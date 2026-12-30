use core::{mem::size_of, ptr, slice, str};
use minik_abi::*;
use sha2::{Digest, Sha256};

mod darwin;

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
mod linux;
mod linux_elf;

#[derive(Clone, Copy, PartialEq)]
enum Abi {
    Minik,
    Darwin,
    Linux,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Free,
    Reserved,
    Ready,
    Running,
    Waiting,
    Blocked,
    Polling,
    Desktop,
    Zombie,
    Sleeping,
    Joining,
    Futex,
    Kernel,
    Stopping,
}

struct Process {
    linux_cloexec: u64,
    pid: u64,
    birth_ms: u64,
    parent: u64,
    state: State,
    waiter: u64,
    code: i64,
    exit_status: WaitStatus,
    reap: bool,
    orphan: bool,
    name: [u8; 32],
    args: [u8; MAX_ARGS],
    args_len: usize,
    argv: ArgVector,
    executable: Option<usize>,
    executable_source: u64,
    executable_bytes: usize,
    executable_hash: [u8; 32],
    environment: EnvVectorExt,
    terminal_mode: u64,
    graphical_console: u64,
    heap: u64,
    space: AddressSpace,
    fds: descriptor::Table,
    cwd: usize,
    root: usize,
    jail: u64,
    identity: Identity,
    pending_exit: Option<WaitStatus>,
    abi: Abi,
    session: u64,
    process_group: u64,
    controlling_tty: u64,
    signals: u64,
    signal_queue: u64,
    signal_ignore: u64,
    metrics: RuntimeProcessInfo,
}

impl Process {
    const EMPTY: Self = Self {
        linux_cloexec: 0,
        pid: 0,
        birth_ms: 0,
        parent: 0,
        state: State::Free,
        waiter: 0,
        code: 0,
        exit_status: WaitStatus {
            status: 0,
            kind: WAIT_EXITED,
            detail: 0,
        },
        reap: false,
        orphan: false,
        name: [0; 32],
        args: [0; MAX_ARGS],
        args_len: 0,
        argv: ArgVector::EMPTY,
        executable: None,
        executable_source: 0,
        executable_bytes: 0,
        executable_hash: [0; 32],
        environment: EnvVectorExt::EMPTY,
        terminal_mode: TERMINAL_RAW,
        graphical_console: 0,
        heap: HEAP_START,
        space: AddressSpace::EMPTY,
        fds: descriptor::EMPTY,
        cwd: 0,
        root: 0,
        jail: 0,
        identity: crate::access::ROOT,
        pending_exit: None,
        abi: Abi::Minik,
        session: 0,
        process_group: 0,
        controlling_tty: 0,
        signals: 0,
        signal_queue: 0,
        signal_ignore: 0,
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
    scheduling: crate::scheduler::TaskState,
    job_domain: crate::job_policy::Domain,
    job_order: u64,
    waiting_job: u64,
    fs_base: u64,
    clear_tid: u64,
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
    io_byte: Option<u8>,
    job_started: bool,
    poll_at: u64,
    io_start: Option<u64>,
    io_pending: Option<u64>,
    poll_fds: [PollFd; MAX_FDS],
    poll_count: usize,
    poll_deadline: Option<u64>,
    poll_active: bool,
    desktop_wait: Option<DesktopWait>,
    wait_extended: bool,
}

impl Task {
    const EMPTY: Self = Self {
        scheduling: crate::scheduler::TaskState::NEW,
        job_domain: crate::job_policy::Domain::Exclusive,
        job_order: 0,
        waiting_job: 0,
        fs_base: 0,
        clear_tid: 0,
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
        io_byte: None,
        job_started: false,
        poll_at: 0,
        io_start: None,
        io_pending: None,
        poll_fds: [PollFd {
            fd: -1,
            events: 0,
            revents: 0,
        }; MAX_FDS],
        poll_count: 0,
        poll_deadline: None,
        poll_active: false,
        desktop_wait: None,
        wait_extended: false,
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
static mut POLICIES: [crate::scheduler::Policy; crate::smp::MAX_CPUS] =
    [crate::scheduler::Policy::NEW; crate::smp::MAX_CPUS];
static mut SCHEDULING: [SchedulerInfo; crate::smp::MAX_CPUS] = [SchedulerInfo {
    logical_id: 0,
    sample_us: 0,
    gate_acquisitions: 0,
    gate_wait_us: 0,
    gate_wait_max_us: 0,
    gate_hold_us: 0,
    gate_hold_max_us: 0,
    services: 0,
    runnable_wait_us: 0,
    runnable_wait_max_us: 0,
    interactive_services: 0,
    interactive_wait_us: 0,
    interactive_wait_max_us: 0,
}; crate::smp::MAX_CPUS];
static mut NEXT_PID: u64 = 1;
static mut NEXT_TID: u64 = 1;
static mut NEXT_JOB_ORDER: u64 = 1;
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
    if current() != MAX_PROCESSES {
        if let Ok((index, false)) = unsafe { descriptor::pty_index(&PROCESSES[current()].fds, 0) } {
            return crate::pty::get(index).flags & TTY_CANON != 0;
        }
    }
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
        if let Ok((index, false)) = descriptor::pty_index(&PROCESSES[current()].fds, fd) {
            let output = TTY_OPOST | TTY_ONLCR;
            let mut attributes = if mode == TERMINAL_RAW {
                Termios::RAW
            } else {
                Termios::COOKED
            };
            attributes.flags =
                (attributes.flags & !output) | (crate::pty::get(index).flags & output);
            crate::pty::set(index, attributes)?;
            PROCESSES[current()].terminal_mode = mode;
            return Ok(0);
        }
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
        arch::fs_base(TASKS[current_task()].fs_base);
    }
}

pub fn cancelling() -> bool {
    unsafe { current() != MAX_PROCESSES && PROCESSES[current()].pending_exit.is_some() }
}

fn notify(index: usize, signal: u64) {
    unsafe {
        if matches!(
            PROCESSES[index].state,
            State::Free | State::Reserved | State::Zombie
        ) || PROCESSES[index].pid == 1
        {
            return;
        }
        let bit = 1 << signal;
        if signal != SIGNAL_KILL && PROCESSES[index].signal_ignore & bit != 0 {
            return;
        }
        if signal != SIGNAL_KILL && PROCESSES[index].signal_queue & bit != 0 {
            PROCESSES[index].signals |= bit;
        } else if !matches!(signal, SIGNAL_CHLD | SIGNAL_WINCH) {
            begin_process_exit(index, signal_status(signal));
        }
    }
}

fn terminal_notifications() {
    for index in 0..crate::pty::MAX_PTYS {
        let (session, group, signals, hangup) = crate::pty::notifications(index);
        unsafe {
            let targets = core::array::from_fn::<_, MAX_PROCESSES, _>(|owner| {
                (PROCESSES[owner].session, PROCESSES[owner].process_group)
            });
            for (owner, (owner_session, owner_group)) in targets.into_iter().enumerate() {
                if hangup && session != 0 && owner_session == session {
                    notify(owner, SIGNAL_HUP);
                }
                if group != 0 && owner_group == group && owner_session == session {
                    for signal in [SIGNAL_INT, SIGNAL_QUIT, SIGNAL_WINCH] {
                        if signals & (1 << signal) != 0 {
                            notify(owner, signal);
                        }
                    }
                }
            }
        }
    }
}

pub fn terminal_access(token: u64, session: u64, group: u64) -> bool {
    unsafe {
        let p = &PROCESSES[current()];
        // Foreground membership restricts our controlling terminal, not a delegated FD.
        session == 0
            || p.controlling_tty != token
            || p.session == session && p.process_group == group
    }
}

pub fn terminal_selected(index: usize) -> bool {
    terminal_selected_for(current(), index)
}

fn terminal_selected_for(mut owner: usize, index: usize) -> bool {
    if owner == MAX_PROCESSES {
        return false;
    }
    let selected = crate::pty::console_selection(index);
    let (session, _) = crate::pty::control(index);
    unsafe {
        let process = &PROCESSES[owner];
        if selected == 0
            || process.controlling_tty != crate::pty::token(index)
            || process.session != session
        {
            return true;
        }
        // Legacy Console selection names a PID subtree, not its inherited PGID.
        if selected == session {
            return process.pid == selected
                && !matches!(process.state, State::Free | State::Zombie)
                && process.pending_exit.is_none();
        }
        for _ in 0..MAX_PROCESSES {
            let process = &PROCESSES[owner];
            if matches!(process.state, State::Free | State::Zombie)
                || process.pending_exit.is_some()
                || process.session != session
            {
                return false;
            }
            if process.pid == selected {
                return true;
            }
            let Some(parent) = PROCESSES
                .iter()
                .position(|p| p.state != State::Free && p.pid == process.parent)
            else {
                return false;
            };
            owner = parent;
        }
        false
    }
}

fn input_selected_for(owner: usize, fd: u64) -> bool {
    unsafe {
        match descriptor::pty_index(&PROCESSES[owner].fds, fd) {
            Ok((index, false)) => {
                crate::pty::events(index, false) & POLL_HUP != 0
                    || terminal_selected_for(owner, index)
            }
            Ok((_, true)) => true,
            Err(_) => {
                console_fd_for(owner, fd)
                    || !descriptor::console(&PROCESSES[owner].fds, fd).unwrap_or(false)
            }
        }
    }
}

fn signal_send(target: i64, signal: u64) -> Result<i64, i64> {
    if signal != 0 && (signal >= 64 || SIGNAL_SUPPORTED & (1 << signal) == 0) {
        return Err(UNAVAILABLE);
    }
    if target == i64::MIN || target == -1 {
        return Err(INVALID);
    }
    let mut found = false;
    let mut targets = [false; MAX_PROCESSES];
    unsafe {
        for index in 0..MAX_PROCESSES {
            let p = &PROCESSES[index];
            let matches = if target > 0 {
                p.pid == target as u64
            } else {
                p.process_group
                    == if target == 0 {
                        PROCESSES[current()].process_group
                    } else {
                        (-target) as u64
                    }
            };
            if !matches
                || !visible(p)
                || matches!(p.state, State::Free | State::Zombie | State::Reserved)
                || p.pid == 1
            {
                continue;
            }
            if identity().uid != 0 && identity().uid != p.identity.uid {
                return Err(PERMISSION);
            }
            found = true;
            targets[index] = true;
        }
    }
    if found {
        if signal != 0 {
            for (index, selected) in targets.into_iter().enumerate() {
                if selected {
                    notify(index, signal);
                }
            }
        }
        Ok(0)
    } else {
        Err(NO_PROCESS)
    }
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
        begin_process_exit(target, signal_status(SIGNAL_KILL));
        Ok(0)
    }
}

fn poll_requested_events(owner: usize, fd: i64, interest: u64) -> u64 {
    let mask = unsafe { descriptor::poll_mask(&PROCESSES[owner].fds, fd, interest) };
    poll_events(owner, fd) & mask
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

pub fn job_waiting_for(owner: u64) {
    if current_task() != NO_TASK_INDEX {
        unsafe { TASKS[current_task()].waiting_job = owner };
    }
}

#[cfg(feature = "irq-read-test")]
pub fn irq_read_test_active() -> bool {
    let index = current_task();
    index != NO_TASK_INDEX && unsafe { TASKS[index].frame.rax == FD_READ }
}

async fn elf_load(
    space: &mut AddressSpace,
    executable: &fs::Executable,
    profile: crate::elf::Profile,
    linux: bool,
) -> Result<(crate::linux::Image, usize, [u8; 32]), i64> {
    let length = executable.len().await?;
    let mut data = [0; 64];
    executable.read(0, &mut data).await?;
    if linux && (!matches!(data[7], 0 | 3) || data[8] != 0 || data[48..52] != [0; 4]) {
        return Err(INVALID);
    }
    let mut plan = crate::elf::Plan::new(&data, length, profile)?;
    for index in 0..plan.headers {
        let header = plan.offset + index * 56;
        let mut bytes = [0; 56];
        executable.read(header, &mut bytes).await?;
        if linux {
            let kind = u32::from_le_bytes(bytes[..4].try_into().unwrap());
            let flags = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
            match kind {
                1 if flags & 4 == 0 => return Err(INVALID),
                0 | 1 | 4 | 6 | 0x6474_e550 | 0x6474_e552 => {}
                0x6474_e551 if flags & 1 == 0 => {}
                _ => return Err(INVALID),
            }
        }
        plan.push(&bytes, length)?;
    }
    let required = plan.validate_budget(profile)?;
    let actual = plan.required_pages(0)?;
    if memory::stats().1 < actual.saturating_sub(space.owned() as usize) {
        return Err(NO_MEMORY);
    }
    if profile.heap_pages != 0 {
        log!(
            "loader: large-native file={} image-owned={} with-heap={} quota={}\n",
            length,
            actual,
            required,
            profile.pages
        );
    }
    let mut phdr = 0;
    let mut valid_entry = false;
    let mut contents = [0; PAGE_SIZE];
    for segment in &plan.segments[..plan.count] {
        let (address, mem_size, file_size, file_offset, flags) = (
            segment.address,
            segment.memory_bytes,
            segment.file_bytes,
            segment.offset,
            segment.flags,
        );
        if file_offset <= plan.offset as u64
            && plan.offset as u64 + (plan.headers * 56) as u64 <= file_offset + file_size
        {
            phdr = address + (plan.offset as u64 - file_offset);
        }
        let first = address & !0xfff;
        let last = (address + mem_size).div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
        for page in (first..last).step_by(PAGE_SIZE) {
            space.map(page, flags & 2 != 0, flags & 1 != 0)?;
        }
        let mut copied = 0;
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
        valid_entry |= flags & 1 != 0 && (address..address + file_size).contains(&plan.entry);
    }
    if linux && (!valid_entry || phdr == 0) {
        return Err(INVALID);
    }
    let (length, hash) = executable_fingerprint(executable, &mut contents).await?;
    Ok((
        crate::linux::Image {
            entry: plan.entry,
            phdr,
            phnum: plan.headers as u64,
        },
        length,
        hash,
    ))
}

async fn executable_fingerprint(
    executable: &fs::Executable,
    contents: &mut [u8; PAGE_SIZE],
) -> Result<(usize, [u8; 32]), i64> {
    let length = executable.len().await?;
    let mut hash = Sha256::new();
    for offset in (0..length).step_by(contents.len()) {
        crate::jobs::bounded_step().await;
        let len = (length - offset).min(contents.len());
        executable.read(offset, &mut contents[..len]).await?;
        hash.update(&contents[..len]);
    }
    Ok((length, hash.finalize().into()))
}

async fn executable_load(
    process: &mut Process,
    executable: &fs::Executable,
    path: &str,
    profile: crate::elf::Profile,
    linux: bool,
) -> Result<(Frame, usize, [u8; 32]), i64> {
    if linux {
        let image = linux_elf::load(&mut process.space, executable, profile).await?;
        let entry = image.entry;
        let stack = linux::stack(
            &mut process.space,
            &process.argv,
            &process.environment,
            process.identity,
            image,
            path,
        )?;
        let mut contents = [0; PAGE_SIZE];
        let (bytes, hash) = executable_fingerprint(executable, &mut contents).await?;
        process.abi = Abi::Linux;
        return Ok((
            Frame {
                rip: entry,
                rsp: stack,
                ..Frame::EMPTY
            },
            bytes,
            hash,
        ));
    }
    let mut magic = [0; 4];
    executable.read(0, &mut magic).await?;
    process.abi = if linux {
        Abi::Linux
    } else if crate::macho::recognizes(magic) {
        Abi::Darwin
    } else {
        Abi::Minik
    };
    let mut darwin = None;
    let (image, bytes, hash) = if process.abi == Abi::Darwin {
        let loaded = crate::macho::load(&mut process.space, executable).await?;
        let entry = loaded.entry;
        darwin = Some(loaded);
        let image = crate::linux::Image {
            entry,
            phdr: 0,
            phnum: 0,
        };
        let mut contents = [0; PAGE_SIZE];
        let (bytes, hash) = executable_fingerprint(executable, &mut contents).await?;
        (image, bytes, hash)
    } else {
        elf_load(&mut process.space, executable, profile, linux).await?
    };
    for page in ((STACK_TOP - STACK_PAGES * PAGE_SIZE as u64)..STACK_TOP).step_by(PAGE_SIZE) {
        process.space.map(page, true, false)?;
    }
    let stack = match process.abi {
        Abi::Linux => {
            let mut bytes = [0; crate::linux::STACK_BYTES];
            let stack = crate::linux::stack(
                &image,
                &process.argv,
                &process.environment,
                process.identity,
                path,
                STACK_TOP,
                &mut bytes,
            )?;
            process
                .space
                .write(STACK_TOP - bytes.len() as u64, &bytes)?;
            stack
        }
        Abi::Darwin => {
            let frame = crate::macho::start(
                &mut process.space,
                darwin.as_ref().ok_or(INVALID)?,
                &process.argv,
                &process.environment,
                path,
                STACK_TOP,
            )?;
            return Ok((frame, bytes, hash));
        }
        Abi::Minik => STACK_TOP - 8,
    };
    Ok((
        Frame {
            rip: image.entry,
            rsp: stack,
            ..Frame::EMPTY
        },
        bytes,
        hash,
    ))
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
    spawn_with(program, command, &argv, parent, stdio, false, false).await
}

async fn spawn_with(
    program: &str,
    command: &str,
    argv: &ArgVector,
    parent: u64,
    stdio: Option<[u64; 3]>,
    new_console: bool,
    linux: bool,
) -> Result<u64, i64> {
    spawn_configured(
        program,
        command,
        argv,
        parent,
        stdio,
        new_console,
        None,
        crate::elf::Profile::LIGHT,
        linux,
    )
    .await
}

struct SpawnSettings<'a> {
    environment: Option<&'a EnvVectorExt>,
    cwd: usize,
    index: Option<usize>,
    new_session: bool,
    generic: bool,
}

impl Drop for SpawnSettings<'_> {
    fn drop(&mut self) {
        fs::release(self.cwd);
    }
}

async fn spawn_configured(
    program: &str,
    command: &str,
    argv: &ArgVector,
    parent: u64,
    stdio: Option<[u64; 3]>,
    new_console: bool,
    settings: Option<SpawnSettings<'_>>,
    profile: crate::elf::Profile,
    linux: bool,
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
    let child_cwd = settings
        .as_ref()
        .filter(|settings| settings.generic)
        .map_or_else(cwd, |settings| settings.cwd);
    let _namespace = if settings.as_ref().is_some_and(|settings| settings.generic) {
        if jailed() && root() >= 64 {
            Some(crate::storage::lease().await)
        } else {
            fs::namespace(program, child_cwd).await?
        }
    } else if program.contains('/') || jailed() {
        path_namespace(program).await?
    } else {
        None
    };
    let path_len = if program.contains('/') {
        fs::resolve(program, child_cwd, root(), &mut path).await?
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
                child_cwd,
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
    if name.len() >= 32 && !settings.as_ref().is_some_and(|settings| settings.generic) {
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
        let mut fds = if parent == 0 {
            descriptor::initial()?
        } else if new_console {
            descriptor::graphical_initial(
                parent,
                crate::pty::token(crate::graphical_console::pty()?),
            )?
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
        process.argv = *argv;
        if parent != 0 {
            process.environment = PROCESSES[current()].environment;
        }
        if let Some(environment) = settings.as_ref().and_then(|settings| settings.environment) {
            process.environment = *environment;
        }
        process
            .space
            .set_limit(profile.pages as u64)
            .expect("native profile page limit");
        let loaded = match process.space.create() {
            Ok(()) => executable_load(&mut process, &executable, path, profile, linux).await,
            Err(error) => Err(error),
        };
        let (frame, executable_bytes, executable_hash) = match loaded {
            Ok(image) => image,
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
        let label_len = name.len().min(process.name.len() - 1);
        process.name[..label_len].copy_from_slice(&name.as_bytes()[..label_len]);
        process.args[..command.len()].copy_from_slice(command.as_bytes());
        process.args_len = command.len();
        if parent != 0 {
            let source = &PROCESSES[current()];
            process.terminal_mode = source.terminal_mode;
            process.graphical_console = source.graphical_console;
            process.session = source.session;
            process.process_group = source.process_group;
            process.controlling_tty = source.controlling_tty;
            process.signal_ignore = source.signal_ignore;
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
        if let Some(settings) = settings.as_ref() {
            if let Some(terminal_index) = settings.index {
                if let Err(error) = crate::pty::attach(terminal_index, process.pid, process.pid) {
                    process.space.destroy();
                    groups::transfer(group, 0, 0, 1, 1).expect("rollback terminal spawn quota");
                    descriptor::release(&mut process.fds);
                    PROCESSES[index] = Process::EMPTY;
                    TASKS[task_index] = Task::EMPTY;
                    return Err(error);
                }
            }
            if let Some(environment) = settings.environment {
                process.environment = *environment;
            }
            process.cwd = settings.cwd;
            if settings.new_session {
                process.session = process.pid;
                process.process_group = process.pid;
                process.controlling_tty = settings.index.map_or(0, crate::pty::token);
            }
        }
        let executable_node = executable.node();
        fs::retain(executable_node);
        process.executable = Some(executable_node);
        process.executable_source = executable.source();
        process.executable_bytes = executable_bytes;
        process.executable_hash = executable_hash;
        fs::retain(process.cwd);
        fs::retain(process.root);
        process.birth_ms = crate::clock::millis();
        process.state = State::Ready;
        let pid = process.pid;
        PROCESSES[index] = process;
        TASKS[task_index] = Task {
            tid: NEXT_TID,
            owner: index,
            state: State::Ready,
            leader: true,
            frame,
            ..Task::EMPTY
        };
        NEXT_TID += 1;
        Ok(pid)
    }
}

fn validate_environment(environment: &EnvVectorExt) -> Result<(), i64> {
    environment.validate(MAX_ENV_EXT)?;
    for entry in environment.iter() {
        let (key, value) = entry.split_once('=').ok_or(INVALID)?;
        if !env_name_extended(key) || value.len() > 128 {
            return Err(INVALID);
        }
    }
    Ok(())
}

async fn spawn_generic(request: GenericSpawn) -> Result<i64, i64> {
    if request.flags & !(SPAWN_NEW_SESSION | SPAWN_NATIVE_LARGE | SPAWN_NATIVE_PRIVATE) != 0
        || request.flags & (SPAWN_NATIVE_LARGE | SPAWN_NATIVE_PRIVATE)
            == (SPAWN_NATIVE_LARGE | SPAWN_NATIVE_PRIVATE)
    {
        return Err(INVALID);
    }
    let profile = if request.flags & SPAWN_NATIVE_PRIVATE != 0 {
        crate::access::admin()?;
        crate::elf::Profile::PRIVATE
    } else if request.flags & SPAWN_NATIVE_LARGE != 0 {
        crate::access::admin()?;
        crate::elf::Profile::LARGE
    } else {
        crate::elf::Profile::LIGHT
    };
    let mut executable = [0; MAX_PATH];
    let program = read_text(request.program, request.program_len, &mut executable)?;
    let mut raw = [0; MAX_ARGS];
    let command = read_text(request.command, request.command_len, &mut raw)?;
    let argv = read_value::<ArgVector>(request.argv)?;
    argv.validate(MAX_ARGC)?;
    if command.is_empty()
        || command.as_bytes().contains(&0)
        || program.is_empty()
        || program.as_bytes().contains(&0)
        || argv.count == 0
        || argv.iter().next() == Some("")
    {
        return Err(INVALID);
    }
    let environment = if request.environment == 0 {
        None
    } else {
        let environment = read_value::<EnvVectorExt>(request.environment)?;
        validate_environment(&environment)?;
        Some(environment)
    };
    let stdio = if request.stdio == 0 {
        None
    } else {
        let fds = read_value::<[u64; 3]>(request.stdio)?;
        unsafe { descriptor::validate_stdio(&PROCESSES[current()].fds, &fds)? };
        Some(fds)
    };
    let child_cwd = if request.cwd == 0 && request.cwd_len == 0 {
        cwd()
    } else {
        let mut path_buffer = [0; MAX_PATH];
        let (path, _namespace) = read_path(request.cwd, request.cwd_len, &mut path_buffer).await?;
        let stat = fs::stat(path).await?;
        if stat.kind != 1 {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat, 1)?;
        stat.node as usize
    };
    fs::retain(child_cwd);
    spawn_configured(
        program,
        command,
        &argv,
        unsafe { PROCESSES[current()].pid },
        stdio,
        false,
        Some(SpawnSettings {
            environment: environment.as_ref(),
            cwd: child_cwd,
            index: None,
            new_session: request.flags & SPAWN_NEW_SESSION != 0,
            generic: true,
        }),
        profile,
        false,
    )
    .await
    .map(|pid| pid as i64)
}

// Keep legacy command scratch out of the vector-spawn future.
async fn spawn_command(frame: Frame) -> Result<i64, i64> {
    let mut buffer = [0; MAX_ARGS];
    let command = read_text(frame.rdi, frame.rsi, &mut buffer)?;
    let parent = unsafe { PROCESSES[current()].pid };
    let stdio = if frame.rax == SPAWN_IO {
        Some(read_value::<[u64; 3]>(frame.rdx)?)
    } else {
        None
    };
    Ok(spawn_io(command, parent, stdio).await? as i64)
}

async fn process_syscall(frame: Frame) -> Result<i64, i64> {
    if !matches!(frame.rax, SPAWN | SPAWN_IO | SPAWN_PROFILE_VECTOR)
        && (frame.rsi != 0 || frame.rdx != 0 || frame.r10 != 0)
    {
        return Err(INVALID);
    }
    match frame.rax {
        SPAWN_GENERIC => spawn_generic(read_value::<GenericSpawn>(frame.rdi)?).await,
        EXECUTABLE_INFO => executable_info(frame.rdi).await,
        SPAWN_PTY | SPAWN_PTY_EXT => spawn_pty_syscall(frame.rax, frame.rdi).await,
        SPAWN_VECTOR | SPAWN_PROFILE_VECTOR | LINUX_SPAWN => {
            let profile = if frame.rax == SPAWN_PROFILE_VECTOR {
                let profile = match frame.rsi {
                    NATIVE_PROFILE_LIGHT => crate::elf::Profile::LIGHT,
                    NATIVE_PROFILE_LARGE => {
                        crate::access::admin()?;
                        crate::elf::Profile::LARGE
                    }
                    _ => return Err(INVALID),
                };
                if frame.rdx != 0 || frame.r10 != 0 {
                    return Err(INVALID);
                }
                profile
            } else {
                crate::elf::Profile::LIGHT
            };
            let request = read_value::<SpawnVector>(frame.rdi)?;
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
            Ok(spawn_configured(
                program,
                command,
                &argv,
                parent,
                stdio,
                false,
                None,
                profile,
                frame.rax == LINUX_SPAWN,
            )
            .await? as i64)
        }
        _ => Err(INVALID),
    }
}

async fn spawn_pty_syscall(number: u64, address: u64) -> Result<i64, i64> {
    let request = read_value::<PtySpawn>(address)?;
    let mut executable = [0; MAX_PATH];
    let program = read_text(request.program, request.program_len, &mut executable)?;
    let mut raw = [0; MAX_ARGS];
    let command = read_text(request.command, request.command_len, &mut raw)?;
    let argv = read_value::<ArgVector>(request.argv)?;
    let environment = if number == SPAWN_PTY {
        read_value::<EnvVector>(request.environment)?.extended()?
    } else {
        read_value::<EnvVectorExt>(request.environment)?
    };
    validate_environment(&environment)?;
    let mut path_buffer = [0; MAX_PATH];
    let (path, namespace) = read_path(request.cwd, request.cwd_len, &mut path_buffer).await?;
    let stat = fs::stat(path).await?;
    if stat.kind != 1 {
        return Err(NOT_DIR);
    }
    let (index, master) =
        unsafe { descriptor::pty_index(&PROCESSES[current()].fds, request.slave)? };
    if master || crate::pty::control(index).0 != 0 {
        return Err(PERMISSION);
    }
    fs::retain(stat.node as usize);
    drop(namespace);
    let parent = unsafe { PROCESSES[current()].pid };
    spawn_configured(
        program,
        command,
        &argv,
        parent,
        Some([request.slave; 3]),
        false,
        Some(SpawnSettings {
            environment: Some(&environment),
            cwd: stat.node as usize,
            index: Some(index),
            new_session: true,
            generic: false,
        }),
        crate::elf::Profile::LIGHT,
        false,
    )
    .await
    .map(|pid| pid as i64)
}

async fn executable_info(address: u64) -> Result<i64, i64> {
    let (node, mut info) = unsafe {
        let process = &mut PROCESSES[current()];
        process
            .space
            .check_write(address, size_of::<ExecutableInfo>())?;
        (
            process.executable.ok_or(NO_PROCESS)?,
            ExecutableInfo {
                source: process.executable_source,
                node: process.executable.ok_or(NO_PROCESS)? as u64,
                bytes: process.executable_bytes as u64,
                sha256: process.executable_hash,
                ..ExecutableInfo::default()
            },
        )
    };
    info.path_len = visible_path(node, &mut info.path).await? as u64;
    write_value(address, &info)?;
    Ok(0)
}

async fn visible_path(node: usize, output: &mut [u8; MAX_PATH]) -> Result<usize, i64> {
    let _namespace = if node >= 64 || root() >= 64 {
        Some(crate::storage::lease().await)
    } else {
        None
    };
    visible_path_in_namespace(node, output).await
}

async fn visible_path_in_namespace(node: usize, output: &mut [u8; MAX_PATH]) -> Result<usize, i64> {
    let mut len = fs::node_path(node, output).await?;
    if jailed() {
        let mut root_path = [0; MAX_PATH];
        let root_len = fs::node_path(root(), &mut root_path).await?;
        if len < root_len
            || output[..root_len] != root_path[..root_len]
            || len > root_len && root_len != 1 && output[root_len] != b'/'
        {
            return Err(PERMISSION);
        }
        if len == root_len {
            output[0] = b'/';
            len = 1;
        } else if root_len != 1 {
            output.copy_within(root_len..len, 0);
            len -= root_len;
        }
    }
    output[len..].fill(0);
    Ok(len)
}

fn observable(process: &Process) -> bool {
    process.pid != 0
        && !matches!(
            process.state,
            State::Free | State::Reserved | State::Zombie | State::Stopping
        )
        && process.pending_exit.is_none()
        && visible(process)
}

fn observation_allowed(process: &Process) -> bool {
    let caller = identity();
    caller.uid == 0 || caller.uid == process.identity.uid
}

async fn observation_syscall(frame: Frame) -> Result<i64, i64> {
    if frame.r10 != 0 {
        return Err(INVALID);
    }
    if frame.rdx == PROCESS_BOOT_INFO {
        if frame.rdi != 0 {
            return Err(INVALID);
        }
        let id = crate::security::boot_id()?;
        write_value(
            frame.rsi,
            &KernelBootInfo {
                monotonic_ms: crate::clock::millis(),
                id,
            },
        )?;
        return Ok(1);
    }
    if !matches!(frame.rdx, PROCESS_SNAPSHOT_INDEX | PROCESS_SNAPSHOT_PID) {
        return Err(INVALID);
    }
    unsafe {
        PROCESSES[current()]
            .space
            .check_write(frame.rsi, size_of::<ProcessSnapshot>())?
    };
    let index = unsafe {
        if frame.rdx == PROCESS_SNAPSHOT_INDEX {
            let Some((index, _)) = PROCESSES
                .iter()
                .enumerate()
                .filter(|(_, p)| observable(p) && observation_allowed(p))
                .nth(frame.rdi as usize)
            else {
                return Ok(0);
            };
            index
        } else {
            let index = PROCESSES
                .iter()
                .position(|p| p.pid == frame.rdi && observable(p))
                .ok_or(NO_PROCESS)?;
            if !observation_allowed(&PROCESSES[index]) {
                return Err(PERMISSION);
            }
            index
        }
    };
    let (pid, birth, cwd) = unsafe {
        let process = &PROCESSES[index];
        (process.pid, process.birth_ms, process.cwd)
    };
    fs::retain(cwd);
    let mut path = [0; MAX_PATH];
    let resolved = visible_path(cwd, &mut path).await;
    fs::release(cwd);
    unsafe {
        let process = &PROCESSES[index];
        if process.pid != pid || process.birth_ms != birth || !observable(process) {
            return Err(NO_PROCESS);
        }
        if !observation_allowed(process) {
            return Err(PERMISSION);
        }
        if process.cwd != cwd {
            return Err(BUSY);
        }
        let len = resolved?;
        let info = ProcessSnapshot {
            pid,
            parent: visible_parent(process),
            uid: process.identity.uid as u64,
            gid: process.identity.gid as u64,
            birth_ms: birth,
            observed_ms: crate::clock::millis(),
            cwd_len: len as u64,
            name: process.name,
            argv: process.argv,
            environment: process.environment,
            cwd: path,
        };
        write_value(frame.rsi, &info)?;
    }
    Ok(1)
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
        TASKS[current_task()].io_byte = bytes.first().copied();
    }
    Ok(value)
}

fn finish(status: WaitStatus) {
    finish_process(current(), status);
}

fn finish_process(owner: usize, status: WaitStatus) {
    let code = status.status as i64;
    unsafe {
        assert!(!active_jobs(owner), "teardown before syscall drain");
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
            CONSOLE_EPOCH = CONSOLE_EPOCH
                .checked_add(1)
                .expect("Console epoch exhausted");
            CONSOLE_CONTROLLER = 0;
            CONSOLE_PID = 0;
            descriptor::reset_console();
        } else if CONSOLE_PID == pid {
            CONSOLE_EPOCH = CONSOLE_EPOCH
                .checked_add(1)
                .expect("Console epoch exhausted");
            CONSOLE_PID = CONSOLE_CONTROLLER;
            descriptor::reset_console();
        }
        descriptor::release(&mut PROCESSES[owner].fds);
        fs::release(PROCESSES[owner].cwd);
        fs::release(PROCESSES[owner].root);
        if let Some(node) = PROCESSES[owner].executable.take() {
            fs::release(node);
        }
        PROCESSES[owner].code = code;
        PROCESSES[owner].exit_status = status;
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
            if task.clear_tid != 0 && PROCESSES[owner].abi == Abi::Linux {
                // Linux exit ignores an inaccessible clear_child_tid destination.
                let _ = PROCESSES[owner]
                    .space
                    .write(task.clear_tid, &0u32.to_ne_bytes());
                task.clear_tid = 0;
            }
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
                task.frame.rax = if task.wait_extended {
                    WAIT_EXT
                } else {
                    code as u64
                };
                task.state = State::Ready;
                reap |= !task.wait_extended;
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
        if let Some(index) = PROCESSES
            .iter()
            .position(|p| p.pid == parent && p.state != State::Free)
        {
            notify(index, SIGNAL_CHLD);
        }
    }
}

fn begin_exit(code: i64) {
    begin_process_exit(current(), normal_status(code));
}

fn normal_status(code: i64) -> WaitStatus {
    WaitStatus {
        status: code as u64,
        kind: WAIT_EXITED,
        detail: 0,
    }
}

fn signal_status(signal: u64) -> WaitStatus {
    WaitStatus {
        status: 128 + signal,
        kind: WAIT_SIGNALED,
        detail: signal,
    }
}

fn clear_extended_wait(index: usize) {
    unsafe {
        let task = &mut TASKS[current_task()];
        if task.wait_extended && PROCESSES[index].waiter == task.tid {
            PROCESSES[index].waiter = 0;
        }
        task.wait_extended = false;
        task.waiting = 0;
    }
}

fn wait_extended(pid: u64, address: u64, c: u64, d: u64) -> Result<i64, i64> {
    unsafe {
        if c != 0 || d != 0 {
            return Err(INVALID);
        }
        let parent = PROCESSES[current()].pid;
        let tid = TASKS[current_task()].tid;
        let index = PROCESSES
            .iter()
            .position(|p| p.state != State::Free && p.pid == pid && p.parent == parent)
            .ok_or(NO_PROCESS)?;
        if PROCESSES[index].waiter != 0
            && !(PROCESSES[index].waiter == tid && TASKS[current_task()].wait_extended)
        {
            return Err(BUSY);
        }
        if let Err(error) = PROCESSES[current()]
            .space
            .check_write(address, size_of::<WaitStatus>())
        {
            clear_extended_wait(index);
            return Err(error);
        }
        if PROCESSES[index].state == State::Zombie {
            let result = write_value(address, &PROCESSES[index].exit_status);
            clear_extended_wait(index);
            result?;
            PROCESSES[index].reap = true;
        } else if PROCESSES[current()].signals != 0 {
            clear_extended_wait(index);
            return Err(INTERRUPTED);
        } else {
            PROCESSES[index].waiter = tid;
            let task = &mut TASKS[current_task()];
            task.wait_extended = true;
            task.waiting = pid;
            task.state = State::Waiting;
            task.frame.rip -= 2;
        }
        Ok(0)
    }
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
                    begin_process_exit(index, signal_status(SIGNAL_KILL));
                }
            }
        }
    }
}

fn begin_process_exit(owner: usize, status: WaitStatus) {
    unsafe {
        if PROCESSES[owner].pending_exit.is_some() {
            return;
        }
        if !active_jobs(owner) {
            finish_process(owner, status);
            return;
        }
        account_all();
        PROCESSES[owner].pending_exit = Some(status);
        for task in TASKS.iter_mut() {
            if task.owner == owner && task.state != State::Free && !task.job_started {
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

unsafe fn active_jobs(owner: usize) -> bool {
    TASKS
        .iter()
        .any(|task| task.owner == owner && task.job_started)
}

fn native_job_domain(number: u64, handle: u64) -> crate::job_policy::Domain {
    use crate::job_policy::Domain;
    match number {
        SOCKET_CONNECT | SOCKET_SEND | SOCKET_RECV | SOCKET_SHUTDOWN_WRITE => {
            Domain::Socket(handle)
        }
        WRITE | FD_READ | FD_WRITE | FD_SEEK | FD_TRUNCATE | FD_SYNC => Domain::OwnedIo,
        MONOTONIC_MS
        | UNIX_TIME
        | SELF_PID
        | TASK_ID
        | CPU_CURRENT
        | YIELD
        | SLEEP_MS
        | FUTEX_WAIT
        | FUTEX_WAKE
        | TASK_SCHEDULING
        | SCHEDULER_INFO
        | DISPLAY_SPAN
        | DISPLAY_INPUT
        | DISPLAY_BLOCK
        | DESKTOP_WAIT
        | GPU_UPLOAD
        | GPU_UPLOAD_BLOCK
        | GPU_PRESENT
        | GPU_READBACK
        | GRAPHICAL_CONSOLE_INPUT
        | GRAPHICAL_CONSOLE_OUTPUT
        | FD_POLL => Domain::Leaf,
        _ => Domain::Exclusive,
    }
}

unsafe fn job_snapshot() -> [Option<crate::job_policy::Job>; MAX_TASKS] {
    core::array::from_fn(|index| {
        let task = &TASKS[index];
        (task.state == State::Kernel).then_some(crate::job_policy::Job {
            owner: task.owner,
            order: task.job_order,
            domain: task.job_domain,
            active: task.job_started,
        })
    })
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
            begin_exit(0);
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
    futex_address_in(current(), address)
}

fn futex_address_in(owner: usize, address: u64) -> Result<u32, i64> {
    if address % 4 != 0 {
        return Err(INVALID);
    }
    unsafe {
        let space = &mut PROCESSES[owner].space;
        space.check_write(address, 4)?;
        let physical = space.translate(address, true)?;
        Ok(
            (*memory::direct(physical).cast::<core::sync::atomic::AtomicU32>())
                .load(core::sync::atomic::Ordering::SeqCst),
        )
    }
}

static mut BLOCK_PIXELS: [u32; DISPLAY_BLOCK_PIXELS] = [0; DISPLAY_BLOCK_PIXELS];

fn with_block_pixels(
    address: u64,
    width: u64,
    height: u64,
    stride: u64,
    operation: impl FnOnce(&[u32]) -> Result<(), i64>,
) -> Result<i64, i64> {
    let length = pixel_block_len(width, height, stride).ok_or(INVALID)?;
    // This scratch is borrowed only by a synchronous poll under the kernel gate.
    unsafe {
        let pixels = &mut BLOCK_PIXELS[..length];
        let bytes = slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), length * 4);
        PROCESSES[current()].space.read_pages(address, bytes)?;
        operation(pixels)?;
    }
    Ok(0)
}

fn block_syscall(frame: Frame) -> Result<i64, i64> {
    crate::access::admin()?;
    if frame.rsi != 0 || frame.rdx != 0 || frame.r10 != 0 {
        return Err(INVALID);
    }
    let pid = unsafe { PROCESSES[current()].pid };
    if frame.rax == DISPLAY_BLOCK {
        let block = read_value::<DisplayBlock>(frame.rdi)?;
        crate::display::validate_block(pid, block)?;
        with_block_pixels(
            block.pixels,
            block.width,
            block.height,
            block.stride,
            |pixels| crate::display::write_block(pid, block, pixels),
        )
    } else {
        let block = read_value::<GpuUploadBlock>(frame.rdi)?;
        crate::gpu::validate_upload_block(pid, block)?;
        with_block_pixels(
            block.pixels,
            block.width,
            block.height,
            block.stride,
            |pixels| crate::gpu::upload_block(pid, block, pixels),
        )
    }
}

fn desktop_ready(index: usize) -> Result<u64, i64> {
    unsafe {
        let task = &TASKS[index];
        let owner = task.owner;
        let request = task.desktop_wait.ok_or(INVALID)?;
        let mut records = task.poll_fds;
        let count = task.poll_count;
        let pid = PROCESSES[owner].pid;
        if PROCESSES[owner].identity.uid != 0 || PROCESSES[owner].jail != 0 {
            return Err(PERMISSION);
        }
        if PROCESSES[owner].signals != 0 {
            return Err(INTERRUPTED);
        }
        let input = crate::display::input_ready(pid)?;
        let mut flags = 0;
        if request.events & DESKTOP_READY_INPUT != 0 && input {
            flags |= DESKTOP_READY_INPUT;
        }
        if request.futex_ptr != 0 {
            let value = futex_address_in(owner, request.futex_ptr)?;
            if request.events & DESKTOP_READY_COMPLETION != 0
                && value != request.futex_expected as u32
            {
                flags |= DESKTOP_READY_COMPLETION;
            }
        }
        for record in &mut records[..count] {
            record.revents = if request.events & DESKTOP_READY_FDS != 0 {
                poll_requested_events(owner, record.fd, record.events)
            } else {
                0
            };
            if record.revents != 0 {
                flags |= DESKTOP_READY_FDS;
            }
        }
        if request.events & DESKTOP_READY_FDS != 0 && crate::graphical_console::owner() == pid {
            let pty = crate::graphical_console::pty()?;
            if crate::pty::events(pty, true) & (POLL_READ | POLL_HUP | POLL_ERROR) != 0 {
                flags |= DESKTOP_READY_FDS;
            }
        }
        if request.deadline_ms == 0 || crate::clock::millis() >= request.deadline_ms {
            flags |= DESKTOP_READY_DEADLINE;
        }
        if flags != 0 && count != 0 {
            let bytes =
                slice::from_raw_parts(records.as_ptr().cast::<u8>(), count * size_of::<PollFd>());
            PROCESSES[owner].space.write(request.fds, bytes)?;
        }
        Ok(flags)
    }
}

fn desktop_wait(frame: Frame) -> Result<i64, i64> {
    crate::access::admin()?;
    if frame.rsi != 0 || frame.rdx != 0 || frame.r10 != 0 {
        return Err(INVALID);
    }
    let request = read_value::<DesktopWait>(frame.rdi)?;
    if request.events & !15 != 0
        || request.events & DESKTOP_READY_DEADLINE == 0
        || request.futex_expected > u32::MAX as u64
        || request.futex_ptr == 0 && request.futex_expected != 0
        || request.count > MAX_FDS as u64
        || request.deadline_ms.saturating_sub(crate::clock::millis()) > MAX_SLEEP_MS
    {
        return Err(INVALID);
    }
    let mut records = [PollFd::default(); MAX_FDS];
    let count = request.count as usize;
    unsafe {
        if count != 0 {
            let bytes = slice::from_raw_parts_mut(
                records.as_mut_ptr().cast::<u8>(),
                count * size_of::<PollFd>(),
            );
            PROCESSES[current()]
                .space
                .check_write(request.fds, bytes.len())?;
            PROCESSES[current()].space.read(request.fds, bytes)?;
        }
        if records[..count]
            .iter()
            .any(|record| record.events & !(POLL_READ | POLL_WRITE) != 0)
        {
            return Err(INVALID);
        }
        let index = current_task();
        TASKS[index].desktop_wait = Some(request);
        TASKS[index].poll_fds = records;
        TASKS[index].poll_count = count;
        match desktop_ready(index) {
            Ok(0) => {
                TASKS[index].state = State::Desktop;
                Ok(0)
            }
            result => {
                TASKS[index].desktop_wait = None;
                result.map(|flags| flags as i64)
            }
        }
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
                | SCHEDULER_INFO
                | RUNTIME_MEMORY_INFO
                | DEVICE_IRQ_INFO
                | USB_CONTROLLER_INFO
                | USB_DEVICE_INFO
                | STORAGE_INFO
                | BLOCK_CACHE_INFO
                | GROUP_INFO
                | NETWORK_INFO
                | NETWORK_CONFIG
                | NETWORK_LEASE
                | LINK_INFO
                | LINK_SET
                | ADDRESS_CLEAR
                | ROUTE_INFO
                | ROUTE_CHANGE
                | ROUTE_LOOKUP
                | NEIGHBOR_CHANGE
                | ARP_INFO
                | PING
                | TRACE_PROBE
                | SOCKET
                | SOCKET_BIND
                | SOCKET_CONNECT
                | SOCKET_SEND
                | SOCKET_RECV
                | SOCKET_CLOSE
                | SOCKET_SHUTDOWN_WRITE
                | SOCKET_LISTEN
                | SOCKET_ACCEPT
                | SOCKET_LOCAL
                | SOCKET_DIAGNOSTICS
        )
    {
        return Err(PERMISSION);
    }
    match frame.rax {
        TASK_SCHEDULING => unsafe {
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            let task = &mut TASKS[current_task()];
            let previous = task.scheduling.class.value();
            match a {
                0 if b == 0 => Ok(previous as i64),
                1 => {
                    let class = crate::scheduler::Class::from_u64(b).ok_or(INVALID)?;
                    if class == crate::scheduler::Class::Interactive {
                        crate::access::admin()?;
                    }
                    task.scheduling.class = class;
                    Ok(previous as i64)
                }
                2 => {
                    let info = TaskSchedulingInfo {
                        tid: task.tid,
                        class: previous,
                        services: task.scheduling.runnable.count,
                        runnable_wait_us: task.scheduling.runnable.total_us,
                        runnable_wait_max_us: task.scheduling.runnable.max_us,
                        syscalls: task.scheduling.syscall.count,
                        syscall_latency_us: task.scheduling.syscall.total_us,
                        syscall_latency_max_us: task.scheduling.syscall.max_us,
                        head_of_line_us: task.scheduling.head_of_line(crate::clock::micros()),
                    };
                    write_value(b, &info)?;
                    Ok(0)
                }
                _ => Err(INVALID),
            }
        },
        SCHEDULER_INFO => unsafe {
            crate::access::admin()?;
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            if a >= crate::smp::count() as u64 {
                return Ok(0);
            }
            let mut info = SCHEDULING[a as usize];
            let gate = crate::smp::scheduling_info(a as usize);
            info.logical_id = gate.logical_id;
            info.sample_us = gate.sample_us;
            info.gate_acquisitions = gate.gate_acquisitions;
            info.gate_wait_us = gate.gate_wait_us;
            info.gate_wait_max_us = gate.gate_wait_max_us;
            info.gate_hold_us = gate.gate_hold_us;
            info.gate_hold_max_us = gate.gate_hold_max_us;
            write_value(b, &info)?;
            Ok(1)
        },
        THREAD_DETACH => {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            detach(a)
        }
        FD_DUP => {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            unsafe { descriptor::dup(&mut PROCESSES[current()].fds, a) }
        }
        FD_COUNT => {
            if a != 0 || b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            Ok(unsafe { descriptor::count(&PROCESSES[current()].fds) })
        }
        LOCAL_SHUTDOWN => {
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            unsafe {
                descriptor::local_shutdown(&PROCESSES[current()].fds, a, b)?;
            }
            Ok(0)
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
                    if unsafe { PROCESSES[current()].signals != 0 } {
                        return Err(INTERRUPTED);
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
            if unsafe { PROCESSES[current()].signals != 0 } {
                return Err(INTERRUPTED);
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
        PTY_OPEN => unsafe {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            PROCESSES[current()]
                .space
                .check_write(a, size_of::<PtyPair>())?;
            let owner = PROCESSES[current()].pid;
            let pair = descriptor::pty_open(&mut PROCESSES[current()].fds, owner)?;
            write_value(a, &pair)?;
            Ok(0)
        },
        PTY_SLAVE => unsafe {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            let owner = PROCESSES[current()].pid;
            descriptor::pty_slave(&mut PROCESSES[current()].fds, a, owner)
        },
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
        TTY_GET | TTY_SET | TTY_SIZE_GET | TTY_SIZE_SET | TTY_CONTROL => {
            if d != 0 {
                return Err(INVALID);
            }
            let fds = unsafe { PROCESSES[current()].fds };
            let endpoint = descriptor::pty_index(&fds, a);
            if frame.rax == TTY_GET || frame.rax == TTY_SET {
                if c != 0 {
                    return Err(INVALID);
                }
                if frame.rax == TTY_GET {
                    let termios = match endpoint {
                        Ok((index, _)) => crate::pty::get(index),
                        Err(_) if descriptor::console(&fds, a)? => {
                            if terminal_cooked() {
                                Termios::COOKED
                            } else {
                                Termios::RAW
                            }
                        }
                        Err(error) => return Err(error),
                    };
                    write_value(b, &termios)?;
                } else {
                    let termios = read_value::<Termios>(b)?;
                    match endpoint {
                        Ok((index, _)) => crate::pty::set(index, termios)?,
                        Err(_) if descriptor::console(&fds, a)? => {
                            if termios != Termios::RAW && termios != Termios::COOKED {
                                return Err(UNAVAILABLE);
                            }
                            terminal_mode_fd(u64::from(termios == Termios::COOKED), a)?;
                        }
                        Err(error) => return Err(error),
                    }
                }
                return Ok(0);
            }
            if endpoint.is_err() && descriptor::console(&fds, a)? {
                if graphical_console() {
                    return Err(UNAVAILABLE);
                }
                if c != 0 {
                    return Err(INVALID);
                }
                match frame.rax {
                    TTY_SIZE_GET => write_value(b, &crate::native_console::size()?)?,
                    TTY_SIZE_SET => return Err(UNAVAILABLE),
                    _ => return Err(UNAVAILABLE),
                }
                return Ok(0);
            }
            let (index, master) = endpoint?;
            match frame.rax {
                TTY_SIZE_GET => {
                    if c != 0 {
                        return Err(INVALID);
                    }
                    write_value(b, &crate::pty::size(index))?;
                }
                TTY_SIZE_SET => {
                    if c != 0 {
                        return Err(INVALID);
                    }
                    crate::pty::resize(index, read_value(b)?)?;
                }
                _ => {
                    let (session, foreground) = crate::pty::control(index);
                    let info = session_info(0)?;
                    match b {
                        0 => {
                            if c != 0 {
                                return Err(INVALID);
                            }
                            if master || info.pid != info.session || info.tty != 0 {
                                return Err(PERMISSION);
                            }
                            crate::pty::attach(index, info.session, info.group)?;
                            unsafe {
                                PROCESSES[current()].controlling_tty = crate::pty::token(index);
                            }
                        }
                        1 => {
                            if c != 0 {
                                return Err(INVALID);
                            }
                            return Ok(foreground as i64);
                        }
                        2 => {
                            if info.session != session
                                || info.tty != crate::pty::token(index)
                                || !unsafe {
                                    PROCESSES.iter().any(|p| {
                                        p.state != State::Free
                                            && p.session == session
                                            && p.process_group == c
                                    })
                                }
                            {
                                return Err(PERMISSION);
                            }
                            crate::pty::foreground(index, c);
                        }
                        _ => return Err(INVALID),
                    }
                }
            }
            Ok(0)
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
        PROCESS_SIGNAL => {
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            signal_send(a as i64, b)
        }
        SIGNAL_MASK => unsafe {
            if c != 0
                || d != 0
                || (a | b) & !SIGNAL_SUPPORTED != 0
                || (a | b) & (1 << SIGNAL_KILL) != 0
                || a & b != 0
            {
                return Err(INVALID);
            }
            PROCESSES[current()].signal_queue = a;
            PROCESSES[current()].signal_ignore = b;
            PROCESSES[current()].signals &= a;
            Ok(0)
        },
        SIGNAL_TAKE => unsafe {
            if a != 0 || b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            Ok(core::mem::take(&mut PROCESSES[current()].signals) as i64)
        },
        FD_POLL => {
            if d != 0 || b > MAX_FDS as u64 || (c as i64) < -1 {
                return Err(INVALID);
            }
            let len = b as usize;
            let mut records = [PollFd::default(); MAX_FDS];
            let mut bytes = [0; size_of::<PollFd>() * MAX_FDS];
            unsafe {
                PROCESSES[current()]
                    .space
                    .check_write(a, len * size_of::<PollFd>())?;
                PROCESSES[current()]
                    .space
                    .read(a, &mut bytes[..len * size_of::<PollFd>()])?;
                ptr::copy_nonoverlapping(
                    bytes.as_ptr(),
                    records.as_mut_ptr().cast(),
                    len * size_of::<PollFd>(),
                );
                let task_index = current_task();
                if PROCESSES[current()].signals != 0 {
                    TASKS[task_index].poll_active = false;
                    return Err(INTERRUPTED);
                }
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
                    && task
                        .poll_deadline
                        .is_some_and(|t| crate::clock::millis() >= t);
                if count != 0 || c == 0 || timeout {
                    task.poll_active = false;
                    let data = slice::from_raw_parts(
                        records.as_ptr().cast::<u8>(),
                        len * size_of::<PollFd>(),
                    );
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
        VM_LIMIT => {
            crate::access::admin()?;
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            unsafe { PROCESSES[current()].space.set_limit(a)? };
            Ok(0)
        }
        VM_GET_LIMIT => {
            if a != 0 || b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            Ok(unsafe { PROCESSES[current()].space.limit() } as i64)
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
            let index = crate::graphical_console::pty()?;
            let directory = cwd();
            fs::retain(directory);
            match spawn_configured(
                "sh",
                "sh",
                &argv,
                pid,
                None,
                true,
                Some(SpawnSettings {
                    environment: None,
                    cwd: directory,
                    index: Some(index),
                    new_session: true,
                    generic: false,
                }),
                crate::elf::Profile::LIGHT,
                false,
            )
            .await
            {
                Ok(child) => {
                    crate::graphical_console::started();
                    Ok(child as i64)
                }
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
                let count = crate::graphical_console::output(&mut bytes[..length])?;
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
        AUDIO_CAPTURE_OPEN | AUDIO_CAPTURE_READ | AUDIO_CAPTURE_CLOSE => {
            crate::access::admin()?;
            let pid = unsafe { PROCESSES[current()].pid };
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            match frame.rax {
                AUDIO_CAPTURE_OPEN => {
                    if b != 0 {
                        return Err(INVALID);
                    }
                    return crate::audio::capture_open(pid, a).map(|handle| handle as i64);
                }
                AUDIO_CAPTURE_READ => {
                    unsafe {
                        PROCESSES[current()]
                            .space
                            .check_write(b, size_of::<AudioPacket>())?;
                    }
                    let packet = crate::audio::capture_read(pid, a)?;
                    write_value(b, &packet)?;
                }
                _ => {
                    if b != 0 {
                        return Err(INVALID);
                    }
                    crate::audio::capture_close(pid, a)?;
                }
            }
            Ok(0)
        }
        AUDIO_OPEN | AUDIO_WRITE | AUDIO_STATUS | AUDIO_CONTROL | AUDIO_CLOSE => {
            crate::access::admin()?;
            let pid = unsafe { PROCESSES[current()].pid };
            if d != 0 {
                return Err(INVALID);
            }
            match frame.rax {
                AUDIO_OPEN => {
                    crate::audio::open(pid, a, b, c)?;
                    Ok(0)
                }
                AUDIO_WRITE => {
                    if c != 0 || b == 0 || b > AUDIO_MAX_SAMPLES as u64 || b & 1 != 0 {
                        return Err(INVALID);
                    }
                    crate::audio::check(pid)?;
                    let mut bytes = [0u8; AUDIO_MAX_SAMPLES * 2];
                    let bytes = &mut bytes[..b as usize * 2];
                    unsafe {
                        PROCESSES[current()].space.read(a, bytes)?;
                    }
                    crate::audio::write(pid, bytes).map(|count| count as i64)
                }
                AUDIO_STATUS => {
                    if b != 0 || c != 0 {
                        return Err(INVALID);
                    }
                    crate::audio::check(pid)?;
                    unsafe {
                        PROCESSES[current()]
                            .space
                            .check_write(a, size_of::<AudioStatus>())?;
                    }
                    let info = crate::audio::status(pid)?;
                    write_value(a, &info)?;
                    Ok(0)
                }
                AUDIO_CONTROL => {
                    if c != 0 {
                        return Err(INVALID);
                    }
                    if matches!(a, AUDIO_MASTER_SET | AUDIO_MASTER_GET) {
                        return crate::audio::master(pid, a, b);
                    }
                    crate::audio::control(pid, a, b)?;
                    Ok(0)
                }
                _ => {
                    if a != 0 || b != 0 || c != 0 {
                        return Err(INVALID);
                    }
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
                let terminal = match descriptor::pty_index(&PROCESSES[index].fds, 0) {
                    Ok((pty, false))
                        if crate::pty::token(pty) == PROCESSES[index].controlling_tty =>
                    {
                        Some(pty)
                    }
                    Ok(_) | Err(NOT_TTY | BAD_FD) => None,
                    Err(error) => return Err(error),
                };
                let mut fds = match terminal {
                    Some(pty) => descriptor::pty_initial(pty)?,
                    None => descriptor::initial()?,
                };
                if let Some(pty) = terminal {
                    if let Err(error) = crate::pty::jail_session(
                        pty,
                        PROCESSES[index].session,
                        PROCESSES[index].process_group,
                        pid,
                    ) {
                        descriptor::release(&mut fds);
                        return Err(error);
                    }
                }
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
                PROCESSES[index].controlling_tty = terminal.map_or(0, crate::pty::token);
                PROCESSES[index].signals = 0;
                PROCESSES[index].signal_queue = 0;
                PROCESSES[index].signal_ignore = 0;
                if CONSOLE_CONTROLLER == pid {
                    CONSOLE_EPOCH = CONSOLE_EPOCH
                        .checked_add(1)
                        .expect("Console epoch exhausted");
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
            if let Ok((index, false)) = descriptor::pty_index(&PROCESSES[current()].fds, 0) {
                let session = PROCESSES[current()].session;
                if caller != session
                    || PROCESSES[current()].controlling_tty != crate::pty::token(index)
                    || crate::pty::control(index).0 != session
                {
                    return Err(PERMISSION);
                }
                let pid = if a == 0 { caller } else { a };
                let target = PROCESSES
                    .iter()
                    .find(|p| {
                        p.pid == pid
                            && p.session == session
                            && (p.pid == caller || p.parent == caller)
                            && !matches!(p.state, State::Free | State::Zombie)
                            && p.pending_exit.is_none()
                    })
                    .ok_or(NO_PROCESS)?;
                crate::pty::console_select(index, target.process_group, pid);
                return Ok(0);
            }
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
            if descriptor::pty_index(&PROCESSES[current()].fds, 0).is_ok() {
                terminal_notifications();
                let bit = 1 << SIGNAL_INT;
                let cancelled = PROCESSES[current()].signals & bit != 0;
                PROCESSES[current()].signals &= !bit;
                return Ok(i64::from(cancelled));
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
            if !descriptor::terminal(&PROCESSES[current()].fds, 0)? {
                return Err(BAD_FD);
            }
            let mode =
                if descriptor::pty_index(&PROCESSES[current()].fds, 0).is_ok() || console_input() {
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
            if !descriptor::terminal(&fds, a)? {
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
        USB_CONTROLLER_INFO => {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            let info = crate::usb::info()?;
            write_value(a, &info)?;
            Ok(0)
        }
        USB_DEVICE_INFO => {
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            let index = usize::try_from(a).map_err(|_| INVALID)?;
            match crate::usb::device(index)? {
                Some(info) => {
                    write_value(b, &info)?;
                    Ok(1)
                }
                None => Ok(0),
            }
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
            if unsafe { PROCESSES[current()].signals != 0 } {
                return Err(INTERRUPTED);
            }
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
                if descriptor::terminal(&fds, 0)?
                    && terminal_cooked()
                    && (descriptor::pty_index(&fds, 0).is_ok() || console_input())
                {
                    terminal_mode(TERMINAL_RAW)?;
                }
                match descriptor::read(fds, 0, &mut byte).await? {
                    0 => Err(INVALID),
                    _ => Ok(byte[0] as i64),
                }
            }
        }
        FD_READ => {
            if unsafe { PROCESSES[current()].signals != 0 } {
                return Err(INTERRUPTED);
            }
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
            let mode = if c & OPEN_MODE != 0 {
                Some(d)
            } else if d == 0 {
                None
            } else {
                return Err(INVALID);
            };
            fs::open_flags(c, mode)?;
            let (path, _namespace) = read_path(a, b, &mut path_buffer).await?;
            let mut fds = unsafe { PROCESSES[current()].fds };
            let result = descriptor::open(&mut fds, path, c, mode).await;
            unsafe { PROCESSES[current()].fds = fds };
            result
        }
        FD_NULL => unsafe {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            descriptor::null(&mut PROCESSES[current()].fds, a)
        },
        FD_CHMOD => {
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            let fds = unsafe { PROCESSES[current()].fds };
            descriptor::chmod(fds, a, b).await?;
            Ok(0)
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
            Ok(i64::from(descriptor::terminal(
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
            begin_exit(a as u8 as i64);
            Ok(0)
        }
        GET_ARGV | GET_ENV | GET_ENV_EXT => unsafe {
            if b != 0 || c != 0 || d != 0 {
                return Err(INVALID);
            }
            if frame.rax == GET_ARGV {
                write_value(a, &PROCESSES[current()].argv)?;
            } else if frame.rax == GET_ENV {
                write_value(a, &PROCESSES[current()].environment.legacy()?)?;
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
            unsafe {
                let mut legacy = PROCESSES[current()].environment.legacy()?;
                legacy.set(name, value)?;
                PROCESSES[current()].environment = legacy.extended()?;
            }
            Ok(0)
        }
        ENV_UPDATE_EXT => {
            let mut name = [0; 32];
            let name = read_text(a, b, &mut name)?;
            let mut bytes = [0; 128];
            let value = if c == 0 {
                if d != 0 {
                    return Err(INVALID);
                }
                None
            } else {
                Some(read_text(c, d, &mut bytes)?)
            };
            unsafe {
                PROCESSES[current()].environment.set(name, value)?;
            }
            Ok(0)
        }
        WAIT_EXT => wait_extended(a, b, c, d),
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
            crate::rtl8139::report_harvest();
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
        LINK_INFO => {
            crate::rtl8139::mac()?;
            Ok(i64::from(net::link_up()))
        }
        LINK_SET | ADDRESS_CLEAR | ROUTE_CHANGE | NEIGHBOR_CHANGE => {
            if identity().uid != 0 {
                return Err(PERMISSION);
            }
            match frame.rax {
                LINK_SET => {
                    if a > 1 {
                        return Err(INVALID);
                    }
                    net::set_link(a == 1)?;
                }
                ADDRESS_CLEAR => crate::dhcp::clear_address()?,
                ROUTE_CHANGE => {
                    let entry = read_value::<RouteEntry>(b)?;
                    net::route_change(a, entry)?;
                }
                NEIGHBOR_CHANGE => {
                    let entry = read_value::<ArpEntry>(b)?;
                    net::neighbor_change(a, entry)?;
                }
                _ => unreachable!(),
            }
            Ok(0)
        }
        ROUTE_INFO => {
            if let Some(entry) = net::route_entry(a as usize)? {
                write_value(b, &entry)?;
                Ok(1)
            } else {
                Ok(0)
            }
        }
        ROUTE_LOOKUP => {
            let destination = u32::try_from(a).map_err(|_| INVALID)?.to_be_bytes();
            write_value(b, &net::route_lookup(destination)?)?;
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
        TRACE_PROBE => {
            let destination = u32::try_from(a).map_err(|_| INVALID)?.to_be_bytes();
            if b >> 24 != 0 {
                return Err(INVALID);
            }
            unsafe {
                PROCESSES[current()]
                    .space
                    .check_write(c, size_of::<TraceReply>())?;
            }
            let pid = unsafe { PROCESSES[current()].pid };
            let reply = net::trace(destination, b & 0xffff, pid, d, (b >> 16) as u8).await?;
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
        SOCKET_SHUTDOWN_WRITE => {
            if c != 0 || d != 0 {
                return Err(INVALID);
            }
            let pid = unsafe { PROCESSES[current()].pid };
            socket::shutdown_write(pid, a, b).await?;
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
            terminal_notifications();
            let now = crate::clock::millis();
            for index in 0..MAX_TASKS {
                if TASKS[index].state == State::Desktop
                    && !TASKS.iter().any(|task| {
                        task.owner == TASKS[index].owner
                            && task.job_started
                            && task.job_domain == crate::job_policy::Domain::Exclusive
                    })
                {
                    match desktop_ready(index) {
                        Ok(0) => {}
                        result => {
                            TASKS[index].desktop_wait = None;
                            TASKS[index].state = State::Ready;
                            TASKS[index].frame.rax =
                                result.map_or_else(|error| error as u64, |flags| flags);
                        }
                    }
                }
            }
            for task in TASKS.iter_mut() {
                if task.state == State::Waiting
                    && task.wait_extended
                    && PROCESSES[task.owner].signals != 0
                {
                    task.frame.rax = WAIT_EXT;
                    task.state = State::Ready;
                }
                if task.state == State::Polling
                    && (PROCESSES[task.owner].signals != 0
                        || task.poll_deadline.is_some_and(|end| now >= end)
                        || task.poll_fds[..task.poll_count]
                            .iter()
                            .any(|p| poll_requested_events(task.owner, p.fd, p.events) != 0))
                {
                    task.state = State::Ready;
                }
                if task.state == State::Blocked
                    && (PROCESSES[task.owner].signals != 0
                        || (task.io_write || input_selected_for(task.owner, task.io_fd))
                            && if let (Some(byte), Ok((index, master))) = (
                                task.io_byte.filter(|_| task.io_write),
                                descriptor::pty_index(&PROCESSES[task.owner].fds, task.io_fd),
                            ) {
                                crate::pty::write_ready(index, master, byte)
                            } else {
                                descriptor::ready(
                                    &PROCESSES[task.owner].fds,
                                    task.io_fd,
                                    task.io_write,
                                    PROCESSES[task.owner].graphical_console != 0,
                                )
                            })
                {
                    task.state = State::Ready;
                }
                if matches!(task.state, State::Sleeping | State::Futex)
                    && task.deadline != 0
                    && now >= task.deadline
                {
                    if task.state == State::Futex {
                        task.frame.rax = if PROCESSES[task.owner].abi == Abi::Linux {
                            linux::errno(TIMED_OUT) as u64
                        } else {
                            TIMED_OUT as u64
                        };
                    }
                    task.state = State::Ready;
                    task.deadline = 0;
                }
            }
            net::poll();
            let cursor = CURSORS[cpu];
            let mut candidates = [None; MAX_TASKS];
            let service_us = crate::clock::micros();
            let jobs = job_snapshot();
            let mut classes =
                core::array::from_fn::<_, MAX_TASKS, _>(|index| TASKS[index].scheduling.class);
            let blockers = core::array::from_fn::<_, MAX_TASKS, _>(|waiter| {
                let mut mask = 0u32;
                for holder in 0..MAX_TASKS {
                    if holder != waiter
                        && (TASKS[holder].job_started
                            && TASKS[waiter].waiting_job == TASKS[holder].tid
                            || matches!((jobs[holder], jobs[waiter]), (Some(a), Some(b)) if crate::job_policy::waits_for(b, a)))
                    {
                        mask |= 1 << holder;
                    }
                }
                mask
            });
            crate::scheduler::Class::donate(&mut classes, &blockers);
            for index in 0..MAX_TASKS {
                let owner = TASKS[index].owner;
                let kernel = TASKS[index].state == State::Kernel;
                let head_of_line = kernel && !crate::job_policy::admitted(index, &jobs);
                let ready = !head_of_line
                    && (TASKS[index].state == State::Ready
                        && PROCESSES[owner].pending_exit.is_none()
                        || kernel && (now >= TASKS[index].poll_at || crate::jobs::changed(index)))
                    && (PROCESSES[owner].pending_exit.is_some()
                        || groups::ready(PROCESSES[owner].space.group, service_us));
                TASKS[index]
                    .scheduling
                    .eligible(service_us, ready, head_of_line);
                if ready {
                    candidates[index] = Some(crate::scheduler::Candidate {
                        class: classes[index],
                        since: TASKS[index]
                            .scheduling
                            .ready_since
                            .expect("eligible task timestamp"),
                    });
                }
            }
            if let Some(index) = POLICIES[cpu].choose(&candidates, cursor, service_us) {
                let elapsed = TASKS[index].scheduling.served(service_us);
                let metrics = &mut SCHEDULING[cpu];
                metrics.services = metrics.services.saturating_add(1);
                metrics.runnable_wait_us = metrics.runnable_wait_us.saturating_add(elapsed);
                metrics.runnable_wait_max_us = metrics.runnable_wait_max_us.max(elapsed);
                if candidates[index].expect("selected candidate").class
                    == crate::scheduler::Class::Interactive
                {
                    metrics.interactive_services = metrics.interactive_services.saturating_add(1);
                    metrics.interactive_wait_us =
                        metrics.interactive_wait_us.saturating_add(elapsed);
                    metrics.interactive_wait_max_us = metrics.interactive_wait_max_us.max(elapsed);
                }
                CURSORS[cpu] = index;
                if TASKS[index].state == State::Kernel {
                    if now < TASKS[index].poll_at {
                        crate::irq::early();
                    }
                    poll_job(index);
                    reap();
                }
                if TASKS[index].state == State::Ready
                    && PROCESSES[TASKS[index].owner].pending_exit.is_none()
                {
                    break index;
                }
                continue;
            }
            // No subsystem references or active user CR3 survive gate release.
            let delay = TASKS
                .iter()
                .enumerate()
                .filter(|(index, task)| {
                    task.state == State::Kernel && crate::job_policy::admitted(*index, &jobs)
                })
                .map(|(_, task)| task.poll_at.saturating_sub(crate::clock::millis()).max(1))
                .min()
                .unwrap_or(10);
            let delay = TASKS
                .iter()
                .filter_map(|task| task.desktop_wait)
                .map(|request| {
                    request
                        .deadline_ms
                        .saturating_sub(crate::clock::millis())
                        .clamp(1, 10)
                })
                .min()
                .unwrap_or(10)
                .min(delay);
            crate::smp::idle(delay);
            reap();
        };
        assert!(!CURRENT_TASKS.contains(&next), "double task dispatch");
        CURRENT_TASKS[cpu] = next;
        CURRENTS[cpu] = TASKS[next].owner;
        CURSORS[cpu] = next;
        TASKS[next].state = State::Running;
        TASKS[next].scheduling.completed(crate::clock::micros());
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
    let linux_abi = PROCESSES[current()].abi == Abi::Linux;
    let is_darwin = PROCESSES[current()].abi == Abi::Darwin;
    let io_frame = if linux_abi {
        linux::io_frame(TASKS[index].frame)
    } else if is_darwin {
        darwin::native_frame(TASKS[index].frame)
    } else {
        TASKS[index].frame
    };
    if matches!(
        io_frame.rax,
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
        assert!(
            crate::job_policy::admitted(index, &job_snapshot()),
            "conflicting syscall admission"
        );
        TASKS[index].job_started = true;
        install_job(index, linux_abi, is_darwin);
    }
    if let core::task::Poll::Ready(result) = crate::jobs::poll(index) {
        TASKS[index].job_started = false;
        TASKS[index].waiting_job = 0;
        let result = result.unwrap_or_else(|error| if is_darwin { -error } else { error });
        let would_block = result == if is_darwin { -35 } else { WOULD_BLOCK };
        let frame = io_frame;
        if !would_block
            || !matches!(
                frame.rax,
                WRITE | FD_WRITE | FD_READ | LOCAL_SEND | LOCAL_RECV | LOCAL_ACCEPT
            )
        {
            if let Some(start) = TASKS[index].io_start.take() {
                let elapsed = crate::clock::micros().saturating_sub(start);
                let metrics = &mut PROCESSES[current()].metrics;
                metrics.io_completed += 1;
                metrics.io_latency_us += elapsed;
                metrics.io_max_us = metrics.io_max_us.max(elapsed);
            }
        }
        if would_block && frame.rax == FD_POLL {
            TASKS[index].state = State::Polling;
            TASKS[index].frame.rip -= 2;
        } else if would_block
            && matches!(
                frame.rax,
                WRITE | FD_WRITE | FD_READ | LOCAL_SEND | LOCAL_RECV | LOCAL_ACCEPT
            )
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
            if frame.vector == 129 && PROCESSES[current()].abi == Abi::Darwin {
                darwin::result(&mut TASKS[index].frame, result);
            } else if linux_abi {
                TASKS[index].frame.rax = linux::errno(result) as u64;
            } else {
                TASKS[index].frame.rax = result as u64;
            }
            if TASKS[index].state == State::Kernel {
                TASKS[index].state = State::Ready;
            }
        }
        if PROCESSES[current()].pending_exit.is_some() {
            TASKS[index].state = State::Stopping;
            if !active_jobs(current()) {
                let code = PROCESSES[current()]
                    .pending_exit
                    .take()
                    .expect("retirement status");
                finish(code);
            }
        }
    } else {
        assert_ne!(
            TASKS[index].job_domain,
            crate::job_policy::Domain::Leaf,
            "leaf syscall suspended"
        );
        if TASKS[index].io_start.is_some() {
            TASKS[index].io_pending = Some(crate::clock::micros());
        }
        TASKS[index].poll_at = crate::clock::millis() + crate::jobs::retry_ms();
    }
    charge_cpu(cpu, crate::clock::micros());
    CURRENT_TASKS[cpu] = NO_TASK_INDEX;
    CURRENTS[cpu] = MAX_PROCESSES;
}

// Release future-construction scratch before polling the installed job.
#[inline(never)]
unsafe fn install_job(index: usize, linux_abi: bool, is_darwin: bool) {
    let frame = TASKS[index].frame;
    if linux_abi {
        crate::jobs::install(index, linux::syscall(frame));
    } else if is_darwin {
        darwin::install(index, frame);
    } else if matches!(frame.rax, DISPLAY_BLOCK | GPU_UPLOAD_BLOCK) {
        crate::jobs::install(index, async move { block_syscall(frame) });
    } else if frame.rax == DESKTOP_WAIT {
        crate::jobs::install(index, async move { desktop_wait(frame) });
    } else if frame.rax == RUNTIME_PROCESS_INFO && frame.rdx != 0 {
        crate::jobs::install(index, observation_syscall(frame));
    } else if matches!(frame.rax, SPAWN | SPAWN_IO) {
        crate::jobs::install(index, spawn_command(frame));
    } else if matches!(
        frame.rax,
        SPAWN_GENERIC
            | EXECUTABLE_INFO
            | SPAWN_PTY
            | SPAWN_PTY_EXT
            | SPAWN_VECTOR
            | SPAWN_PROFILE_VECTOR
            | LINUX_SPAWN
    ) {
        crate::jobs::install(index, process_syscall(frame));
    } else {
        crate::jobs::install(index, syscall(frame));
    }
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

fn linux_trap(frame: &Frame) {
    if matches!(frame.rax, 60 | 231) {
        begin_exit(frame.rdi as u8 as i64);
        return;
    }
    unsafe {
        TASKS[current_task()].state = State::Kernel;
        TASKS[current_task()].poll_at = 0;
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
        if PROCESSES[current()].abi == Abi::Linux {
            TASKS[current_task()].fs_base = arch::read_fs_base();
        }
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
    let abi = unsafe { PROCESSES[current()].abi };
    if matches!(frame.vector, 128 | 129) {
        unsafe {
            TASKS[current_task()]
                .scheduling
                .syscall_since
                .get_or_insert(crate::smp::entry_us(crate::smp::cpu()));
            let task = &mut TASKS[current_task()];
            task.job_domain = if frame.vector == 128 && abi == Abi::Minik {
                native_job_domain(frame.rax, frame.rdi)
            } else {
                crate::job_policy::Domain::Exclusive
            };
            task.job_order = NEXT_JOB_ORDER;
            NEXT_JOB_ORDER = NEXT_JOB_ORDER
                .checked_add(1)
                .expect("syscall order exhausted");
        }
    }
    if frame.vector == 129 && abi == Abi::Darwin {
        if frame.rax == crate::macho::EXIT {
            begin_exit(frame.rdi as u8 as i64);
        } else {
            unsafe {
                TASKS[current_task()].state = State::Kernel;
                TASKS[current_task()].poll_at = 0;
            }
        }
    } else if frame.vector == 128 && abi == Abi::Darwin {
        unsafe {
            TASKS[current_task()].frame.rax = 78;
            TASKS[current_task()].frame.rflags |= 1;
        }
    } else if frame.vector == 129 && abi == Abi::Linux {
        linux_trap(frame);
    } else if frame.vector == 128 && abi == Abi::Linux {
        unsafe { TASKS[current_task()].frame.rax = crate::linux::ENOSYS as u64 };
    } else if frame.vector == 129 {
        unsafe { TASKS[current_task()].frame.rax = INVALID as u64 };
    } else if frame.vector == 128 && frame.rax == EXIT {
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
        begin_process_exit(
            current(),
            WaitStatus {
                status: 128 + frame.vector,
                kind: WAIT_FAULTED,
                detail: frame.vector,
            },
        );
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
