//! Unified intermediate representation (`DldCommand`) for queued device operations.
//!
//! All CLI modes (subcommands, `run`, `task`, and `legacy`) as well as programmatic
//! callers produce a `Vec<DldCommand>` that `DldContext::main_loop` executes in order.

use std::path::PathBuf;

/// Dual-chip NOR flash configuration mode (`--set-dual-chip <0|1|2>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DualChipMode {
    /// Single-chip mode (`0`: `dual_flash = 0, dual_sec_reg = 0`).
    Disabled = 0,
    /// Dual-chip flash enabled (`1`: `dual_flash = 1, dual_sec_reg = 0`).
    Flash = 1,
    /// Dual-chip flash + security register enabled (`2`: `dual_flash = 1, dual_sec_reg = 1`).
    FlashAndSecReg = 2,
}

impl DualChipMode {
    /// Parse a raw numeric mode (`0`, `1`, or `2`).
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Disabled),
            1 => Some(Self::Flash),
            2 => Some(Self::FlashAndSecReg),
            _ => None,
        }
    }

    /// Return `(dual_flash, dual_sec_reg)` flags for `FLASH_CMD_SET_DUAL_CHIP`.
    pub const fn flags(self) -> (u8, u8) {
        match self {
            Self::Disabled => (0, 0),
            Self::Flash => (1, 0),
            Self::FlashAndSecReg => (1, 1),
        }
    }
}

/// A single queued operation to execute on the target BES device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DldCommand {
    EraseTarget {
        target: crate::ChipTarget,
    },
    ConfigureDualChip {
        target: crate::ChipTarget,
        mode: DualChipMode,
    },
    FlashId {
        target: crate::ChipTarget,
    },
    FlashSize {
        target: crate::ChipTarget,
    },
    FlashUniqueId {
        target: crate::ChipTarget,
    },
    FlashInfo {
        target: crate::ChipTarget,
    },
    SectorInfo {
        addr: u32,
    },
    LegacyImage(crate::image::LegacyImage),
    PreparedImage(crate::image::PreparedImage),
    ImageMagic {
        security: bool,
        addr: u32,
        value: u32,
    },
    /// Burn a firmware file from disk at `addr`.
    Burn {
        addr: u32,
        file: PathBuf,
        /// Controller presence is checked against the programmer's capability bitmap.
        chip: Option<u8>,
        /// Optional custom magic value to write after burning.
        magic: Option<u32>,
        /// Optional OTA remap offset.
        remap: Option<u32>,
        /// Whether to burn both primary and remapped partitions.
        remap_both: bool,
    },
    /// Burn an in-memory firmware byte buffer at `addr` (used by WASM / embedded callers).
    BurnBytes {
        addr: u32,
        data: Vec<u8>,
        chip: Option<u8>,
        magic: Option<u32>,
        remap: Option<u32>,
        remap_both: bool,
    },
    /// Erase a flash sector range (`addr..addr + len`).
    EraseSector {
        addr: u32,
        len: u32,
        chip: Option<u8>,
    },
    /// Erase an entire flash chip.
    EraseChip {
        chip: Option<u8>,
    },
    /// Burn security register data from a file.
    SecBurn {
        addr: u32,
        file: PathBuf,
        chip: Option<u8>,
    },
    /// Burn security register data from an in-memory byte slice.
    SecBurnBytes {
        addr: u32,
        data: Vec<u8>,
        chip: Option<u8>,
    },
    /// Erase a security register range.
    SecErase {
        addr: u32,
        len: u32,
        chip: Option<u8>,
    },
    /// Lock a security register range permanently.
    SecLock {
        addr: u32,
        len: u32,
    },
    /// Read up to 16 bytes from a security register range (`FLASH_CMD_SEC_REG_READ`).
    SecRegRead {
        addr: u32,
        len: u8,
        chip: Option<u8>,
    },
    /// Write a 32-bit magic word into a security register address.
    SecMagic {
        addr: u32,
        value: u32,
    },
    /// Load and run `programmer.bin` in RAM without performing flash operations.
    Ramrun,
    /// Read a 16-bit eFuse page.
    EfuseRead {
        page: u8,
    },
    /// Program a 16-bit eFuse page.
    EfuseWrite {
        page: u8,
        value: u16,
    },
    /// Read a 32-bit word from memory.
    Read32 {
        addr: u32,
    },
    /// Bulk-read an arbitrary byte range from memory/Flash (`TYPE_BULK_READ`).
    BulkRead {
        addr: u32,
        len: u32,
    },
    /// Write a 32-bit word to memory.
    Write32 {
        addr: u32,
        value: u32,
    },
    /// Read-modify-write a 32-bit word in memory using `mask`.
    Update32 {
        addr: u32,
        value: u32,
        mask: u32,
    },
    /// Configure dual-chip flash mode for subsequent operations.
    SetDualChip {
        chip: u8,
        mode: DualChipMode,
    },
    /// Query current software bootmode flags (`SYS_CMD_GET_BOOTMODE`).
    GetBootMode,
    /// Set software bootmode flags (`SYS_CMD_SET_BOOTMODE`).
    SetBootMode {
        mode: u32,
    },
    /// Clear software bootmode flags (`SYS_CMD_CLR_BOOTMODE`).
    ClearBootMode {
        mode: u32,
    },
    /// Boot directly from flash after operations complete (`SYS_CMD_FLASH_BOOT`).
    FlashBoot,
    /// Reboot the target chip after operations complete.
    Reboot,
    /// Shutdown the target chip after operations complete.
    Shutdown,
}

impl DldCommand {
    pub fn validate(&self) -> Result<(), crate::DldError> {
        use crate::DldError;
        let invalid = || DldError::Protocol("invalid command range or options".into());
        let (addr, len, chip) = match self {
            Self::EraseTarget { target } | Self::FlashInfo { target } => {
                return target.validate(true);
            }
            Self::ConfigureDualChip { target, .. }
            | Self::FlashId { target }
            | Self::FlashSize { target }
            | Self::FlashUniqueId { target } => return target.validate(false),
            Self::SectorInfo { .. } => return Ok(()),
            Self::LegacyImage(image) => return image.validate(),
            Self::PreparedImage(image) => return image.validate(),
            Self::ImageMagic { addr, .. } => (*addr, 4, None),
            Self::BurnBytes {
                addr,
                data,
                chip,
                magic,
                remap,
                remap_both,
            } => {
                let len = u32::try_from(data.len()).map_err(|_| invalid())?;
                if (*remap_both && remap.is_none()) || (magic.is_some() && len < 4) {
                    return Err(invalid());
                }
                if let Some(offset) = remap {
                    addr.checked_add(*offset)
                        .and_then(|a| a.checked_add(len.saturating_sub(1)))
                        .ok_or_else(invalid)?;
                }
                (*addr, len as usize, *chip)
            }
            Self::SecBurnBytes { addr, data, chip } => (*addr, data.len(), *chip),
            Self::EraseSector { addr, len, chip } | Self::SecErase { addr, len, chip } => {
                (*addr, *len as usize, *chip)
            }
            Self::BulkRead { addr, len } => (*addr, *len as usize, None),
            Self::SecRegRead { addr, len, chip } => {
                if *len == 0 || *len > 16 {
                    return Err(invalid());
                }
                (*addr, *len as usize, *chip)
            }
            Self::SecLock { addr, len } => (*addr, *len as usize, None),
            Self::Read32 { addr }
            | Self::Write32 { addr, .. }
            | Self::Update32 { addr, .. }
            | Self::SecMagic { addr, .. } => (*addr, 4, None),
            Self::EraseChip { chip } => (0, 1, *chip),
            Self::SetDualChip { chip, .. } => (0, 1, Some(*chip)),
            Self::Burn {
                chip,
                remap,
                remap_both,
                ..
            } => {
                if *remap_both && remap.is_none() {
                    return Err(invalid());
                }
                (0, 1, *chip)
            }
            Self::SecBurn { chip, .. } => (0, 1, *chip),
            _ => (0, 1, None),
        };
        let len = u32::try_from(len).map_err(|_| invalid())?;
        if len == 0
            || addr.checked_add(len - 1).is_none()
            || chip.is_some_and(|n| n >= crate::MAX_FLASH_CONTROLLERS)
        {
            return Err(invalid());
        }
        Ok(())
    }

    /// Resolve every input before the first device write, including later queue entries.
    pub fn resolve_files(commands: &[Self]) -> Result<Vec<Self>, crate::DldError> {
        crate::image::prepare_commands(commands)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dual_chip_mode_roundtrip_and_flags() {
        assert_eq!(DualChipMode::from_u8(0), Some(DualChipMode::Disabled));
        assert_eq!(DualChipMode::from_u8(1), Some(DualChipMode::Flash));
        assert_eq!(DualChipMode::from_u8(2), Some(DualChipMode::FlashAndSecReg));
        assert_eq!(DualChipMode::from_u8(3), None);

        assert_eq!(DualChipMode::Disabled.flags(), (0, 0));
        assert_eq!(DualChipMode::Flash.flags(), (1, 0));
        assert_eq!(DualChipMode::FlashAndSecReg.flags(), (1, 1));
    }
}
