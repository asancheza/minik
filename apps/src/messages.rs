//! Bounded direct-TCP chat model and portable persistence/protocol codec.
pub const PEERS: usize = 4;
pub const HISTORY: usize = 64;
pub const TEXT: usize = 512;
pub const NAME: usize = 32;
pub const HEADER: usize = 24;
pub const PACKET: usize = HEADER + TEXT + NAME + 1;
pub const SNAPSHOT: usize = 40_960;
pub const RETRIES: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Bounds,
    Utf8,
    Version,
    Invalid,
    UnknownPeer,
    DuplicateConflict,
    Full,
}

#[derive(Clone, Copy)]
pub struct Text<const N: usize> {
    pub bytes: [u8; N],
    pub len: usize,
}
impl<const N: usize> Text<N> {
    pub const EMPTY: Self = Self {
        bytes: [0; N],
        len: 0,
    };
    pub fn set(&mut self, s: &str) -> Result<(), Fault> {
        if s.len() > N || s.chars().any(|c| c.is_control() && c != '\n') {
            return Err(Fault::Bounds);
        }
        self.bytes[..s.len()].copy_from_slice(s.as_bytes());
        self.len = s.len();
        Ok(())
    }
    pub fn as_str(&self) -> &str {
        // Model codecs and editors validate every write.
        core::str::from_utf8(&self.bytes[..self.len]).expect("validated text")
    }
    pub fn append(&mut self, s: &str) -> Result<(), Fault> {
        if self.len + s.len() > N || s.chars().any(|c| c.is_control() && c != '\n') {
            return Err(Fault::Bounds);
        }
        self.bytes[self.len..self.len + s.len()].copy_from_slice(s.as_bytes());
        self.len += s.len();
        Ok(())
    }
    pub fn backspace(&mut self) {
        if let Some((at, _)) = self.as_str().char_indices().last() {
            self.len = at;
        }
    }
}
#[derive(Clone, Copy)]
pub struct Peer {
    pub node: u32,
    pub ip: [u8; 4],
    pub port: u16,
    pub name: Text<NAME>,
}
impl Peer {
    pub const EMPTY: Self = Self {
        node: 0,
        ip: [0; 4],
        port: 0,
        name: Text::EMPTY,
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Delivery {
    Incoming = 0,
    Pending = 1,
    Delivered = 2,
    Failed = 3,
}
#[derive(Clone, Copy)]
pub struct Message {
    pub peer: u32,
    pub id: u64,
    pub delivery: Delivery,
    pub attempts: u8,
    pub text: Text<TEXT>,
}
impl Message {
    pub const EMPTY: Self = Self {
        peer: 0,
        id: 0,
        delivery: Delivery::Incoming,
        attempts: 0,
        text: Text::EMPTY,
    };
}
pub struct Model {
    pub node: u32,
    pub port: u16,
    pub name: Text<NAME>,
    pub next: u64,
    pub peers: [Peer; PEERS],
    pub count: usize,
    pub history: [Message; HISTORY],
    pub used: usize,
    pub selected: usize,
    pub draft: Text<TEXT>,
}
impl Model {
    /// Initialize fields directly in owned zeroed native memory, never return a large arena.
    pub unsafe fn init(ptr: *mut Self) {
        core::ptr::addr_of_mut!((*ptr).node).write(1);
        core::ptr::addr_of_mut!((*ptr).port).write(4040);
        core::ptr::addr_of_mut!((*ptr).name).write(Text::EMPTY);
        (*ptr).name.set("Minik").expect("constant");
        core::ptr::addr_of_mut!((*ptr).next).write(1);
        for i in 0..PEERS {
            core::ptr::addr_of_mut!((*ptr).peers[i]).write(Peer::EMPTY);
        }
        for i in 0..HISTORY {
            core::ptr::addr_of_mut!((*ptr).history[i]).write(Message::EMPTY);
        }
        core::ptr::addr_of_mut!((*ptr).count).write(0);
        core::ptr::addr_of_mut!((*ptr).used).write(0);
        core::ptr::addr_of_mut!((*ptr).selected).write(0);
        core::ptr::addr_of_mut!((*ptr).draft).write(Text::EMPTY);
    }
    pub fn peer(&self, node: u32) -> Result<usize, Fault> {
        self.peers[..self.count]
            .iter()
            .position(|p| p.node == node)
            .ok_or(Fault::UnknownPeer)
    }
    pub fn add_peer(&mut self, peer: Peer) -> Result<(), Fault> {
        if peer.node == 0
            || peer.node == self.node
            || peer.port == 0
            || peer.name.len == 0
            || self.peer(peer.node).is_ok()
        {
            return Err(Fault::Invalid);
        }
        if self.count == PEERS {
            return Err(Fault::Full);
        }
        self.peers[self.count] = peer;
        self.count += 1;
        Ok(())
    }
    pub fn queue(&mut self) -> Result<usize, Fault> {
        if self.selected >= self.count || self.draft.len == 0 {
            return Err(Fault::Invalid);
        }
        if self.used == HISTORY {
            return Err(Fault::Full);
        }
        let next = self.next.checked_add(1).ok_or(Fault::Bounds)?;
        let at = self.used;
        self.history[at] = Message {
            peer: self.peers[self.selected].node,
            id: self.next,
            delivery: Delivery::Pending,
            attempts: 0,
            text: self.draft,
        };
        self.next = next;
        self.used += 1;
        self.draft.len = 0;
        Ok(at)
    }
    /// The caller must persist a newly accepted record before emitting ACK.
    pub fn receive(&mut self, node: u32, id: u64, text: &str) -> Result<bool, Fault> {
        self.peer(node)?;
        if id == 0 || text.is_empty() {
            return Err(Fault::Invalid);
        }
        let mut value = Text::EMPTY;
        value.set(text)?;
        if let Some(old) = self.history[..self.used]
            .iter()
            .find(|m| m.peer == node && m.id == id && m.delivery == Delivery::Incoming)
        {
            return if old.text.as_str() == text {
                Ok(false)
            } else {
                Err(Fault::DuplicateConflict)
            };
        }
        if self.used == HISTORY {
            return Err(Fault::Full);
        }
        self.history[self.used] = Message {
            peer: node,
            id,
            text: value,
            delivery: Delivery::Incoming,
            attempts: 0,
        };
        self.used += 1;
        Ok(true)
    }
    pub fn ack(&mut self, node: u32, id: u64) -> Result<(), Fault> {
        self.peer(node)?;
        let m = self.history[..self.used]
            .iter_mut()
            .find(|m| m.peer == node && m.id == id && m.delivery != Delivery::Incoming)
            .ok_or(Fault::Invalid)?;
        m.delivery = Delivery::Delivered;
        Ok(())
    }
    pub fn retry(&mut self) -> bool {
        let mut changed = false;
        for m in &mut self.history[..self.used] {
            if m.peer == self.peers[self.selected].node && m.delivery == Delivery::Failed {
                m.delivery = Delivery::Pending;
                m.attempts = 0;
                changed = true;
            }
        }
        changed
    }
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, Fault> {
        let mut w = Writer { out, at: 0 };
        w.bytes(b"MMSG\x01")?;
        w.u32(self.node)?;
        w.u16(self.port)?;
        w.text(&self.name)?;
        w.u64(self.next)?;
        w.byte(self.count as u8)?;
        w.byte(self.selected as u8)?;
        w.text(&self.draft)?;
        for p in &self.peers[..self.count] {
            w.u32(p.node)?;
            w.bytes(&p.ip)?;
            w.u16(p.port)?;
            w.text(&p.name)?;
        }
        w.byte(self.used as u8)?;
        for m in &self.history[..self.used] {
            w.u32(m.peer)?;
            w.u64(m.id)?;
            w.byte(m.delivery as u8)?;
            w.byte(m.attempts)?;
            w.text(&m.text)?;
        }
        let sum = checksum(&w.out[..w.at]);
        w.u64(sum)?;
        Ok(w.at)
    }
    /// Decode only into a separate candidate; invalid files never overwrite live history.
    pub fn decode(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        if bytes.len() < 13 {
            return Err(Fault::Invalid);
        }
        let end = bytes.len() - 8;
        if checksum(&bytes[..end]) != u64::from_le_bytes(bytes[end..].try_into().unwrap()) {
            return Err(Fault::Invalid);
        }
        let mut r = Reader {
            bytes: &bytes[..end],
            at: 0,
        };
        if r.take(5)? != b"MMSG\x01" {
            return Err(Fault::Version);
        }
        self.node = r.u32()?;
        self.port = r.u16()?;
        self.name = r.text()?;
        self.next = r.u64()?;
        if self.node == 0 || self.port == 0 || self.name.len == 0 || self.next == 0 {
            return Err(Fault::Invalid);
        }
        let count = r.byte()? as usize;
        self.selected = r.byte()? as usize;
        self.draft = r.text()?;
        self.count = 0;
        if count > PEERS
            || (count != 0 && self.selected >= count)
            || (count == 0 && self.selected != 0)
        {
            return Err(Fault::Bounds);
        }
        for _ in 0..count {
            let node = r.u32()?;
            let ip = r.take(4)?.try_into().unwrap();
            let port = r.u16()?;
            let name = r.text()?;
            self.add_peer(Peer {
                node,
                ip,
                port,
                name,
            })?;
        }
        self.used = r.byte()? as usize;
        if self.used > HISTORY {
            return Err(Fault::Bounds);
        }
        let mut max = 0;
        for i in 0..self.used {
            let peer = r.u32()?;
            self.peer(peer)?;
            let id = r.u64()?;
            let delivery = match r.byte()? {
                0 => Delivery::Incoming,
                1 => Delivery::Pending,
                2 => Delivery::Delivered,
                3 => Delivery::Failed,
                _ => return Err(Fault::Invalid),
            };
            let attempts = r.byte()?;
            let text = r.text()?;
            if id == 0 || attempts > RETRIES || text.len == 0 {
                return Err(Fault::Invalid);
            }
            if self.history[..i].iter().any(|m| {
                m.peer == peer
                    && m.id == id
                    && (m.delivery == Delivery::Incoming) == (delivery == Delivery::Incoming)
            }) {
                return Err(Fault::DuplicateConflict);
            }
            if delivery != Delivery::Incoming {
                max = max.max(id);
            }
            self.history[i] = Message {
                peer,
                id,
                delivery,
                attempts,
                text,
            };
        }
        if r.at != end || self.next <= max {
            return Err(Fault::Invalid);
        }
        Ok(())
    }
}
pub(crate) fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |a, b| {
        (a ^ u64::from(*b)).wrapping_mul(0x100000001b3)
    })
}
struct Writer<'a> {
    out: &'a mut [u8],
    at: usize,
}
impl Writer<'_> {
    fn bytes(&mut self, b: &[u8]) -> Result<(), Fault> {
        let end = self.at.checked_add(b.len()).ok_or(Fault::Bounds)?;
        if end > self.out.len() {
            return Err(Fault::Bounds);
        }
        self.out[self.at..end].copy_from_slice(b);
        self.at = end;
        Ok(())
    }
    fn byte(&mut self, b: u8) -> Result<(), Fault> {
        self.bytes(&[b])
    }
    fn u16(&mut self, n: u16) -> Result<(), Fault> {
        self.bytes(&n.to_le_bytes())
    }
    fn u32(&mut self, n: u32) -> Result<(), Fault> {
        self.bytes(&n.to_le_bytes())
    }
    fn u64(&mut self, n: u64) -> Result<(), Fault> {
        self.bytes(&n.to_le_bytes())
    }
    fn text<const N: usize>(&mut self, t: &Text<N>) -> Result<(), Fault> {
        self.u16(t.len as u16)?;
        self.bytes(t.as_str().as_bytes())
    }
}
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Fault> {
        let end = self.at.checked_add(n).ok_or(Fault::Bounds)?;
        let b = self.bytes.get(self.at..end).ok_or(Fault::Bounds)?;
        self.at = end;
        Ok(b)
    }
    fn byte(&mut self) -> Result<u8, Fault> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Fault> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, Fault> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, Fault> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn text<const N: usize>(&mut self) -> Result<Text<N>, Fault> {
        let len = self.u16()? as usize;
        if len > N {
            return Err(Fault::Bounds);
        }
        let s = core::str::from_utf8(self.take(len)?).map_err(|_| Fault::Utf8)?;
        let mut t = Text::EMPTY;
        t.set(s)?;
        Ok(t)
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct Record<'a> {
    pub node: u32,
    pub id: u64,
    pub name: &'a str,
    pub text: &'a str,
    pub ack: bool,
}
pub fn frame(
    out: &mut [u8],
    node: u32,
    id: u64,
    name: &str,
    text: &str,
    ack: bool,
) -> Result<usize, Fault> {
    if node == 0
        || id == 0
        || name.len() > NAME
        || text.len() > TEXT
        || (!ack && (name.is_empty() || text.is_empty()))
        || (ack && (!name.is_empty() || !text.is_empty()))
    {
        return Err(Fault::Invalid);
    }
    let mut validated = Text::<TEXT>::EMPTY;
    validated.set(text)?;
    let mut validated = Text::<NAME>::EMPTY;
    validated.set(name)?;
    let n = HEADER + if ack { 0 } else { 1 + name.len() + text.len() };
    if out.len() < n {
        return Err(Fault::Bounds);
    }
    out[..n].fill(0);
    out[..4].copy_from_slice(b"MNET");
    out[4] = 1;
    out[5] = if ack { 2 } else { 1 };
    out[6..8].copy_from_slice(&(n as u16).to_le_bytes());
    out[8..12].copy_from_slice(&node.to_le_bytes());
    out[12..20].copy_from_slice(&id.to_le_bytes());
    if !ack {
        out[HEADER] = name.len() as u8;
        out[HEADER + 1..HEADER + 1 + name.len()].copy_from_slice(name.as_bytes());
        out[HEADER + 1 + name.len()..n].copy_from_slice(text.as_bytes());
    }
    Ok(n)
}
pub fn frame_length(bytes: &[u8]) -> Result<Option<usize>, Fault> {
    if bytes.len() < HEADER {
        return Ok(None);
    }
    if &bytes[..4] != b"MNET" || bytes[4] != 1 {
        return Err(Fault::Version);
    }
    if !matches!(bytes[5], 1 | 2) || bytes[20..24] != [0; 4] {
        return Err(Fault::Invalid);
    }
    let n = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
    if !(HEADER..=PACKET).contains(&n)
        || (bytes[5] == 2 && n != HEADER)
        || (bytes[5] == 1 && n < HEADER + 3)
    {
        return Err(Fault::Bounds);
    }
    Ok(Some(n))
}
pub fn parse(bytes: &[u8]) -> Result<Record<'_>, Fault> {
    let n = frame_length(bytes)?.ok_or(Fault::Bounds)?;
    if n != bytes.len() {
        return Err(Fault::Bounds);
    }
    let node = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let id = u64::from_le_bytes(bytes[12..20].try_into().unwrap());
    if node == 0 || id == 0 {
        return Err(Fault::Invalid);
    }
    let ack = bytes[5] == 2;
    let (name, text) = if ack {
        ("", "")
    } else {
        let len = bytes[HEADER] as usize;
        if len == 0 || len > NAME || HEADER + 1 + len >= n {
            return Err(Fault::Bounds);
        }
        let name =
            core::str::from_utf8(&bytes[HEADER + 1..HEADER + 1 + len]).map_err(|_| Fault::Utf8)?;
        let text = core::str::from_utf8(&bytes[HEADER + 1 + len..]).map_err(|_| Fault::Utf8)?;
        let mut v = Text::<TEXT>::EMPTY;
        v.set(text)?;
        let mut v = Text::<NAME>::EMPTY;
        v.set(name)?;
        (name, text)
    };
    Ok(Record {
        node,
        id,
        name,
        text,
        ack,
    })
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;
    fn model() -> Box<Model> {
        let mut value = Box::<Model>::new_uninit();
        unsafe {
            Model::init(value.as_mut_ptr());
            value.assume_init()
        }
    }
    fn setup() -> Box<Model> {
        let mut m = model();
        let mut name = Text::EMPTY;
        name.set("Peer").unwrap();
        m.add_peer(Peer {
            node: 2,
            ip: [10, 0, 2, 2],
            port: 4041,
            name,
        })
        .unwrap();
        m
    }
    #[test]
    fn partial_protocol_utf8_and_malformed() {
        let mut b = [0; PACKET];
        let n = frame(&mut b, 2, 9, "Peer", "hola \u{1f30d}", false).unwrap();
        for at in 0..HEADER {
            assert_eq!(frame_length(&b[..at]), Ok(None));
        }
        for at in HEADER..n {
            assert_eq!(parse(&b[..at]), Err(Fault::Bounds));
        }
        assert_eq!(parse(&b[..n]).unwrap().text, "hola \u{1f30d}");
        b[5] = 9;
        assert_eq!(parse(&b[..n]), Err(Fault::Invalid));
        b[5] = 1;
        b[n - 1] = 255;
        assert_eq!(parse(&b[..n]), Err(Fault::Utf8));
    }
    #[test]
    fn acknowledgements_not_send_success_and_dedup() {
        let mut m = setup();
        m.draft.set("synthetic").unwrap();
        let at = m.queue().unwrap();
        assert_eq!(m.history[at].delivery, Delivery::Pending);
        assert_eq!(m.ack(3, 1), Err(Fault::UnknownPeer));
        m.ack(2, 1).unwrap();
        assert_eq!(m.history[at].delivery, Delivery::Delivered);
        assert_eq!(m.receive(2, 1, "remote"), Ok(true));
        assert_eq!(m.receive(2, 1, "remote"), Ok(false));
        assert_eq!(m.receive(2, 1, "different"), Err(Fault::DuplicateConflict));
    }
    #[test]
    fn snapshot_reopen_pending_draft_and_corruption() {
        let mut m = setup();
        m.draft.set("pending \u{00f1}").unwrap();
        m.queue().unwrap();
        m.history[0].attempts = 2;
        m.draft.set("unsent").unwrap();
        let mut b = [0; SNAPSHOT];
        let n = m.encode(&mut b).unwrap();
        let mut reopened = model();
        reopened.decode(&b[..n]).unwrap();
        assert_eq!(reopened.history[0].text.as_str(), "pending \u{00f1}");
        assert_eq!(reopened.history[0].attempts, 2);
        assert_eq!(reopened.draft.as_str(), "unsent");
        b[20] ^= 1;
        assert_eq!(reopened.decode(&b[..n]), Err(Fault::Invalid));
    }
    #[test]
    fn hard_limits_and_utf8_backspace() {
        let mut m = setup();
        for id in 1..=HISTORY as u64 {
            m.receive(2, id, "synthetic").unwrap();
        }
        assert_eq!(m.receive(2, 100, "overflow"), Err(Fault::Full));
        assert_eq!(m.receive(2, 1, "synthetic"), Ok(false));
        let mut text = Text::<4>::EMPTY;
        text.set("\u{00f1}").unwrap();
        text.backspace();
        assert_eq!(text.as_str(), "");
        assert_eq!(text.set("12345"), Err(Fault::Bounds));
    }
}
