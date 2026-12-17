//! Flash command (`FLASH_CMD`) subcommands and payload builders for `MsgType::FlashCmd` (`0x65`).

/// Subcommands carried in `payload[0]` of a `MsgType::FlashCmd` (`0x65`) packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FlashCmd {
    // 0x1X: Flash information queries
    /// Query flash JEDEC ID (`[0x11]` or `[0x11, id:u8, cs:u8]`).
    GetFlashId = 0x11,
    /// Query flash unique ID (`[0x12]` or `[0x12, id:u8, cs:u8]`).
    GetFlashUniqueId = 0x12,
    /// Query flash capacity in bytes (`[0x13]` or `[0x13, id:u8, cs:u8]`).
    GetFlashSize = 0x13,
    /// Query flash controller configuration (`[0x14]`).
    GetFlashCtrlInfo = 0x14,

    // 0x2X: Main flash sector erase & direct burn
    /// Erase flash sector range (`[0x21, addr:u32 LE, len:u32 LE]`).
    EraseSector = 0x21,
    /// Direct small-payload flash burn (`[0x22, addr:u32 LE, data...]`).
    BurnData = 0x22,

    // 0x3X: Whole-chip erase
    /// Erase an entire flash chip (`[0x31, id:u8, cs:u8]` or `[0x31, addr:u32 LE]`).
    EraseChip = 0x31,

    // 0x4X: Security register operations
    /// Erase security register range (`[0x41, addr:u32 LE, len:u32 LE]`).
    SecRegErase = 0x41,
    /// Burn security register data directly (`[0x42, addr:u32 LE, data...]`).
    SecRegBurn = 0x42,
    /// Lock security register range (`[0x43, addr:u32 LE, len:u32 LE]`).
    SecRegLock = 0x43,
    /// Read security register range (`[0x44, addr:u32 LE, len:u8]`).
    SecRegRead = 0x44,

    // 0x5X: Address remapping (OTA A/B bank remap)
    /// Enable flash address remapping (`[0x51, addr:u32, len:u32, offset:u32, burn_both:u8]`).
    EnableRemap = 0x51,
    /// Disable flash address remapping (`[0x52]`).
    DisableRemap = 0x52,

    // 0x6X: Dual-chip configuration
    /// Configure dual-chip NOR flash mode (`[0x61, id:u8, dual_flash:u8, dual_sec_reg:u8]`).
    SetDualChip = 0x61,
}

#[allow(non_upper_case_globals)]
impl FlashCmd {
    /// Alias for `GetFlashUniqueId`.
    pub const GetUniqueId: Self = Self::GetFlashUniqueId;

    /// Convert a raw byte into a `FlashCmd`.
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            // Canonical 0x11..=0x14 values + legacy 0x01..=0x04 compatibility
            0x11 | 0x02 => Some(Self::GetFlashId),
            0x12 | 0x04 => Some(Self::GetFlashUniqueId),
            0x13 | 0x03 => Some(Self::GetFlashSize),
            0x14 | 0x01 => Some(Self::GetFlashCtrlInfo),
            0x21 => Some(Self::EraseSector),
            0x22 => Some(Self::BurnData),
            0x31 => Some(Self::EraseChip),
            0x41 => Some(Self::SecRegErase),
            0x42 => Some(Self::SecRegBurn),
            0x43 => Some(Self::SecRegLock),
            0x44 => Some(Self::SecRegRead),
            0x51 => Some(Self::EnableRemap),
            0x52 => Some(Self::DisableRemap),
            0x61 => Some(Self::SetDualChip),
            _ => None,
        }
    }
}

/// Build the 9-byte payload for `FLASH_CMD_ERASE_SECTOR` (`[0x21, addr:u32 LE, len:u32 LE]`).
pub fn flash_cmd_erase_sector_payload(addr: u32, len: u32) -> [u8; 9] {
    let a = addr.to_le_bytes();
    let l = len.to_le_bytes();
    [
        FlashCmd::EraseSector as u8,
        a[0],
        a[1],
        a[2],
        a[3],
        l[0],
        l[1],
        l[2],
        l[3],
    ]
}

/// Build the payload for `FLASH_CMD_BURN_DATA` (`[0x22, addr:u32 LE, data...]`).
pub fn flash_cmd_burn_data_payload(addr: u32, data: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(5 + data.len());
    payload.push(FlashCmd::BurnData as u8);
    payload.extend_from_slice(&addr.to_le_bytes());
    payload.extend_from_slice(data);
    payload
}

/// Build the 3-byte payload for `FLASH_CMD_ERASE_CHIP` by `(id, cs)` (`[0x31, id, cs]`).
pub fn flash_cmd_erase_chip_payload(id: u8, cs: u8) -> [u8; 3] {
    [FlashCmd::EraseChip as u8, id, cs]
}

/// Build the 5-byte payload for `FLASH_CMD_ERASE_CHIP` by address (`[0x31, addr:u32 LE]`).
pub fn flash_cmd_erase_chip_by_addr_payload(addr: u32) -> [u8; 5] {
    let a = addr.to_le_bytes();
    [FlashCmd::EraseChip as u8, a[0], a[1], a[2], a[3]]
}

/// Build the 9-byte payload for `FLASH_CMD_SEC_REG_ERASE` (`[0x41, addr:u32 LE, len:u32 LE]`).
pub fn flash_cmd_sec_reg_erase_payload(addr: u32, len: u32) -> [u8; 9] {
    let a = addr.to_le_bytes();
    let l = len.to_le_bytes();
    [
        FlashCmd::SecRegErase as u8,
        a[0],
        a[1],
        a[2],
        a[3],
        l[0],
        l[1],
        l[2],
        l[3],
    ]
}

/// Build the payload for `FLASH_CMD_SEC_REG_BURN` (`[0x42, addr:u32 LE, data...]`).
pub fn flash_cmd_sec_reg_burn_payload(addr: u32, data: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(5 + data.len());
    payload.push(FlashCmd::SecRegBurn as u8);
    payload.extend_from_slice(&addr.to_le_bytes());
    payload.extend_from_slice(data);
    payload
}

/// Build the 9-byte payload for `FLASH_CMD_SEC_REG_LOCK` (`[0x43, addr:u32 LE, len:u32 LE]`).
pub fn flash_cmd_sec_reg_lock_payload(addr: u32, len: u32) -> [u8; 9] {
    let a = addr.to_le_bytes();
    let l = len.to_le_bytes();
    [
        FlashCmd::SecRegLock as u8,
        a[0],
        a[1],
        a[2],
        a[3],
        l[0],
        l[1],
        l[2],
        l[3],
    ]
}

/// Build the 6-byte payload for `FLASH_CMD_SEC_REG_READ` (`[0x44, addr:u32 LE, len:u8]`).
pub fn flash_cmd_sec_reg_read_payload(addr: u32, len: u8) -> [u8; 6] {
    let a = addr.to_le_bytes();
    [FlashCmd::SecRegRead as u8, a[0], a[1], a[2], a[3], len]
}

/// Build the 14-byte payload for `FLASH_CMD_ENABLE_REMAP`
/// (`[0x51, addr:u32 LE, len:u32 LE, offset:u32 LE, burn_both:u8]`).
pub fn flash_cmd_enable_remap_payload(
    addr: u32,
    len: u32,
    offset: u32,
    burn_both: bool,
) -> [u8; 14] {
    let a = addr.to_le_bytes();
    let l = len.to_le_bytes();
    let o = offset.to_le_bytes();
    [
        FlashCmd::EnableRemap as u8,
        a[0],
        a[1],
        a[2],
        a[3],
        l[0],
        l[1],
        l[2],
        l[3],
        o[0],
        o[1],
        o[2],
        o[3],
        burn_both as u8,
    ]
}

/// Build the 1-byte payload for `FLASH_CMD_DISABLE_REMAP` (`[0x52]`).
pub const fn flash_cmd_disable_remap_payload() -> [u8; 1] {
    [FlashCmd::DisableRemap as u8]
}

/// Build the 4-byte payload for `FLASH_CMD_SET_DUAL_CHIP`
/// (`[0x61, id:u8, dual_flash:u8, dual_sec_reg:u8]`).
pub const fn flash_cmd_set_dual_chip_payload(
    id: u8,
    dual_flash: u8,
    dual_sec_reg: u8,
) -> [u8; 4] {
    [FlashCmd::SetDualChip as u8, id, dual_flash, dual_sec_reg]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flash_cmd_roundtrip() {
        assert_eq!(FlashCmd::from_u8(0x11), Some(FlashCmd::GetFlashId));
        assert_eq!(FlashCmd::from_u8(0x12), Some(FlashCmd::GetFlashUniqueId));
        assert_eq!(FlashCmd::from_u8(0x13), Some(FlashCmd::GetFlashSize));
        assert_eq!(FlashCmd::from_u8(0x14), Some(FlashCmd::GetFlashCtrlInfo));
        assert_eq!(FlashCmd::from_u8(0x21), Some(FlashCmd::EraseSector));
        assert_eq!(FlashCmd::from_u8(0x22), Some(FlashCmd::BurnData));
        assert_eq!(FlashCmd::from_u8(0x31), Some(FlashCmd::EraseChip));
        assert_eq!(FlashCmd::from_u8(0x41), Some(FlashCmd::SecRegErase));
        assert_eq!(FlashCmd::from_u8(0x42), Some(FlashCmd::SecRegBurn));
        assert_eq!(FlashCmd::from_u8(0x43), Some(FlashCmd::SecRegLock));
        assert_eq!(FlashCmd::from_u8(0x44), Some(FlashCmd::SecRegRead));
        assert_eq!(FlashCmd::from_u8(0x51), Some(FlashCmd::EnableRemap));
        assert_eq!(FlashCmd::from_u8(0x52), Some(FlashCmd::DisableRemap));
        assert_eq!(FlashCmd::from_u8(0x61), Some(FlashCmd::SetDualChip));
        assert_eq!(FlashCmd::from_u8(0x99), None);
    }

    #[test]
    fn test_flash_cmd_payload_builders() {
        assert_eq!(
            flash_cmd_erase_sector_payload(0x3000_0000, 0x1000),
            [0x21, 0x00, 0x00, 0x00, 0x30, 0x00, 0x10, 0x00, 0x00]
        );
        assert_eq!(flash_cmd_erase_chip_payload(0, 1), [0x31, 0, 1]);
        assert_eq!(
            flash_cmd_erase_chip_by_addr_payload(0x3000_0000),
            [0x31, 0x00, 0x00, 0x00, 0x30]
        );
        assert_eq!(
            flash_cmd_set_dual_chip_payload(0, 1, 1),
            [0x61, 0x00, 0x01, 0x01]
        );
        assert_eq!(flash_cmd_disable_remap_payload(), [0x52]);
        assert_eq!(
            flash_cmd_enable_remap_payload(0x3000_0000, 0x10000, 0x20000, true),
            [
                0x51, 0x00, 0x00, 0x00, 0x30, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01
            ]
        );
    }
}
