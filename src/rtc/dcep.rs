//! The Data Channel Establishment Protocol (RFC 8832): the two small messages by which one side
//! tells the other of a new channel on a stream, and what the messages on streams are (RFC 8831).

/// What a message on a stream is.
pub const CONTROL: u32 = 50;
pub const TEXT: u32 = 51;
pub const BINARY: u32 = 53;
pub const EMPTY_TEXT: u32 = 56;
pub const EMPTY_BINARY: u32 = 57;

#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub struct Open {
    pub unordered: bool,
    /// How many times a message may be sent again, if that is limited.
    pub retransmits: Option<u32>,
    /// For how many milliseconds a message is worth sending, if that is limited.
    pub lifetime: Option<u32>,
    pub priority: u16,
    pub label: String,
    pub protocol: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Message {
    Open(Open),
    Ack,
}

pub fn read(bytes: &[u8]) -> Option<Message> {
    match *bytes.first()? {
        2 => Some(Message::Ack),
        3 => {
            let kind = *bytes.get(1)?;
            let priority = u16::from_be_bytes([*bytes.get(2)?, *bytes.get(3)?]);
            let limit = u32::from_be_bytes(bytes.get(4..8)?.try_into().ok()?);
            let label = u16::from_be_bytes([*bytes.get(8)?, *bytes.get(9)?]) as usize;
            let protocol = u16::from_be_bytes([*bytes.get(10)?, *bytes.get(11)?]) as usize;
            let (label, protocol) = (bytes.get(12..12 + label)?, bytes.get(12 + label..12 + label + protocol)?);
            let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
            let (retransmits, lifetime) = match kind & 0x7f {
                0 => (None, None),
                1 => (Some(limit), None),
                2 => (None, Some(limit)),
                _ => return None,
            };
            Some(Message::Open(Open { unordered: kind & 0x80 != 0, retransmits, lifetime, priority, label: text(label), protocol: text(protocol) }))
        }
        _ => None,
    }
}

pub fn ack() -> Vec<u8> {
    vec![2]
}

impl Open {
    pub fn write(&self) -> Vec<u8> {
        let kind = (self.unordered as u8) << 7 | if self.retransmits.is_some() { 1 } else if self.lifetime.is_some() { 2 } else { 0 };
        let (label, protocol) = (&self.label.as_bytes()[..self.label.len().min(65535)], &self.protocol.as_bytes()[..self.protocol.len().min(65535)]);
        let mut out = vec![3, kind];
        out.extend_from_slice(&self.priority.to_be_bytes());
        out.extend_from_slice(&self.retransmits.or(self.lifetime).unwrap_or(0).to_be_bytes());
        out.extend_from_slice(&(label.len() as u16).to_be_bytes());
        out.extend_from_slice(&(protocol.len() as u16).to_be_bytes());
        out.extend_from_slice(label);
        out.extend_from_slice(protocol);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_is_announced_and_read_back() {
        let open = Open { unordered: true, retransmits: Some(3), lifetime: None, priority: 256, label: "chat \u{b5}".into(), protocol: "v1".into() };
        let bytes = open.write();
        assert_eq!(bytes[..12], [3, 0x81, 1, 0, 0, 0, 0, 3, 0, 7, 0, 2]);
        assert_eq!(read(&bytes), Some(Message::Open(open)));
        let timed = Open { lifetime: Some(500), ..Open::default() };
        assert_eq!(timed.write()[..8], [3, 2, 0, 0, 0, 0, 1, 0xf4]);
        assert_eq!(read(&timed.write()), Some(Message::Open(timed)));
        assert_eq!(read(&ack()), Some(Message::Ack));
        // Cut short, lengths that lie, kinds that do not exist.
        for n in 0..bytes.len() {
            assert_eq!(read(&bytes[..n]), None, "cut at {n}");
        }
        let mut lie = bytes.clone();
        lie[8] = 0xff;
        assert_eq!(read(&lie), None);
        assert_eq!(read(&[3, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(read(&[9]), None);
    }
}
