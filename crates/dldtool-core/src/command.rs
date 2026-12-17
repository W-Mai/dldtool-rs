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
    /// Burn a firmware file from disk at `addr`.
    Burn {
        addr: u32,
        file: PathBuf,
        /// Target flash chip index (`0` or `1`) for dual-chip setups.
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
    EraseChip { chip: Option<u8> },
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
    SecLock { addr: u32, len: u32 },
    /// Write a 32-bit magic word into a security register address.
    SecMagic { addr: u32, value: u32 },
    /// Load and run `programmer.bin` in RAM without performing flash operations.
    Ramrun,
    /// Read a 16-bit eFuse page.
    EfuseRead { page: u8 },
    /// Program a 16-bit eFuse page.
    EfuseWrite { page: u8, value: u16 },
    /// Read a 32-bit word from memory.
    Read32 { addr: u32 },
    /// Write a 32-bit word to memory.
    Write32 { addr: u32, value: u32 },
    /// Read-modify-write a 32-bit word in memory using `mask`.
    Update32 { addr: u32, value: u32, mask: u32 },
    /// Configure dual-chip flash mode for subsequent operations.
    SetDualChip { chip: u8, mode: DualChipMode },
    /// Reboot the target chip after operations complete.
    Reboot,
    /// Shutdown the target chip after operations complete.
    Shutdown,
}

impl DldCommand {
    /// Resolve every input before the first device write, including later queue entries.
    pub fn resolve_files(commands: &[Self]) -> Result<Vec<Self>, crate::DldError> {
        commands
            .iter()
            .map(|command| {
                Ok(match command {
                    Self::Burn {
                        addr,
                        file,
                        chip,
                        magic,
                        remap,
                        remap_both,
                    } => Self::BurnBytes {
                        addr: *addr,
                        data: std::fs::read(file)?,
                        chip: *chip,
                        magic: *magic,
                        remap: *remap,
                        remap_both: *remap_both,
                    },
                    Self::SecBurn { addr, file, chip } => Self::SecBurnBytes {
                        addr: *addr,
                        data: std::fs::read(file)?,
                        chip: *chip,
                    },
                    other => other.clone(),
                })
            })
            .collect()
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
