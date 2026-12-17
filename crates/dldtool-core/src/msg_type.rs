//! Protocol message type (`MSG_TYPE`) enumeration.
//!
//! Every `0xBE` frame carries an 8-bit `type` field (`MsgType`) at byte index 1
//! indicating the request or reply category.

/// Wire message type codes (`enum MSG_TYPE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MsgType {
    /// System commands (`SYS_CMD` in `payload[0]`). Used both as `Sys` and `SysCmd`.
    Sys = 0x00,
    /// Read memory (`[addr:u32, len:u8]`).
    Read = 0x01,
    /// Write memory (`[addr:u32, data...]`).
    Write = 0x02,
    /// Bulk memory read (`[addr:u32, len:u32]`).
    BulkRead = 0x03,
    /// Extended write (conditional OTA extension).
    ExtWrite = 0x04,
    /// Bulk write start.
    BulkWriteStart = 0x05,
    /// Bulk write data chunk.
    BulkWriteData = 0x06,

    /// Asynchronous notification from programmer to host.
    Notif = 0x10,

    /// Synchronization handshake (ROM bootloader and RAM programmer).
    Sync = 0x50,
    /// Signature metadata header (`SIG_INFO`).
    SigInfo = 0x51,
    /// Signature payload (`SIG`).
    Sig = 0x52,
    /// Code download metadata (`[addr:u32, crc:u32, len:u32]`).
    CodeInfo = 0x53,
    /// Code payload stream.
    Code = 0x54,
    /// Execute loaded code in RAM.
    Run = 0x55,

    /// Configure flash sector size.
    SectorSize = 0x60,
    /// Start flash erase + burn transaction (`[addr:u32, len:u32, sector_size:u32]`).
    EraseBurnStart = 0x61,
    /// Flash burn data chunk (`[seq:u16, data...]`).
    EraseBurnData = 0x62,
    /// Obsoleted command `0x63`.
    Obsoleted63 = 0x63,
    /// Obsoleted command `0x64`.
    Obsoleted64 = 0x64,
    /// Flash command (`FLASH_CMD` in `payload[0]`).
    FlashCmd = 0x65,
    /// Query sector version/address info (`[addr:u32]`).
    GetSectorInfo = 0x66,
    /// Start security register erase + burn (`[addr:u32, len:u32, sector_size:u32]`).
    SecRegEraseBurnStart = 0x67,
    /// Security register burn data chunk (`[seq:u16, data...]`).
    SecRegEraseBurnData = 0x68,

    /// Production test command.
    ProdTest = 0x81,
    /// Runtime command.
    RuntimeCmd = 0x82,
    /// Bluetooth calibration command.
    BtCalibCmd = 0x83,
    /// eFuse read/write command (`EFUSE_CMD` in `payload[0]`).
    EfuseCmd = 0x84,
    /// eMMC OTA command.
    MmcOta = 0x85,

    /// Protocol extension element.
    ProtoEl = 0xA0,

    // Connectivity mode messages (0xB0..=0xC4)
    ConnReply = 0xB0,
    ConnDownloadStart = 0xB1,
    ConnDownloadFirmware = 0xB2,
    ConnDownloadEnd = 0xB3,
    ConnRunFirmware = 0xB4,
    ConnSysReboot = 0xB5,
    ConnSysShutdown = 0xB6,
    ConnSysSetBootMode = 0xB8,
    ConnSysClrBootMode = 0xB9,
    ConnSysGetBootMode = 0xBA,
    ConnSysMem32Read = 0xBB,
    ConnSysMem32Write = 0xBC,
    ConnFlashRead = 0xBD,
    ConnRunFlash = 0xBE,
    ConnCalculateCrc = 0xBF,
    ConnReplyErr = 0xC0,
    ConnAnalogRegRead = 0xC1,
    ConnAnalogRegWrite = 0xC2,
    ConnUsbphyRegRead = 0xC3,
    ConnUsbphyRegWrite = 0xC4,

    /// Invalid message type sentinel (`0xFF`).
    Invalid = 0xFF,
}

#[allow(non_upper_case_globals)]
impl MsgType {
    /// Alias matching `SysCmd` naming convention (`0x00`).
    pub const SysCmd: Self = Self::Sys;

    /// Convert a raw byte into a `MsgType`, if defined by the wire protocol.
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x00 => Some(Self::Sys),
            0x01 => Some(Self::Read),
            0x02 => Some(Self::Write),
            0x03 => Some(Self::BulkRead),
            0x04 => Some(Self::ExtWrite),
            0x05 => Some(Self::BulkWriteStart),
            0x06 => Some(Self::BulkWriteData),
            0x10 => Some(Self::Notif),
            0x50 => Some(Self::Sync),
            0x51 => Some(Self::SigInfo),
            0x52 => Some(Self::Sig),
            0x53 => Some(Self::CodeInfo),
            0x54 => Some(Self::Code),
            0x55 => Some(Self::Run),
            0x60 => Some(Self::SectorSize),
            0x61 => Some(Self::EraseBurnStart),
            0x62 => Some(Self::EraseBurnData),
            0x63 => Some(Self::Obsoleted63),
            0x64 => Some(Self::Obsoleted64),
            0x65 => Some(Self::FlashCmd),
            0x66 => Some(Self::GetSectorInfo),
            0x67 => Some(Self::SecRegEraseBurnStart),
            0x68 => Some(Self::SecRegEraseBurnData),
            0x81 => Some(Self::ProdTest),
            0x82 => Some(Self::RuntimeCmd),
            0x83 => Some(Self::BtCalibCmd),
            0x84 => Some(Self::EfuseCmd),
            0x85 => Some(Self::MmcOta),
            0xA0 => Some(Self::ProtoEl),
            0xB0 => Some(Self::ConnReply),
            0xB1 => Some(Self::ConnDownloadStart),
            0xB2 => Some(Self::ConnDownloadFirmware),
            0xB3 => Some(Self::ConnDownloadEnd),
            0xB4 => Some(Self::ConnRunFirmware),
            0xB5 => Some(Self::ConnSysReboot),
            0xB6 => Some(Self::ConnSysShutdown),
            0xB8 => Some(Self::ConnSysSetBootMode),
            0xB9 => Some(Self::ConnSysClrBootMode),
            0xBA => Some(Self::ConnSysGetBootMode),
            0xBB => Some(Self::ConnSysMem32Read),
            0xBC => Some(Self::ConnSysMem32Write),
            0xBD => Some(Self::ConnFlashRead),
            0xBE => Some(Self::ConnRunFlash),
            0xBF => Some(Self::ConnCalculateCrc),
            0xC0 => Some(Self::ConnReplyErr),
            0xC1 => Some(Self::ConnAnalogRegRead),
            0xC2 => Some(Self::ConnAnalogRegWrite),
            0xC3 => Some(Self::ConnUsbphyRegRead),
            0xC4 => Some(Self::ConnUsbphyRegWrite),
            0xFF => Some(Self::Invalid),
            _ => None,
        }
    }

    /// Alias for `from_u8`.
    pub const fn from_byte(b: u8) -> Option<Self> {
        Self::from_u8(b)
    }

    /// Returns `true` if this message type is actively used in serial download workflows.
    pub const fn is_used_by_dldtool(self) -> bool {
        matches!(
            self,
            Self::Sys
                | Self::Read
                | Self::Write
                | Self::BulkRead
                | Self::Notif
                | Self::Sync
                | Self::SigInfo
                | Self::Sig
                | Self::CodeInfo
                | Self::Code
                | Self::Run
                | Self::SectorSize
                | Self::EraseBurnStart
                | Self::EraseBurnData
                | Self::FlashCmd
                | Self::GetSectorInfo
                | Self::SecRegEraseBurnStart
                | Self::SecRegEraseBurnData
                | Self::EfuseCmd
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_msg_type_roundtrip() {
        assert_eq!(MsgType::from_u8(0x00), Some(MsgType::Sys));
        assert_eq!(MsgType::from_u8(0x00), Some(MsgType::SysCmd));
        assert_eq!(MsgType::from_u8(0x01), Some(MsgType::Read));
        assert_eq!(MsgType::from_u8(0x02), Some(MsgType::Write));
        assert_eq!(MsgType::from_u8(0x03), Some(MsgType::BulkRead));
        assert_eq!(MsgType::from_u8(0x50), Some(MsgType::Sync));
        assert_eq!(MsgType::from_u8(0x53), Some(MsgType::CodeInfo));
        assert_eq!(MsgType::from_u8(0x61), Some(MsgType::EraseBurnStart));
        assert_eq!(MsgType::from_u8(0x62), Some(MsgType::EraseBurnData));
        assert_eq!(MsgType::from_u8(0x65), Some(MsgType::FlashCmd));
        assert_eq!(MsgType::from_u8(0x67), Some(MsgType::SecRegEraseBurnStart));
        assert_eq!(MsgType::from_u8(0x84), Some(MsgType::EfuseCmd));
        assert_eq!(MsgType::from_u8(0xB0), Some(MsgType::ConnReply));
        assert_eq!(MsgType::from_u8(0xFF), Some(MsgType::Invalid));
        assert_eq!(MsgType::from_u8(0x7F), None);
    }

    #[test]
    fn test_msg_type_used_by_dldtool() {
        assert!(MsgType::Sync.is_used_by_dldtool());
        assert!(MsgType::FlashCmd.is_used_by_dldtool());
        assert!(MsgType::EfuseCmd.is_used_by_dldtool());
        assert!(!MsgType::ConnReply.is_used_by_dldtool());
        assert!(!MsgType::Invalid.is_used_by_dldtool());
    }
}
