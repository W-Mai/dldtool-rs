//! Memory read, write, masked update, and bulk read command payloads (`MsgType::Read`, `Write`, `BulkRead`).

/// Memory operation type codes (`struct mem_oper_t::type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MemOperType {
    /// Write a 32-bit word (`0x01`).
    Write = 0x01,
    /// Read-modify-write a 32-bit word with a bitmask (`0x02`).
    Update = 0x02,
    /// Read a 32-bit word (`0x03`).
    Read = 0x03,
    /// Bulk-read an arbitrary byte range (`0x04`).
    BulkRead = 0x04,
}

impl MemOperType {
    /// Convert a raw byte into a `MemOperType`.
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x01 => Some(Self::Write),
            0x02 => Some(Self::Update),
            0x03 => Some(Self::Read),
            0x04 => Some(Self::BulkRead),
            _ => None,
        }
    }
}

/// High-level memory operation descriptor (`--w4`, `--u4`, bulk read).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemOper {
    /// Write a 32-bit value to `addr`.
    Write { addr: u32, value: u32 },
    /// Read `addr`, compute `(old & !mask) | (value & mask)`, and write back.
    Update { addr: u32, value: u32, mask: u32 },
    /// Read a 32-bit value from `addr`.
    Read { addr: u32 },
    /// Bulk-read `len` bytes starting at `addr`.
    BulkRead { addr: u32, len: u32 },
}

impl MemOper {
    /// Return the corresponding `MemOperType`.
    pub const fn oper_type(&self) -> MemOperType {
        match self {
            Self::Write { .. } => MemOperType::Write,
            Self::Update { .. } => MemOperType::Update,
            Self::Read { .. } => MemOperType::Read,
            Self::BulkRead { .. } => MemOperType::BulkRead,
        }
    }

    /// Compute the updated 32-bit word for a masked update: `(old & !mask) | (value & mask)`.
    pub const fn apply_mask(old: u32, value: u32, mask: u32) -> u32 {
        (old & !mask) | (value & mask)
    }
}

/// Build the 5-byte payload for `MsgType::Read` (`[addr:u32 LE, len:u8]`).
pub const fn mem_read_payload(addr: u32, len: u8) -> [u8; 5] {
    let a = addr.to_le_bytes();
    [a[0], a[1], a[2], a[3], len]
}

/// Build the 8-byte payload for a 32-bit `MsgType::Write` (`[addr:u32 LE, value:u32 LE]`).
pub const fn mem_write32_payload(addr: u32, value: u32) -> [u8; 8] {
    let a = addr.to_le_bytes();
    let v = value.to_le_bytes();
    [a[0], a[1], a[2], a[3], v[0], v[1], v[2], v[3]]
}

/// Build the 8-byte payload for `MsgType::BulkRead` (`[addr:u32 LE, total_len:u32 LE]`).
pub const fn mem_bulk_read_payload(addr: u32, total_len: u32) -> [u8; 8] {
    let a = addr.to_le_bytes();
    let l = total_len.to_le_bytes();
    [a[0], a[1], a[2], a[3], l[0], l[1], l[2], l[3]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mem_oper_type_and_mask() {
        assert_eq!(MemOperType::from_u8(0x01), Some(MemOperType::Write));
        assert_eq!(MemOperType::from_u8(0x02), Some(MemOperType::Update));
        assert_eq!(MemOperType::from_u8(0x03), Some(MemOperType::Read));
        assert_eq!(MemOperType::from_u8(0x04), Some(MemOperType::BulkRead));
        assert_eq!(MemOperType::from_u8(0x05), None);

        let updated = MemOper::apply_mask(0xAABB_CCDD, 0x1234_5678, 0x0000_FFFF);
        assert_eq!(updated, 0xAABB_5678);
    }

    #[test]
    fn test_mem_payload_builders() {
        assert_eq!(
            mem_read_payload(0x2000_0000, 4),
            [0x00, 0x00, 0x00, 0x20, 0x04]
        );
        assert_eq!(
            mem_write32_payload(0x2000_0000, 0x1234_5678),
            [0x00, 0x00, 0x00, 0x20, 0x78, 0x56, 0x34, 0x12]
        );
        assert_eq!(
            mem_bulk_read_payload(0x3000_0000, 0x0000_1000),
            [0x00, 0x00, 0x00, 0x30, 0x00, 0x10, 0x00, 0x00]
        );
    }
}
