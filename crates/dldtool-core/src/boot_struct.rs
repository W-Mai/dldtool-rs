//! BES `boot_struct` v1, v2, v3, and v4+ binary header and signature structures.
//!
//! Every `programmer.bin` and secure-boot firmware image starts with a 16-byte
//! header whose first 4 bytes equal `BOOT_MAGIC_NUMBER` (`0xBE57EC1C`, stored
//! little-endian as `1C EC 57 BE`).

use crate::error::DldError;

/// Magic number stored at offset `0x00` of a programmer `boot_struct` header.
pub const BOOT_MAGIC_NUMBER: u32 = 0xBE57_EC1C;

/// Non-programmer firmware image default magic (`0xFFFFFFFF`).
pub const BOOT_NON_PROGRAMMER_MAGIC: u32 = 0xFFFF_FFFF;

/// Flag bit indicating that secure-boot verification is enabled (`v3+`).
pub const BOOT_STRUCT_FLAG_SECURE_BOOT: u16 = 1 << 0;

/// Hash algorithm identifiers (`boot_hdr_v1_t::hash_type` / `sec_key_struct_v2_t::hash_type`).
pub const BOOT_HASH_TYPE_MD5: u8 = 1;
pub const BOOT_HASH_TYPE_SHA256: u8 = 2;

/// Public-key algorithm identifiers (`boot_hdr_v1_t::key_type`).
pub const BOOT_KEY_TYPE_RSA2048: u8 = 1;
pub const BOOT_KEY_TYPE_ECDSA192: u8 = 2;
pub const BOOT_KEY_TYPE_ECDSA256: u8 = 3;
pub const BOOT_KEY_TYPE_ED25519: u8 = 4;

/// Maximum RSA-2048 key buffer length in `v1`/`v2`/`v3` (`4 + 256 + 256 = 516`).
pub const MAX_KEY_LEN_V1: usize = 516;
/// Maximum RSA-2048 signature buffer length in `v1`/`v2`/`v3` (`256`).
pub const MAX_SIG_LEN_V1: usize = 256;
/// SHA-256 key hash length (`32`).
pub const MAX_KEY_HASH_LEN: usize = 32;

/// Maximum RSA-3072 key buffer length in `v4+` (`4 + 384 + 384 = 772`).
pub const MAX_KEY_LEN_V4: usize = 772;
/// Maximum RSA-3072 signature buffer length in `v4+` (`384`).
pub const MAX_SIG_LEN_V4: usize = 384;

/// ED25519 public key length (`32`).
pub const ED25519_KEY_LEN: usize = 32;
/// ED25519 signature length (`64`).
pub const ED25519_SIG_LEN: usize = 64;

/// Signed region byte range `(start_offset, length)` for `boot_struct_v1_t` (`0x04..0x214`).
pub const BOOT_STRUCT_V1_SIGN_OFFSET: usize = 0x04;
pub const BOOT_STRUCT_V1_SIGN_LEN: usize = 0x210;

/// Signed region byte range `(start_offset, length)` for `sec_key_struct_v2_t` (`0x04..0x224`).
pub const SEC_KEY_V2_SIGN_OFFSET: usize = 0x04;
pub const SEC_KEY_V2_SIGN_LEN: usize = 0x220;

/// Signed region byte range `(start_offset, length)` for `boot_struct_v3_t` (`0x10..0x218`).
pub const BOOT_STRUCT_V3_SIGN_OFFSET: usize = 0x10;
pub const BOOT_STRUCT_V3_SIGN_LEN: usize = 0x208;

/// Signed region byte range `(start_offset, length)` for `boot_struct_t` v4+ (`0x10..0x31C`).
pub const BOOT_STRUCT_V4_SIGN_OFFSET: usize = 0x10;
pub const BOOT_STRUCT_V4_SIGN_LEN: usize = 0x30C;

/// Code offset inside `programmer.bin` for v1/v4+ compatibility layout (`0x41C = 1052`).
pub const CODE_OFFSET_V1: usize = 0x41C;
/// Code offset inside `programmer.bin` for v2 compact layout (`0x128 = 296`).
pub const CODE_OFFSET_V2: usize = 0x128;
/// Code offset inside `programmer.bin` for v3 layout (`0x61C = 1564`).
pub const CODE_OFFSET_V3: usize = 0x61C;
/// Full v4+ `boot_struct_t` size (`0x49C = 1180`).
pub const BOOT_STRUCT_V4_SIZE: usize = 0x49C;

/// Hash algorithm enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum HashType {
    Md5 = BOOT_HASH_TYPE_MD5,
    Sha256 = BOOT_HASH_TYPE_SHA256,
}

impl HashType {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            BOOT_HASH_TYPE_MD5 => Some(Self::Md5),
            BOOT_HASH_TYPE_SHA256 => Some(Self::Sha256),
            _ => None,
        }
    }
}

/// Public-key algorithm enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum KeyType {
    Rsa2048 = BOOT_KEY_TYPE_RSA2048,
    Ecdsa192 = BOOT_KEY_TYPE_ECDSA192,
    Ecdsa256 = BOOT_KEY_TYPE_ECDSA256,
    Ed25519 = BOOT_KEY_TYPE_ED25519,
}

impl KeyType {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            BOOT_KEY_TYPE_RSA2048 => Some(Self::Rsa2048),
            BOOT_KEY_TYPE_ECDSA192 => Some(Self::Ecdsa192),
            BOOT_KEY_TYPE_ECDSA256 => Some(Self::Ecdsa256),
            BOOT_KEY_TYPE_ED25519 => Some(Self::Ed25519),
            _ => None,
        }
    }
}

/// 16-byte header for `boot_struct` v1 (`struct boot_hdr_v1_t`).
#[repr(C, packed)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootHdrV1 {
    pub magic: u32,
    pub security: u16,
    pub hash_type: u8,
    pub key_type: u8,
    pub key_len: u16,
    pub sig_len: u16,
    pub build_info_start: u32,
}

impl BootHdrV1 {
    pub fn parse(data: &[u8]) -> Result<Self, BootStructError> {
        if data.len() < 16 {
            return Err(BootStructError::TooSmall);
        }
        let magic = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        if magic != BOOT_MAGIC_NUMBER {
            return Err(BootStructError::BadMagic(magic));
        }
        Ok(Self {
            magic,
            security: u16::from_le_bytes([data[4], data[5]]),
            hash_type: data[6],
            key_type: data[7],
            key_len: u16::from_le_bytes([data[8], data[9]]),
            sig_len: u16::from_le_bytes([data[10], data[11]]),
            build_info_start: u32::from_le_bytes([data[12], data[13], data[14], data[15]]),
        })
    }
}

/// 16-byte header for `boot_struct` v2 (`struct boot_hdr_v2_t`).
#[repr(C, packed)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootHdrV2 {
    pub magic: u32,
    pub security: u16,
    pub version: u16,
    pub reserved: u32,
    pub build_info_start: u32,
}

/// 16-byte generic header for `boot_struct` v3 and v4+ (`struct boot_hdr_t`).
#[repr(C, packed)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootHdr {
    pub magic: u32,
    pub flag: u16,
    pub version: u16,
    pub reserved_008: u32,
    pub build_info_start: u32,
}

impl BootHdr {
    pub fn parse(data: &[u8]) -> Result<Self, BootStructError> {
        if data.len() < 16 {
            return Err(BootStructError::TooSmall);
        }
        let magic = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        if magic != BOOT_MAGIC_NUMBER {
            return Err(BootStructError::BadMagic(magic));
        }
        Ok(Self {
            magic,
            flag: u16::from_le_bytes([data[4], data[5]]),
            version: u16::from_le_bytes([data[6], data[7]]),
            reserved_008: u32::from_le_bytes([data[8], data[9], data[10], data[11]]),
            build_info_start: u32::from_le_bytes([data[12], data[13], data[14], data[15]]),
        })
    }
}

/// Unified parsed `boot_struct` header summary used across all versions (v1..=v5+).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootStruct {
    /// Detected structure version (`1`, `2`, `3`, `4`, `5`, ...).
    pub version: u8,
    /// Header magic word (`0xBE57EC1C`).
    pub magic: u32,
    /// Security / flag field at offset `0x04`.
    pub security: u16,
    /// Raw version word at offset `0x06`.
    pub raw_version: u16,
    /// RAM address of the trailing `build_info` string (`offset 0x0C`).
    pub build_info_start: u32,
    /// Byte offset in `programmer.bin` where the executable code segment begins.
    pub code_offset: usize,
}

impl BootStruct {
    /// Return the byte slice of `data` covered by the boot header signature for this version.
    pub fn signed_region<'a>(&self, data: &'a [u8]) -> Option<&'a [u8]> {
        let (offset, len) = match self.version {
            1 => (BOOT_STRUCT_V1_SIGN_OFFSET, BOOT_STRUCT_V1_SIGN_LEN),
            2 => (SEC_KEY_V2_SIGN_OFFSET, SEC_KEY_V2_SIGN_LEN),
            3 => (BOOT_STRUCT_V3_SIGN_OFFSET, BOOT_STRUCT_V3_SIGN_LEN),
            _ => (BOOT_STRUCT_V4_SIGN_OFFSET, BOOT_STRUCT_V4_SIGN_LEN),
        };
        data.get(offset..offset + len)
    }
}

/// Parse the `boot_struct` header at the beginning of a `programmer.bin` image.
///
/// The code offset follows the `prepare_code_msg` dispatch rules:
/// - `security == 1` (or v4+ programmer union compatible with v1): `0x41C`
/// - `security == 2`: `0x128`
/// - `security == 3`: `0x61C`
/// - Explicit v4+ when `security != 1..=3` and `ver_field >= 4`: `0x49C` (or `0x41C` when programmer uses v1 union)
pub fn parse_header(data: &[u8]) -> Result<BootStruct, BootStructError> {
    if data.len() < 16 {
        return Err(BootStructError::TooSmall);
    }

    let magic = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    if magic != BOOT_MAGIC_NUMBER {
        return Err(BootStructError::BadMagic(magic));
    }

    let security = u16::from_le_bytes([data[4], data[5]]);
    let ver_field = u16::from_le_bytes([data[6], data[7]]);
    let build_info_start = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);

    let (version, code_offset) = match security {
        0x0002 => (2, CODE_OFFSET_V2),
        0x0003 => (3, CODE_OFFSET_V3),
        0x0001 => {
            let v = if ver_field >= 2 && ver_field <= u8::MAX as u16 {
                ver_field as u8
            } else {
                1
            };
            (v, CODE_OFFSET_V1)
        }
        _ if ver_field >= 4 => (ver_field.min(u8::MAX as u16) as u8, BOOT_STRUCT_V4_SIZE),
        _ => (1, CODE_OFFSET_V1),
    };

    Ok(BootStruct {
        version,
        magic,
        security,
        raw_version: ver_field,
        build_info_start,
        code_offset,
    })
}

/// Trailing build metadata extracted from a `programmer.bin` binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildInfo {
    /// Complete raw ASCII build string (e.g. `"Feb 16 2025 17:39:05 5e08e9ce3d:programmer"`).
    pub raw: String,
    /// Timestamp portion before `<commit>:<target>`, if structured.
    pub timestamp: Option<String>,
    /// Git commit short hash (without `-dirty`), if structured.
    pub git_commit: Option<String>,
    /// Whether the `-dirty` suffix was present on the commit hash.
    pub dirty: bool,
    /// Build target name after `:` (typically `"programmer"`).
    pub build_target: Option<String>,
}

impl BuildInfo {
    /// Parse a raw build info string into structured fields if it matches
    /// `[<date/time>] <commit>[-dirty]:<target>`.
    pub fn from_raw(raw: impl Into<String>) -> Self {
        let raw = raw.into();
        let trimmed = raw.trim();

        if let Some((before_colon, target)) = trimmed.rsplit_once(':') {
            let target_clean = target
                .chars()
                .take_while(|c| c.is_ascii_graphic())
                .collect::<String>();
            // Split before_colon by last whitespace to separate timestamp and commit
            let (ts_opt, commit_part) = match before_colon.rsplit_once(' ') {
                Some((ts, commit)) => {
                    let ts_trimmed = ts.trim();
                    (
                        if ts_trimmed.is_empty() {
                            None
                        } else {
                            Some(ts_trimmed.to_string())
                        },
                        commit.trim(),
                    )
                }
                None => (None, before_colon.trim()),
            };

            let (commit_hash, dirty) = if let Some(stripped) = commit_part.strip_suffix("-dirty") {
                (stripped.to_string(), true)
            } else {
                (commit_part.to_string(), false)
            };

            if !commit_hash.is_empty() && !target_clean.is_empty() {
                return Self {
                    raw,
                    timestamp: ts_opt,
                    git_commit: Some(commit_hash),
                    dirty,
                    build_target: Some(target_clean),
                };
            }
        }

        Self {
            raw,
            timestamp: None,
            git_commit: None,
            dirty: false,
            build_target: None,
        }
    }
}

/// Scan the tail of a `programmer.bin` image for an embedded ASCII `build_info` string.
pub fn parse_build_info(data: &[u8]) -> Option<BuildInfo> {
    if data.len() < 32 {
        return None;
    }

    let start = data.len().saturating_sub(512);
    let search = &data[start..];

    // Look for a contiguous printable ASCII sequence containing ':' and at least 11 characters
    let mut i = 0;
    while i < search.len() {
        if search[i].is_ascii_graphic() || search[i] == b' ' {
            let mut end = i;
            while end < search.len()
                && (search[end].is_ascii_graphic() || search[end] == b' ')
            {
                end += 1;
            }
            let slice = &search[i..end];
            if slice.len() > 10 && slice.contains(&b':') {
                let s = String::from_utf8_lossy(slice).trim().to_string();
                if s.contains(':') && s.len() > 10 {
                    return Some(BuildInfo::from_raw(s));
                }
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }

    None
}

/// Errors returned when parsing a `boot_struct` header.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BootStructError {
    #[error("file too small for boot_struct header")]
    TooSmall,
    #[error("bad magic: 0x{0:08X}, expected 0xBE57EC1C")]
    BadMagic(u32),
}

impl From<BootStructError> for DldError {
    fn from(err: BootStructError) -> Self {
        match err {
            BootStructError::TooSmall => DldError::InvalidBootStruct(err.to_string()),
            BootStructError::BadMagic(m) => DldError::BadMagic(m),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_header_versions_and_offsets() {
        // v1 header (security = 1, ver = 1) -> code_offset = 0x41C
        let mut buf = vec![0u8; 32];
        buf[0..4].copy_from_slice(&BOOT_MAGIC_NUMBER.to_le_bytes());
        buf[4..6].copy_from_slice(&1u16.to_le_bytes());
        buf[6..8].copy_from_slice(&1u16.to_le_bytes());
        buf[12..16].copy_from_slice(&0x0411_1CFCu32.to_le_bytes());

        let hdr_v1 = parse_header(&buf).unwrap();
        assert_eq!(hdr_v1.magic, BOOT_MAGIC_NUMBER);
        assert_eq!(hdr_v1.version, 1);
        assert_eq!(hdr_v1.code_offset, 0x41C);
        assert_eq!(hdr_v1.build_info_start, 0x0411_1CFC);

        // v2 header (security = 2) -> code_offset = 0x128
        buf[4..6].copy_from_slice(&2u16.to_le_bytes());
        let hdr_v2 = parse_header(&buf).unwrap();
        assert_eq!(hdr_v2.version, 2);
        assert_eq!(hdr_v2.code_offset, 0x128);

        // v3 header (security = 3) -> code_offset = 0x61C
        buf[4..6].copy_from_slice(&3u16.to_le_bytes());
        let hdr_v3 = parse_header(&buf).unwrap();
        assert_eq!(hdr_v3.version, 3);
        assert_eq!(hdr_v3.code_offset, 0x61C);

        // v4+ explicit header (security = 0, ver = 4) -> code_offset = 0x49C
        buf[4..6].copy_from_slice(&0u16.to_le_bytes());
        buf[6..8].copy_from_slice(&4u16.to_le_bytes());
        let hdr_v4 = parse_header(&buf).unwrap();
        assert_eq!(hdr_v4.version, 4);
        assert_eq!(hdr_v4.code_offset, 0x49C);
    }

    #[test]
    fn test_parse_header_errors() {
        assert_eq!(parse_header(&[0u8; 8]), Err(BootStructError::TooSmall));
        let mut bad = [0u8; 16];
        bad[0..4].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        assert_eq!(
            parse_header(&bad),
            Err(BootStructError::BadMagic(0xDEAD_BEEF))
        );
    }

    #[test]
    fn test_build_info_parsing() {
        let mut image = vec![0u8; 128];
        let info_str = b"Feb 16 2025 17:39:05 5e08e9ce3d-dirty:programmer\0";
        let pos = image.len() - info_str.len() - 4;
        image[pos..pos + info_str.len()].copy_from_slice(info_str);

        let info = parse_build_info(&image).expect("should find build_info");
        assert_eq!(
            info.raw,
            "Feb 16 2025 17:39:05 5e08e9ce3d-dirty:programmer"
        );
        assert_eq!(info.timestamp.as_deref(), Some("Feb 16 2025 17:39:05"));
        assert_eq!(info.git_commit.as_deref(), Some("5e08e9ce3d"));
        assert!(info.dirty);
        assert_eq!(info.build_target.as_deref(), Some("programmer"));
    }
}
