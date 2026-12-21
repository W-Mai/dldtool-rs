//! Protocol communication state machine (`CommState`), message header validation,
//! and dynamic timeout calculations.

use crate::error::DldError;
use crate::msg_type::MsgType;
use std::fmt;
use std::time::Duration;

/// Default read timeout for standard command ACKs and synchronization (`2000` ms).
pub const DEFAULT_TIMEOUT_MS: u32 = 2000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SerialMode {
    #[default]
    Uart,
    Usb,
}

/// Communication state machine values (`comm_state` global in `dldtool`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CommState {
    SyncInit = 0x01,
    SyncConfirmed = 0x02,
    CodeInfo = 0x03,
    CodePrepare = 0x04,
    CodeSend = 0x05,
    CodeSending = 0x06,
    CodeRun = 0x07,
    CmdSend = 0x08,
    EraseSector = 0x09,
    EraseChip = 0x0A,
    BulkRead = 0x0B,
    PgmSyncStart = 0x0C,
    PgmSyncDone = 0x0D,
    BurnFileStart = 0x0E,
    BurnData = 0x0F,
    CmdDone = 0x10,
    SigStage = 0x11,
    SecBurnStart = 0x12,
    SecBurnData = 0x13,
    EfuseCmd = 0x14,
}

impl CommState {
    /// Convert a raw byte into a `CommState`.
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x01 => Some(Self::SyncInit),
            0x02 => Some(Self::SyncConfirmed),
            0x03 => Some(Self::CodeInfo),
            0x04 => Some(Self::CodePrepare),
            0x05 => Some(Self::CodeSend),
            0x06 => Some(Self::CodeSending),
            0x07 => Some(Self::CodeRun),
            0x08 => Some(Self::CmdSend),
            0x09 => Some(Self::EraseSector),
            0x0A => Some(Self::EraseChip),
            0x0B => Some(Self::BulkRead),
            0x0C => Some(Self::PgmSyncStart),
            0x0D => Some(Self::PgmSyncDone),
            0x0E => Some(Self::BurnFileStart),
            0x0F => Some(Self::BurnData),
            0x10 => Some(Self::CmdDone),
            0x11 => Some(Self::SigStage),
            0x12 => Some(Self::SecBurnStart),
            0x13 => Some(Self::SecBurnData),
            0x14 => Some(Self::EfuseCmd),
            _ => None,
        }
    }
}

impl fmt::Display for CommState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} (0x{:02X})", self, *self as u8)
    }
}

/// Compute the dynamic timeout in milliseconds for `burn_data` / `burn_file`:
/// `((data_len / 16384) + 1) * 2000` ms.
#[inline]
pub const fn burn_data_timeout_ms(data_len: usize) -> u32 {
    let timeout = ((data_len / 0x4000) as u64 + 1).saturating_mul(2000);
    if timeout > u32::MAX as u64 {
        u32::MAX
    } else {
        timeout as u32
    }
}

/// Compute the dynamic `Duration` for `burn_data` / `burn_file`.
#[inline]
pub const fn burn_data_timeout(data_len: usize) -> Duration {
    Duration::from_millis(burn_data_timeout_ms(data_len) as u64)
}

/// Validate a received packet header (`msg_type`, `msg_len`) against the current `CommState`
/// (`check_msg_hdr`).
pub fn check_msg_hdr(state: CommState, msg_type: u8, msg_len: u8) -> Result<(), DldError> {
    if msg_len > crate::packet::MAX_PAYLOAD_LEN as u8 {
        return Err(DldError::UnexpectedMessage {
            state: state as u8,
            msg_type,
            msg_len,
        });
    }

    let Some(parsed_type) = MsgType::from_u8(msg_type) else {
        return Err(DldError::UnexpectedMessage {
            state: state as u8,
            msg_type,
            msg_len,
        });
    };

    let valid = match (state, parsed_type) {
        (
            CommState::PgmSyncStart | CommState::SyncInit | CommState::SyncConfirmed,
            MsgType::Sync,
        ) => msg_len <= 0x15,
        (CommState::PgmSyncStart, MsgType::SectorSize) => msg_len == 6,
        (CommState::CodeInfo | CommState::CodePrepare, MsgType::CodeInfo) => true,
        (CommState::CodeSend | CommState::CodeSending, MsgType::Code) => msg_len <= 0x11,
        (CommState::CodeRun, MsgType::Run) => msg_len <= 0x04,
        (CommState::SigStage, MsgType::SigInfo | MsgType::Sig) => true,
        (CommState::SigStage, MsgType::GetSectorInfo) => msg_len == 1 || msg_len == 9,
        (
            CommState::BurnFileStart | CommState::SecBurnStart,
            MsgType::EraseBurnStart | MsgType::SecRegEraseBurnStart,
        ) => true,
        (
            CommState::BurnData | CommState::SecBurnData,
            MsgType::EraseBurnData | MsgType::SecRegEraseBurnData,
        ) => true,
        (CommState::EraseSector, MsgType::FlashCmd) => true,
        (CommState::EraseChip, MsgType::FlashCmd) => true,
        (CommState::BulkRead, MsgType::BulkRead) => msg_len == 1,
        (CommState::EfuseCmd, MsgType::EfuseCmd | MsgType::Sync) => msg_len <= 0x15,
        (CommState::CmdDone, MsgType::FlashCmd) => msg_len <= 0x15,
        (
            CommState::CmdSend,
            MsgType::Sys
            | MsgType::Read
            | MsgType::Write
            | MsgType::BulkRead
            | MsgType::FlashCmd
            | MsgType::GetSectorInfo
            | MsgType::EfuseCmd
            | MsgType::CodeInfo,
        ) => true,
        (_, MsgType::Notif) => true,
        _ => false,
    };

    if valid {
        Ok(())
    } else {
        Err(DldError::UnexpectedMessage {
            state: state as u8,
            msg_type,
            msg_len,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_comm_state_roundtrip() {
        assert_eq!(CommState::from_u8(0x01), Some(CommState::SyncInit));
        assert_eq!(CommState::from_u8(0x0C), Some(CommState::PgmSyncStart));
        assert_eq!(CommState::from_u8(0x0F), Some(CommState::BurnData));
        assert_eq!(CommState::from_u8(0x12), Some(CommState::SecBurnStart));
        assert_eq!(CommState::from_u8(0x13), Some(CommState::SecBurnData));
        assert_eq!(CommState::from_u8(0x14), Some(CommState::EfuseCmd));
        assert_eq!(CommState::from_u8(0x99), None);
    }

    #[test]
    fn test_burn_data_timeout() {
        assert_eq!(burn_data_timeout_ms(0), 2000);
        assert_eq!(burn_data_timeout_ms(4096), 2000);
        assert_eq!(burn_data_timeout_ms(16384), 4000);
        assert_eq!(burn_data_timeout_ms(32768), 6000);
        assert_eq!(burn_data_timeout_ms(65536), 10000);
        assert_eq!(burn_data_timeout(16384), Duration::from_millis(4000));
    }

    #[test]
    fn test_check_msg_hdr_validation() {
        assert!(check_msg_hdr(CommState::PgmSyncStart, MsgType::Sync as u8, 1).is_ok());
        assert!(check_msg_hdr(CommState::PgmSyncStart, MsgType::Sync as u8, 0x16).is_err());
        assert!(check_msg_hdr(CommState::PgmSyncStart, MsgType::SectorSize as u8, 6).is_ok());
        assert!(check_msg_hdr(CommState::PgmSyncStart, MsgType::SectorSize as u8, 5).is_err());
        assert!(check_msg_hdr(CommState::BurnData, MsgType::EraseBurnData as u8, 1).is_ok());
        assert!(check_msg_hdr(CommState::BurnData, MsgType::Run as u8, 1).is_err());
    }
}
