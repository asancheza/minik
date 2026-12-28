use super::*;
use minik_user as os;

pub struct Client {
    generation: u32,
    sequence: u32,
    outstanding: bool,
    capabilities: u8,
    ping: bool,
    confirmed: bool,
    invalidated: bool,
    terminal: bool,
}
fn exact(fd: u64, mut bytes: &mut [u8]) -> os::Result<()> {
    while !bytes.is_empty() {
        let n = os::read(fd, bytes)?;
        if n == 0 {
            return Err(os::BROKEN_PIPE);
        }
        bytes = &mut bytes[n..];
    }
    Ok(())
}
impl Client {
    pub const fn new() -> Self {
        Self {
            generation: 0,
            sequence: 0,
            outstanding: false,
            capabilities: 0,
            ping: false,
            confirmed: false,
            invalidated: false,
            terminal: false,
        }
    }
    pub fn event(&mut self) -> os::Result<Event> {
        match self.guard_event()? {
            GuardEvent::Event(event) => Ok(event),
            _ => Err(os::INVALID),
        }
    }
    pub fn guard_event(&mut self) -> os::Result<GuardEvent> {
        if self.outstanding {
            return Err(os::BUSY);
        }
        let mut bytes = [0; HEADER];
        exact(0, &mut bytes)?;
        let h = Header::decode(&bytes).map_err(|_| os::INVALID)?;
        if h.kind > 8
            || (self.terminal && h.kind != 5)
            || (h.kind == 6 && self.capabilities & CAP_CLOSE_GUARD == 0)
            || (h.kind == 7 && self.capabilities == 0)
            || (h.kind == 8 && self.capabilities & CAP_ASYNC_PAINT == 0)
            || (self.generation != 0 && self.generation != h.generation)
            || h.sequence != self.sequence.checked_add(1).ok_or(os::TOO_LARGE)?
        {
            return Err(os::INVALID);
        }
        let mut bytes = [0; EVENT_SIZE];
        exact(0, &mut bytes)?;
        let event = GuardEvent::decode(h.kind, &bytes).map_err(|_| os::INVALID)?;
        self.generation = h.generation;
        self.sequence = h.sequence;
        self.outstanding = !matches!(event, GuardEvent::Event(Event::Close));
        self.terminal |= matches!(event, GuardEvent::Event(Event::Close));
        self.ping = matches!(event, GuardEvent::Ping);
        self.confirmed |= self.ping;
        if matches!(event, GuardEvent::Paint) {
            self.invalidated = false;
        }
        Ok(event)
    }
    pub fn close_guard_confirmed(&self) -> bool {
        self.confirmed && self.capabilities & CAP_CLOSE_GUARD != 0
    }
    pub fn capabilities_confirmed(&self) -> bool {
        self.confirmed
    }
    /// Opt in on the first Configure credit, before its normal frame.
    pub fn enable_close_guard(&mut self) -> os::Result<()> {
        self.enable_capabilities(CAP_CLOSE_GUARD)
    }
    pub fn enable_capabilities(&mut self, capabilities: u8) -> os::Result<()> {
        if self.sequence != 1 || self.capabilities != 0
            || capabilities == 0 || capabilities & !KNOWN_CAPABILITIES != 0 {
            return Err(os::INVALID);
        }
        self.send(CAPABILITIES, &[capabilities])?;
        self.capabilities = capabilities;
        Ok(())
    }
    /// One coalesced request; the host grants Paint credit for the latest model.
    pub fn invalidate(&mut self) -> os::Result<()> {
        if self.terminal {
            return Err(os::INVALID);
        }
        if self.capabilities & CAP_ASYNC_PAINT == 0 || !self.confirmed || self.outstanding {
            return Err(os::BUSY);
        }
        if !self.invalidated {
            self.write_record(INVALIDATE, &[1])?;
            self.invalidated = true;
        }
        Ok(())
    }
    /// Wait/Cancel require a normal frame on the same credit; Accept consumes it.
    pub fn close_decision(&mut self, decision: CloseDecision) -> os::Result<()> {
        if self.capabilities & CAP_CLOSE_GUARD == 0 || self.ping {
            return Err(os::INVALID);
        }
        self.send(CLOSE_DECISION, &[decision as u8])?;
        if decision == CloseDecision::Accept {
            self.outstanding = false;
            self.terminal = true;
        }
        Ok(())
    }
    pub fn alive(&mut self) -> os::Result<()> {
        if !self.ping {
            return Err(os::INVALID);
        }
        self.send(ALIVE, &[1])?;
        self.outstanding = false;
        Ok(())
    }
    fn send(&self, kind: u8, bytes: &[u8]) -> os::Result<()> {
        if self.terminal || !self.outstanding || bytes.len() > MAX_FRAME {
            return Err(os::INVALID);
        }
        self.write_record(kind, bytes)
    }
    fn write_record(&self, kind: u8, bytes: &[u8]) -> os::Result<()> {
        let header = Header {
            kind,
            length: bytes.len() as u16,
            generation: self.generation,
            sequence: self.sequence,
        };
        Header::decode(&header.encode()).map_err(|_| os::INVALID)?;
        os::write_all(1, &header.encode())?;
        os::write_all(1, bytes)
    }
    pub fn frame(&mut self, bytes: &[u8], view: View) -> os::Result<()> {
        Frame::validate(bytes, view).map_err(|_| os::INVALID)?;
        self.send(FRAME, bytes)?;
        self.outstanding = false;
        Ok(())
    }
    pub fn error(&mut self, message: &str) -> os::Result<()> {
        if !ascii(message.as_bytes()) {
            return Err(os::INVALID);
        }
        self.send(ERROR, message.as_bytes())?;
        self.outstanding = false;
        Ok(())
    }
    pub fn surface_begin(&self, width: u16, height: u16) -> os::Result<()> {
        if width == 0 || height == 0 || width > MAX_SURFACE || height > MAX_SURFACE {
            return Err(os::INVALID);
        }
        let mut b = [0; 4];
        b[..2].copy_from_slice(&width.to_le_bytes());
        b[2..].copy_from_slice(&height.to_le_bytes());
        self.send(SURFACE_BEGIN, &b)
    }
    /// Full-width contiguous rows; encode into a caller-owned bounded scratch buffer.
    pub fn surface_rows(
        &self,
        y: u16,
        width: u16,
        rows: u16,
        pixels: &[u8],
        scratch: &mut [u8],
    ) -> os::Result<()> {
        let n = usize::from(width) * usize::from(rows);
        if width == 0
            || rows == 0
            || n > 2048
            || pixels.len() != n * 2
            || scratch.len() < 6 + pixels.len()
        {
            return Err(os::INVALID);
        }
        scratch[..2].copy_from_slice(&y.to_le_bytes());
        scratch[2..4].copy_from_slice(&width.to_le_bytes());
        scratch[4..6].copy_from_slice(&rows.to_le_bytes());
        scratch[6..6 + pixels.len()].copy_from_slice(pixels);
        self.send(SURFACE_ROWS, &scratch[..6 + pixels.len()])
    }
}
impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}
