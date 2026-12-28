use core::{mem::size_of, ptr, slice, str};
use minik_abi::*;

use crate::{
    arch::{self, Frame},
    descriptor, fs, groups, log,
    memory::{self, AddressSpace},
    net, socket,
};

const MAX_PROCESSES: usize = 16;
const MAX_TASKS: usize = 32;
const KERNEL_STACK: usize = 32 * 1024;
const THREAD_STACKS: u64 = 0x6000_0000;
const THREAD_STRIDE: u64 = 0x20000;
const STACK_TOP: u64 = 0x7000_0000;
const STACK_PAGES: u64 = 16;
const HEAP_START: u64 = 0x1000_0000;
const HEAP_END: u64 = 0x1100_0000;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Free,
    Reserved,
    Ready,
    Running,
    Waiting,
    Blocked,
    Polling,
    Zombie,
    Sleeping,
    Joining,
    Futex,
    Kernel,
    Stopping,
}

fn poll_requested_events(owner: usize, fd: i64, interest: u64) -> u64 {
    let mask = unsafe { descriptor::poll_mask(&PROCESSES[owner].fds, fd, interest) };
    poll_events(owner, fd) & mask
}

struct Process {
    pid: u64,
    parent: u64,
    state: State,
    waiter: u64,
    code: i64,
    reap: bool,
    orphan: bool,
    name: [u8; 32],
    args: [u8; MAX_ARGS],
    args_len: usize,
    argv: ArgVector,
    environment: EnvVector,
    terminal_mode: u64,
    graphical_console: u64,
    heap: u64,
    space: AddressSpace,
    fds: descriptor::Table,
    cwd: usize,
    root: usize,
    jail: u64,
    identity: Identity,
    job: u64,
    pending_exit: Option<i64>,
    session: u64,
    process_group: u64,
    controlling_tty: u64,
    metrics: RuntimeProcessInfo,
}

impl Process {
    const EMPTY: Self = Self {
        pid: 0,
        parent: 0,
        state: State::Free,
        waiter: 0,
        code: 0,
        reap: false,
        orphan: false,
        name: [0; 32],
        args: [0; MAX_ARGS],
        args_len: 0,
        argv: ArgVector::EMPTY,
        environment: EnvVector::EMPTY,
        terminal_mode: TERMINAL_RAW,
        graphical_console: 0,
        heap: HEAP_START,
        space: AddressSpace::EMPTY,
        fds: descriptor::EMPTY,
        cwd: 0,
        root: 0,
        jail: 0,
        identity: crate::access::ROOT,
        job: 0,
        pending_exit: None,
        session: 0,
        process_group: 0,
        controlling_tty: 0,
        metrics: RuntimeProcessInfo {
            pid: 0,
            parent: 0,
            uid: 0,
            state: 0,
            user_us: 0,
            kernel_us: 0,
            owned_frames: 0,
            io_wait_us: 0,
            io_completed: 0,
            io_latency_us: 0,
            io_max_us: 0,
            name: [0; 32],
        },
    };
}

struct Task {
    tid: u64,
    owner: usize,
    state: State,
    frame: Frame,
    fpu: crate::fpu::State,
    leader: bool,
    detached: bool,
    waiting: u64,
    waiter: u64,
    result_address: u64,
    code: i64,
    stack: u64,
    reap: bool,
    deadline: u64,
    futex: u64,
    io_fd: u64,
    io_write: bool,
    job_started: bool,
    poll_at: u64,
    io_start: Option<u64>,
    io_pending: Option<u64>,
    poll_fds: [PollFd; MAX_FDS],
    poll_count: usize,
    poll_deadline: Option<u64>,
    poll_active: bool,
}

impl Task {
    const EMPTY: Self = Self {
        tid: 0,
        owner: 0,
        state: State::Free,
        frame: Frame::EMPTY,
        fpu: crate::fpu::State::CLEAN,
        leader: false,
        detached: false,
        waiting: 0,
        waiter: 0,
        result_address: 0,
        code: 0,
        stack: 0,
        reap: false,
        deadline: 0,
        futex: 0,
        io_fd: 0,
        io_write: false,
        job_started: false,
        poll_at: 0,
        io_start: None,
        io_pending: None,
        poll_fds: [PollFd { fd: -1, events: 0, revents: 0 }; MAX_FDS],
        poll_count: 0,
        poll_deadline: None,
        poll_active: false,
    };
}

static mut STACK_TOPS: [u64; MAX_TASKS] = [0; MAX_TASKS];

pub fn init_stacks() {
    let tops =
        core::array::from_fn(|index| memory::kernel_stack(index + 4, KERNEL_STACK / PAGE_SIZE));
    unsafe { STACK_TOPS = tops };
}
static mut PROCESSES: [Process; MAX_PROCESSES] = [const { Process::EMPTY }; MAX_PROCESSES];
static mut TASKS: [Task; MAX_TASKS] = [const { Task::EMPTY }; MAX_TASKS];
const NO_TASK_INDEX: usize = MAX_TASKS;
static mut CURRENTS: [usize; crate::smp::MAX_CPUS] = [MAX_PROCESSES; crate::smp::MAX_CPUS];
static mut CURRENT_TASKS: [usize; crate::smp::MAX_CPUS] = [NO_TASK_INDEX; crate::smp::MAX_CPUS];
static mut CURSORS: [usize; crate::smp::MAX_CPUS] = [MAX_TASKS - 1; crate::smp::MAX_CPUS];
static mut NEXT_PID: u64 = 1;
static mut NEXT_TID: u64 = 1;
static mut RUN_STARTS: [Option<u64>; crate::smp::MAX_CPUS] = [None; crate::smp::MAX_CPUS];
static mut USER_RUN: [bool; crate::smp::MAX_CPUS] = [false; crate::smp::MAX_CPUS];
static mut CPU_USER: [u64; crate::smp::MAX_CPUS] = [0; crate::smp::MAX_CPUS];
static mut CPU_KERNEL: [u64; crate::smp::MAX_CPUS] = [0; crate::smp::MAX_CPUS];
static mut CONSOLE_PID: u64 = 0;
static mut CONSOLE_CONTROLLER: u64 = 0;
static mut CONSOLE_INIT: u64 = 0;
static mut CONSOLE_PRIMARY: u64 = 0;
static mut CONSOLE_EPOCH: u64 = 0;

#[derive(Clone, Copy)]
struct ConsoleLoan {
    state: u64,
    issuer: u64,
    receiver: u64,
    description: usize,
    controller: u64,
    epoch: u64,
    connection: u64,
    generation: u64,
    at: u64,
    mode: u64,
    nonblocking: bool,
    identity: Identity,
    session: u64,
    jail: u64,
}
impl ConsoleLoan {
    const EMPTY: Self = Self {
        state: 0,
        issuer: 0,
        receiver: 0,
        description: 0,
        controller: 0,
        epoch: 0,
        connection: 0,
        generation: 0,
        at: 0,
        mode: 0,
        nonblocking: false,
        identity: Identity { uid: 0, gid: 0 },
        session: 0,
        jail: 0,
    };
    fn matches(self, transfer: descriptor::ConsoleTransfer) -> bool {
        self.state != 0
            && self.connection == transfer.connection
            && self.generation == transfer.generation
            && self.at == transfer.at
            && self.description == transfer.description
            && self.receiver == transfer.receiver
    }
}
static mut CONSOLE_LOAN: ConsoleLoan = ConsoleLoan::EMPTY;

fn console_live(pid: u64) -> bool {
    unsafe {
        pid != 0
            && PROCESSES.iter().any(|p| {
                p.pid == pid
                    && !matches!(p.state, State::Free | State::Zombie)
                    && p.pending_exit.is_none()
            })
    }
}

fn console_credentials(pid: u64) -> Option<(Identity, u64, u64)> {
    unsafe {
        PROCESSES
            .iter()
            .find(|p| {
                p.pid == pid
                    && pid != 0
                    && !matches!(p.state, State::Free | State::Zombie)
                    && p.pending_exit.is_none()
            })
            .map(|p| (p.identity, p.session, p.jail))
    }
}

fn console_context_changing(pid: u64) {
    unsafe {
        if CONSOLE_LOAN.state != 0
            && (CONSOLE_LOAN.issuer == pid
                || CONSOLE_LOAN.receiver == pid
                || CONSOLE_LOAN.controller == pid)
        {
            console_revoke();
        }
    }
}

fn console_revoke() {
    unsafe {
        let loan = CONSOLE_LOAN;
        CONSOLE_LOAN = ConsoleLoan::EMPTY;
        if loan.state == 2 {
            descriptor::restore_console_nonblocking(loan.description, loan.nonblocking);
            if loan.epoch == CONSOLE_EPOCH && loan.issuer == CONSOLE_PID {
                if let Some(owner) = PROCESSES.iter_mut().find(|p| {
                    p.pid == loan.issuer
                        && !matches!(p.state, State::Free | State::Zombie)
                        && p.pending_exit.is_none()
                }) {
                    owner.terminal_mode = loan.mode;
                }
            }
        }
    }
}

fn console_loan_live() -> bool {
    unsafe {
        let loan = CONSOLE_LOAN;
        if loan.state == 0 {
            return false;
        }
        if loan.epoch != CONSOLE_EPOCH
            || loan.issuer != CONSOLE_PID
            || loan.controller != CONSOLE_CONTROLLER
            || !console_live(loan.issuer)
            || !console_live(loan.receiver)
            || !console_live(loan.controller)
            || [loan.issuer, loan.receiver, loan.controller]
                .into_iter()
                .any(|pid| {
                    console_credentials(pid) != Some((loan.identity, loan.session, loan.jail))
                })
        {
            console_revoke();
            return false;
        }
        loan.state == 2
    }
}

pub fn console_description(description: usize) -> bool {
    console_description_for(current(), description)
}

pub fn console_set_description(description: usize) -> bool {
    unsafe {
        if current() != MAX_PROCESSES
            && !graphical_console()
            && console_loan_live()
            && PROCESSES[current()].pid == CONSOLE_LOAN.issuer
            && description == CONSOLE_LOAN.description
        {
            console_revoke();
        }
    }
    console_description(description)
}

fn console_description_for(index: usize, description: usize) -> bool {
    if index == MAX_PROCESSES {
        return false;
    }
    unsafe {
        if PROCESSES[index].graphical_console != 0 {
            return console_for(index);
        }
        if console_loan_live() {
            return PROCESSES[index].pid == CONSOLE_LOAN.receiver
                && description == CONSOLE_LOAN.description
                && PROCESSES[index].pending_exit.is_none();
        }
        let selected = if CONSOLE_PID == 0 {
            CONSOLE_PRIMARY
        } else {
            CONSOLE_PID
        };
        PROCESSES[index].pid == selected && console_live(selected)
    }
}

fn console_fd_for(index: usize, fd: u64) -> bool {
    if index == MAX_PROCESSES {
        return false;
    }
    unsafe {
        descriptor::console_id(&PROCESSES[index].fds, fd)
            .is_ok_and(|id| console_description_for(index, id))
    }
}

pub fn console_offer(transfer: descriptor::ConsoleTransfer) {
    unsafe {
        if graphical_console()
            || current() == MAX_PROCESSES
            || console_loan_live()
            || PROCESSES[current()].pid != CONSOLE_PID
            || !console_live(CONSOLE_PID)
            || !console_live(CONSOLE_CONTROLLER)
            || !console_live(transfer.receiver)
        {
            return;
        }
        let Some((identity, session, jail)) = console_credentials(CONSOLE_PID) else {
            return;
        };
        if console_credentials(transfer.receiver) != Some((identity, session, jail))
            || console_credentials(CONSOLE_CONTROLLER) != Some((identity, session, jail))
        {
            return;
        }
        CONSOLE_LOAN = ConsoleLoan {
            state: 1,
            issuer: CONSOLE_PID,
            receiver: transfer.receiver,
            description: transfer.description,
            controller: CONSOLE_CONTROLLER,
            epoch: CONSOLE_EPOCH,
            connection: transfer.connection,
            generation: transfer.generation,
            at: transfer.at,
            identity,
            session,
            jail,
            ..ConsoleLoan::EMPTY
        };
    }
}

pub fn console_received(transfer: descriptor::ConsoleTransfer) {
    unsafe {
        if !CONSOLE_LOAN.matches(transfer) || CONSOLE_LOAN.state != 1 {
            return;
        }
        console_loan_live();
        if CONSOLE_LOAN.state != 1 {
            return;
        }
        if current() == MAX_PROCESSES || PROCESSES[current()].pid != transfer.receiver {
            console_revoke();
            return;
        }
        let owner = PROCESSES
            .iter()
            .find(|p| p.pid == CONSOLE_LOAN.issuer)
            .expect("live Console issuer");
        CONSOLE_LOAN.mode = owner.terminal_mode;
        CONSOLE_LOAN.nonblocking = descriptor::console_nonblocking(transfer.description);
        CONSOLE_LOAN.state = 2;
    }
}

pub fn console_discarded(transfer: descriptor::ConsoleTransfer) {
    unsafe {
        if CONSOLE_LOAN.matches(transfer) && CONSOLE_LOAN.state == 1 {
            console_revoke();
        }
    }
}

pub fn console_connection_closed(index: usize, generation: u64) {
    unsafe {
        if CONSOLE_LOAN.state != 0
            && CONSOLE_LOAN.connection / 2 == index as u64
            && CONSOLE_LOAN.generation == generation
        {
            console_revoke();
        }
    }
}

pub fn console_description_closed(description: usize) {
    unsafe {
        if CONSOLE_LOAN.state != 0 && CONSOLE_LOAN.description == description {
            console_revoke();
        }
    }
}

pub fn console_alias_closed(description: usize) {
    unsafe {
        if CONSOLE_LOAN.state == 2
            && CONSOLE_LOAN.description == description
            && !PROCESSES
                .iter()
                .any(|p| p.pid == CONSOLE_LOAN.receiver && p.fds.contains(&description))
        {
            console_revoke();
        }
    }
}

pub fn console_input() -> bool {
    console_for(current())
}

pub fn graphical_console() -> bool {
    current() != MAX_PROCESSES && unsafe { PROCESSES[current()].graphical_console != 0 }
}

fn console_context() -> (u64, u64) {
    if graphical_console() {
        crate::graphical_console::context()
    } else {
        unsafe { (CONSOLE_CONTROLLER, CONSOLE_PID) }
    }
}

pub fn terminal_cooked() -> bool {
    selected_cooked(console_context().1)
}

pub fn graphical_cooked() -> bool {
    selected_cooked(crate::graphical_console::context().1)
}

fn selected_cooked(selected: u64) -> bool {
    unsafe {
        if selected == 0 {
            return false;
        }
        let index = PROCESSES
            .iter()
            .position(|p| p.pid == selected && p.state != State::Free)
            .unwrap_or(MAX_PROCESSES);
        index != MAX_PROCESSES && PROCESSES[index].terminal_mode == TERMINAL_COOKED
    }
}

fn terminal_mode(mode: u64) -> Result<i64, i64> {
    terminal_mode_fd(mode, 0)
}

fn terminal_mode_fd(mode: u64, fd: u64) -> Result<i64, i64> {
    if mode > TERMINAL_COOKED {
        return Err(INVALID);
    }
    unsafe {
        if !descriptor::console(&PROCESSES[current()].fds, fd)? {
            return Err(BAD_FD);
        }
        if !graphical_console() {
            let description = descriptor::console_id(&PROCESSES[current()].fds, fd)?;
            if !console_set_description(description) {
                return Err(PERMISSION);
            }
        }
        let (controller, selected) = console_context();
        if mode == TERMINAL_COOKED && controller == 0 {
            return Err(PERMISSION);
        }
        if console_input() || !graphical_console() {
            if mode == TERMINAL_RAW
                && if graphical_console() {
                    terminal_cooked()
                } else {
                    physical_console_cooked()
                }
            {
                descriptor::switch_raw()?;
            }
            PROCESSES[current()].terminal_mode = mode;
            if let Some(selected) = PROCESSES.iter_mut().find(|p| p.pid == selected) {
                selected.terminal_mode = mode;
            }
        } else {
            PROCESSES[current()].terminal_mode = mode;
        }
    }
    Ok(0)
}

fn console_for(mut index: usize) -> bool {
    if index == MAX_PROCESSES {
        return false;
    }
    unsafe {
        if PROCESSES[index].graphical_console == 0 {
            return console_fd_for(index, 0);
        }
        let (controller, selected) = if PROCESSES[index].graphical_console != 0 {
            crate::graphical_console::context()
        } else {
            (CONSOLE_CONTROLLER, CONSOLE_PID)
        };
        if selected == 0 {
            return true;
        }
        if selected == controller {
            return PROCESSES[index].pid == selected;
        }
        for _ in 0..MAX_PROCESSES {
            let process = &PROCESSES[index];
            if process.pid == selected {
                return process.pending_exit.is_none();
            }
            if process.pending_exit.is_some() {
                return false;
            }
            let Some(parent) = PROCESSES
                .iter()
                .position(|p| p.state != State::Free && p.pid == process.parent)
            else {
                return false;
            };
            index = parent;
        }
        false
    }
}

pub fn user_dispatch() {
    unsafe {
        let cpu = crate::smp::cpu();
        let now = crate::clock::micros();
        charge_cpu(cpu, now);
        RUN_STARTS[cpu] = Some(now);
        USER_RUN[cpu] = true;
    }
}

pub fn restore_fpu() {
    unsafe {
        assert_ne!(
            current_task(),
            NO_TASK_INDEX,
            "FPU return without task lease"
        );
        crate::fpu::restore_task(ptr::addr_of!(TASKS[current_task()].fpu));
    }
}

pub fn cancelling() -> bool {
    unsafe { current() != MAX_PROCESSES && PROCESSES[current()].pending_exit.is_some() }
}

fn kill(pid: u64) -> Result<i64, i64> {
    unsafe {
        if pid == 0 || pid == 1 {
            return Err(PERMISSION);
        }
        let caller = current();
        let target = PROCESSES
            .iter()
            .position(|p| p.pid == pid && p.state != State::Free)
            .ok_or(NO_PROCESS)?;
        if target == caller {
            return Err(PERMISSION);
        }
        if !visible(&PROCESSES[target]) {
            return Err(PERMISSION);
        }
        if identity().uid != 0 && identity().uid != PROCESSES[target].identity.uid {
            return Err(PERMISSION);
        }
        if PROCESSES[target].state == State::Zombie {
            return Err(NO_PROCESS);
        }
        begin_process_exit(target, 137);
        Ok(0)
    }
}

fn current() -> usize {
    unsafe { CURRENTS[crate::smp::cpu()] }
}

fn current_task() -> usize {
    unsafe { CURRENT_TASKS[crate::smp::cpu()] }
}

pub fn identity() -> Identity {
    if current() == MAX_PROCESSES {
        crate::access::ROOT
    } else {
        unsafe { PROCESSES[current()].identity }
    }
}

fn cwd() -> usize {
    if current() == MAX_PROCESSES {
        0
    } else {
        unsafe { PROCESSES[current()].cwd }
    }
}

fn root() -> usize {
    if current() == MAX_PROCESSES {
        0
    } else {
        unsafe { PROCESSES[current()].root }
    }
}

pub fn jailed() -> bool {
    current() != MAX_PROCESSES && unsafe { PROCESSES[current()].jail != 0 }
}

fn visible(process: &Process) -> bool {
    !jailed() || unsafe { process.jail == PROCESSES[current()].jail }
}

fn visible_parent(process: &Process) -> u64 {
    if !jailed() {
        return process.parent;
    }
    unsafe {
        if PROCESSES
            .iter()
            .any(|p| p.pid == process.parent && visible(p))
        {
            process.parent
        } else {
            0
        }
    }
}

async fn path_namespace(path: &str) -> Result<Option<crate::storage::Lease>, i64> {
    // A non-global root cannot cross backends or traverse the global /data mount.
    if jailed() && root() != 0 {
        Ok(if root() >= 64 {
            Some(crate::storage::lease().await)
        } else {
            None
        })
    } else {
        fs::namespace(path, cwd()).await
    }
}

async fn read_path(
    address: u64,
    length: u64,
    output: &mut [u8; MAX_PATH],
) -> Result<(&str, Option<crate::storage::Lease>), i64> {
    let mut input = [0; MAX_PATH];
    let path = read_text(address, length, &mut input)?;
    let namespace = path_namespace(path).await?;
    let len = fs::resolve(path, cwd(), root(), output).await?;
    Ok((
        str::from_utf8(&output[..len]).map_err(|_| INVALID)?,
        namespace,
    ))
}
pub fn job_identity() -> u64 {
    if current_task() == NO_TASK_INDEX {
        u64::MAX
    } else {
        unsafe { TASKS[current_task()].tid }
    }
}

#[cfg(feature = "irq-read-test")]
pub fn irq_read_test_active() -> bool {
    let index = current_task();
    index != NO_TASK_INDEX && unsafe { TASKS[index].frame.rax == FD_READ }
}

fn field<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N], i64> {
    data.get(offset..offset.checked_add(N).ok_or(INVALID)?)
        .ok_or(INVALID)?
        .try_into()
        .map_err(|_| INVALID)
}

async fn elf_load(space: &mut AddressSpace, executable: &fs::Executable) -> Result<u64, i64> {
    let mut data = [0; 64];
    executable.read(0, &mut data).await?;
    let data = &data[..];
    if data.get(..7) != Some(b"\x7fELF\x02\x01\x01")
        || u16::from_le_bytes(field(data, 16)?) != 2
        || u16::from_le_bytes(field(data, 18)?) != 62
        || u32::from_le_bytes(field(data, 20)?) != 1
        || u16::from_le_bytes(field(data, 52)?) != 64
        || u16::from_le_bytes(field(data, 54)?) != 56
    {
        return Err(INVALID);
    }
    let entry = u64::from_le_bytes(field(data, 24)?);
    let offset = usize::try_from(u64::from_le_bytes(field(data, 32)?)).map_err(|_| INVALID)?;
    let count = u16::from_le_bytes(field(data, 56)?) as usize;
    if count == 0 || count > 16 {
        return Err(INVALID);
    }
    if offset.checked_add(count * 56).ok_or(INVALID)? > executable.len().await? {
        return Err(INVALID);
    }
    let mut valid_entry = false;
    for index in 0..count {
        let header = offset.checked_add(index * 56).ok_or(INVALID)?;
        let mut bytes = [0; 56];
        executable.read(header, &mut bytes).await?;
        let header = &bytes[..];
        let kind = u32::from_le_bytes(field(header, 0)?);
        if kind == 2 || kind == 3 {
            return Err(INVALID);
        }
        if kind != 1 {
            continue;
        }
        let flags = u32::from_le_bytes(field(header, 4)?);
        let file_offset = u64::from_le_bytes(field(header, 8)?);
        let address = u64::from_le_bytes(field(header, 16)?);
        let file_size = u64::from_le_bytes(field(header, 32)?);
        let mem_size = u64::from_le_bytes(field(header, 40)?);
        let alignment = u64::from_le_bytes(field(header, 48)?);
        if file_size > mem_size
            || flags & !7 != 0
            || flags & 3 == 3
            || alignment > 1
                && (!alignment.is_power_of_two() || address % alignment != file_offset % alignment)
            || address < 0x400000
            || address.checked_add(mem_size).ok_or(INVALID)? > 0x1000000
        {
            return Err(INVALID);
        }
        if file_offset.checked_add(file_size).ok_or(INVALID)? > executable.len().await? as u64 {
            return Err(INVALID);
        }
        if mem_size == 0 {
            continue;
        }
        let first = address & !0xfff;
        let last = (address + mem_size).div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
        for page in (first..last).step_by(PAGE_SIZE) {
            space.map(page, flags & 2 != 0, flags & 1 != 0)?;
        }
        let mut copied = 0;
        let mut contents = [0; PAGE_SIZE];
        while copied < file_size as usize {
            let destination = address + copied as u64;
            let chunk =
                (PAGE_SIZE - destination as usize % PAGE_SIZE).min(file_size as usize - copied);
            executable
                .read(file_offset as usize + copied, &mut contents[..chunk])
                .await?;
            unsafe {
                ptr::copy_nonoverlapping(
                    contents.as_ptr(),
                    memory::direct(space.translate(destination, false)?),
                    chunk,
                );
            }
            copied += chunk;
        }
        valid_entry |= flags & 1 != 0 && (address..address + mem_size).contains(&entry);
    }
    if !valid_entry {
        return Err(INVALID);
    }
    for page in ((STACK_TOP - STACK_PAGES * PAGE_SIZE as u64)..STACK_TOP).step_by(PAGE_SIZE) {
        space.map(page, true, false)?;
    }
    Ok(entry)
}

pub async fn spawn(command: &str, parent: u64) -> Result<u64, i64> {
    spawn_io(command, parent, None).await
}

async fn spawn_io(command: &str, parent: u64, stdio: Option<[u64; 3]>) -> Result<u64, i64> {
    let mut argv = ArgVector::EMPTY;
    for arg in command.split_ascii_whitespace() {
        argv.push(arg, MAX_ARGC)?;
    }
    let program = command.split_whitespace().next().ok_or(INVALID)?;
    spawn_with(program, command, &argv, parent, stdio, false).await
}

async fn spawn_with(
    program: &str,
    command: &str,
    argv: &ArgVector,
    parent: u64,
    stdio: Option<[u64; 3]>,
    new_console: bool,
) -> Result<u64, i64> {
    if command.is_empty() || command.len() > MAX_ARGS || command.as_bytes().contains(&0) {
        return Err(INVALID);
    }
    argv.validate(MAX_ARGC)?;
    if program.is_empty()
        || program.as_bytes().contains(&0)
        || argv.count == 0
        || argv.iter().next() == Some("")
    {
        return Err(INVALID);
    }
    let mut path = [0u8; MAX_PATH];
    let _namespace = if program.contains('/') || jailed() {
        path_namespace(program).await?
    } else {
        None
    };
    let path_len = if program.contains('/') {
        fs::resolve(program, cwd(), root(), &mut path).await?
    } else {
        if program.len() + 5 > path.len() {
            return Err(TOO_LARGE);
        }
        path[..5].copy_from_slice(b"/bin/");
        path[5..5 + program.len()].copy_from_slice(program.as_bytes());
        let len = program.len() + 5;
        if jailed() {
            let mut input = [0; MAX_PATH];
            input[..len].copy_from_slice(&path[..len]);
            fs::resolve(
                str::from_utf8(&input[..len]).map_err(|_| INVALID)?,
                cwd(),
                root(),
                &mut path,
            )
            .await?
        } else {
            len
        }
    };
    let path = str::from_utf8(&path[..path_len]).map_err(|_| INVALID)?;
    let executable = fs::executable(path).await?;
    let name = path.rsplit('/').next().ok_or(INVALID)?;
    if name.len() >= 32 {
        return Err(TOO_LARGE);
    }
    unsafe {
        if NEXT_PID > i64::MAX as u64 || NEXT_TID > i64::MAX as u64 {
            return Err(NO_PROCESS);
        }
        let index = PROCESSES
            .iter()
            .position(|process| process.state == State::Free)
            .ok_or(NO_PROCESS)?;
        let task_index = TASKS
            .iter()
            .position(|t| t.state == State::Free)
            .ok_or(NO_TASK)?;
        let mut fds = if parent == 0 || new_console {
            descriptor::initial()?
        } else {
            let source = PROCESSES
                .iter()
                .find(|p| p.pid == parent && p.state != State::Free)
                .ok_or(NO_PROCESS)?;
            descriptor::inherit(&source.fds, stdio)?
        };
        let (identity, group) = if parent == 0 {
            (crate::access::ROOT, 1)
        } else {
            let source = PROCESSES
                .iter()
                .find(|p| p.pid == parent && p.state != State::Free)
                .ok_or(NO_PROCESS)?;
            (source.identity, source.space.group)
        };
        if let Err(error) = groups::transfer(0, group, 0, 1, 1) {
            descriptor::release(&mut fds);
            return Err(error);
        }
        PROCESSES[index].state = State::Reserved;
        TASKS[task_index].state = State::Reserved;
        TASKS[task_index].owner = index;
        let mut process = Process::EMPTY;
        process.identity = identity;
        process.space.group = group;
        let loaded = match process.space.create() {
            Ok(()) => elf_load(&mut process.space, &executable).await,
            Err(error) => Err(error),
        };
        let entry = match loaded {
            Ok(entry) => entry,
            Err(error) => {
                process.space.destroy();
                groups::transfer(group, 0, 0, 1, 1).expect("rollback spawn quota");
                descriptor::release(&mut fds);
                PROCESSES[index] = Process::EMPTY;
                TASKS[task_index] = Task::EMPTY;
                return Err(error);
            }
        };
        process.pid = NEXT_PID;
        NEXT_PID += 1;
        process.parent = parent;
        process.name[..name.len()].copy_from_slice(name.as_bytes());
        process.args[..command.len()].copy_from_slice(command.as_bytes());
        process.args_len = command.len();
        process.argv = *argv;
        if parent != 0 {
            let source = &PROCESSES[current()];
            process.environment = source.environment;
            process.terminal_mode = source.terminal_mode;
            process.graphical_console = source.graphical_console;
            process.session = source.session;
            process.process_group = source.process_group;
            process.controlling_tty = source.controlling_tty;
            if new_console {
                process.graphical_console = parent;
            }
        }
        process.fds = fds;
        process.cwd = if parent == 0 { 0 } else { cwd() };
        process.root = if parent == 0 { 0 } else { root() };
        process.jail = if parent == 0 {
            0
        } else {
            PROCESSES[current()].jail
        };
        if parent == 0 {
            process.session = process.pid;
            process.process_group = process.pid;
        }
        if CONSOLE_INIT != 0 && parent == CONSOLE_INIT && process.graphical_console == 0 {
            if console_live(CONSOLE_PRIMARY) {
                process.space.destroy();
                groups::transfer(group, 0, 0, 1, 1).expect("rollback primary spawn quota");
                descriptor::release(&mut process.fds);
                PROCESSES[index] = Process::EMPTY;
                TASKS[task_index] = Task::EMPTY;
                return Err(BUSY);
            }
            CONSOLE_PRIMARY = process.pid;
        }
        fs::retain(process.cwd);
        fs::retain(process.root);
        process.state = State::Ready;
        let pid = process.pid;
        PROCESSES[index] = process;
        TASKS[task_index] = Task {
            tid: NEXT_TID,
            owner: index,
            state: State::Ready,
            leader: true,
            frame: Frame {
                rip: entry,
                rsp: STACK_TOP - 8,
                ..Frame::EMPTY
            },
            ..Task::EMPTY
        };
        NEXT_TID += 1;
        Ok(pid)
    }
}

fn live_count() -> u64 {
    unsafe {
        PROCESSES
            .iter()
            .filter(|process| {
                !matches!(process.state, State::Free | State::Reserved | State::Zombie)
            })
            .count() as u64
    }
}

fn read_text(address: u64, length: u64, buffer: &mut [u8]) -> Result<&str, i64> {
    let length = usize::try_from(length).map_err(|_| TOO_LARGE)?;
    let target = buffer.get_mut(..length).ok_or(TOO_LARGE)?;
    unsafe {
        PROCESSES[current()].space.read(address, target)?;
    }
    str::from_utf8(target).map_err(|_| INVALID)
}

fn write_value<T: Copy>(address: u64, value: &T) -> Result<(), i64> {
    // The ABI records have no padding and contain only initialized integer fields.
    let bytes = unsafe { slice::from_raw_parts(value as *const T as *const u8, size_of::<T>()) };
    unsafe { PROCESSES[current()].space.write(address, bytes) }
}

fn read_value<T: Copy + Default>(address: u64) -> Result<T, i64> {
    let mut value = T::default();
    // Used only with ABI records whose integer fields accept every bit pattern.
    let bytes =
        unsafe { slice::from_raw_parts_mut(&mut value as *mut T as *mut u8, size_of::<T>()) };
    unsafe {
        PROCESSES[current()].space.read(address, bytes)?;
    }
    Ok(value)
}

fn finish(code: i64) {
    finish_process(current(), code);
}

fn finish_process(owner: usize, code: i64) {
    unsafe {
        let pid = PROCESSES[owner].pid;
        if pid == 1 {
            panic!("init exited with status {}", code);
        }
        account_all();
        console_context_changing(pid);
        if CONSOLE_PRIMARY == pid {
            CONSOLE_PRIMARY = 0;
        }
        // A parked remote owns no task-stack pointer or user translation.
        // Invalidate its lease before slots, frames or descriptors can be reused.
        for cpu in 0..crate::smp::count() {
            if cpu != crate::smp::cpu() && CURRENTS[cpu] == owner {
                CURRENT_TASKS[cpu] = NO_TASK_INDEX;
                CURRENTS[cpu] = MAX_PROCESSES;
                RUN_STARTS[cpu] = None;
            }
        }
        socket::release(pid);
        crate::display::retire(pid);
        crate::audio::retire(pid);
        retire_graphical_console(pid);
        crate::graphical_console::retire(pid);
        if CONSOLE_CONTROLLER == pid {
            CONSOLE_EPOCH = CONSOLE_EPOCH.checked_add(1).expect("Console epoch exhausted");
            CONSOLE_CONTROLLER = 0;
            CONSOLE_PID = 0;
            descriptor::reset_console();
        } else if CONSOLE_PID == pid {
            CONSOLE_EPOCH = CONSOLE_EPOCH.checked_add(1).expect("Console epoch exhausted");
            CONSOLE_PID = CONSOLE_CONTROLLER;
            descriptor::reset_console();
        }
        descriptor::release(&mut PROCESSES[owner].fds);
        fs::release(PROCESSES[owner].cwd);
        fs::release(PROCESSES[owner].root);
        PROCESSES[owner].code = code;
        PROCESSES[owner].state = State::Zombie;
        let now = crate::clock::micros();
        for task in TASKS
            .iter_mut()
            .filter(|t| t.state != State::Free && t.owner == owner)
        {
            if let Some(start) = task.io_pending.take() {
                PROCESSES[owner].metrics.io_wait_us += now.saturating_sub(start);
            }
        }
        for task in TASKS
            .iter_mut()
            .filter(|t| t.state != State::Free && t.owner == owner)
        {
            task.state = State::Zombie;
            task.reap = true;
        }
        let mut reap = PROCESSES[owner].orphan;
        let parent = PROCESSES[owner].parent;
        let waiter = PROCESSES[owner].waiter;
        for task in TASKS.iter_mut() {
            if task.tid == waiter
                && task.state == State::Waiting
                && PROCESSES[task.owner].pid == parent
                && task.waiting == pid
            {
                task.frame.rax = code as u64;
                task.state = State::Ready;
                reap = true;
            }
        }
        for process in PROCESSES.iter_mut() {
            if process.state != State::Free && process.parent == pid {
                process.parent = 1;
                process.orphan = true;
                if process.state == State::Zombie {
                    process.reap = true;
                }
            }
        }
        PROCESSES[owner].reap = reap;
    }
}

fn begin_exit(code: i64) {
    begin_process_exit(current(), code);
}

fn retire_graphical_console(pid: u64) {
    if crate::graphical_console::owner() != pid {
        return;
    }
    crate::graphical_console::begin_close();
    unsafe {
        for index in 0..MAX_PROCESSES {
            if PROCESSES[index].state != State::Free && PROCESSES[index].graphical_console == pid {
                PROCESSES[index].orphan = true;
                if PROCESSES[index].state == State::Zombie {
                    PROCESSES[index].reap = true;
                } else if PROCESSES[index].pending_exit.is_none() {
                    begin_process_exit(index, 137);
                }
            }
        }
    }
}

fn begin_process_exit(owner: usize, code: i64) {
    unsafe {
        if PROCESSES[owner].job == 0 {
            finish_process(owner, code);
            return;
        }
        account_all();
        PROCESSES[owner].pending_exit = Some(code);
        let active = PROCESSES[owner].job;
        for task in TASKS.iter_mut() {
            if task.owner == owner && task.state != State::Free && task.tid != active {
                task.state = State::Stopping;
            }
        }
        for cpu in 0..crate::smp::count() {
            if cpu != crate::smp::cpu() && CURRENTS[cpu] == owner {
                CURRENT_TASKS[cpu] = NO_TASK_INDEX;
                CURRENTS[cpu] = MAX_PROCESSES;
                RUN_STARTS[cpu] = None;
            }
        }
        log!(
            "minik: pid {} retiring; draining pending I/O\n",
            PROCESSES[owner].pid
        );
    }
}

fn thread_create(entry: u64, argument: u64, trampoline: u64, reserved: u64) -> Result<i64, i64> {
    if reserved != 0 {
        return Err(INVALID);
    }
    unsafe {
        if NEXT_TID > i64::MAX as u64 {
            return Err(NO_TASK);
        }
        let process = &mut PROCESSES[current()];
        process.space.check_execute(entry)?;
        process.space.check_execute(trampoline)?;
        let index = TASKS
            .iter()
            .position(|t| t.state == State::Free)
            .ok_or(NO_TASK)?;
        if process.space.remaining() < STACK_PAGES as usize + 4
            || memory::stats().1 < STACK_PAGES as usize + 4
        {
            return Err(NO_MEMORY);
        }
        groups::task(process.space.group, true)?;
        let stack = THREAD_STACKS + index as u64 * THREAD_STRIDE;
        for page in 0..STACK_PAGES {
            if let Err(error) = process
                .space
                .map(stack + page * PAGE_SIZE as u64, true, false)
            {
                for mapped in 0..page {
                    process.space.unmap(stack + mapped * PAGE_SIZE as u64);
                }
                groups::task(process.space.group, false).expect("rollback thread quota");
                return Err(error);
            }
        }
        let rsp = stack + STACK_PAGES * PAGE_SIZE as u64 - 8;
        process.space.write(rsp, &trampoline.to_ne_bytes())?;
        TASKS[index] = Task {
            tid: NEXT_TID,
            owner: current(),
            state: State::Ready,
            stack,
            frame: Frame {
                rip: entry,
                rsp,
                rdi: argument,
                ..Frame::EMPTY
            },
            ..Task::EMPTY
        };
        NEXT_TID += 1;
        Ok(TASKS[index].tid as i64)
    }
}

fn thread_exit(code: i64) {
    unsafe {
        let task = &mut TASKS[current_task()];
        task.state = State::Zombie;
        task.code = code;
        task.reap = task.detached;
        let waiter = task.waiter;
        let target = TASKS
            .iter()
            .position(|t| t.tid == waiter && t.state == State::Joining);
        if let Some(index) = target {
            let address = TASKS[index].result_address;
            TASKS[index].frame.rax = PROCESSES[current()]
                .space
                .write(address, &code.to_ne_bytes())
                .map_or_else(|error| error as u64, |()| 0);
            TASKS[index].state = State::Ready;
            TASKS[current_task()].reap = true;
        }
        if !TASKS
            .iter()
            .any(|t| t.owner == current() && !matches!(t.state, State::Free | State::Zombie))
        {
            finish(0);
        }
    }
}

fn join(tid: u64, address: u64) -> Result<i64, i64> {
    unsafe {
        PROCESSES[current()]
            .space
            .check_write(address, size_of::<i64>())?;
        let index = TASKS
            .iter()
            .position(|t| t.tid == tid && t.owner == current() && t.state != State::Free)
            .ok_or(NO_TASK)?;
        if index == current_task() || TASKS[index].leader {
            return Err(DEADLOCK);
        }
        let mut cursor = index;
        for _ in 0..MAX_TASKS {
            if TASKS[cursor].state != State::Joining {
                break;
            }
            let next = TASKS[cursor].waiting;
            if next == TASKS[current_task()].tid {
                return Err(DEADLOCK);
            }
            cursor = TASKS
                .iter()
                .position(|t| t.tid == next && t.state != State::Free)
                .ok_or(NO_TASK)?;
        }
        if TASKS[index].detached {
            return Err(INVALID);
        }
        if TASKS[index].waiter != 0 {
            return Err(BUSY);
        }
        if TASKS[index].state == State::Zombie {
            write_value(address, &TASKS[index].code)?;
            TASKS[index].reap = true;
        } else {
            TASKS[index].waiter = TASKS[current_task()].tid;
            TASKS[current_task()].state = State::Joining;
            TASKS[current_task()].waiting = tid;
            TASKS[current_task()].result_address = address;
        }
        Ok(0)
    }
}

fn detach(tid: u64) -> Result<i64, i64> {
    unsafe {
        let task = TASKS
            .iter_mut()
            .find(|t| t.tid == tid && t.owner == current() && t.state != State::Free)
            .ok_or(NO_TASK)?;
        if task.leader || task.detached {
            return Err(INVALID);
        }
        if task.waiter != 0 || task.reap {
            return Err(BUSY);
        }
        task.detached = true;
        task.reap = true;
        Ok(0)
    }
}

fn poll_events(owner: usize, fd: i64) -> u64 {
    unsafe {
        let cpu = crate::smp::cpu();
        let previous = CURRENTS[cpu];
        CURRENTS[cpu] = owner;
        let events = descriptor::events(
            &PROCESSES[owner].fds,
            fd,
            PROCESSES[owner].graphical_console != 0,
        );
        CURRENTS[cpu] = previous;
        events
    }
}

fn futex_address(address: u64) -> Result<u32, i64> {
    if address % 4 != 0 {
        return Err(INVALID);
    }
    unsafe {
        let space = &mut PROCESSES[current()].space;
        space.check_write(address, 4)?;
        let physical = space.translate(address, true)?;
        Ok(
            (*memory::direct(physical).cast::<core::sync::atomic::AtomicU32>())
                .load(core::sync::atomic::Ordering::SeqCst),
        )
    }
}

async fn syscall(frame: Frame) -> Result<i64, i64> {
    let (a, b, c, d) = (frame.rdi, frame.rsi, frame.rdx, frame.r10);
    let mut path_buffer = [0; MAX_PATH];
    if jailed()
        && matches!(
            frame.rax,
            CONSOLE_OWNER
                | MEMORY_INFO
                | CPU_INFO
                | RUNTIME_CPU_INFO
                | RUNTIME_MEMORY_INFO
                | DEVICE_IRQ_INFO
                | STORAGE_INFO
                | BLOCK_CACHE_INFO
                | GROUP_INFO
                | NETWORK_INFO
                | NETWORK_CONFIG
                | NETWORK_LEASE
                | ARP_INFO
                | PING
                | SOCKET
                | SOCKET_BIND
                | SOCKET_CONNECT
                | SOCKET_SEND
                | SOCKET_RECV
                | SOCKET_CLOSE
                | SOCKET_LISTEN
                | SOCKET_ACCEPT
                | SOCKET_LOCAL
                | SOCKET_DIAGNOSTICS
        )
    {
        return Err(PERMISSION);
    }
    match frame.rax {
        FD_COUNT => {
            if a != 0 || b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            Ok(unsafe { descriptor::count(&PROCESSES[current()].fds) })
        }
        FD_POLL => {
            if d != 0 || b > MAX_FDS as u64 || (c as i64) < -1 {
                return Err(INVALID);
            }
            let len = b as usize;
            let mut records = [PollFd::default(); MAX_FDS];
            let mut bytes = [0; size_of::<PollFd>() * MAX_FDS];
            unsafe {
                PROCESSES[current()].space.check_write(a, len * size_of::<PollFd>())?;
                PROCESSES[current()].space.read(a, &mut bytes[..len * size_of::<PollFd>()])?;
                ptr::copy_nonoverlapping(bytes.as_ptr(), records.as_mut_ptr().cast(), len * size_of::<PollFd>());
                let task_index = current_task();
                let mut count = 0;
                for record in &mut records[..len] {
                    if record.events & !(POLL_READ | POLL_WRITE) != 0 {
                        return Err(INVALID);
                    }
                    record.revents = poll_requested_events(current(), record.fd, record.events);
                    count += usize::from(record.revents != 0);
                }
                let task = &mut TASKS[task_index];
                let timeout = task.poll_active
                    && task.poll_deadline.is_some_and(|t| crate::clock::millis() >= t);
                if count != 0 || c == 0 || timeout {
                    task.poll_active = false;
                    let data = slice::from_raw_parts(records.as_ptr().cast::<u8>(), len * size_of::<PollFd>());
                    PROCESSES[current()].space.write(a, data)?;
                    return Ok(count as i64);
                }
                if !task.poll_active {
                    task.poll_deadline = if c == u64::MAX {
                        None
                    } else {
                        Some(crate::clock::millis().checked_add(c).ok_or(INVALID)?)
                    };
                    task.poll_active = true;
                }
                task.poll_fds = records;
                task.poll_count = len;
                Err(WOULD_BLOCK)
            }
        }
        LOCAL_PAIR | LOCAL_LISTEN | LOCAL_CONNECT | LOCAL_ACCEPT | LOCAL_PEER => {
            let peer = unsafe {
                LocalPeer {
                    pid: PROCESSES[current()].pid,
                    uid: identity().uid,
                    gid: identity().gid,
                }
            };
            let jail = unsafe { PROCESSES[current()].jail };
            match frame.rax {
                LOCAL_PAIR => {
                    if b != 0 || c != 0 || d != 0 {
                        return Err(INVALID);
                    }
                    unsafe {
                        PROCESSES[current()]
                            .space
                            .check_write(a, size_of::<[u64; 2]>())?;
                    }
                    let pair =
                        unsafe { descriptor::local_pair(&mut PROCESSES[current()].fds, peer)? };
                    write_value(a, &pair)?;
                    Ok(0)
                }
                LOCAL_PEER => {
                    if c != 0 || d != 0 {
                        return Err(INVALID);
                    }
                    let peer = unsafe { descriptor::local_peer(&PROCESSES[current()].fds, a)? };
                    write_value(b, &peer)?;
                    Ok(0)
                }
                LOCAL_ACCEPT => {
                    if b != 0 || c != 0 || d != 0 {
                        return Err(INVALID);
                    }
                    unsafe { descriptor::local_accept(&mut PROCESSES[current()].fds, a) }
                }
                _ => {
                    if d != 0 || frame.rax == LOCAL_CONNECT && c != 0 {
                        return Err(INVALID);
                    }
                    let (path, _lease) = read_path(a, b, &mut path_buffer).await?;
                    unsafe {
                        if frame.rax == LOCAL_LISTEN {
                            descriptor::local_listen(
                                &mut PROCESSES[current()].fds,
                                path,
                                c,
                                jail,
                                peer,
                            )
                        } else {
                            descriptor::local_connect(
                                &mut PROCESSES[current()].fds,
                                path,
                                jail,
                                peer,
                            )
                        }
                    }
                }
            }
        }
        LOCAL_SEND | LOCAL_RECV => {
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            let mut request = read_value::<LocalMessage>(b)?;
            let len = usize::try_from(request.length).map_err(|_| TOO_LARGE)?;
            if len > 4096 || request.count > LOCAL_RIGHTS as u64 {
                return Err(TOO_LARGE);
            }
            let mut bytes = [0; 4096];
            if frame.rax == LOCAL_SEND {
                unsafe {
                    PROCESSES[current()]
                        .space
                        .read(request.buffer, &mut bytes[..len])?;
                }
                unsafe {
                    descriptor::local_send(
                        &PROCESSES[current()].fds,
                        a,
                        &bytes[..len],
                        &request.rights[..request.count as usize],
                    )
                    .map(|n| n as i64)
                }
            } else {
                unsafe {
                    PROCESSES[current()]
                        .space
                        .check_write(b, size_of::<LocalMessage>())?;
                    PROCESSES[current()]
                        .space
                        .check_write(request.buffer, len)?;
                    let transfer =
                        descriptor::local_recv_transfer(&PROCESSES[current()].fds, a, len);
                    let (len, count) = descriptor::local_recv(
                        &mut PROCESSES[current()].fds,
                        a,
                        &mut bytes[..len],
                        &mut request.rights[..request.count as usize],
                    )?;
                    let copied = PROCESSES[current()]
                        .space
                        .write(request.buffer, &bytes[..len]);
                    request.length = len as u64;
                    request.count = count as u64;
                    let copied = copied.and_then(|_| write_value(b, &request));
                    if let Err(error) = copied {
                        if let Some(transfer) = transfer {
                            console_discarded(transfer);
                        }
                        for &fd in &request.rights[..count] {
                            descriptor::close(&mut PROCESSES[current()].fds, fd)
                                .expect("rollback received descriptor");
                        }
                        return Err(error);
                    }
                    if let Some(transfer) = transfer {
                        console_received(transfer);
                    }
                    Ok(len as i64)
                }
            }
        }
        PROCESS_SESSION => {
            if d != 0 {
                return Err(INVALID);
            }
            if a == 1 {
                write_value(c, &session_info(b)?)?;
                Ok(0)
            } else {
                session_change(a, b, c)
            }
        }
        TTY_GET | TTY_SET => {
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            let fds = unsafe { PROCESSES[current()].fds };
            if !descriptor::console(&fds, a)? {
                return Err(NOT_TTY);
            }
            if frame.rax == TTY_GET {
                let value = if terminal_cooked() { Termios::COOKED } else { Termios::RAW };
                write_value(b, &value)?;
                Ok(0)
            } else {
                let value = read_value::<Termios>(b)?;
                if value != Termios::RAW && value != Termios::COOKED {
                    return Err(UNAVAILABLE);
                }
                terminal_mode_fd(u64::from(value == Termios::COOKED), a)
            }
        }
        FD_DUP => {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            unsafe { descriptor::dup(&mut PROCESSES[current()].fds, a) }
        }
        FD_FLAGS => unsafe {
            if d != 0 || c > 1 {
                return Err(INVALID);
            }
            descriptor::flags(
                &PROCESSES[current()].fds,
                a,
                if c == 0 { None } else { Some(b) },
            )
        },
        THREAD_DETACH => {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            detach(a)
        }
        VM_LIMIT => {
            crate::access::admin()?;
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            unsafe { PROCESSES[current()].space.set_limit(a)? };
            Ok(0)
        }
        VM_RESERVE => {
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            unsafe {
                PROCESSES[current()]
                    .space
                    .reserve(a, b)
                    .map(|address| address as i64)
            }
        }
        VM_UNMAP | VM_PROTECT => {
            if d != 0 || frame.rax == VM_UNMAP && c != 0 {
                return Err(INVALID);
            }
            unsafe {
                let space = &mut PROCESSES[current()].space;
                if frame.rax == VM_UNMAP {
                    space.remove_region(a, b)?;
                } else {
                    space.protect_region(a, b, c)?;
                }
            }
            Ok(0)
        }
        GRAPHICAL_CONSOLE_OPEN => {
            crate::access::admin()?;
            if a != 0 || b != 0 || c != 0 || d != 0 || graphical_console() {
                return Err(INVALID);
            }
            let pid = unsafe { PROCESSES[current()].pid };
            let mut argv = ArgVector::EMPTY;
            argv.push("sh", MAX_ARGC)?;
            crate::graphical_console::open(pid)?;
            match spawn_with("sh", "sh", &argv, pid, None, true).await {
                Ok(child) => Ok(child as i64),
                Err(error) => {
                    crate::graphical_console::release();
                    Err(error)
                }
            }
        }
        GRAPHICAL_CONSOLE_INPUT | GRAPHICAL_CONSOLE_OUTPUT => {
            crate::access::admin()?;
            crate::graphical_console::authorize(unsafe { PROCESSES[current()].pid })?;
            if c != 0 || d != 0 || b == 0 || b > 4096 {
                return Err(INVALID);
            }
            let mut bytes = [0u8; 4096];
            let length = b as usize;
            if frame.rax == GRAPHICAL_CONSOLE_INPUT {
                unsafe {
                    PROCESSES[current()].space.read(a, &mut bytes[..length])?;
                }
                Ok(crate::graphical_console::input(&bytes[..length])? as i64)
            } else {
                unsafe {
                    PROCESSES[current()].space.check_write(a, length)?;
                }
                let count = crate::graphical_console::output(&mut bytes[..length]);
                unsafe {
                    PROCESSES[current()].space.write(a, &bytes[..count])?;
                }
                Ok(count as i64)
            }
        }
        GRAPHICAL_CONSOLE_CLOSE => {
            crate::graphical_console::authorize(unsafe { PROCESSES[current()].pid })?;
            if a != 0 || b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            let pid = unsafe { PROCESSES[current()].pid };
            retire_graphical_console(pid);
            while unsafe {
                PROCESSES
                    .iter()
                    .any(|p| p.state != State::Free && p.graphical_console == pid)
            } {
                crate::jobs::cooperate().await;
            }
            crate::graphical_console::release();
            Ok(0)
        }
        GPU_INFO | GPU_OPEN | GPU_CREATE | GPU_UPLOAD | GPU_PRESENT | GPU_DESTROY | GPU_CLOSE
        | GPU_READBACK => {
            crate::access::admin()?;
            let pid = unsafe { PROCESSES[current()].pid };
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            if frame.rax != GPU_INFO {
                crate::display::check(pid)?;
            }
            match frame.rax {
                GPU_INFO => {
                    write_value(a, &crate::gpu::info())?;
                    Ok(0)
                }
                GPU_OPEN => {
                    let (native_width, native_height) = crate::display::dimensions(pid)?;
                    let (width, height) = if a == 0 {
                        (native_width, native_height)
                    } else {
                        let mode = read_value::<GpuMode>(a)?;
                        (mode.width, mode.height)
                    };
                    crate::gpu::open(pid, width, height)?;
                    Ok(0)
                }
                GPU_CREATE => {
                    let request = read_value::<GpuTexture>(a)?;
                    unsafe {
                        PROCESSES[current()]
                            .space
                            .check_write(a, size_of::<GpuTexture>())?;
                    }
                    let texture = crate::gpu::create(pid, request)?;
                    write_value(a, &texture)?;
                    Ok(0)
                }
                GPU_UPLOAD => {
                    let request = read_value::<GpuUpload>(a)?;
                    crate::gpu::validate_upload(pid, request)?;
                    let mut pixels = [0u32; GPU_MAX_UPLOAD];
                    let length = request.count as usize;
                    let buffer = unsafe {
                        core::slice::from_raw_parts_mut(
                            pixels.as_mut_ptr().cast::<u8>(),
                            length * 4,
                        )
                    };
                    unsafe {
                        PROCESSES[current()].space.read(request.pixels, buffer)?;
                    }
                    crate::gpu::upload(pid, request, &pixels[..length])?;
                    Ok(0)
                }
                GPU_PRESENT => {
                    let request = read_value::<GpuFrame>(a)?;
                    crate::display::check(pid)?;
                    if request.count > GPU_MAX_LAYERS as u64 {
                        return Err(INVALID);
                    }
                    let mut layers = [GpuLayer::default(); GPU_MAX_LAYERS];
                    for index in 0..request.count as usize {
                        let address = request
                            .layers
                            .checked_add((index * size_of::<GpuLayer>()) as u64)
                            .ok_or(INVALID)?;
                        layers[index] = read_value::<GpuLayer>(address)?;
                    }
                    crate::gpu::present(pid, request.clear, &layers[..request.count as usize])?;
                    Ok(0)
                }
                GPU_DESTROY => {
                    crate::gpu::destroy(pid, a)?;
                    Ok(0)
                }
                GPU_READBACK => {
                    let request = read_value::<GpuReadback>(a)?;
                    crate::gpu::validate_readback(pid, request)?;
                    let length = request.count as usize;
                    unsafe {
                        PROCESSES[current()]
                            .space
                            .check_write(request.pixels, length * 4)?;
                    }
                    let mut pixels = [0u32; GPU_MAX_READBACK];
                    crate::gpu::readback(pid, request, &mut pixels[..length])?;
                    let bytes = unsafe {
                        core::slice::from_raw_parts(pixels.as_ptr().cast::<u8>(), length * 4)
                    };
                    unsafe {
                        PROCESSES[current()].space.write(request.pixels, bytes)?;
                    }
                    Ok(0)
                }
                _ => {
                    if a != 0 {
                        return Err(INVALID);
                    }
                    crate::gpu::close(pid)?;
                    Ok(0)
                }
            }
        }
        AUDIO_OPEN | AUDIO_WRITE | AUDIO_STATUS | AUDIO_CONTROL | AUDIO_CLOSE => {
            crate::access::admin()?;
            let pid = unsafe { PROCESSES[current()].pid };
            if d != 0 { return Err(INVALID); }
            match frame.rax {
                AUDIO_OPEN => { crate::audio::open(pid, a, b, c)?; Ok(0) }
                AUDIO_WRITE => {
                    if c != 0 || b == 0 || b > AUDIO_MAX_SAMPLES as u64 || b & 1 != 0 {
                        return Err(INVALID);
                    }
                    crate::audio::check(pid)?;
                    let mut bytes = [0u8; AUDIO_MAX_SAMPLES * 2];
                    let bytes = &mut bytes[..b as usize * 2];
                    unsafe { PROCESSES[current()].space.read(a, bytes)?; }
                    crate::audio::write(pid, bytes).map(|count| count as i64)
                }
                AUDIO_STATUS => {
                    if b != 0 || c != 0 { return Err(INVALID); }
                    crate::audio::check(pid)?;
                    unsafe { PROCESSES[current()].space.check_write(a, size_of::<AudioStatus>())?; }
                    let info = crate::audio::status(pid)?;
                    write_value(a, &info)?;
                    Ok(0)
                }
                AUDIO_CONTROL => {
                    if c != 0 { return Err(INVALID); }
                    crate::audio::control(pid, a, b)?;
                    Ok(0)
                }
                _ => {
                    if a != 0 || b != 0 || c != 0 { return Err(INVALID); }
                    crate::audio::close(pid)?;
                    Ok(0)
                }
            }
        }
        DISPLAY_ACQUIRE | DISPLAY_SPAN | DISPLAY_INPUT | DISPLAY_RELEASE => {
            crate::access::admin()?;
            let pid = unsafe { PROCESSES[current()].pid };
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            match frame.rax {
                DISPLAY_ACQUIRE => {
                    unsafe {
                        PROCESSES[current()]
                            .space
                            .check_write(a, size_of::<DisplayInfo>())?;
                    }
                    let info = crate::display::acquire(pid)?;
                    write_value(a, &info)?;
                    Ok(0)
                }
                DISPLAY_SPAN => {
                    let request = read_value::<DisplaySpan>(a)?;
                    crate::display::validate_span(pid, request)?;
                    let mut pixels = [0; 4096];
                    let pixels = &mut pixels[..request.count as usize * 4];
                    unsafe {
                        PROCESSES[current()]
                            .space
                            .read_pages(request.pixels, pixels)?;
                    }
                    crate::display::write(request, pixels);
                    Ok(0)
                }
                DISPLAY_INPUT => {
                    unsafe {
                        PROCESSES[current()]
                            .space
                            .check_write(a, size_of::<DisplayInput>())?;
                    }
                    if let Some(event) = crate::display::input(pid)? {
                        write_value(a, &event)?;
                        Ok(1)
                    } else {
                        Ok(0)
                    }
                }
                _ => {
                    if a != 0 {
                        return Err(INVALID);
                    }
                    crate::display::release(pid)?;
                    Ok(0)
                }
            }
        }
        JAIL_ENTER => {
            crate::access::admin()?;
            let next = Identity {
                uid: u32::try_from(c).map_err(|_| INVALID)?,
                gid: u32::try_from(d).map_err(|_| INVALID)?,
            };
            if next.uid == 0 || next.gid == 0 {
                return Err(INVALID);
            }
            let (path, _namespace) = read_path(a, b, &mut path_buffer).await?;
            let stat = fs::stat(path).await?;
            if stat.kind != 1 {
                return Err(NOT_DIR);
            }
            unsafe {
                let index = current();
                let pid = PROCESSES[index].pid;
                if pid == 1
                    || TASKS
                        .iter()
                        .filter(|t| t.state != State::Free && t.owner == index)
                        .count()
                        != 1
                    || PROCESSES
                        .iter()
                        .any(|p| p.state != State::Free && p.parent == pid)
                {
                    return Err(BUSY);
                }
                // Allocate before changing anything: failure leaves the caller intact.
                let fds = descriptor::initial()?;
                let node = stat.node as usize;
                fs::retain(node);
                fs::retain(node);
                console_context_changing(pid);
                if CONSOLE_PRIMARY == pid {
                    CONSOLE_PRIMARY = 0;
                }
                if CONSOLE_INIT == pid {
                    CONSOLE_INIT = 0;
                }
                socket::release(pid);
                crate::display::retire(pid);
                crate::audio::retire(pid);
                retire_graphical_console(pid);
                descriptor::release(&mut PROCESSES[index].fds);
                fs::release(PROCESSES[index].cwd);
                fs::release(PROCESSES[index].root);
                PROCESSES[index].fds = fds;
                PROCESSES[index].cwd = node;
                PROCESSES[index].root = node;
                PROCESSES[index].identity = next;
                PROCESSES[index].jail = pid;
                PROCESSES[index].session = pid;
                PROCESSES[index].process_group = pid;
                PROCESSES[index].controlling_tty = 0;
                if CONSOLE_CONTROLLER == pid {
                    CONSOLE_EPOCH = CONSOLE_EPOCH.checked_add(1).expect("Console epoch exhausted");
                    CONSOLE_CONTROLLER = 0;
                    CONSOLE_PID = 0;
                    PROCESSES[index].terminal_mode = TERMINAL_RAW;
                    descriptor::reset_console();
                }
            }
            Ok(0)
        }
        JAIL_INFO => {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            write_value(
                a,
                &JailInfo {
                    handle: unsafe { PROCESSES[current()].jail },
                    network: u64::from(!jailed()),
                },
            )?;
            Ok(0)
        }
        CONSOLE_OWNER => unsafe {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            let caller = PROCESSES[current()].pid;
            let (controller, selected) = console_context();
            if controller != 0 && controller != caller {
                return Err(PERMISSION);
            }
            let pid = if a == 0 { caller } else { a };
            if pid != caller
                && !PROCESSES.iter().any(|p| {
                    p.pid == pid
                        && p.parent == caller
                        && !matches!(p.state, State::Free | State::Zombie)
                        && p.pending_exit.is_none()
                        && p.graphical_console == PROCESSES[current()].graphical_console
                })
            {
                return Err(NO_PROCESS);
            }
            if graphical_console() {
                crate::graphical_console::select(caller, pid);
                return Ok(0);
            }
            if controller == 0 && (caller != CONSOLE_PRIMARY || !console_live(CONSOLE_PRIMARY)) {
                return Err(PERMISSION);
            }
            let epoch = CONSOLE_EPOCH.checked_add(1).ok_or(TOO_LARGE)?;
            console_revoke();
            CONSOLE_EPOCH = epoch;
            CONSOLE_CONTROLLER = caller;
            if selected != pid {
                descriptor::reset_console();
            }
            CONSOLE_PID = pid;
            Ok(0)
        },
        TERMINAL_MODE => {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            terminal_mode(a)
        }
        TERMINAL_POLL => unsafe {
            if a != 0 || b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            if PROCESSES[current()].pid != console_context().0 {
                return Err(PERMISSION);
            }
            Ok(i64::from(descriptor::poll_console()))
        },
        TERMINAL_INFO => unsafe {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            if !descriptor::console(&PROCESSES[current()].fds, 0)? {
                return Err(BAD_FD);
            }
            let mode = if console_input() {
                u64::from(terminal_cooked())
            } else {
                PROCESSES[current()].terminal_mode
            };
            write_value(a, &TerminalInfo { mode })?;
            Ok(0)
        },
        TERMINAL_READ => {
            if d > MAX_SLEEP_MS {
                return Err(INVALID);
            }
            let len = usize::try_from(c).map_err(|_| TOO_LARGE)?;
            if len > FILE_CAPACITY {
                return Err(TOO_LARGE);
            }
            let mut buffer = [0; FILE_CAPACITY];
            let fds = unsafe {
                PROCESSES[current()].space.check_write(b, len)?;
                PROCESSES[current()].fds
            };
            if !descriptor::console(&fds, a)? {
                return Err(BAD_FD);
            }
            let deadline = crate::clock::millis() + d;
            loop {
                if cancelling() {
                    return Err(WOULD_BLOCK);
                }
                match descriptor::read(fds, a, &mut buffer[..len]).await {
                    Err(WOULD_BLOCK) if crate::clock::millis() < deadline => {
                        crate::jobs::cooperate().await;
                    }
                    result => {
                        let count = result?;
                        unsafe {
                            PROCESSES[current()].space.write(b, &buffer[..count])?;
                        }
                        return Ok(count as i64);
                    }
                }
            }
        }
        PROCESS_KILL => {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            kill(a)
        }
        WAIT_POLL => unsafe {
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            PROCESSES[current()]
                .space
                .check_write(b, size_of::<i64>())?;
            let pid = PROCESSES[current()].pid;
            let target = PROCESSES
                .iter()
                .position(|p| p.pid == a && p.parent == pid && p.state != State::Free)
                .ok_or(NO_PROCESS)?;
            if PROCESSES[target].waiter != 0 {
                return Err(BUSY);
            }
            if PROCESSES[target].state != State::Zombie {
                return Ok(0);
            }
            write_value(b, &PROCESSES[target].code)?;
            PROCESSES[target].reap = true;
            reap();
            Ok(1)
        },
        RUNTIME_PROCESS_INFO => unsafe {
            account_all();
            if let Some(p) = PROCESSES
                .iter()
                .filter(|p| p.pid != 0 && p.state != State::Free && visible(p))
                .nth(a as usize)
            {
                let mut info = p.metrics;
                info.pid = p.pid;
                info.parent = visible_parent(p);
                info.uid = p.identity.uid as u64;
                info.state = if p.state == State::Zombie {
                    2
                } else if p.pending_exit.is_some() {
                    1
                } else {
                    0
                };
                info.owned_frames = p.space.owned();
                info.name = p.name;
                let now = crate::clock::micros();
                for task in TASKS
                    .iter()
                    .filter(|t| t.state != State::Free && PROCESSES[t.owner].pid == p.pid)
                {
                    if let Some(start) = task.io_pending {
                        info.io_wait_us += now.saturating_sub(start);
                    }
                }
                write_value(b, &info)?;
                Ok(1)
            } else {
                Ok(0)
            }
        },
        RUNTIME_CPU_INFO => unsafe {
            account_all();
            if a >= crate::smp::count() as u64 {
                return Ok(0);
            }
            write_value(
                b,
                &RuntimeCpuInfo {
                    logical_id: a,
                    user_us: CPU_USER[a as usize],
                    kernel_us: CPU_KERNEL[a as usize],
                    sample_us: crate::clock::micros(),
                },
            )?;
            Ok(1)
        },
        DEVICE_IRQ_INFO => {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            write_value(a, &crate::irq::info())?;
            Ok(0)
        }
        RUNTIME_MEMORY_INFO => unsafe {
            let (total, free) = memory::stats();
            write_value(
                a,
                &RuntimeMemoryInfo {
                    total_frames: total as u64,
                    free_frames: free as u64,
                    process_owned_frames: PROCESSES.iter().map(|p| p.space.owned()).sum(),
                    live_processes: live_count(),
                },
            )?;
            Ok(0)
        },
        WRITE | FD_WRITE => {
            let mut buffer = [0; FILE_CAPACITY];
            let (fd, address, length) = if frame.rax == WRITE {
                (1, a, b)
            } else {
                (a, b, c)
            };
            let len = usize::try_from(length)
                .map_err(|_| TOO_LARGE)?
                .min(buffer.len());
            let bytes = &mut buffer[..len];
            unsafe {
                PROCESSES[current()].space.read(address, bytes)?;
                let fds = PROCESSES[current()].fds;
                Ok(descriptor::write(fds, fd, bytes).await? as i64)
            }
        }
        READ_KEY => {
            let mut byte = [0];
            unsafe {
                let fds = PROCESSES[current()].fds;
                // READ_KEY is the original raw API, including for ABI-1 TUIs.
                if descriptor::console(&fds, 0)? && console_input() && terminal_cooked() {
                    terminal_mode(TERMINAL_RAW)?;
                }
                match descriptor::read(fds, 0, &mut byte).await? {
                    0 => Err(INVALID),
                    _ => Ok(byte[0] as i64),
                }
            }
        }
        FD_READ => {
            let mut buffer = [0; FILE_CAPACITY];
            let len = usize::try_from(c).map_err(|_| TOO_LARGE)?.min(buffer.len());
            unsafe {
                PROCESSES[current()].space.check_write(b, len)?;
                let fds = PROCESSES[current()].fds;
                let len = descriptor::read(fds, a, &mut buffer[..len]).await?;
                PROCESSES[current()].space.write(b, &buffer[..len])?;
                Ok(len as i64)
            }
        }
        FD_OPEN => {
            let (path, _namespace) = read_path(a, b, &mut path_buffer).await?;
            let mut fds = unsafe { PROCESSES[current()].fds };
            let result = descriptor::open(&mut fds, path, c).await;
            unsafe { PROCESSES[current()].fds = fds };
            result
        }
        FD_CLOSE => unsafe {
            descriptor::close(&mut PROCESSES[current()].fds, a)?;
            Ok(0)
        },
        FD_DUP2 => unsafe { descriptor::dup2(&mut PROCESSES[current()].fds, a, b) },
        FD_PIPE => unsafe {
            PROCESSES[current()]
                .space
                .check_write(a, size_of::<[u64; 2]>())?;
            let pair = descriptor::pipe(&mut PROCESSES[current()].fds)?;
            write_value(a, &pair)?;
            Ok(0)
        },
        FD_SEEK => {
            let fds = unsafe { PROCESSES[current()].fds };
            descriptor::seek(fds, a, b as i64, c).await
        }
        FD_TRUNCATE => {
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            let fds = unsafe { PROCESSES[current()].fds };
            descriptor::truncate(fds, a, usize::try_from(b).map_err(|_| TOO_LARGE)?).await?;
            Ok(0)
        }
        FD_SYNC => {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            let fds = unsafe { PROCESSES[current()].fds };
            descriptor::sync(fds, a).await?;
            Ok(0)
        }
        SELF_PID => {
            if a != 0 || b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            i64::try_from(unsafe { PROCESSES[current()].pid }).map_err(|_| INVALID)
        }
        FD_CONSOLE => unsafe {
            Ok(i64::from(descriptor::console(
                &PROCESSES[current()].fds,
                a,
            )?))
        },
        FD_LOCK => unsafe {
            descriptor::lock(&PROCESSES[current()].fds, a, b)?;
            Ok(0)
        },
        IDENTITY => {
            write_value(a, &identity())?;
            Ok(0)
        }
        SET_IDENTITY => {
            let next = Identity {
                uid: u32::try_from(a).map_err(|_| INVALID)?,
                gid: u32::try_from(b).map_err(|_| INVALID)?,
            };
            if identity().uid != 0 && identity() != next {
                return Err(PERMISSION);
            }
            if identity() != next {
                console_context_changing(unsafe { PROCESSES[current()].pid });
            }
            if next.uid != 0 {
                crate::display::retire(unsafe { PROCESSES[current()].pid });
                crate::audio::retire(unsafe { PROCESSES[current()].pid });
                retire_graphical_console(unsafe { PROCESSES[current()].pid });
            }
            unsafe { PROCESSES[current()].identity = next };
            Ok(0)
        }
        STAT | CHMOD | CHOWN => {
            let (path, _namespace) = read_path(a, b, &mut path_buffer).await?;
            match frame.rax {
                STAT => {
                    let stat = fs::stat(path).await?;
                    write_value(c, &stat)?;
                }
                CHMOD => fs::chmod(path, c).await?,
                _ => {
                    fs::chown(
                        path,
                        Identity {
                            uid: u32::try_from(c).map_err(|_| INVALID)?,
                            gid: u32::try_from(d).map_err(|_| INVALID)?,
                        },
                    )
                    .await?
                }
            }
            Ok(0)
        }
        FSTAT => {
            let fds = unsafe { PROCESSES[current()].fds };
            let stat = descriptor::stat(fds, a).await?;
            write_value(b, &stat)?;
            Ok(0)
        }
        GROUP_CREATE | GROUP_REMOVE | GROUP_LIMIT | GROUP_ATTACH => {
            crate::access::admin()?;
            unsafe { account_all() };
            match frame.rax {
                GROUP_CREATE => return Ok(groups::create(a)? as i64),
                GROUP_REMOVE => groups::remove(a)?,
                GROUP_LIMIT => groups::limit(a, read_value(b)?)?,
                _ => unsafe {
                    let pid = if a == 0 { PROCESSES[current()].pid } else { a };
                    let index = PROCESSES
                        .iter()
                        .position(|p| p.state != State::Free && p.pid == pid)
                        .ok_or(NO_PROCESS)?;
                    let process = &mut PROCESSES[index];
                    let tasks = TASKS
                        .iter()
                        .filter(|t| t.state != State::Free && t.owner == index)
                        .count() as u64;
                    groups::transfer(process.space.group, b, process.space.owned(), tasks, 1)?;
                    process.space.group = b;
                },
            }
            Ok(0)
        }
        GROUP_INFO => {
            unsafe { account_all() };
            let handle = if a == 0 {
                unsafe { PROCESSES[current()].space.group }
            } else {
                a
            };
            write_value(b, &groups::info(handle, crate::clock::micros())?)?;
            Ok(0)
        }
        EXIT => {
            finish(a as u8 as i64);
            Ok(0)
        }
        SPAWN | SPAWN_IO => {
            let mut buffer = [0; MAX_ARGS];
            let command = read_text(a, b, &mut buffer)?;
            let parent = unsafe { PROCESSES[current()].pid };
            let stdio = if frame.rax == SPAWN_IO {
                Some(read_value::<[u64; 3]>(c)?)
            } else {
                None
            };
            Ok(spawn_io(command, parent, stdio).await? as i64)
        }
        SPAWN_VECTOR => {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            let request = read_value::<SpawnVector>(a)?;
            let mut raw = [0; MAX_ARGS];
            let command = read_text(request.command, request.command_len, &mut raw)?;
            let mut path = [0; MAX_PATH];
            let program = read_text(request.program, request.program_len, &mut path)?;
            let argv = read_value::<ArgVector>(request.argv)?;
            argv.validate(MAX_ARGC)?;
            let stdio = if request.stdio == 0 {
                None
            } else {
                Some(read_value::<[u64; 3]>(request.stdio)?)
            };
            let parent = unsafe { PROCESSES[current()].pid };
            Ok(spawn_with(program, command, &argv, parent, stdio, false).await? as i64)
        }
        GET_ARGV | GET_ENV => unsafe {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            if frame.rax == GET_ARGV {
                write_value(a, &PROCESSES[current()].argv)?;
            } else {
                write_value(a, &PROCESSES[current()].environment)?;
            }
            Ok(0)
        },
        ENV_SET | ENV_UNSET => {
            let mut name = [0; 16];
            let name = read_text(a, b, &mut name)?;
            let mut value = [0; 128];
            let value = if frame.rax == ENV_SET {
                Some(read_text(c, d, &mut value)?)
            } else {
                if c != 0 || d != 0 {
                    return Err(INVALID);
                }
                None
            };
            unsafe { PROCESSES[current()].environment.set(name, value)? };
            Ok(0)
        }
        WAIT => unsafe {
            let parent = PROCESSES[current()].pid;
            let index = PROCESSES
                .iter()
                .position(|process| {
                    process.state != State::Free && process.pid == a && process.parent == parent
                })
                .ok_or(NO_PROCESS)?;
            if PROCESSES[index].waiter != 0 {
                return Err(BUSY);
            }
            if PROCESSES[index].state == State::Zombie {
                PROCESSES[index].reap = true;
                Ok(PROCESSES[index].code)
            } else {
                PROCESSES[index].waiter = TASKS[current_task()].tid;
                TASKS[current_task()].state = State::Waiting;
                TASKS[current_task()].waiting = a;
                Ok(0)
            }
        },
        YIELD => Ok(0),
        SLEEP_MS => unsafe {
            if a > MAX_SLEEP_MS {
                return Err(INVALID);
            }
            if a != 0 {
                TASKS[current_task()].deadline = crate::clock::millis() + a;
                TASKS[current_task()].state = State::Sleeping;
            }
            Ok(0)
        },
        THREAD_CREATE => thread_create(a, b, c, d),
        THREAD_EXIT => {
            thread_exit(a as i64);
            Ok(0)
        }
        THREAD_JOIN => join(a, b),
        TASK_ID => unsafe { Ok(TASKS[current_task()].tid as i64) },
        CPU_CURRENT => Ok(crate::smp::cpu() as i64),
        CPU_INFO => {
            let index = usize::try_from(a).map_err(|_| INVALID)?;
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            if index >= crate::smp::count() {
                return Ok(0);
            }
            write_value(b, &crate::smp::info(index))?;
            Ok(1)
        }
        FUTEX_WAIT => unsafe {
            if b > u32::MAX as u64 || c > MAX_SLEEP_MS {
                return Err(INVALID);
            }
            if futex_address(a)? != b as u32 {
                return Err(WOULD_BLOCK);
            }
            let task = &mut TASKS[current_task()];
            task.futex = a;
            task.deadline = if c == 0 {
                0
            } else {
                crate::clock::millis() + c
            };
            task.state = State::Futex;
            Ok(0)
        },
        FUTEX_WAKE => unsafe {
            futex_address(a)?;
            if b > MAX_TASKS as u64 {
                return Err(INVALID);
            }
            let mut count = 0;
            for task in TASKS.iter_mut() {
                if count < b
                    && task.owner == current()
                    && task.state == State::Futex
                    && task.futex == a
                {
                    task.state = State::Ready;
                    task.deadline = 0;
                    count += 1;
                }
            }
            Ok(count as i64)
        },
        UNIX_TIME => crate::security::unix_time(),
        MONOTONIC_MS => Ok(crate::clock::millis() as i64),
        RANDOM_BYTES => {
            let mut bytes = [0; 256];
            let length = usize::try_from(b).map_err(|_| TOO_LARGE)?;
            let bytes = bytes
                .get_mut(..length)
                .filter(|b| !b.is_empty())
                .ok_or(INVALID)?;
            unsafe {
                PROCESSES[current()].space.check_write(a, length)?;
            }
            crate::security::random(bytes)?;
            unsafe {
                PROCESSES[current()].space.write(a, bytes)?;
            }
            Ok(length as i64)
        }
        READ_DIR => {
            let (path, _namespace) = read_path(a, b, &mut path_buffer).await?;
            if let Some(entry) = fs::read_dir(path, c as usize).await? {
                write_value(d, &entry)?;
                Ok(1)
            } else {
                Ok(0)
            }
        }
        READ_FILE => {
            let (path, _namespace) = read_path(a, b, &mut path_buffer).await?;
            let mut data = [0; FILE_CAPACITY];
            let capacity = data.len().min(d as usize);
            let length = fs::read(path, &mut data[..capacity]).await?;
            unsafe {
                PROCESSES[current()].space.write(c, &data[..length])?;
            }
            Ok(length as i64)
        }
        GET_ARGS => unsafe {
            let process = &mut PROCESSES[current()];
            if b < process.args_len as u64 {
                return Err(TOO_LARGE);
            }
            process.space.write(a, &process.args[..process.args_len])?;
            Ok(process.args_len as i64)
        },
        MEMORY_INFO => {
            let (total, free) = memory::stats();
            write_value(
                a,
                &MemoryInfo {
                    total_pages: total as u64,
                    free_pages: free as u64,
                    processes: live_count(),
                },
            )?;
            Ok(0)
        }
        ALLOC_PAGES => unsafe {
            if a == 0 || a > 64 {
                return Err(INVALID);
            }
            let process = &mut PROCESSES[current()];
            let end = process.heap + a * PAGE_SIZE as u64;
            if end > HEAP_END
                || process.space.remaining() < a as usize + 4
                || memory::stats().1 < a as usize + 4
            {
                return Err(NO_MEMORY);
            }
            let start = process.heap;
            for page in (start..end).step_by(PAGE_SIZE) {
                if let Err(error) = process.space.map(page, true, false) {
                    for mapped in (start..page).step_by(PAGE_SIZE) {
                        process.space.unmap(mapped);
                    }
                    return Err(error);
                }
            }
            process.heap = end;
            Ok(start as i64)
        },
        CREATE_FILE | MAKE_DIR => {
            let (path, _namespace) = read_path(a, b, &mut path_buffer).await?;
            fs::create(path, frame.rax == MAKE_DIR).await?;
            Ok(0)
        }
        HALT => {
            crate::access::admin()?;
            if crate::storage::info().mounted != 0 {
                crate::storage::flush().await?;
            }
            crate::smp::report_stacks();
            log!("minik: halted\n");
            arch::poweroff()
        }
        FILE_LIMIT => {
            let (path, _namespace) = read_path(a, b, &mut path_buffer).await?;
            Ok(fs::path_capacity(path).await? as i64)
        }
        STORAGE_INFO => {
            write_value(a, &crate::storage::info())?;
            Ok(0)
        }
        BLOCK_CACHE_INFO => {
            crate::access::admin()?;
            write_value(a, &crate::block::cache_info())?;
            Ok(0)
        }
        STORAGE_FLUSH => {
            crate::access::admin()?;
            crate::storage::flush().await?;
            Ok(0)
        }
        WRITE_FILE => {
            let (path, _namespace) = read_path(a, b, &mut path_buffer).await?;
            let mut data = [0; FILE_CAPACITY];
            let length = usize::try_from(d).map_err(|_| TOO_LARGE)?;
            let data = data.get_mut(..length).ok_or(TOO_LARGE)?;
            unsafe {
                PROCESSES[current()].space.read(c, data)?;
            }
            fs::write(path, data).await?;
            Ok(length as i64)
        }
        UNLINK | CHDIR => {
            let (path, _namespace) = read_path(a, b, &mut path_buffer).await?;
            if frame.rax == UNLINK {
                if jailed() && fs::stat(path).await?.node as usize == root() {
                    return Err(BUSY);
                }
                fs::unlink(path).await?;
            } else {
                let stat = fs::stat(path).await?;
                if stat.kind != 1 {
                    return Err(NOT_DIR);
                }
                crate::access::check(&stat, 1)?;
                let node = stat.node as usize;
                fs::retain(node);
                unsafe {
                    fs::release(PROCESSES[current()].cwd);
                    PROCESSES[current()].cwd = node;
                }
            }
            Ok(0)
        }
        RENAME | RENAME_NO_REPLACE => {
            let (old, _old_namespace) = read_path(a, b, &mut path_buffer).await?;
            let mut new_buffer = [0; MAX_PATH];
            let (new, _new_namespace) = read_path(c, d, &mut new_buffer).await?;
            if jailed() {
                if fs::stat(old).await?.node as usize == root() {
                    return Err(BUSY);
                }
                match fs::stat(new).await {
                    Ok(stat) if stat.node as usize == root() => return Err(BUSY),
                    Ok(_) | Err(NOT_FOUND) => {}
                    Err(error) => return Err(error),
                }
            }
            if frame.rax == RENAME_NO_REPLACE {
                fs::rename_no_replace(old, new).await?;
            } else {
                fs::rename(old, new).await?;
            }
            Ok(0)
        }
        GETCWD => {
            let _namespace = if cwd() >= 64 || root() >= 64 {
                Some(crate::storage::lease().await)
            } else {
                None
            };
            let mut len = fs::node_path(cwd(), &mut path_buffer).await?;
            if jailed() {
                let mut root_buffer = [0; MAX_PATH];
                let root_len = fs::node_path(root(), &mut root_buffer).await?;
                if len < root_len
                    || path_buffer[..root_len] != root_buffer[..root_len]
                    || len > root_len && root_len != 1 && path_buffer[root_len] != b'/'
                {
                    return Err(PERMISSION);
                }
                if len == root_len {
                    path_buffer[0] = b'/';
                    len = 1;
                } else if root_len != 1 {
                    path_buffer.copy_within(root_len..len, 0);
                    len -= root_len;
                }
            }
            if b < len as u64 {
                return Err(TOO_LARGE);
            }
            unsafe { PROCESSES[current()].space.write(a, &path_buffer[..len])? };
            Ok(len as i64)
        }
        PROCESS_INFO => unsafe {
            let process = PROCESSES
                .iter()
                .filter(|process| {
                    !matches!(process.state, State::Free | State::Reserved) && visible(process)
                })
                .nth(a as usize);
            if let Some(process) = process {
                let info = ProcessInfo {
                    pid: process.pid,
                    parent: visible_parent(process),
                    state: if process.state == State::Zombie {
                        4
                    } else if TASKS.iter().any(|t| {
                        (t.state == State::Running || t.tid == job_identity())
                            && PROCESSES[t.owner].pid == process.pid
                    }) {
                        2
                    } else if TASKS
                        .iter()
                        .any(|t| t.state == State::Ready && PROCESSES[t.owner].pid == process.pid)
                    {
                        1
                    } else {
                        3
                    },
                    name: process.name,
                };
                write_value(b, &info)?;
                Ok(1)
            } else {
                Ok(0)
            }
        },
        NETWORK_INFO => {
            write_value(a, &net::info()?)?;
            Ok(0)
        }
        NETWORK_CONFIG => {
            if identity().uid != 0 {
                return Err(PERMISSION);
            }
            let request = read_value::<NetworkConfig>(a)?;
            net::poll();
            crate::dhcp::configure(request).await?;
            Ok(0)
        }
        NETWORK_LEASE => {
            crate::rtl8139::mac()?;
            write_value(a, &crate::dhcp::lease())?;
            Ok(0)
        }
        SOCKET_DIAGNOSTICS => {
            if c > 1 {
                return Err(INVALID);
            }
            if c == 1 && identity().uid != 0 {
                return Err(PERMISSION);
            }
            net::poll();
            let pid = unsafe { PROCESSES[current()].pid };
            if let Some(info) = socket::diagnostic(pid, c == 1, a as usize) {
                write_value(b, &info)?;
                Ok(1)
            } else {
                Ok(0)
            }
        }
        ARP_INFO => {
            if let Some(entry) = net::arp_entry(a as usize)? {
                write_value(b, &entry)?;
                Ok(1)
            } else {
                Ok(0)
            }
        }
        PING => {
            let destination = u32::try_from(a).map_err(|_| INVALID)?.to_be_bytes();
            let pid = unsafe { PROCESSES[current()].pid };
            let reply = net::ping(destination, b, pid, d).await?;
            write_value(c, &reply)?;
            Ok(0)
        }
        SOCKET => {
            let pid = unsafe { PROCESSES[current()].pid };
            Ok(socket::create(pid, a)? as i64)
        }
        SOCKET_BIND | SOCKET_CONNECT => {
            let peer = read_value::<SocketAddress>(b)?;
            let pid = unsafe { PROCESSES[current()].pid };
            if frame.rax == SOCKET_BIND {
                socket::bind(pid, a, peer)?;
            } else {
                socket::connect(pid, a, peer, c).await?;
            }
            Ok(0)
        }
        SOCKET_SEND | SOCKET_RECV => {
            let mut request = read_value::<SocketIo>(b)?;
            let length = usize::try_from(request.length).map_err(|_| TOO_LARGE)?;
            let mut data = [0; SOCKET_BUFFER];
            let data = data.get_mut(..length).ok_or(TOO_LARGE)?;
            let pid = unsafe { PROCESSES[current()].pid };
            if frame.rax == SOCKET_SEND {
                unsafe {
                    PROCESSES[current()].space.read(request.buffer, data)?;
                }
                Ok(socket::send(pid, a, request.peer, data, request.timeout_ms).await? as i64)
            } else {
                unsafe {
                    let space = &mut PROCESSES[current()].space;
                    space.check_write(b, size_of::<SocketIo>())?;
                    space.check_write(request.buffer, length)?;
                }
                let (length, peer) = socket::recv(pid, a, data, request.timeout_ms).await?;
                unsafe {
                    PROCESSES[current()]
                        .space
                        .write(request.buffer, &data[..length])?;
                }
                request.peer = peer;
                request.length = length as u64;
                write_value(b, &request)?;
                Ok(length as i64)
            }
        }
        SOCKET_CLOSE => {
            let pid = unsafe { PROCESSES[current()].pid };
            socket::close(pid, a, b).await?;
            Ok(0)
        }
        SOCKET_LISTEN => {
            let pid = unsafe { PROCESSES[current()].pid };
            socket::listen(pid, a, b)?;
            Ok(0)
        }
        SOCKET_ACCEPT | SOCKET_LOCAL => {
            unsafe {
                PROCESSES[current()]
                    .space
                    .check_write(b, size_of::<SocketAddress>())?;
            }
            let pid = unsafe { PROCESSES[current()].pid };
            if frame.rax == SOCKET_ACCEPT {
                let (handle, peer) = socket::accept(pid, a)?;
                write_value(b, &peer)?;
                Ok(handle as i64)
            } else {
                write_value(b, &socket::local(pid, a)?)?;
                Ok(0)
            }
        }
        _ => Err(INVALID),
    }
}

fn schedule() -> *const Frame {
    unsafe {
        let cpu = crate::smp::cpu();
        reap();
        let next = loop {
            let now = crate::clock::millis();
            for task in TASKS.iter_mut() {
                if task.state == State::Polling
                    && (task.poll_deadline.is_some_and(|end| now >= end)
                        || task.poll_fds[..task.poll_count].iter().any(|p| {
                            poll_requested_events(task.owner, p.fd, p.events) != 0
                        }))
                {
                    task.state = State::Ready;
                }
                if task.state == State::Blocked
                    && (task.io_write
                        || console_fd_for(task.owner, task.io_fd)
                        || !descriptor::console(&PROCESSES[task.owner].fds, task.io_fd)
                            .unwrap_or(false))
                    && descriptor::ready(
                        &PROCESSES[task.owner].fds,
                        task.io_fd,
                        task.io_write,
                        PROCESSES[task.owner].graphical_console != 0,
                    )
                {
                    task.state = State::Ready;
                }
                if matches!(task.state, State::Sleeping | State::Futex)
                    && task.deadline != 0
                    && now >= task.deadline
                {
                    if task.state == State::Futex {
                        task.frame.rax = TIMED_OUT as u64;
                    }
                    task.state = State::Ready;
                    task.deadline = 0;
                }
            }
            net::poll();
            let cursor = CURSORS[cpu];
            let mut selected = None;
            for offset in 1..=MAX_TASKS {
                let index = (cursor + offset) % MAX_TASKS;
                let owner = TASKS[index].owner;
                if !matches!(TASKS[index].state, State::Ready | State::Kernel)
                    || PROCESSES[owner].pending_exit.is_none()
                        && !groups::ready(PROCESSES[owner].space.group, crate::clock::micros())
                {
                    continue;
                }
                if TASKS[index].state == State::Kernel {
                    if now < TASKS[index].poll_at && !crate::jobs::changed(index)
                        || PROCESSES[owner].job != 0 && PROCESSES[owner].job != TASKS[index].tid
                    {
                        continue;
                    }
                    if now < TASKS[index].poll_at {
                        crate::irq::early();
                    }
                    poll_job(index);
                    CURSORS[cpu] = index;
                    reap();
                }
                if TASKS[index].state == State::Ready && PROCESSES[owner].pending_exit.is_none() {
                    selected = Some(index);
                    break;
                }
            }
            if let Some(next) = selected {
                break next;
            }
            // No subsystem references or active user CR3 survive gate release.
            let delay = TASKS
                .iter()
                .filter(|task| {
                    task.state == State::Kernel
                        && (PROCESSES[task.owner].job == 0 || PROCESSES[task.owner].job == task.tid)
                })
                .map(|task| task.poll_at.saturating_sub(crate::clock::millis()).max(1))
                .min()
                .unwrap_or(10);
            crate::smp::idle(delay);
            reap();
        };
        assert!(!CURRENT_TASKS.contains(&next), "double task dispatch");
        CURRENT_TASKS[cpu] = next;
        CURRENTS[cpu] = TASKS[next].owner;
        CURSORS[cpu] = next;
        TASKS[next].state = State::Running;
        PROCESSES[current()].space.activate();
        arch::kernel_stack(STACK_TOPS[next]);
        RUN_STARTS[cpu] = Some(crate::clock::micros());
        USER_RUN[cpu] = false;
        if TASKS.iter().any(|task| task.state == State::Ready) {
            crate::smp::wake_idle();
        }
        ptr::addr_of!(TASKS[next].frame)
    }
}

unsafe fn poll_job(index: usize) {
    let cpu = crate::smp::cpu();
    assert!(!CURRENT_TASKS.contains(&index), "leased syscall job");
    CURRENT_TASKS[cpu] = index;
    CURRENTS[cpu] = TASKS[index].owner;
    RUN_STARTS[cpu] = Some(crate::clock::micros());
    USER_RUN[cpu] = false;
    let now = crate::clock::micros();
    if let Some(start) = TASKS[index].io_pending.take() {
        PROCESSES[current()].metrics.io_wait_us += now.saturating_sub(start);
    }
    if matches!(
        TASKS[index].frame.rax,
        WRITE
            | READ_KEY
            | TERMINAL_READ
            | FD_READ
            | FD_WRITE
            | FD_OPEN
            | FD_SEEK
            | FD_TRUNCATE
            | FD_SYNC
            | READ_FILE
            | WRITE_FILE
            | STORAGE_FLUSH
            | SOCKET_CONNECT
            | SOCKET_SEND
            | SOCKET_RECV
            | SOCKET_CLOSE
    ) && TASKS[index].io_start.is_none()
    {
        TASKS[index].io_start = Some(now);
    }
    if !TASKS[index].job_started {
        assert_eq!(PROCESSES[current()].job, 0);
        PROCESSES[current()].job = TASKS[index].tid;
        TASKS[index].job_started = true;
        crate::jobs::install(index, syscall(TASKS[index].frame));
    }
    if let core::task::Poll::Ready(result) = crate::jobs::poll(index) {
        PROCESSES[current()].job = 0;
        TASKS[index].job_started = false;
        let result = result.unwrap_or_else(|error| error);
        let frame = TASKS[index].frame;
        if result != WOULD_BLOCK
            || !matches!(frame.rax, WRITE | FD_WRITE | FD_READ | LOCAL_SEND | LOCAL_RECV | LOCAL_ACCEPT)
        {
            if let Some(start) = TASKS[index].io_start.take() {
                let elapsed = crate::clock::micros().saturating_sub(start);
                let metrics = &mut PROCESSES[current()].metrics;
                metrics.io_completed += 1;
                metrics.io_latency_us += elapsed;
                metrics.io_max_us = metrics.io_max_us.max(elapsed);
            }
        }
        if result == WOULD_BLOCK && frame.rax == FD_POLL {
            TASKS[index].state = State::Polling;
            TASKS[index].frame.rip -= 2;
        } else if result == WOULD_BLOCK
            && matches!(frame.rax, WRITE | FD_WRITE | FD_READ | LOCAL_SEND | LOCAL_RECV | LOCAL_ACCEPT)
            && descriptor::blocking(
                &PROCESSES[current()].fds,
                if frame.rax == WRITE { 1 } else { frame.rdi },
            )
        {
            TASKS[index].state = State::Blocked;
            TASKS[index].io_fd = if frame.rax == WRITE { 1 } else { frame.rdi };
            TASKS[index].io_write = matches!(frame.rax, WRITE | FD_WRITE | LOCAL_SEND);
            TASKS[index].frame.rip -= 2;
            TASKS[index].io_pending = Some(crate::clock::micros());
        } else {
            TASKS[index].frame.rax = result as u64;
            if TASKS[index].state == State::Kernel {
                TASKS[index].state = State::Ready;
            }
        }
        if let Some(code) = PROCESSES[current()].pending_exit.take() {
            finish(code);
        }
    } else {
        if TASKS[index].io_start.is_some() {
            TASKS[index].io_pending = Some(crate::clock::micros());
        }
        TASKS[index].poll_at = crate::clock::millis() + crate::jobs::retry_ms();
    }
    charge_cpu(cpu, crate::clock::micros());
    CURRENT_TASKS[cpu] = NO_TASK_INDEX;
    CURRENTS[cpu] = MAX_PROCESSES;
}

unsafe fn reap() {
    // All callers run on permanent CPU dispatch stacks with the kernel root.
    for (index, task) in TASKS.iter_mut().enumerate() {
        if !CURRENT_TASKS.contains(&index) && task.state == State::Zombie {
            if task.stack != 0 {
                for page in 0..STACK_PAGES {
                    PROCESSES[task.owner]
                        .space
                        .unmap(task.stack + page * PAGE_SIZE as u64);
                }
                task.stack = 0;
            }
            if task.reap && !task.leader || PROCESSES[task.owner].reap {
                groups::task(PROCESSES[task.owner].space.group, false).expect("release task quota");
                *task = Task::EMPTY;
            }
        }
    }
    for (index, process) in PROCESSES.iter_mut().enumerate() {
        if !CURRENTS.contains(&index) && process.state == State::Zombie && process.reap {
            let group = process.space.group;
            process.space.destroy();
            groups::transfer(group, 0, 0, 0, 1).expect("release process quota");
            *process = Process::EMPTY;
        }
    }
    let owner = crate::graphical_console::owner();
    if owner != 0 && crate::graphical_console::closing() {
        retire_graphical_console(owner);
    }
    if owner != 0
        && !PROCESSES
            .iter()
            .any(|p| p.state != State::Free && (p.pid == owner || p.graphical_console == owner))
    {
        crate::graphical_console::release();
    }
}

unsafe fn charge_cpu(cpu: usize, end: u64) {
    if let Some(start) = RUN_STARTS[cpu].take() {
        groups::charge(PROCESSES[CURRENTS[cpu]].space.group, start, end);
        let elapsed = end.saturating_sub(start);
        let metrics = &mut PROCESSES[CURRENTS[cpu]].metrics;
        if USER_RUN[cpu] {
            metrics.user_us = metrics.user_us.saturating_add(elapsed);
            CPU_USER[cpu] = CPU_USER[cpu].saturating_add(elapsed);
        } else {
            metrics.kernel_us = metrics.kernel_us.saturating_add(elapsed);
            CPU_KERNEL[cpu] = CPU_KERNEL[cpu].saturating_add(elapsed);
        }
    }
}

unsafe fn account_all() {
    crate::smp::quiesce();
    for cpu in 0..crate::smp::count() {
        let end = if cpu == crate::smp::cpu() {
            crate::clock::micros()
        } else {
            crate::smp::entry_us(cpu)
        };
        charge_cpu(cpu, end);
    }
    if current_task() != NO_TASK_INDEX {
        RUN_STARTS[crate::smp::cpu()] = Some(crate::clock::micros());
        USER_RUN[crate::smp::cpu()] = false;
    }
}

#[no_mangle]
extern "C" fn handle_trap(frame: &Frame) -> *const Frame {
    crate::smp::ack(frame.vector);
    if matches!(frame.vector, 32 | 33 | 255) && frame.cs & 3 == 0 {
        return frame;
    }
    if frame.cs & 3 != 3 {
        panic!(
            "kernel exception {} cpu={} rip={:#x} rsp={:#x} error={:#x} cr2={:#x} stack-slot={:?}; PF bits: present={} write={} user={} reserved={} execute={}",
            frame.vector,
            crate::smp::cpu(),
            frame.rip,
            frame.rsp,
            frame.error,
            arch::fault_address(),
            memory::stack_region(arch::fault_address()),
            frame.error & 1, (frame.error >> 1) & 1, (frame.error >> 2) & 1,
            (frame.error >> 3) & 1, (frame.error >> 4) & 1
        );
    }
    crate::smp::lock();
    // A sibling may have ended this process while this CPU was entering or
    // waiting for the gate. Its saved frame must never resurrect that context.
    if current_task() == NO_TASK_INDEX {
        return schedule();
    }
    unsafe {
        assert!(
            TASKS[current_task()].state == State::Running,
            "invalid CPU task lease"
        );
        TASKS[current_task()].frame = *frame;
        crate::fpu::save_task(ptr::addr_of_mut!(TASKS[current_task()].fpu));
        charge_cpu(crate::smp::cpu(), crate::smp::entry_us(crate::smp::cpu()));
        RUN_STARTS[crate::smp::cpu()] = Some(crate::clock::micros());
        USER_RUN[crate::smp::cpu()] = false;
    }
    net::poll();
    let demand_resolved = if frame.vector == 14 && frame.error & (1 | 8) == 0 {
        match unsafe {
            PROCESSES[current()].space.resolve(
                arch::fault_address(),
                frame.error & 2 != 0,
                frame.error & 16 != 0,
            )
        } {
            Ok(()) => true,
            Err(error) => {
                log!(
                    "minik: demand fault address={:#x} error={}\n",
                    arch::fault_address(),
                    error
                );
                false
            }
        }
    } else {
        false
    };
    if frame.vector == 128 && frame.rax == EXIT {
        begin_exit(frame.rdi as u8 as i64);
    } else if frame.vector == 128 {
        unsafe {
            TASKS[current_task()].state = State::Kernel;
            TASKS[current_task()].poll_at = 0;
        }
    } else if demand_resolved {
        // Retry the original user instruction after scheduling reloads CR3.
    } else if !matches!(frame.vector, 32 | 33 | 255) {
        unsafe {
            log!(
                "minik: pid {} fault {} at {:#x}, address={:#x}; terminated; tid={} cpu={} rsp={:#x} error={:#x}\n",
                PROCESSES[current()].pid,
                frame.vector,
                frame.rip,
                arch::fault_address(),
                TASKS[current_task()].tid,
                crate::smp::cpu(),
                frame.rsp,
                frame.error
            );
        }
        begin_exit(128 + frame.vector as i64);
    }
    unsafe {
        if TASKS[current_task()].state == State::Running {
            TASKS[current_task()].state = State::Ready;
        }
        charge_cpu(crate::smp::cpu(), crate::clock::micros());
        CURRENT_TASKS[crate::smp::cpu()] = NO_TASK_INDEX;
        CURRENTS[crate::smp::cpu()] = MAX_PROCESSES;
    }
    schedule()
}

pub fn start() -> ! {
    let pid = crate::jobs::boot(spawn("/bin/init", 0)).expect("load /bin/init");
    unsafe { CONSOLE_INIT = pid };
    log!("minik: starting init pid={} in ring 3\n", pid);
    crate::smp::timer_init();
    crate::smp::start_aps();
    crate::native_console::init();
    unsafe { arch::enter_user(schedule()) }
}

pub fn secondary_start() -> ! {
    unsafe { arch::enter_user(schedule()) }
}


pub fn physical_console_cooked() -> bool {
    selected_cooked(unsafe { CONSOLE_PID })
}


fn session_info(target: u64) -> Result<SessionInfo, i64> {
    unsafe {
        let p = if target == 0 {
            &PROCESSES[current()]
        } else {
            PROCESSES
                .iter()
                .find(|p| p.pid == target && p.state != State::Free && visible(p))
                .ok_or(NO_PROCESS)?
        };
        Ok(SessionInfo {
            pid: p.pid,
            parent: visible_parent(p),
            session: p.session,
            group: p.process_group,
            tty: p.controlling_tty,
        })
    }
}


fn session_change(action: u64, target: u64, group: u64) -> Result<i64, i64> {
    unsafe {
        let caller = current();
        if action == 0 {
            if target != 0 || group != 0 {
                return Err(INVALID);
            }
            if PROCESSES[caller].pid == PROCESSES[caller].process_group {
                return Err(PERMISSION);
            }
            console_context_changing(PROCESSES[caller].pid);
            let p = &mut PROCESSES[caller];
            p.session = p.pid;
            p.process_group = p.pid;
            p.controlling_tty = 0;
            return Ok(p.pid as i64);
        }
        if action != 2 {
            return Err(INVALID);
        }
        let index = if target == 0 {
            caller
        } else {
            PROCESSES
                .iter()
                .position(|p| p.pid == target && p.state != State::Free && visible(p))
                .ok_or(NO_PROCESS)?
        };
        let p = &PROCESSES[index];
        if (index != caller && p.parent != PROCESSES[caller].pid)
            || p.session != PROCESSES[caller].session
            || p.pid == p.session
        {
            return Err(PERMISSION);
        }
        let group = if group == 0 { p.pid } else { group };
        if group != p.pid
            && !PROCESSES.iter().any(|other| {
                other.state != State::Free
                    && other.session == p.session
                    && other.process_group == group
            })
        {
            return Err(PERMISSION);
        }
        PROCESSES[index].process_group = group;
        Ok(0)
    }
}
