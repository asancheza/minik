use minik_abi::*;

const CAPACITY: usize = 4096;
const LINE: usize = 1024;
pub const MAX_PTYS: usize = 8;

struct Ring {
    bytes: [u8; CAPACITY],
    start: usize,
    len: usize,
}
impl Ring {
    const EMPTY: Self = Self {
        bytes: [0; CAPACITY],
        start: 0,
        len: 0,
    };
    fn free(&self) -> usize {
        CAPACITY - self.len
    }
    fn push(&mut self, byte: u8) {
        assert!(self.len < CAPACITY);
        self.bytes[(self.start + self.len) % CAPACITY] = byte;
        self.len += 1;
    }
    fn read(&mut self, out: &mut [u8]) -> usize {
        let len = out.len().min(self.len);
        for b in &mut out[..len] {
            *b = self.bytes[self.start];
            self.start = (self.start + 1) % CAPACITY;
        }
        self.len -= len;
        len
    }
}

struct Pty {
    token: u64,
    owner: u64,
    identity: Identity,
    masters: usize,
    slaves: usize,
    hangup: bool,
    input: Ring,
    output: Ring,
    line: [u8; LINE],
    line_len: usize,
    records: [usize; 16],
    record_start: usize,
    record_len: usize,
    termios: Termios,
    size: WinSize,
    session: u64,
    foreground: u64,
    console_selected: u64,
    signals: u64,
    session_hup: bool,
}

impl Pty {
    const EMPTY: Self = Self {
        token: 0,
        owner: 0,
        identity: crate::access::ROOT,
        masters: 0,
        slaves: 0,
        hangup: false,
        input: Ring::EMPTY,
        output: Ring::EMPTY,
        line: [0; LINE],
        line_len: 0,
        records: [0; 16],
        record_start: 0,
        record_len: 0,
        termios: Termios::COOKED,
        size: WinSize {
            rows: 24,
            cols: 80,
            xpixel: 0,
            ypixel: 0,
        },
        session: 0,
        foreground: 0,
        console_selected: 0,
        signals: 0,
        session_hup: false,
    };
    fn full_line(&self, byte: u8) -> bool {
        self.termios.flags & TTY_CANON != 0
            && self.line_len == LINE - 1
            && !matches!(byte, 8 | 127 | 21 | 4 | b'\n')
            && !(byte == b'\r' && self.termios.flags & TTY_ICRNL != 0)
            && !(matches!(byte, 3 | 28) && self.termios.flags & TTY_ISIG != 0)
    }
    fn input_space(&self, byte: u8) -> bool {
        if self.termios.flags & TTY_ISIG != 0 && matches!(byte, 3 | 28) {
            return true;
        }
        if self.termios.flags & TTY_CANON == 0 {
            return self.input.free() != 0;
        }
        if matches!(byte, b'\n' | 4) || byte == b'\r' && self.termios.flags & TTY_ICRNL != 0 {
            self.record_len < self.records.len()
                && self.input.free() >= self.line_len + usize::from(byte != 4)
        } else {
            // A full editing line still permits erase, EOF and signal bytes.
            self.line_len < LINE - 1 || matches!(byte, 8 | 127 | 21)
        }
    }
    fn output_byte(&mut self, byte: u8) {
        if byte == b'\n' && self.termios.flags & (TTY_OPOST | TTY_ONLCR) == 48 {
            self.output.push(b'\r');
        }
        self.output.push(byte);
    }
    fn feed(&mut self, mut byte: u8) {
        let flags = self.termios.flags;
        if flags & TTY_ICRNL != 0 && byte == b'\r' {
            byte = b'\n';
        }
        if flags & TTY_ISIG != 0 && matches!(byte, 3 | 28) {
            self.signals |= 1 << if byte == 3 { SIGNAL_INT } else { SIGNAL_QUIT };
            self.line_len = 0;
            self.input = Ring::EMPTY;
            self.record_len = 0;
            if flags & TTY_ECHO != 0 {
                for b in if byte == 3 { b"^C" } else { b"^\\" } {
                    self.output.push(*b);
                }
                self.output_byte(b'\n');
            }
            return;
        }
        if flags & TTY_CANON == 0 {
            self.input.push(byte);
            if flags & TTY_ECHO != 0 {
                self.output_byte(byte);
            }
            return;
        }
        match byte {
            8 | 127 => {
                if self.line_len != 0 {
                    self.line_len -= 1;
                    if flags & TTY_ECHO != 0 {
                        for b in b"\x08 \x08" {
                            self.output.push(*b);
                        }
                    }
                }
            }
            21 => {
                self.line_len = 0;
                if flags & TTY_ECHO != 0 {
                    for b in b"^U" {
                        self.output.push(*b);
                    }
                    self.output_byte(b'\n');
                }
            }
            4 | b'\n' => {
                if byte == b'\n' {
                    self.line[self.line_len] = byte;
                    self.line_len += 1;
                }
                for b in &self.line[..self.line_len] {
                    self.input.push(*b);
                }
                self.records[(self.record_start + self.record_len) % 16] = self.line_len;
                self.record_len += 1;
                self.line_len = 0;
                if byte == b'\n' && flags & TTY_ECHO != 0 {
                    self.output_byte(b'\n');
                }
            }
            _ => {
                self.line[self.line_len] = byte;
                self.line_len += 1;
                if flags & TTY_ECHO != 0 {
                    self.output.push(byte);
                }
            }
        }
    }
}

static mut PTYS: [Pty; MAX_PTYS] = [const { Pty::EMPTY }; MAX_PTYS];
static mut NEXT: u64 = 1;

pub fn allocate(owner: u64) -> Result<(usize, u64), i64> {
    unsafe {
        let index = PTYS.iter().position(|p| p.token == 0).ok_or(NO_FDS)?;
        if NEXT == u64::MAX {
            return Err(NO_FDS);
        }
        let token = NEXT;
        NEXT += 1;
        PTYS[index] = Pty {
            token,
            owner,
            identity: crate::process::identity(),
            masters: 1,
            slaves: 1,
            ..Pty::EMPTY
        };
        Ok((index, token))
    }
}
pub fn identity(index: usize) -> Result<Identity, i64> {
    unsafe {
        Ok(PTYS
            .get(index)
            .filter(|pty| pty.token != 0)
            .ok_or(BAD_FD)?
            .identity)
    }
}
pub fn reopen(token: u64, owner: u64) -> Result<usize, i64> {
    unsafe {
        let index = PTYS
            .iter()
            .position(|p| p.token == token && token != 0)
            .ok_or(NOT_FOUND)?;
        let p = &mut PTYS[index];
        if p.owner != owner {
            return Err(PERMISSION);
        }
        retain_slave(index)?;
        Ok(index)
    }
}
pub fn retain_slave(index: usize) -> Result<(), i64> {
    unsafe {
        let p = &mut PTYS[index];
        if p.hangup {
            return Err(TTY_HANGUP);
        }
        p.slaves = p.slaves.checked_add(1).ok_or(NO_FDS)?;
    }
    Ok(())
}

pub fn jail_session(index: usize, session: u64, group: u64, next: u64) -> Result<(), i64> {
    unsafe {
        let p = &mut PTYS[index];
        if p.hangup {
            return Err(TTY_HANGUP);
        }
        if session == 0 || p.session != session || p.foreground != group || next == 0 {
            return Err(PERMISSION);
        }
        p.session = next;
        p.foreground = next;
        p.console_selected = 0;
        p.input = Ring::EMPTY;
        p.line_len = 0;
        p.record_start = 0;
        p.record_len = 0;
        p.signals = 0;
    }
    Ok(())
}
pub fn token(index: usize) -> u64 {
    unsafe { PTYS[index].token }
}
pub fn close(index: usize, master: bool) {
    unsafe {
        let p = &mut PTYS[index];
        if master {
            p.masters -= 1;
        } else {
            p.slaves -= 1;
        }
        if (master && p.masters == 0) || (!master && p.slaves == 0) {
            p.hangup = true;
            if master {
                p.session_hup = true;
            }
        }
    }
}
pub fn get(index: usize) -> Termios {
    unsafe { PTYS[index].termios }
}
pub fn set(index: usize, termios: Termios) -> Result<(), i64> {
    if termios.flags & !63 != 0 || termios.min > 1 || termios.time != 0 {
        return Err(UNAVAILABLE);
    }
    unsafe {
        let p = &mut PTYS[index];
        if p.hangup {
            return Err(TTY_HANGUP);
        }
        if (termios.flags ^ p.termios.flags) & TTY_CANON != 0
            && (p.input.len != 0 || p.line_len != 0 || p.record_len != 0)
        {
            return Err(BUSY);
        }
        p.termios = termios;
    }
    Ok(())
}
pub fn size(index: usize) -> WinSize {
    unsafe { PTYS[index].size }
}
pub fn resize(index: usize, size: WinSize) -> Result<(), i64> {
    if size.rows == 0 || size.cols == 0 {
        return Err(INVALID);
    }
    unsafe {
        let p = &mut PTYS[index];
        if p.hangup {
            return Err(TTY_HANGUP);
        }
        if p.size != size {
            p.size = size;
            p.signals |= 1 << SIGNAL_WINCH;
        }
    }
    Ok(())
}
pub fn control(index: usize) -> (u64, u64) {
    unsafe { (PTYS[index].session, PTYS[index].foreground) }
}
pub fn attach(index: usize, session: u64, group: u64) -> Result<(), i64> {
    unsafe {
        let p = &mut PTYS[index];
        if p.hangup {
            return Err(TTY_HANGUP);
        }
        if p.session != 0 && p.session != session {
            return Err(PERMISSION);
        }
        p.session = session;
        p.foreground = group;
        p.console_selected = 0;
    }
    Ok(())
}
pub fn foreground(index: usize, group: u64) {
    unsafe {
        PTYS[index].foreground = group;
        PTYS[index].console_selected = 0;
    }
}
pub fn console_select(index: usize, group: u64, selected: u64) {
    foreground(index, group);
    unsafe {
        PTYS[index].console_selected = selected;
    }
}
pub fn console_selection(index: usize) -> u64 {
    unsafe { PTYS[index].console_selected }
}
pub fn events(index: usize, master: bool) -> u64 {
    unsafe {
        let p = &PTYS[index];
        let readable = if master {
            p.output.len != 0 || p.hangup
        } else {
            p.hangup
                || if p.termios.flags & TTY_CANON != 0 {
                    p.record_len != 0
                } else {
                    p.input.len != 0 || p.termios.min == 0
                }
        };
        let writable = !p.hangup
            && if master {
                p.input_space(b'x') && (p.termios.flags & TTY_ECHO == 0 || p.output.free() >= 8)
            } else {
                p.output.free()
                    >= if p.termios.flags & (TTY_OPOST | TTY_ONLCR) == 48 {
                        2
                    } else {
                        1
                    }
            };
        (u64::from(readable) * POLL_READ)
            | (u64::from(writable) * POLL_WRITE)
            | if p.hangup { POLL_HUP } else { 0 }
    }
}
pub fn write_ready(index: usize, master: bool, byte: u8) -> bool {
    unsafe {
        let p = &PTYS[index];
        if p.hangup {
            return true;
        }
        if master {
            (p.full_line(byte) || p.input_space(byte))
                && (p.termios.flags & TTY_ECHO == 0 || p.output.free() >= 8)
        } else {
            p.output.free()
                > usize::from(byte == b'\n' && p.termios.flags & (TTY_OPOST | TTY_ONLCR) == 48)
        }
    }
}
pub fn read(index: usize, master: bool, out: &mut [u8]) -> Result<usize, i64> {
    if out.is_empty() {
        return Ok(0);
    }
    unsafe {
        let p = &mut PTYS[index];
        if master {
            if p.output.len == 0 && !p.hangup {
                return Err(WOULD_BLOCK);
            }
            return Ok(p.output.read(out));
        }
        if p.termios.flags & TTY_CANON != 0 {
            if p.record_len == 0 {
                if p.hangup {
                    if p.input.len != 0 {
                        return Ok(p.input.read(out));
                    }
                    let len = out.len().min(p.line_len);
                    out[..len].copy_from_slice(&p.line[..len]);
                    p.line.copy_within(len..p.line_len, 0);
                    p.line_len -= len;
                    return Ok(len);
                }
                return Err(WOULD_BLOCK);
            }
            let len = out.len().min(p.records[p.record_start]);
            let len = p.input.read(&mut out[..len]);
            p.records[p.record_start] -= len;
            if p.records[p.record_start] == 0 {
                p.record_start = (p.record_start + 1) % 16;
                p.record_len -= 1;
            }
            Ok(len)
        } else {
            if p.input.len == 0 && !p.hangup && p.termios.min != 0 {
                return Err(WOULD_BLOCK);
            }
            Ok(p.input.read(out))
        }
    }
}
pub fn write(index: usize, master: bool, bytes: &[u8]) -> Result<usize, i64> {
    if bytes.is_empty() {
        return Ok(0);
    }
    unsafe {
        let p = &mut PTYS[index];
        if p.hangup {
            return Err(TTY_HANGUP);
        }
        let mut count = 0;
        for &b in bytes {
            if master {
                if !p.input_space(b) || p.termios.flags & TTY_ECHO != 0 && p.output.free() < 8 {
                    if count == 0 && p.full_line(b) {
                        return Err(TOO_LARGE);
                    }
                    break;
                }
                p.feed(b);
            } else {
                let expand = b == b'\n' && p.termios.flags & (TTY_OPOST | TTY_ONLCR) == 48;
                if p.output.free() < 1 + usize::from(expand) {
                    break;
                }
                if expand {
                    p.output.push(b'\r');
                }
                p.output.push(b);
            }
            count += 1;
        }
        if count == 0 {
            Err(WOULD_BLOCK)
        } else {
            Ok(count)
        }
    }
}
pub fn notifications(index: usize) -> (u64, u64, u64, bool) {
    unsafe {
        let p = &mut PTYS[index];
        let result = (
            p.session,
            p.foreground,
            core::mem::take(&mut p.signals),
            core::mem::take(&mut p.session_hup),
        );
        if p.masters == 0 && p.slaves == 0 {
            *p = Pty::EMPTY;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn release(index: usize) {
        close(index, true);
        close(index, false);
        notifications(index);
        assert_eq!(token(index), 0);
    }

    #[test]
    fn canonical_input_preserves_full_line_until_edit_and_commit() {
        let _guard = SERIAL.lock().unwrap();
        let (index, _) = allocate(7).unwrap();
        set(
            index,
            Termios {
                flags: Termios::COOKED.flags & !TTY_ECHO,
                ..Termios::COOKED
            },
        )
        .unwrap();
        assert_eq!(write(index, true, &[b'a'; LINE - 1]), Ok(LINE - 1));
        assert_eq!(write(index, true, b"z"), Err(TOO_LARGE));
        let mut bytes = [0; LINE];
        assert_eq!(read(index, false, &mut bytes), Err(WOULD_BLOCK));
        assert_eq!(write(index, true, b"\x7fz\n"), Ok(3));
        assert_eq!(read(index, false, &mut bytes), Ok(LINE));
        assert!(bytes[..LINE - 2].iter().all(|&b| b == b'a'));
        assert_eq!(&bytes[LINE - 2..], b"z\n");
        assert_eq!(read(index, false, &mut bytes), Err(WOULD_BLOCK));
        release(index);
    }

    #[test]
    fn raw_backpressure_recovers_and_hangup_drains_before_eof() {
        let _guard = SERIAL.lock().unwrap();
        let (index, _) = allocate(7).unwrap();
        set(index, Termios::RAW).unwrap();
        assert_eq!(write(index, true, &[b'x'; CAPACITY + 1]), Ok(CAPACITY));
        assert_eq!(events(index, true) & POLL_WRITE, 0);
        assert_eq!(write(index, true, b"y"), Err(WOULD_BLOCK));
        let mut bytes = [0; CAPACITY];
        assert_eq!(read(index, false, &mut bytes[..17]), Ok(17));
        assert!(bytes[..17].iter().all(|&b| b == b'x'));
        assert_ne!(events(index, true) & POLL_WRITE, 0);
        assert_eq!(write(index, true, &[b'y'; 17]), Ok(17));
        close(index, true);
        assert_ne!(events(index, false) & POLL_HUP, 0);
        assert_eq!(read(index, false, &mut bytes), Ok(CAPACITY));
        assert!(bytes[..CAPACITY - 17].iter().all(|&b| b == b'x'));
        assert!(bytes[CAPACITY - 17..].iter().all(|&b| b == b'y'));
        assert_eq!(read(index, false, &mut bytes), Ok(0));
        assert_eq!(write(index, false, b"z"), Err(TTY_HANGUP));
        close(index, false);
        assert!(notifications(index).3);
        assert_eq!(token(index), 0);
    }

    #[test]
    fn exhaustion_and_reuse_preserve_token_ownership_and_session_notifications() {
        let _guard = SERIAL.lock().unwrap();
        let pairs = core::array::from_fn::<_, MAX_PTYS, _>(|_| allocate(7).unwrap());
        assert_eq!(allocate(7), Err(NO_FDS));
        let (index, old_token) = pairs[0];
        assert_eq!(reopen(old_token, 8), Err(PERMISSION));
        attach(index, 41, 42).unwrap();
        assert_eq!(attach(index, 43, 44), Err(PERMISSION));
        resize(
            index,
            WinSize {
                rows: 31,
                cols: 99,
                xpixel: 0,
                ypixel: 0,
            },
        )
        .unwrap();
        assert_eq!(notifications(index), (41, 42, 1 << SIGNAL_WINCH, false));
        assert_eq!(notifications(index), (41, 42, 0, false));
        for (index, _) in pairs {
            release(index);
        }
        assert_eq!(reopen(old_token, 7), Err(NOT_FOUND));
        let (next_index, next_token) = allocate(7).unwrap();
        assert_eq!(next_index, index);
        assert_ne!(next_token, old_token);
        release(next_index);
    }

    #[test]
    fn jail_session_requires_foreground_and_discards_old_input_not_output() {
        let _guard = SERIAL.lock().unwrap();
        let (index, token) = allocate(7).unwrap();
        set(index, Termios::RAW).unwrap();
        attach(index, 41, 42).unwrap();
        assert_eq!(write(index, true, b"old"), Ok(3));
        assert_eq!(write(index, false, b"out"), Ok(3));
        assert_eq!(jail_session(index, 41, 43, 99), Err(PERMISSION));
        assert_eq!(events(index, false) & POLL_READ, POLL_READ);
        retain_slave(index).unwrap();
        jail_session(index, 41, 42, 99).unwrap();
        close(index, false);
        assert_eq!(self::token(index), token);
        assert_eq!(notifications(index), (99, 99, 0, false));
        let mut bytes = [0; 3];
        assert_eq!(read(index, false, &mut bytes), Err(WOULD_BLOCK));
        assert_eq!(read(index, true, &mut bytes), Ok(3));
        assert_eq!(&bytes, b"out");
        assert_eq!(write(index, true, b"new"), Ok(3));
        assert_eq!(read(index, false, &mut bytes), Ok(3));
        assert_eq!(&bytes, b"new");
        release(index);
    }

    #[test]
    fn consecutive_jail_children_need_private_sessions_not_an_inherited_terminal() {
        let _guard = SERIAL.lock().unwrap();
        let (shared, _) = allocate(7).unwrap();
        attach(shared, 41, 42).unwrap();
        jail_session(shared, 41, 42, 99).unwrap();
        assert_eq!(jail_session(shared, 41, 42, 100), Err(PERMISSION));
        release(shared);

        let (parent, _) = allocate(7).unwrap();
        set(parent, Termios::RAW).unwrap();
        attach(parent, 41, 42).unwrap();
        assert_eq!(write(parent, true, b"parent"), Ok(6));
        for child in [99, 100] {
            let (private, _) = allocate(42).unwrap();
            attach(private, child, child).unwrap();
            jail_session(private, child, child, child).unwrap();
            assert_eq!(control(parent), (41, 42));
            assert_eq!(jail_session(private, 41, 42, child), Err(PERMISSION));
            release(private);
        }
        let mut bytes = [0; 6];
        assert_eq!(read(parent, false, &mut bytes), Ok(6));
        assert_eq!(&bytes, b"parent");
        release(parent);
    }
}
