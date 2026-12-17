//! `programmer.bin` RAM agent image parser and builder for tests.
//!
//! Layout of a BES `programmer.bin` image:
//! - `0..code_offset`: `boot_struct` + `code_sig_struct`
//! - `code_offset..`: ARM Thumb executable code segment + trailing `build_info` string + 4-byte load address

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
    /// CRC32 computed over the complete transferred code segment.
    pub code_crc: u32,
    /// Extracted RAM executable payload.
    pub code: Vec<u8>,
    pub signature: Vec<u8>,
    /// Optional trailing `build_info` metadata string.
    pub build_info: Option<BuildInfo>,
    /// Total byte length of the original `programmer.bin` file.
    pub file_size: usize,
}

impl ProgrammerBin {
    /// Parse a `programmer.bin` byte slice.
    pub fn parse(data: &[u8]) -> Result<Self, ProgrammerError> {
        Self::parse_with_version(data, None)
    }

    pub fn parse_with_version(data: &[u8], version: Option<u16>) -> Result<Self, ProgrammerError> {
        if data.is_empty() {
            return Err(ProgrammerError::EmptyFile);
        }

        let mut header = boot_struct::parse_header(data)?;
        if let Some(version) = version.filter(|version| *version != 0) {
            header.version = version;
            header.code_offset = boot_struct::programmer_code_offset(version);
        }
        let code_offset = header.code_offset;

        if data.len() <= code_offset + 4 {
            return Err(ProgrammerError::TooSmall);
        }
        let code_end = data.len() - 4;
        let code_address = u32::from_le_bytes(data[code_end..].try_into().unwrap());
        let code = data[code_offset..code_end].to_vec();
        let code_crc = checksum::crc32(&code);
        let build_info = boot_struct::parse_build_info(&code);

        Ok(Self {
            header,
            code_address,
            code_crc,
            code,
            signature: data[..code_offset].to_vec(),
            build_info,
            file_size: data.len(),
        })
    }

    /// Compute the IEEE 802.3 CRC32 of the extracted `code` segment.
    pub fn computed_code_crc(&self) -> u32 {
        checksum::crc32(&self.code)
    }

    /// Construct a valid synthetic `programmer.bin` byte vector for unit and integration testing.
    pub fn build_synthetic(
        code_address: u32,
        code_payload: &[u8],
        build_info_str: &str,
    ) -> Vec<u8> {
        let code_offset = boot_struct::CODE_OFFSET_V4;

        let mut buf = vec![0u8; code_offset];
        buf[0..4].copy_from_slice(&BOOT_MAGIC_NUMBER.to_le_bytes());
        buf[4..6].copy_from_slice(&1u16.to_le_bytes()); // security = 1
        buf[6..8].copy_from_slice(&5u16.to_le_bytes()); // version = 5
        buf[12..16].copy_from_slice(&code_address.to_le_bytes());

        buf.extend_from_slice(code_payload);
        if !build_info_str.is_empty() {
            buf.push(0);
            buf.extend_from_slice(build_info_str.as_bytes());
            buf.push(0);
        }
        buf.extend_from_slice(&code_address.to_le_bytes());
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
    fn explicit_layout_override_changes_code_and_signature_boundaries() {
        for (version, offset) in [
            (1u16, 0x41C),
            (2, 0x128),
            (3, 0x41C),
            (4, 0x61C),
            (5, 0x61C),
            (0xFFFF, 0x61C),
        ] {
            let mut image = vec![0; offset];
            image[..4].copy_from_slice(&BOOT_MAGIC_NUMBER.to_le_bytes());
            image[4..6].copy_from_slice(&1u16.to_le_bytes());
            image[6..8].copy_from_slice(&5u16.to_le_bytes());
            image.extend([1, 2, 3, 4]);
            image.extend(0x0410061Cu32.to_le_bytes());
            let parsed = ProgrammerBin::parse_with_version(&image, Some(version)).unwrap();
            assert_eq!(parsed.header.version, version);
            assert_eq!(parsed.header.raw_version, 5);
            assert_eq!(parsed.code, [1, 2, 3, 4]);
            assert_eq!(parsed.signature.len(), offset);
            assert_eq!(parsed.signature[6..8], 5u16.to_le_bytes());
        }
        let raw = ProgrammerBin::build_synthetic(0x0410061C, &[1, 2, 3, 4], "");
        assert_eq!(
            ProgrammerBin::parse_with_version(&raw, Some(0)).unwrap(),
            ProgrammerBin::parse(&raw).unwrap()
        );
        let mut v1 = vec![0; 0x41C];
        v1[..4].copy_from_slice(&BOOT_MAGIC_NUMBER.to_le_bytes());
        v1[6..8].copy_from_slice(&0x0102u16.to_le_bytes());
        v1[8..12].copy_from_slice(&0x01000204u32.to_le_bytes());
        v1.extend([1, 2, 3, 4]);
        v1.extend(0x0410041Cu32.to_le_bytes());
        assert_eq!(ProgrammerBin::parse(&v1).unwrap().header.version, 1);
    }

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
        assert_eq!(pgm.code_crc, checksum::crc32(&raw[0x61C..raw.len() - 4]));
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
