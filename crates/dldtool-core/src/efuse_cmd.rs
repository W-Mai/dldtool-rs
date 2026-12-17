//! eFuse command (`EFUSE_CMD`) subcommands and payload builders for `MsgType::EfuseCmd` (`0x84`).

/// Subcommands carried in `payload[0]` of a `MsgType::EfuseCmd` (`0x84`) packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum EfuseCmd {
    /// Read a 16-bit eFuse page (`[0x01, page:u8]`).
    Read = 0x01,
    /// Program a 16-bit eFuse page (`[0x02, page:u8, value:u16 LE]`).
    Write = 0x02,
}

impl EfuseCmd {
    /// Convert a raw byte into an `EfuseCmd`.
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x01 => Some(Self::Read),
            0x02 => Some(Self::Write),
            _ => None,
        }
    }
}

/// Queued eFuse page read operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EfuseReadOp {
    pub page: u8,
}

/// Queued eFuse page write operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EfuseWriteOp {
    pub page: u8,
    pub value: u16,
}

/// Build the 2-byte payload for `EFUSE_CMD_READ` (`[0x01, page:u8]`).
pub const fn efuse_read_payload(page: u8) -> [u8; 2] {
    [EfuseCmd::Read as u8, page]
}

/// Build the 4-byte payload for `EFUSE_CMD_WRITE` (`[0x02, page:u8, value:u16 LE]`).
pub const fn efuse_write_payload(page: u8, value: u16) -> [u8; 4] {
    let b = value.to_le_bytes();
    [EfuseCmd::Write as u8, page, b[0], b[1]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::msg_type::MsgType;
    use crate::packet::Packet;

    #[test]
    fn test_efuse_cmd_roundtrip_and_payloads() {
        assert_eq!(EfuseCmd::from_u8(0x01), Some(EfuseCmd::Read));
        assert_eq!(EfuseCmd::from_u8(0x02), Some(EfuseCmd::Write));
        assert_eq!(EfuseCmd::from_u8(0x03), None);

        let read_pl = efuse_read_payload(3);
        assert_eq!(read_pl, [0x01, 0x03]);
        let pkt = Packet::new(MsgType::EfuseCmd as u8, 5, &read_pl).unwrap();
        assert_eq!(&pkt.to_bytes()[..6], &[0xBE, 0x84, 0x05, 0x02, 0x01, 0x03]);

        let write_pl = efuse_write_payload(5, 0x0080);
        assert_eq!(write_pl, [0x02, 0x05, 0x80, 0x00]);
        let pkt_w = Packet::new(MsgType::EfuseCmd as u8, 6, &write_pl).unwrap();
        assert_eq!(
            &pkt_w.to_bytes()[..8],
            &[0xBE, 0x84, 0x06, 0x04, 0x02, 0x05, 0x80, 0x00]
        );
    }
}
