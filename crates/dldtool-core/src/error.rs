//! Error model and protocol status codes for BES download communication.
//!
//! When the target ROM bootloader or RAM programmer replies to a host command,
//! the first payload byte carries an 8-bit status code (`ErrCode`). Certain
//! codes represent fatal image/signature validation failures that cannot be
//! recovered by retrying over the serial link, whereas transient framing or
//! timeout failures can be retried after flushing the input buffer.

use std::fmt;

/// Protocol error codes returned in device ACK/reply payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ErrCode {
    None = 0x00,
    Len = 0x01,
    Checksum = 0x02,
    NotSync = 0x03,
    NotSec = 0x04,
    SyncWord = 0x05,
    SysCmd = 0x06,
    DataAddr = 0x07,
    DataLen = 0x08,
    AccessRight = 0x09,
    TypeInvalid = 0x0F,

    // Boot struct validation errors (0x11..=0x1E)
    BootMagic = 0x11,
    BootSec = 0x12,
    BootHashType = 0x13,
    BootKeyType = 0x14,
    BootKeyLen = 0x15,
    BootSigLen = 0x16,
    BootSig = 0x17,
    BootCrc = 0x18,
    BootLen = 0x19,
    SigCodeSize = 0x1A,
    SigSigLen = 0x1B,
    SigInfoMissing = 0x1C,
    BootKeyId = 0x1D,
    BootHash = 0x1E,

    // Code download / verification status (0x20..=0x32)
    CodeOk = 0x20,
    BootMissing = 0x21,
    CodeSizeSig = 0x22,
    CodeAddrSize = 0x23,
    CodeInfoMissing = 0x24,
    CodeCrc = 0x25,
    CodeSig = 0x26,
    CodeVer = 0x27,
    CodeMissing = 0x31,
    Version = 0x32,

    // Flash erase / burn status (0x60..=0x6A)
    BurnOk = 0x60,
    SectorSize = 0x61,
    SectorSeqOverflow = 0x62,
    BurnInfoMissing = 0x63,
    SectorDataLen = 0x64,
    SectorDataCrc = 0x65,
    SectorSeq = 0x66,
    EraseFlsh = 0x67,
    BurnFlsh = 0x68,
    VerifyFlsh = 0x69,
    FlashCmd = 0x6A,

    // Framing / transport level mismatches (0xE1..=0xE3)
    TypeMismatched = 0xE1,
    SeqMismatched = 0xE2,
    BufTooSmall = 0xE3,

    Internal = 0xFF,
}

impl ErrCode {
    /// Convert a raw byte into a known `ErrCode`, if defined by the wire protocol.
    pub fn from_u8(code: u8) -> Option<Self> {
        match code {
            0x00 => Some(Self::None),
            0x01 => Some(Self::Len),
            0x02 => Some(Self::Checksum),
            0x03 => Some(Self::NotSync),
            0x04 => Some(Self::NotSec),
            0x05 => Some(Self::SyncWord),
            0x06 => Some(Self::SysCmd),
            0x07 => Some(Self::DataAddr),
            0x08 => Some(Self::DataLen),
            0x09 => Some(Self::AccessRight),
            0x0F => Some(Self::TypeInvalid),
            0x11 => Some(Self::BootMagic),
            0x12 => Some(Self::BootSec),
            0x13 => Some(Self::BootHashType),
            0x14 => Some(Self::BootKeyType),
            0x15 => Some(Self::BootKeyLen),
            0x16 => Some(Self::BootSigLen),
            0x17 => Some(Self::BootSig),
            0x18 => Some(Self::BootCrc),
            0x19 => Some(Self::BootLen),
            0x1A => Some(Self::SigCodeSize),
            0x1B => Some(Self::SigSigLen),
            0x1C => Some(Self::SigInfoMissing),
            0x1D => Some(Self::BootKeyId),
            0x1E => Some(Self::BootHash),
            0x20 => Some(Self::CodeOk),
            0x21 => Some(Self::BootMissing),
            0x22 => Some(Self::CodeSizeSig),
            0x23 => Some(Self::CodeAddrSize),
            0x24 => Some(Self::CodeInfoMissing),
            0x25 => Some(Self::CodeCrc),
            0x26 => Some(Self::CodeSig),
            0x27 => Some(Self::CodeVer),
            0x31 => Some(Self::CodeMissing),
            0x32 => Some(Self::Version),
            0x60 => Some(Self::BurnOk),
            0x61 => Some(Self::SectorSize),
            0x62 => Some(Self::SectorSeqOverflow),
            0x63 => Some(Self::BurnInfoMissing),
            0x64 => Some(Self::SectorDataLen),
            0x65 => Some(Self::SectorDataCrc),
            0x66 => Some(Self::SectorSeq),
            0x67 => Some(Self::EraseFlsh),
            0x68 => Some(Self::BurnFlsh),
            0x69 => Some(Self::VerifyFlsh),
            0x6A => Some(Self::FlashCmd),
            0xE1 => Some(Self::TypeMismatched),
            0xE2 => Some(Self::SeqMismatched),
            0xE3 => Some(Self::BufTooSmall),
            0xFF => Some(Self::Internal),
            _ => None,
        }
    }

    /// Canonical symbolic name for this protocol status code.
    pub fn name(self) -> &'static str {
        err_code_name(self as u8)
    }

    /// Returns `true` if this status code indicates success (`ERR_NONE`, `ERR_CODE_OK`, `ERR_BURN_OK`).
    pub fn is_ok(self) -> bool {
        matches!(self, Self::None | Self::CodeOk | Self::BurnOk)
    }

    /// Returns `true` if the error represents an unrecoverable image magic or
    /// cryptographic signature failure that must abort immediately without retry.
    pub fn is_critical(self) -> bool {
        is_critical_err_code(self as u8)
    }
}

impl fmt::Display for ErrCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (0x{:02X})", self.name(), *self as u8)
    }
}

/// Look up the symbolic name of any raw protocol error byte `0x00..=0xFF`.
pub fn err_code_name(code: u8) -> &'static str {
    match code {
        0x00 => "ERR_NONE",
        0x01 => "ERR_LEN",
        0x02 => "ERR_CHECKSUM",
        0x03 => "ERR_NOT_SYNC",
        0x04 => "ERR_NOT_SEC",
        0x05 => "ERR_SYNC_WORD",
        0x06 => "ERR_SYS_CMD",
        0x07 => "ERR_DATA_ADDR",
        0x08 => "ERR_DATA_LEN",
        0x09 => "ERR_ACCESS_RIGHT",
        0x0F => "ERR_TYPE_INVALID",
        0x11 => "ERR_BOOT_MAGIC",
        0x12 => "ERR_BOOT_SEC",
        0x13 => "ERR_BOOT_HASH_TYPE",
        0x14 => "ERR_BOOT_KEY_TYPE",
        0x15 => "ERR_BOOT_KEY_LEN",
        0x16 => "ERR_BOOT_SIG_LEN",
        0x17 => "ERR_BOOT_SIG",
        0x18 => "ERR_BOOT_CRC",
        0x19 => "ERR_BOOT_LEN",
        0x1A => "ERR_SIG_CODE_SIZE",
        0x1B => "ERR_SIG_SIG_LEN",
        0x1C => "ERR_SIG_INFO_MISSING",
        0x1D => "ERR_BOOT_KEY_ID",
        0x1E => "ERR_BOOT_HASH",
        0x20 => "ERR_CODE_OK",
        0x21 => "ERR_BOOT_MISSING",
        0x22 => "ERR_CODE_SIZE_SIG",
        0x23 => "ERR_CODE_ADDR_SIZE",
        0x24 => "ERR_CODE_INFO_MISSING",
        0x25 => "ERR_CODE_CRC",
        0x26 => "ERR_CODE_SIG",
        0x27 => "ERR_CODE_VER",
        0x31 => "ERR_CODE_MISSING",
        0x32 => "ERR_VERSION",
        0x60 => "ERR_BURN_OK",
        0x61 => "ERR_SECTOR_SIZE",
        0x62 => "ERR_SECTOR_SEQ_OVERFLOW",
        0x63 => "ERR_BURN_INFO_MISSING",
        0x64 => "ERR_SECTOR_DATA_LEN",
        0x65 => "ERR_SECTOR_DATA_CRC",
        0x66 => "ERR_SECTOR_SEQ",
        0x67 => "ERR_ERASE_FLSH",
        0x68 => "ERR_BURN_FLSH",
        0x69 => "ERR_VERIFY_FLSH",
        0x6A => "ERR_FLASH_CMD",
        0xE1 => "ERR_TYPE_MISMATCHED",
        0xE2 => "ERR_SEQ_MISMATCHED",
        0xE3 => "ERR_BUF_TOO_SMALL",
        0xFF => "ERR_INTERNAL",
        _ => "ERR_UNKNOWN",
    }
}

/// Returns `true` if the raw error code indicates a fatal boot magic or signature error.
pub fn is_critical_err_code(code: u8) -> bool {
    matches!(code, 0x11 | 0x17 | 0x26)
}

/// Unified error type across the protocol, parser, and transport layers.
#[derive(Debug, thiserror::Error)]
pub enum DldError {
    #[error("checksum mismatch")]
    ChecksumMismatch,

    #[error("device returned error code 0x{code:02X} ({name})")]
    DeviceError { code: u8, name: &'static str },

    #[error("unexpected message: state=0x{state:02X}, type=0x{msg_type:02X}, len={msg_len}")]
    UnexpectedMessage {
        state: u8,
        msg_type: u8,
        msg_len: u8,
    },

    #[error("sequence mismatch: expected {expected}, got {got}")]
    SeqMismatch { expected: u8, got: u8 },

    #[error("sync error: {0}")]
    SyncError(String),

    #[error("timeout ({0}ms)")]
    Timeout(u32),

    #[error("transport error: {0}")]
    Transport(String),

    #[error("protocol error: {0}")]
    Protocol(String),

    #[error("invalid boot_struct: {0}")]
    InvalidBootStruct(String),

    #[error("invalid programmer binary: {0}")]
    InvalidProgrammer(String),

    #[error("bad magic: 0x{0:08X} (expected 0xBE57EC1C)")]
    BadMagic(u32),

    #[error("unsupported by programmer version 0x{version:04X}")]
    UnsupportedByProgrammerVersion { version: u16 },

    #[error("operation cancelled")]
    Cancelled,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Convenience result alias for `dldtool-core`.
pub type Result<T> = std::result::Result<T, DldError>;

impl DldError {
    /// Construct a `DldError::DeviceError` from a raw protocol error code byte.
    pub fn from_err_code(code: u8) -> Self {
        Self::DeviceError {
            code,
            name: err_code_name(code),
        }
    }

    /// Returns `true` if this error is transient and can be retried after flushing buffers.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::ChecksumMismatch
            | Self::Timeout(_)
            | Self::SeqMismatch { .. }
            | Self::SyncError(_)
            | Self::Transport(_)
            | Self::Io(_) => true,
            Self::DeviceError { code, .. } => !is_critical_err_code(*code),
            Self::Protocol(_) => true,
            Self::UnexpectedMessage { .. }
            | Self::InvalidBootStruct(_)
            | Self::InvalidProgrammer(_)
            | Self::BadMagic(_)
            | Self::UnsupportedByProgrammerVersion { .. }
            | Self::Cancelled => false,
        }
    }

    /// Returns `true` if this error is fatal and must abort the session immediately.
    pub fn is_critical(&self) -> bool {
        match self {
            Self::InvalidBootStruct(_)
            | Self::InvalidProgrammer(_)
            | Self::BadMagic(_)
            | Self::UnsupportedByProgrammerVersion { .. }
            | Self::Cancelled => true,
            Self::DeviceError { code, .. } => is_critical_err_code(*code),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_err_code_roundtrip_and_names() {
        assert_eq!(ErrCode::from_u8(0x00), Some(ErrCode::None));
        assert_eq!(ErrCode::from_u8(0x02), Some(ErrCode::Checksum));
        assert_eq!(ErrCode::from_u8(0x11), Some(ErrCode::BootMagic));
        assert_eq!(ErrCode::from_u8(0x17), Some(ErrCode::BootSig));
        assert_eq!(ErrCode::from_u8(0x20), Some(ErrCode::CodeOk));
        assert_eq!(ErrCode::from_u8(0x26), Some(ErrCode::CodeSig));
        assert_eq!(ErrCode::from_u8(0x60), Some(ErrCode::BurnOk));
        assert_eq!(ErrCode::from_u8(0x68), Some(ErrCode::BurnFlsh));
        assert_eq!(ErrCode::from_u8(0xE2), Some(ErrCode::SeqMismatched));
        assert_eq!(ErrCode::from_u8(0xFF), Some(ErrCode::Internal));
        assert_eq!(ErrCode::from_u8(0xAB), None);

        assert_eq!(err_code_name(0x00), "ERR_NONE");
        assert_eq!(err_code_name(0x68), "ERR_BURN_FLSH");
        assert_eq!(err_code_name(0xAB), "ERR_UNKNOWN");
    }

    #[test]
    fn test_err_code_ok_and_critical() {
        assert!(ErrCode::None.is_ok());
        assert!(ErrCode::CodeOk.is_ok());
        assert!(ErrCode::BurnOk.is_ok());
        assert!(!ErrCode::Checksum.is_ok());

        assert!(ErrCode::BootMagic.is_critical());
        assert!(ErrCode::BootSig.is_critical());
        assert!(ErrCode::CodeSig.is_critical());
        assert!(!ErrCode::Checksum.is_critical());
        assert!(!ErrCode::BurnFlsh.is_critical());
    }

    #[test]
    fn test_dld_error_retryability() {
        let timeout_err = DldError::Timeout(2000);
        assert!(timeout_err.is_retryable());
        assert!(!timeout_err.is_critical());

        let ck_err = DldError::from_err_code(ErrCode::Checksum as u8);
        assert!(ck_err.is_retryable());
        assert!(!ck_err.is_critical());

        let sig_err = DldError::from_err_code(ErrCode::BootSig as u8);
        assert!(!sig_err.is_retryable());
        assert!(sig_err.is_critical());

        let magic_err = DldError::BadMagic(0xDEADBEEF);
        assert!(!magic_err.is_retryable());
        assert!(magic_err.is_critical());
    }
}
