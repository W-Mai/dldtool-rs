//! Wire packet representation, framing codec, and streaming parser for `0xBE` frames.
//!
//! Frame layout:
//! ```text
//! +--------+------+-----+-----+---------------+----------+
//! | prefix | type | seq | len |   payload[]   | checksum |
//! | 1B     | 1B   | 1B  | 1B  |   0..=21 B    | 1B       |
//! | 0xBE   |      |     |     |               |          |
//! +--------+------+-----+-----+---------------+----------+
//! ```
//! Total packet size is `5 + len` bytes (`5..=26` bytes).

use crate::checksum;
use crate::error::DldError;
use std::collections::VecDeque;

/// Synchronization prefix byte starting every BES protocol frame.
pub const PREFIX_CHAR: u8 = 0xBE;

/// Fixed 4-byte frame header length (`prefix + type + seq + len`).
pub const HEADER_SIZE: usize = 4;

/// Minimum wire frame length (`4-byte header + 1-byte checksum`).
pub const MIN_PACKET_SIZE: usize = 5;

/// Maximum payload length for standard tool messages (`MAX_TOOL_MSG_DATA_LEN`).
pub const MAX_TOOL_MSG_DATA_LEN: usize = 21;

/// Hard upper bound enforced by `construct_packet` (`0x16 = 22`).
pub const MAX_PAYLOAD_LEN: usize = 22;

/// Maximum wire frame length (`4 + 22 + 1 = 27`).
pub const MAX_PACKET_SIZE: usize = HEADER_SIZE + MAX_PAYLOAD_LEN + 1;

/// 4-byte wire header of a BES download message.
#[repr(C, packed)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MsgHdr {
    pub prefix: u8,
    pub msg_type: u8,
    pub seq: u8,
    pub len: u8,
}

impl MsgHdr {
    pub const fn new(msg_type: u8, seq: u8, len: u8) -> Self {
        Self {
            prefix: PREFIX_CHAR,
            msg_type,
            seq,
            len,
        }
    }

    pub const fn to_bytes(self) -> [u8; HEADER_SIZE] {
        [self.prefix, self.msg_type, self.seq, self.len]
    }
}

/// Fixed-capacity C-compatible message buffer (`struct message_t`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub hdr: MsgHdr,
    pub data: [u8; MAX_PAYLOAD_LEN + 1],
}

impl Default for Message {
    fn default() -> Self {
        Self::new()
    }
}

impl Message {
    /// Create an empty message initialized with `prefix = 0xBE`.
    pub const fn new() -> Self {
        Self {
            hdr: MsgHdr::new(0, 0, 0),
            data: [0u8; MAX_PAYLOAD_LEN + 1],
        }
    }

    /// Construct a wire packet in-place using the standard checksum rule (excluding `0xBE`).
    pub fn construct(&mut self, msg_type: u8, seq: u8, payload: &[u8]) -> Result<(), DldError> {
        self.construct_with_mode(msg_type, seq, payload, false)
    }

    /// Construct a wire packet in-place, optionally including `0xBE` in the checksum.
    pub fn construct_with_mode(
        &mut self,
        msg_type: u8,
        seq: u8,
        payload: &[u8],
        include_prefix: bool,
    ) -> Result<(), DldError> {
        if payload.len() > MAX_PAYLOAD_LEN {
            return Err(DldError::Protocol(format!(
                "construct_packet payload too large: {} (max {})",
                payload.len(),
                MAX_PAYLOAD_LEN
            )));
        }
        let len = payload.len() as u8;
        self.hdr = MsgHdr::new(msg_type, seq, len);
        self.data.fill(0);
        self.data[..payload.len()].copy_from_slice(payload);
        let ck = if include_prefix {
            checksum::packet_checksum_with_prefix(PREFIX_CHAR, msg_type, seq, len, payload)
        } else {
            checksum::packet_checksum(msg_type, seq, len, payload)
        };
        self.data[payload.len()] = ck;
        Ok(())
    }

    /// Parse a wire buffer into a `Message` using standard checksum verification.
    pub fn parse(buf: &[u8]) -> Result<Self, DldError> {
        Self::parse_with_mode(buf, false)
    }

    /// Parse a wire buffer into a `Message`, optionally including `0xBE` in checksum verification.
    pub fn parse_with_mode(buf: &[u8], include_prefix: bool) -> Result<Self, DldError> {
        let pkt = Packet::parse_with_checksum_mode(buf, include_prefix)?;
        let mut msg = Self::new();
        msg.hdr = MsgHdr::new(pkt.msg_type, pkt.seq, pkt.payload.len() as u8);
        msg.data[..pkt.payload.len()].copy_from_slice(&pkt.payload);
        msg.data[pkt.payload.len()] = pkt.checksum;
        Ok(msg)
    }

    /// Payload slice (`0..hdr.len`).
    pub fn payload(&self) -> &[u8] {
        &self.data[..self.hdr.len as usize]
    }

    /// Trailing checksum byte.
    pub fn checksum(&self) -> u8 {
        self.data[self.hdr.len as usize]
    }

    /// Total wire length (`5 + hdr.len`).
    pub const fn total_len(&self) -> usize {
        HEADER_SIZE + (self.hdr.len as usize) + 1
    }

    /// Serialize this message into a `Vec<u8>`.
    pub fn to_vec(&self) -> Vec<u8> {
        let len = self.hdr.len as usize;
        let mut out = Vec::with_capacity(HEADER_SIZE + len + 1);
        out.extend_from_slice(&self.hdr.to_bytes());
        out.extend_from_slice(&self.data[..=len]);
        out
    }
}

/// High-level owned protocol packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub msg_type: u8,
    pub seq: u8,
    pub payload: Vec<u8>,
    pub checksum: u8,
}

impl Packet {
    /// Construct a new packet using the standard checksum rule (excluding `0xBE`).
    pub fn new(msg_type: u8, seq: u8, payload: &[u8]) -> Result<Self, DldError> {
        Self::new_with_checksum_mode(msg_type, seq, payload, false)
    }

    /// Construct a new packet, optionally including `0xBE` in the checksum.
    pub fn new_with_checksum_mode(
        msg_type: u8,
        seq: u8,
        payload: &[u8],
        include_prefix: bool,
    ) -> Result<Self, DldError> {
        if payload.len() > MAX_PAYLOAD_LEN {
            return Err(DldError::Protocol(format!(
                "packet payload length {} exceeds maximum {}",
                payload.len(),
                MAX_PAYLOAD_LEN
            )));
        }
        let len = payload.len() as u8;
        let ck = if include_prefix {
            checksum::packet_checksum_with_prefix(PREFIX_CHAR, msg_type, seq, len, payload)
        } else {
            checksum::packet_checksum(msg_type, seq, len, payload)
        };
        Ok(Self {
            msg_type,
            seq,
            payload: payload.to_vec(),
            checksum: ck,
        })
    }

    /// Serialize this packet to wire bytes `[0xBE, msg_type, seq, len, payload..., checksum]`.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(MIN_PACKET_SIZE + self.payload.len());
        buf.push(PREFIX_CHAR);
        buf.push(self.msg_type);
        buf.push(self.seq);
        buf.push(self.payload.len() as u8);
        buf.extend_from_slice(&self.payload);
        buf.push(self.checksum);
        buf
    }

    /// Parse a wire packet using the standard checksum rule (excluding `0xBE`).
    pub fn parse(buf: &[u8]) -> Result<Self, DldError> {
        Self::parse_with_checksum_mode(buf, false)
    }

    /// Parse a wire packet, optionally including `0xBE` in the checksum.
    /// Also accepts ROM replies that passed standard or prefix-included checksums when
    /// `include_prefix` is true.
    pub fn parse_with_checksum_mode(buf: &[u8], include_prefix: bool) -> Result<Self, DldError> {
        if buf.len() < MIN_PACKET_SIZE {
            return Err(DldError::Protocol(format!(
                "packet too short: {} bytes (minimum {})",
                buf.len(),
                MIN_PACKET_SIZE
            )));
        }
        if buf[0] != PREFIX_CHAR {
            return Err(DldError::Protocol(format!(
                "invalid packet prefix: 0x{:02X} (expected 0xBE)",
                buf[0]
            )));
        }

        let msg_type = buf[1];
        let seq = buf[2];
        let payload_len = buf[3] as usize;
        if payload_len > MAX_PAYLOAD_LEN {
            return Err(DldError::Protocol(format!(
                "packet payload length {} exceeds maximum {}",
                payload_len, MAX_PAYLOAD_LEN
            )));
        }

        let total_len = HEADER_SIZE + payload_len + 1;
        if buf.len() < total_len {
            return Err(DldError::Protocol(format!(
                "truncated packet: got {} bytes, expected {}",
                buf.len(),
                total_len
            )));
        }

        let payload = &buf[HEADER_SIZE..HEADER_SIZE + payload_len];
        let wire_ck = buf[HEADER_SIZE + payload_len];

        let std_ck = checksum::packet_checksum(msg_type, seq, payload_len as u8, payload);
        let rom_ck = checksum::packet_checksum_with_prefix(
            PREFIX_CHAR,
            msg_type,
            seq,
            payload_len as u8,
            payload,
        );

        let valid = if include_prefix {
            wire_ck == rom_ck || wire_ck == std_ck
        } else {
            wire_ck == std_ck
        };

        if !valid {
            return Err(DldError::ChecksumMismatch);
        }

        Ok(Self {
            msg_type,
            seq,
            payload: payload.to_vec(),
            checksum: wire_ck,
        })
    }

    /// Return the first payload byte as an ACK status code (`ERR_CODE`), if present.
    pub fn ack_code(&self) -> Option<u8> {
        self.payload.first().copied()
    }
}

/// Receive state machine states (`enum PARSE_STATE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseState {
    Header,
    Data,
    Extra,
}

/// Streaming byte-by-byte frame parser (`PacketReader`) suitable for buffered Web Serial
/// or chunked serial streams.
#[derive(Debug, Clone)]
pub struct PacketReader {
    state: ParseState,
    buf: VecDeque<u8>,
    include_prefix_checksum: bool,
}

impl Default for PacketReader {
    fn default() -> Self {
        Self::new()
    }
}

impl PacketReader {
    pub fn new() -> Self {
        Self {
            state: ParseState::Header,
            buf: VecDeque::new(),
            include_prefix_checksum: false,
        }
    }

    pub fn with_rom_checksum(mut self, include_prefix: bool) -> Self {
        self.include_prefix_checksum = include_prefix;
        self
    }

    pub fn state(&self) -> ParseState {
        self.state
    }

    pub fn reset(&mut self) {
        self.state = ParseState::Header;
        self.buf.clear();
    }

    /// Feed incoming serial bytes into the reader.
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        self.buf.extend(bytes);
    }

    /// Attempt to extract the next valid `Packet` from the internal buffer,
    /// discarding any leading non-`0xBE` noise bytes (e.g., UART boot logs).
    pub fn next_packet(&mut self) -> Result<Option<Packet>, DldError> {
        loop {
            // Discard any leading bytes until 0xBE
            while let Some(&front) = self.buf.front() {
                if front == PREFIX_CHAR {
                    break;
                }
                self.buf.pop_front();
            }

            if self.buf.len() < HEADER_SIZE {
                self.state = ParseState::Header;
                return Ok(None);
            }

            let payload_len = self.buf[3] as usize;
            if payload_len > MAX_PAYLOAD_LEN {
                // Bogus length following a false 0xBE byte in boot log; skip this 0xBE and rescan
                self.buf.pop_front();
                self.state = ParseState::Header;
                continue;
            }

            let total_len = HEADER_SIZE + payload_len + 1;
            if self.buf.len() < total_len {
                self.state = ParseState::Data;
                return Ok(None);
            }

            let frame: Vec<u8> = self.buf.drain(..total_len).collect();
            self.state = ParseState::Header;
            return Packet::parse_with_checksum_mode(&frame, self.include_prefix_checksum)
                .map(Some);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_packet_construct_and_parse_sync() {
        let pkt = Packet::new(0x50, 0x00, &[]).unwrap();
        let bytes = pkt.to_bytes();
        assert_eq!(bytes, vec![0xBE, 0x50, 0x00, 0x00, 0xAF]);

        let parsed = Packet::parse(&bytes).unwrap();
        assert_eq!(parsed, pkt);

        let mut msg = Message::new();
        msg.construct(0x50, 0x00, &[]).unwrap();
        assert_eq!(msg.to_vec(), bytes);
        assert_eq!(Message::parse(&bytes).unwrap(), msg);
    }

    #[test]
    fn test_packet_set_dld_rate_2m() {
        // SET_DLD_RATE (0xD1) with 2_000_000 (0x001E8480 LE)
        let payload = [0xD1, 0x80, 0x84, 0x1E, 0x00];
        let pkt = Packet::new(0x00, 0x01, &payload).unwrap();
        let wire = pkt.to_bytes();
        assert_eq!(
            &wire[..9],
            &[0xBE, 0x00, 0x01, 0x05, 0xD1, 0x80, 0x84, 0x1E, 0x00]
        );
        let parsed = Packet::parse(&wire).unwrap();
        assert_eq!(parsed.payload, payload);
    }

    #[test]
    fn test_packet_error_cases() {
        // Too short
        assert!(Packet::parse(&[0xBE, 0x50, 0x00, 0x00]).is_err());
        // Bad prefix
        assert!(Packet::parse(&[0xBF, 0x50, 0x00, 0x00, 0xAF]).is_err());
        // Bad checksum
        assert!(matches!(
            Packet::parse(&[0xBE, 0x50, 0x00, 0x00, 0x00]),
            Err(DldError::ChecksumMismatch)
        ));
        // Payload too long (> 22 bytes)
        assert!(Packet::new(0x54, 0, &[0u8; 23]).is_err());
    }

    #[test]
    fn test_packet_reader_skips_noise_and_reassembles_chunks() {
        let mut reader = PacketReader::new();
        // Push UART console noise + false 0xBE with invalid len 0xFF + real SYNC reply
        let sync_reply = Packet::new(0x50, 0x00, &[0x00, 0x05]).unwrap().to_bytes();
        reader.push_bytes(b"booting BES2800...\r\n");
        reader.push_bytes(&[0xBE, 0x01, 0x02, 0xFF]); // bogus length 255 -> skipped
        reader.push_bytes(&sync_reply[..3]); // partial header
        assert_eq!(reader.next_packet().unwrap(), None);
        assert_eq!(reader.state(), ParseState::Header);

        reader.push_bytes(&sync_reply[3..5]); // header complete, waiting data
        assert_eq!(reader.next_packet().unwrap(), None);
        assert_eq!(reader.state(), ParseState::Data);

        reader.push_bytes(&sync_reply[5..]); // rest of frame
        let pkt = reader.next_packet().unwrap().expect("expected packet");
        assert_eq!(pkt.msg_type, 0x50);
        assert_eq!(pkt.payload, vec![0x00, 0x05]);
    }
}
