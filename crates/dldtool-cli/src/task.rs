use crate::queue::{number, parse_chip_target, validate};
use anyhow::{Context, Result, ensure};
use dldtool_core::{ChipTarget, DldCommand as C, DualChipMode};
use serde::{Deserialize, Deserializer};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy)]
pub struct Word(u32);
impl<'de> Deserialize<'de> for Word {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Value {
            Integer(u32),
            Text(String),
        }
        match Value::deserialize(d)? {
            Value::Integer(v) => Ok(Self(v)),
            Value::Text(v) => number(&v).map(Self).map_err(serde::de::Error::custom),
        }
    }
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub programmer: PathBuf,
    pub baud: Option<u32>,
    pub pgm_rate: Option<u32>,
    pub sector_size_kib: Option<u32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskFile {
    device: Device,
    task: Vec<Task>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    name: String,
    ops: Vec<Operation>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
enum Operation {
    Burn {
        addr: Word,
        file: PathBuf,
        chip: Option<u8>,
        magic: Option<Word>,
        remap: Option<Word>,
        #[serde(default)]
        remap_both: bool,
    },
    EraseSector {
        addr: Word,
        len: Word,
        chip: Option<u8>,
    },
    EraseChip {
        chip: Option<u8>,
    },
    SecBurn {
        addr: Word,
        file: PathBuf,
        chip: Option<u8>,
    },
    SecErase {
        addr: Word,
        len: Word,
        chip: Option<u8>,
    },
    SecLock {
        addr: Word,
        len: Word,
    },
    #[serde(alias = "sec-reg-read")]
    SecRead {
        addr: Word,
        len: Word,
        chip: Option<u8>,
    },
    SecMagic {
        addr: Word,
        value: Word,
    },
    EfuseRead {
        page: u8,
    },
    EfuseWrite {
        page: u8,
        value: Word,
    },
    Read32 {
        addr: Word,
    },
    BulkRead {
        addr: Word,
        len: Word,
    },
    Write32 {
        addr: Word,
        value: Word,
    },
    Update32 {
        addr: Word,
        value: Word,
        mask: Word,
    },
    SetDualChip {
        chip: u8,
        mode: u8,
    },
    FlashInfo {
        chip: Option<u8>,
        addr: Option<Word>,
        #[serde(default)]
        all: bool,
    },
    FlashId {
        chip: Option<u8>,
        addr: Option<Word>,
    },
    FlashSize {
        chip: Option<u8>,
        addr: Option<Word>,
    },
    FlashUniqueId {
        chip: Option<u8>,
        addr: Option<Word>,
    },
    SectorInfo {
        addr: Word,
    },
    #[serde(alias = "get-bootmode")]
    GetBootMode,
    #[serde(alias = "set-bootmode")]
    SetBootMode {
        mode: Word,
    },
    #[serde(alias = "clr-bootmode", alias = "clear-bootmode")]
    ClearBootMode {
        mode: Word,
    },
    FlashBoot,
    Ramrun,
    Reboot,
    Shutdown,
}
impl Operation {
    fn compile(self, base: &Path) -> Result<C> {
        Ok(match self {
            Self::Burn {
                addr,
                file,
                chip,
                magic,
                remap,
                remap_both,
            } => C::Burn {
                addr: addr.0,
                file: base.join(file),
                chip,
                magic: magic.map(|w| w.0),
                remap: remap.map(|w| w.0),
                remap_both,
            },
            Self::EraseSector { addr, len, chip } => C::EraseSector {
                addr: addr.0,
                len: len.0,
                chip,
            },
            Self::EraseChip { chip } => C::EraseChip { chip },
            Self::SecBurn { addr, file, chip } => C::SecBurn {
                addr: addr.0,
                file: base.join(file),
                chip,
            },
            Self::SecErase { addr, len, chip } => C::SecErase {
                addr: addr.0,
                len: len.0,
                chip,
            },
            Self::SecLock { addr, len } => C::SecLock {
                addr: addr.0,
                len: len.0,
            },
            Self::SecRead { addr, len, chip } => {
                ensure!(
                    (1..=16).contains(&len.0),
                    "security-register read length must be 1..=16 bytes"
                );
                C::SecRegRead {
                    addr: addr.0,
                    len: len.0 as u8,
                    chip,
                }
            }
            Self::SecMagic { addr, value } => C::SecMagic {
                addr: addr.0,
                value: value.0,
            },
            Self::EfuseRead { page } => C::EfuseRead { page },
            Self::EfuseWrite { page, value } => C::EfuseWrite {
                page,
                value: value.0.try_into()?,
            },
            Self::Read32 { addr } => C::Read32 { addr: addr.0 },
            Self::BulkRead { addr, len } => C::BulkRead {
                addr: addr.0,
                len: len.0,
            },
            Self::Write32 { addr, value } => C::Write32 {
                addr: addr.0,
                value: value.0,
            },
            Self::Update32 { addr, value, mask } => C::Update32 {
                addr: addr.0,
                value: value.0,
                mask: mask.0,
            },
            Self::SetDualChip { chip, mode } => C::SetDualChip {
                chip,
                mode: DualChipMode::from_u8(mode).context("invalid dual-chip mode")?,
            },
            Self::FlashInfo { chip, addr, all } => C::FlashInfo {
                target: parse_chip_target(chip, addr.map(|w| w.0), all, ChipTarget::All, true)?,
            },
            Self::FlashId { chip, addr } => C::FlashId {
                target: parse_chip_target(chip, addr.map(|w| w.0), false, ChipTarget::Boot, false)?,
            },
            Self::FlashSize { chip, addr } => C::FlashSize {
                target: parse_chip_target(chip, addr.map(|w| w.0), false, ChipTarget::Boot, false)?,
            },
            Self::FlashUniqueId { chip, addr } => C::FlashUniqueId {
                target: parse_chip_target(chip, addr.map(|w| w.0), false, ChipTarget::Boot, false)?,
            },
            Self::SectorInfo { addr } => C::SectorInfo { addr: addr.0 },
            Self::GetBootMode => C::GetBootMode,
            Self::SetBootMode { mode } => C::SetBootMode { mode: mode.0 },
            Self::ClearBootMode { mode } => C::ClearBootMode { mode: mode.0 },
            Self::FlashBoot => C::FlashBoot,
            Self::Ramrun => C::Ramrun,
            Self::Reboot => C::Reboot,
            Self::Shutdown => C::Shutdown,
        })
    }
}
pub fn parse(text: &str, name: &str, base: &Path) -> Result<(PathBuf, Vec<C>, Device)> {
    let file: TaskFile = toml::from_str(text)?;
    let mut names = HashSet::new();
    for task in &file.task {
        ensure!(
            names.insert(&task.name),
            "duplicate task name: {}",
            task.name
        );
    }
    let selected = file
        .task
        .into_iter()
        .find(|task| task.name == name)
        .context("task not found")?;
    ensure!(!selected.ops.is_empty(), "task has no operations");
    let commands = selected
        .ops
        .into_iter()
        .map(|op| op.compile(base))
        .collect::<Result<Vec<_>>>()?;
    for command in &commands {
        validate(command)?;
    }
    Ok((base.join(&file.device.programmer), commands, file.device))
}
pub fn load(path: &Path, name: &str) -> Result<(PathBuf, Vec<C>, Device)> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("read task file {}", path.display()))?;
    parse(&text, name, path.parent().unwrap_or_else(|| Path::new(".")))
}
