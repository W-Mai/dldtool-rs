//! System command (`SYS_CMD`) subcommands and payload builders for `MsgType::Sys` (`0x00`).

/// Subcommands carried in `payload[0]` of a `MsgType::Sys` (`0x00`) packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SysCmd {
    /// Set UART download baud rate (`[0xD1, rate:u32 LE]`).
    SetDldRate = 0xD1,
    /// Set software bootmode flags (`[0xE1, mode:u32 LE]`).
    SetBootMode = 0xE1,
    /// Clear software bootmode flags (`[0xE2, mode:u32 LE]`).
    ClearBootMode = 0xE2,
    /// Query current software bootmode flags (`[0xE3]`).
    GetBootMode = 0xE3,
    /// Reboot target chip (`[0xF1]`).
    Reboot = 0xF1,
    /// Shutdown target chip power (`[0xF2]`).
    Shutdown = 0xF2,
    /// Boot directly from flash (`[0xF3]`).
    FlashBoot = 0xF3,
}

#[allow(non_upper_case_globals)]
impl SysCmd {
    /// Alias for `SetBootMode`.
    pub const SetBootmode: Self = Self::SetBootMode;
    /// Alias for `ClearBootMode`.
    pub const ClrBootmode: Self = Self::ClearBootMode;
    /// Alias for `GetBootMode`.
    pub const GetBootmode: Self = Self::GetBootMode;

    /// Convert a raw byte into a `SysCmd`.
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0xD1 => Some(Self::SetDldRate),
            0xE1 => Some(Self::SetBootMode),
            0xE2 => Some(Self::ClearBootMode),
            0xE3 => Some(Self::GetBootMode),
            0xF1 => Some(Self::Reboot),
            0xF2 => Some(Self::Shutdown),
            0xF3 => Some(Self::FlashBoot),
            _ => None,
        }
    }

    /// Build a 1-byte payload for no-argument system commands (`Reboot`, `Shutdown`, `FlashBoot`, `GetBootMode`).
    pub const fn to_payload(self) -> [u8; 1] {
        [self as u8]
    }
}

/// Build a 1-byte payload for a simple `SysCmd`.
pub fn sys_cmd_payload(cmd: SysCmd) -> Vec<u8> {
    vec![cmd as u8]
}

/// Build the 5-byte payload for `SYS_CMD_SET_DLD_RATE` (`[0xD1, rate:u32 LE]`).
pub fn sys_cmd_set_dld_rate_payload(rate: u32) -> [u8; 5] {
    let b = rate.to_le_bytes();
    [SysCmd::SetDldRate as u8, b[0], b[1], b[2], b[3]]
}

/// Build the 5-byte payload for `SYS_CMD_SET_BOOTMODE` (`[0xE1, mode:u32 LE]`).
pub fn sys_cmd_set_bootmode_payload(mode: u32) -> [u8; 5] {
    let b = mode.to_le_bytes();
    [SysCmd::SetBootMode as u8, b[0], b[1], b[2], b[3]]
}

/// Build the 5-byte payload for `SYS_CMD_CLR_BOOTMODE` (`[0xE2, mode:u32 LE]`).
pub fn sys_cmd_clr_bootmode_payload(mode: u32) -> [u8; 5] {
    let b = mode.to_le_bytes();
    [SysCmd::ClearBootMode as u8, b[0], b[1], b[2], b[3]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sys_cmd_roundtrip() {
        assert_eq!(SysCmd::from_u8(0xD1), Some(SysCmd::SetDldRate));
        assert_eq!(SysCmd::from_u8(0xE1), Some(SysCmd::SetBootMode));
        assert_eq!(SysCmd::from_u8(0xE2), Some(SysCmd::ClearBootMode));
        assert_eq!(SysCmd::from_u8(0xE3), Some(SysCmd::GetBootMode));
        assert_eq!(SysCmd::from_u8(0xF1), Some(SysCmd::Reboot));
        assert_eq!(SysCmd::from_u8(0xF2), Some(SysCmd::Shutdown));
        assert_eq!(SysCmd::from_u8(0xF3), Some(SysCmd::FlashBoot));
        assert_eq!(SysCmd::from_u8(0x00), None);
    }

    #[test]
    fn test_sys_cmd_payload_builders() {
        assert_eq!(sys_cmd_payload(SysCmd::Reboot), vec![0xF1]);
        assert_eq!(sys_cmd_payload(SysCmd::Shutdown), vec![0xF2]);
        assert_eq!(sys_cmd_payload(SysCmd::FlashBoot), vec![0xF3]);
        assert_eq!(
            sys_cmd_set_dld_rate_payload(2_000_000),
            [0xD1, 0x80, 0x84, 0x1E, 0x00]
        );
        assert_eq!(
            sys_cmd_set_bootmode_payload(0x1234_5678),
            [0xE1, 0x78, 0x56, 0x34, 0x12]
        );
        assert_eq!(
            sys_cmd_clr_bootmode_payload(0x0000_0001),
            [0xE2, 0x01, 0x00, 0x00, 0x00]
        );
    }
}
