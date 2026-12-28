// Appended to the pinned std Command/CommandArgs implementation by prepare.py.
use crate::os::fd::{AsRawFd, FromRawFd};
use crate::sys::pal::{checked, syscall};

#[derive(PartialEq, Eq, Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExitStatus {
    status: u64,
    kind: u64,
    detail: u64,
}
const _: () = assert!(core::mem::size_of::<ExitStatus>() == 24);

impl ExitStatus {
    pub fn exit_ok(&self) -> Result<(), ExitStatusError> {
        if self.kind == 0 && self.status == 0 {
            Ok(())
        } else {
            Err(ExitStatusError(*self))
        }
    }
    pub fn code(&self) -> Option<i32> {
        (self.kind == 0).then_some(self.status as i32)
    }
    pub fn exit_code(self) -> Option<ExitCode> {
        self.code().map(|n| ExitCode(n as u8))
    }
    pub fn native_signal(&self) -> Option<i32> {
        (self.kind == 1).then_some(self.detail as i32)
    }
}
impl fmt::Display for ExitStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            0 => write!(f, "exit status: {}", self.status),
            1 => write!(f, "Minik terminating signal: {}", self.detail),
            2 => write!(
                f,
                "Minik x86 exception: {} (status {})",
                self.detail, self.status
            ),
            _ => f.write_str("invalid Minik termination record"),
        }
    }
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub struct ExitStatusError(ExitStatus);
impl From<ExitStatusError> for ExitStatus {
    fn from(error: ExitStatusError) -> Self {
        error.0
    }
}
impl ExitStatusError {
    pub fn code(self) -> Option<NonZero<i32>> {
        self.0.code().and_then(NonZero::new)
    }
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub struct ExitCode(u8);
impl ExitCode {
    pub const SUCCESS: Self = Self(0);
    pub const FAILURE: Self = Self(1);
    pub fn as_i32(&self) -> i32 {
        self.0 as i32
    }
}
impl From<u8> for ExitCode {
    fn from(code: u8) -> Self {
        Self(code)
    }
}

pub struct Process {
    pid: u32,
    status: Option<ExitStatus>,
}
impl Process {
    pub fn id(&self) -> u32 {
        self.pid
    }
    pub fn kill(&mut self) -> io::Result<()> {
        if self.status.is_some() {
            return Ok(());
        }
        match checked(unsafe { syscall(283, self.pid as u64, 9, 0, 0) }) {
            Err(e) if e.raw_os_error() == Some(-9) => self.wait().map(|_| ()),
            result => result.map(|_| ()),
        }
    }
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        if let Some(status) = self.status {
            return Ok(status);
        }
        let status = wait_native(self.pid as u64)?;
        self.status = Some(status);
        Ok(status)
    }
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if let Some(status) = self.status {
            return Ok(Some(status));
        }
        #[repr(C)]
        struct ProcessInfo {
            pid: u64,
            parent: u64,
            state: u64,
            name: [u8; 32],
        }
        const _: () = assert!(core::mem::size_of::<ProcessInfo>() == 56);
        for index in 0.. {
            let mut info = ProcessInfo {
                pid: 0,
                parent: 0,
                state: 0,
                name: [0; 32],
            };
            match checked(unsafe { syscall(16, index, (&raw mut info) as u64, 0, 0) })? {
                0 => return Err(io::Error::from_raw_os_error(-9)),
                1 => {}
                _ => return Err(io::Error::from(io::ErrorKind::InvalidData)),
            }
            if info.pid == u64::from(self.pid) {
                let parent = checked(unsafe { syscall(234, 0, 0, 0, 0) })? as u64;
                if info.parent != parent || !(1..=4).contains(&info.state) {
                    return Err(io::Error::from(io::ErrorKind::InvalidData));
                }
                // WAIT_EXT is blocking; a zombie cannot become live again before our owned wait.
                return if info.state == 4 {
                    self.wait().map(Some)
                } else {
                    Ok(None)
                };
            }
        }
        unreachable!()
    }
}

fn wait_native(pid: u64) -> io::Result<ExitStatus> {
    let mut status = ExitStatus::default();
    checked(unsafe { syscall(300, pid, (&raw mut status) as u64, 0, 0) })?;
    let valid = match status.kind {
        0 => status.status <= 255 && status.detail == 0,
        1 => (1..=28).contains(&status.detail) && status.status == 128 + status.detail,
        2 => status.detail <= 31 && status.status == 128 + status.detail,
        _ => false,
    };
    if !valid {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid Minik WAIT_EXT record",
        ));
    }
    Ok(status)
}

fn terminate_native(pid: u64) -> io::Result<ExitStatus> {
    match checked(unsafe { syscall(283, pid, 9, 0, 0) }) {
        Err(e) if e.raw_os_error() == Some(-9) => {}
        result => {
            result?;
        }
    }
    loop {
        match wait_native(pid) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

fn argument(value: &OsStr) -> io::Result<&str> {
    let text = value.to_str().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "Minik command requires UTF-8")
    })?;
    if text.as_bytes().contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "NUL in Minik command",
        ));
    }
    Ok(text)
}

fn spawn_native(
    cmd: &mut Command,
    default: Stdio,
    needs_stdin: bool,
) -> io::Result<(Process, StdioPipes)> {
    let program = argument(&cmd.program)?;
    if program.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty Minik program",
        ));
    }
    let cwd = cmd.cwd.as_deref().map(argument).transpose()?;
    #[repr(C)]
    struct Environment {
        count: u64,
        used: u64,
        bytes: [u8; 3072],
    }
    const _: () = assert!(core::mem::size_of::<Environment>() == 3088);
    let environment = if let Some(values) = cmd.env.capture_if_changed() {
        let mut record = Environment {
            count: 0,
            used: 0,
            bytes: [0; 3072],
        };
        for (name, value) in &values {
            let (name, value) = (argument(name)?, argument(value)?);
            if name.is_empty()
                || name.len() > 32
                || !name.bytes().enumerate().all(|(index, byte)| {
                    byte == b'_'
                        || byte.is_ascii_alphabetic()
                        || (index != 0 && byte.is_ascii_digit())
                })
                || value.len() > 128
                || record.count == 16
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Minik environment exceeds identifier32/value128/count16 bounds",
                ));
            }
            let start = record.used as usize;
            let end = start + name.len() + value.len() + 2;
            if end > record.bytes.len() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Minik environment payload overflow",
                ));
            }
            record.bytes[start..start + name.len()].copy_from_slice(name.as_bytes());
            record.bytes[start + name.len()] = b'=';
            record.bytes[start + name.len() + 1..end - 1].copy_from_slice(value.as_bytes());
            record.count += 1;
            record.used = end as u64;
        }
        Some(record)
    } else {
        None
    };
    #[repr(C)]
    struct Arguments {
        count: u64,
        used: u64,
        bytes: [u8; 512],
    }
    const _: () = assert!(core::mem::size_of::<Arguments>() == 528);
    let mut argv = Arguments {
        count: 0,
        used: 0,
        bytes: [0; 512],
    };
    let mut command = String::new();
    for arg in &cmd.args {
        let text = argument(arg)?;
        let start = argv.used as usize;
        let end = start
            .checked_add(text.len() + 1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Minik argv overflow"))?;
        if argv.count == 128 || end > argv.bytes.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Minik argv exceeds 128/512 bounds",
            ));
        }
        argv.bytes[start..end - 1].copy_from_slice(text.as_bytes());
        argv.count += 1;
        argv.used = end as u64;
        if !command.is_empty() {
            command.push(' ');
        }
        if !text.is_empty()
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_./-:=+,".contains(&byte))
        {
            command.push_str(text);
        } else {
            command.push('\'');
            command.push_str(&text.replace('\'', "'\\''"));
            command.push('\'');
        }
    }
    if command.len() > 256 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Minik legacy command exceeds 256 bytes",
        ));
    }
    let eof = Stdio::Null;
    let choices = [
        cmd.stdin
            .as_ref()
            .unwrap_or(if !needs_stdin { &eof } else { &default }),
        cmd.stdout.as_ref().unwrap_or(&default),
        cmd.stderr.as_ref().unwrap_or(&default),
    ];
    let mut child_ends = Vec::new();
    let mut parents = [None, None, None];
    let mut fds = [0u64, 1, 2];
    for (index, choice) in choices.into_iter().enumerate() {
        match choice {
            Stdio::Inherit => {}
            Stdio::ParentStdout => fds[index] = 1,
            Stdio::ParentStderr => fds[index] = 2,
            Stdio::InheritFile(file) => fds[index] = file.as_raw_fd() as u64,
            Stdio::MakePipe => {
                let (read, write) = crate::sys::pipe::pipe()?;
                let (child, parent) = if index == 0 {
                    (read, write)
                } else {
                    (write, read)
                };
                fds[index] = child.as_raw_fd() as u64;
                child_ends.push(child);
                parents[index] = Some(parent);
            }
            Stdio::Null => {
                let flags = if index == 0 { 1 } else { 2 };
                let fd = checked(unsafe { syscall(307, flags, 0, 0, 0) })?;
                let null = unsafe { crate::sys::fd::FileDesc::from_raw_fd(fd as i32) };
                fds[index] = null.as_raw_fd() as u64;
                child_ends.push(null);
            }
        }
    }
    #[repr(C)]
    struct Spawn {
        program: u64,
        program_len: u64,
        command: u64,
        command_len: u64,
        argv: u64,
        environment: u64,
        cwd: u64,
        cwd_len: u64,
        stdio: u64,
        flags: u64,
    }
    const _: () = assert!(core::mem::size_of::<Spawn>() == 80);
    let request = Spawn {
        program: program.as_ptr() as u64,
        program_len: program.len() as u64,
        command: command.as_ptr() as u64,
        command_len: command.len() as u64,
        argv: (&raw const argv) as u64,
        environment: environment
            .as_ref()
            .map_or(0, |record| record as *const Environment as u64),
        cwd: cwd.map_or(0, |text| text.as_ptr() as u64),
        cwd_len: cwd.map_or(0, |text| text.len() as u64),
        stdio: fds.as_ptr() as u64,
        flags: cmd.session_flags,
    };
    let raw_pid = checked(unsafe { syscall(302, (&raw const request) as u64, 0, 0, 0) })? as u64;
    let pid = match u32::try_from(raw_pid) {
        Ok(pid) => pid,
        Err(_) => {
            terminate_native(raw_pid)?;
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Minik child ID exceeds std u32",
            ));
        }
    };
    let [stdin, stdout, stderr] = parents;
    Ok((
        Process { pid, status: None },
        StdioPipes {
            stdin,
            stdout,
            stderr,
        },
    ))
}

fn output_native(cmd: &mut Command) -> io::Result<(ExitStatus, Vec<u8>, Vec<u8>)> {
    let (mut child, pipes) = cmd.spawn(Stdio::MakePipe, false)?;
    drop(pipes.stdin);
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let captured = match (pipes.stdout, pipes.stderr) {
        (Some(out), Some(err)) => read_output(out, &mut stdout, err, &mut stderr),
        (Some(out), None) => out.read_to_end(&mut stdout).map(|_| ()),
        (None, Some(err)) => err.read_to_end(&mut stderr).map(|_| ()),
        (None, None) => Ok(()),
    };
    if let Err(error) = captured {
        if let Err(cleanup) = terminate_native(child.pid as u64) {
            return Err(io::Error::new(
                error.kind(),
                format!("Minik output capture failed: {error}; child cleanup failed: {cleanup}"),
            ));
        }
        return Err(error);
    }
    let status = loop {
        match child.wait() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => break result?,
        }
    };
    Ok((status, stdout, stderr))
}

fn read_output_native(
    out: ChildPipe,
    stdout: &mut Vec<u8>,
    err: ChildPipe,
    stderr: &mut Vec<u8>,
) -> io::Result<()> {
    #[repr(C)]
    struct Poll {
        fd: i64,
        events: u64,
        revents: u64,
    }
    let mut pipes = [Some(out), Some(err)];
    while pipes.iter().any(Option::is_some) {
        let mut polls = Vec::new();
        let mut indices = Vec::new();
        for (index, pipe) in pipes.iter().enumerate() {
            if let Some(pipe) = pipe {
                polls.push(Poll {
                    fd: pipe.as_raw_fd() as i64,
                    events: 1,
                    revents: 0,
                });
                indices.push(index);
            }
        }
        match checked(unsafe {
            syscall(
                281,
                polls.as_mut_ptr() as u64,
                polls.len() as u64,
                u64::MAX,
                0,
            )
        }) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => {
                result?;
            }
        }
        for (poll, index) in polls.iter().zip(indices) {
            if poll.revents == 0 {
                continue;
            }
            if poll.revents & 16 != 0 {
                return Err(io::Error::from_raw_os_error(-24));
            }
            let mut bytes = [0; 1024];
            match pipes[index].as_ref().expect("live pipe").read(&mut bytes) {
                Ok(0) => {
                    pipes[index] = None;
                }
                Ok(n) => {
                    if index == 0 {
                        stdout.extend_from_slice(&bytes[..n]);
                    } else {
                        stderr.extend_from_slice(&bytes[..n]);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(())
}
