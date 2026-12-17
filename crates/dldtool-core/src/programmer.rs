//! `programmer.bin` RAM agent image parser and builder for tests.
//!
//! Layout of a BES `programmer.bin` image:
//! - `0..code_offset`: `boot_struct` + `code_sig_struct`
//! - `code_offset - 8..code_offset - 4`: `code_crc` (`u32` LE)
//! - `code_offset - 4..code_offset`: `code_address` (`u32` LE)
//! - `code_offset..`: ARM Thumb executable code segment + trailing `build_info` string + 4-byte tail marker

use crate::boot_struct::{self, BOOT_MAGIC_NUMBER, BootStruct, BootStructError, BuildInfo};
use crate::checksum;
use crate::error::DldError;

/// Parsed representation of a BES `programmer.bin` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgrammerBin {
    /// Parsed `boot_struct` header.
    pub header: BootStruct,
    /// Target RAM load & entry address (`code_address`).
    pub code_address: u32,
    /// Expected CRC32 stored at `code_offset - 8`.
    pub code_crc: u32,
    /// Extracted RAM executable payload.
    pub code: Vec<u8>,
    /// Optional trailing `build_info` metadata string.
    pub build_info: Option<BuildInfo>,
    /// Total byte length of the original `programmer.bin` file.
    pub file_size: usize,
}

impl ProgrammerBin {
    /// Parse a `programmer.bin` byte slice.
    pub fn parse(data: &[u8]) -> Result<Self, ProgrammerError> {
        if data.is_empty() {
            return Err(ProgrammerError::EmptyFile);
        }

        let header = boot_struct::parse_header(data)?;
        let code_offset = header.code_offset;

        if data.len() <= code_offset || code_offset < 8 {
            return Err(ProgrammerError::TooSmall);
        }

        let code_crc = u32::from_le_bytes(
            data[code_offset - 8..code_offset - 4]
                .try_into()
                .map_err(|_| ProgrammerError::TooSmall)?,
        );
        let code_address = u32::from_le_bytes(
            data[code_offset - 4..code_offset]
                .try_into()
                .map_err(|_| ProgrammerError::TooSmall)?,
        );

        let build_info = boot_struct::parse_build_info(data);

        let code_end = data.len().saturating_sub(4);
        let code = if code_end > code_offset {
            data[code_offset..code_end].to_vec()
        } else {
            Vec::new()
        };

        Ok(Self {
            header,
            code_address,
            code_crc,
            code,
            build_info,
            file_size: data.len(),
        })
    }

    /// Compute the IEEE 802.3 CRC32 of the extracted `code` segment.
    pub fn computed_code_crc(&self) -> u32 {
        checksum::crc32(&self.code)
    }

    /// Construct a valid synthetic `programmer.bin` byte vector for unit and integration testing.
    pub fn build_synthetic(code_address: u32, code_payload: &[u8], build_info_str: &str) -> Vec<u8> {
        let code_offset = boot_struct::CODE_OFFSET_V1;
        let code_crc = checksum::crc32(code_payload);

        let mut buf = vec![0u8; code_offset];
        buf[0..4].copy_from_slice(&BOOT_MAGIC_NUMBER.to_le_bytes());
        buf[4..6].copy_from_slice(&1u16.to_le_bytes()); // security = 1
        buf[6..8].copy_from_slice(&5u16.to_le_bytes()); // version = 5
        buf[12..16].copy_from_slice(&code_address.to_le_bytes());

        buf[code_offset - 8..code_offset - 4].copy_from_slice(&code_crc.to_le_bytes());
        buf[code_offset - 4..code_offset].copy_from_slice(&code_address.to_le_bytes());

        buf.extend_from_slice(code_payload);
        if !build_info_str.is_empty() {
            buf.push(0);
            buf.extend_from_slice(build_info_str.as_bytes());
            buf.push(0);
        }
        // 4-byte tail magic marker
        buf.extend_from_slice(&0x0410_061Cu32.to_le_bytes());
        buf
    }
}

/// Errors returned when parsing a `programmer.bin` file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProgrammerError {
    #[error("empty programmer file")]
    EmptyFile,
    #[error(transparent)]
    BootStruct(#[from] BootStructError),
    #[error("file too small for boot_struct header")]
    TooSmall,
}

impl From<ProgrammerError> for DldError {
    fn from(err: ProgrammerError) -> Self {
        match err {
            ProgrammerError::BootStruct(BootStructError::BadMagic(m)) => DldError::BadMagic(m),
            other => DldError::InvalidProgrammer(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_programmer_parse_synthetic() {
        let sample_code = vec![0xAAu8; 256];
        let raw = ProgrammerBin::build_synthetic(
            0x0411_1CFC,
            &sample_code,
            "Feb 16 2025 17:39:05 5e08e9ce3d:programmer",
        );

        let pgm = ProgrammerBin::parse(&raw).unwrap();
        assert_eq!(pgm.header.magic, BOOT_MAGIC_NUMBER);
        assert_eq!(pgm.code_address, 0x0411_1CFC);
        assert_eq!(pgm.code_crc, checksum::crc32(&sample_code));
        assert!(pgm.code.starts_with(&sample_code));
        assert_eq!(pgm.file_size, raw.len());

        let info = pgm.build_info.expect("expected build_info");
        assert_eq!(info.git_commit.as_deref(), Some("5e08e9ce3d"));
        assert_eq!(info.build_target.as_deref(), Some("programmer"));
    }

    #[test]
    fn test_programmer_parse_errors() {
        assert_eq!(ProgrammerBin::parse(&[]), Err(ProgrammerError::EmptyFile));

        let mut tiny = vec![0u8; 32];
        tiny[0..4].copy_from_slice(&BOOT_MAGIC_NUMBER.to_le_bytes());
        tiny[4..6].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(ProgrammerBin::parse(&tiny), Err(ProgrammerError::TooSmall));
    }
}
