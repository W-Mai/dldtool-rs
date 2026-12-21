use crate::cli::StagePlan;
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
    programmer: Option<PathBuf>,
    #[serde(default)]
    ops: Vec<Operation>,
    #[serde(default)]
    stages: Vec<TaskStage>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskStage {
    programmer: PathBuf,
    #[serde(alias = "pgm-rate")]
    pgm_rate: Option<u32>,
    #[serde(alias = "sector-size-kib")]
    sector_size_kib: Option<u32>,
    ops: Vec<Operation>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
enum Operation {
    Programmer {
        file: PathBuf,
        #[serde(alias = "pgm-rate")]
        pgm_rate: Option<u32>,
        #[serde(alias = "sector-size-kib")]
        sector_size_kib: Option<u32>,
    },
    Burn {
        addr: Word,
        file: PathBuf,
        chip: Option<u8>,
        #[serde(alias = "dual-chip", alias = "dual")]
        dual_chip: Option<u8>,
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
        #[serde(alias = "dual-chip", alias = "dual")]
        dual_chip: Option<u8>,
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
        chip: Option<u8>,
        addr: Option<Word>,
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
    fn compile(self, base: &Path) -> Result<Vec<C>> {
        Ok(match self {
            Self::Programmer { .. } => {
                anyhow::bail!("programmer switch must be handled at stage level")
            }
            Self::Burn {
                addr,
                file,
                chip,
                dual_chip,
                magic,
                remap,
                remap_both,
            } => {
                let mut out = Vec::with_capacity(2);
                let cmd_chip = if let Some(mode) = dual_chip {
                    let mode =
                        DualChipMode::from_u8(mode).context("dual-chip mode must be 0,1 or 2")?;
                    let target = chip.map(ChipTarget::Index).unwrap_or(ChipTarget::Boot);
                    out.push(C::ConfigureDualChip { target, mode });
                    None
                } else {
                    chip
                };
                out.push(C::Burn {
                    addr: addr.0,
                    file: base.join(file),
                    chip: cmd_chip,
                    magic: magic.map(|w| w.0),
                    remap: remap.map(|w| w.0),
                    remap_both,
                });
                out
            }
            Self::EraseSector { addr, len, chip } => vec![C::EraseSector {
                addr: addr.0,
                len: len.0,
                chip,
            }],
            Self::EraseChip { chip } => vec![C::EraseChip { chip }],
            Self::SecBurn {
                addr,
                file,
                chip,
                dual_chip,
            } => {
                let mut out = Vec::with_capacity(2);
                let cmd_chip = if let Some(mode) = dual_chip {
                    let mode =
                        DualChipMode::from_u8(mode).context("dual-chip mode must be 0,1 or 2")?;
                    let target = chip.map(ChipTarget::Index).unwrap_or(ChipTarget::Boot);
                    out.push(C::ConfigureDualChip { target, mode });
                    None
                } else {
                    chip
                };
                out.push(C::SecBurn {
                    addr: addr.0,
                    file: base.join(file),
                    chip: cmd_chip,
                });
                out
            }
            Self::SecErase { addr, len, chip } => vec![C::SecErase {
                addr: addr.0,
                len: len.0,
                chip,
            }],
            Self::SecLock { addr, len } => vec![C::SecLock {
                addr: addr.0,
                len: len.0,
            }],
            Self::SecRead { addr, len, chip } => {
                ensure!(
                    (1..=16).contains(&len.0),
                    "security-register read length must be 1..=16 bytes"
                );
                vec![C::SecRegRead {
                    addr: addr.0,
                    len: len.0 as u8,
                    chip,
                }]
            }
            Self::SecMagic { addr, value } => vec![C::SecMagic {
                addr: addr.0,
                value: value.0,
            }],
            Self::EfuseRead { page } => vec![C::EfuseRead { page }],
            Self::EfuseWrite { page, value } => vec![C::EfuseWrite {
                page,
                value: value.0.try_into()?,
            }],
            Self::Read32 { addr } => vec![C::Read32 { addr: addr.0 }],
            Self::BulkRead { addr, len } => vec![C::BulkRead {
                addr: addr.0,
                len: len.0,
            }],
            Self::Write32 { addr, value } => vec![C::Write32 {
                addr: addr.0,
                value: value.0,
            }],
            Self::Update32 { addr, value, mask } => vec![C::Update32 {
                addr: addr.0,
                value: value.0,
                mask: mask.0,
            }],
            Self::SetDualChip { chip, addr, mode } => {
                let mode = DualChipMode::from_u8(mode).context("invalid dual-chip mode")?;
                if let (Some(chip), None) = (chip, addr) {
                    vec![C::SetDualChip { chip, mode }]
                } else {
                    let target =
                        parse_chip_target(chip, addr.map(|w| w.0), false, ChipTarget::Boot, false)?;
                    vec![C::ConfigureDualChip { target, mode }]
                }
            }
            Self::FlashInfo { chip, addr, all } => vec![C::FlashInfo {
                target: parse_chip_target(chip, addr.map(|w| w.0), all, ChipTarget::All, true)?,
            }],
            Self::FlashId { chip, addr } => vec![C::FlashId {
                target: parse_chip_target(chip, addr.map(|w| w.0), false, ChipTarget::Boot, false)?,
            }],
            Self::FlashSize { chip, addr } => vec![C::FlashSize {
                target: parse_chip_target(chip, addr.map(|w| w.0), false, ChipTarget::Boot, false)?,
            }],
            Self::FlashUniqueId { chip, addr } => vec![C::FlashUniqueId {
                target: parse_chip_target(chip, addr.map(|w| w.0), false, ChipTarget::Boot, false)?,
            }],
            Self::SectorInfo { addr } => vec![C::SectorInfo { addr: addr.0 }],
            Self::GetBootMode => vec![C::GetBootMode],
            Self::SetBootMode { mode } => vec![C::SetBootMode { mode: mode.0 }],
            Self::ClearBootMode { mode } => vec![C::ClearBootMode { mode: mode.0 }],
            Self::FlashBoot => vec![C::FlashBoot],
            Self::Ramrun => vec![C::Ramrun],
            Self::Reboot => vec![C::Reboot],
            Self::Shutdown => vec![C::Shutdown],
        })
    }
}
pub type StageCommands = Vec<StagePlan>;

fn validate_stage_overrides(pgm_rate: Option<u32>, sector_size_kib: Option<u32>) -> Result<()> {
    ensure!(pgm_rate.unwrap_or(921600) > 0, "baud rate must be positive");
    ensure!(
        matches!(sector_size_kib.unwrap_or(4), 4 | 16 | 32 | 64 | 128),
        "sector size must be 4,16,32,64 or 128 KiB"
    );
    Ok(())
}

pub fn parse_stages(text: &str, name: &str, base: &Path) -> Result<(StageCommands, Device)> {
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
    ensure!(
        !(selected.ops.is_empty() && selected.stages.is_empty()),
        "task has no operations"
    );
    ensure!(
        selected.ops.is_empty() || selected.stages.is_empty(),
        "task cannot mix top-level ops with stages"
    );
    let mut stages = Vec::new();
    if !selected.stages.is_empty() {
        for stage in selected.stages {
            ensure!(!stage.ops.is_empty(), "task stage has no operations");
            validate_stage_overrides(stage.pgm_rate, stage.sector_size_kib)?;
            let mut cmds = Vec::with_capacity(stage.ops.len());
            for op in stage.ops {
                ensure!(
                    !matches!(op, Operation::Programmer { .. }),
                    "nested programmer switch inside [[task.stages]] is not allowed"
                );
                cmds.extend(op.compile(base)?);
            }
            for command in &cmds {
                validate(command)?;
            }
            stages.push(StagePlan {
                programmer: base.join(stage.programmer),
                commands: cmds,
                pgm_rate: stage.pgm_rate,
                sector_size_kib: stage.sector_size_kib,
            });
        }
    } else {
        let mut current_pgm = base.join(
            selected
                .programmer
                .as_ref()
                .unwrap_or(&file.device.programmer),
        );
        let mut current_rate = None;
        let mut current_sec = None;
        let mut cmds = Vec::with_capacity(selected.ops.len());
        for op in selected.ops {
            if let Operation::Programmer {
                file: next_pgm,
                pgm_rate,
                sector_size_kib,
            } = op
            {
                ensure!(
                    !cmds.is_empty(),
                    "programmer operation requires preceding commands in the current stage"
                );
                validate_stage_overrides(pgm_rate, sector_size_kib)?;
                for command in &cmds {
                    validate(command)?;
                }
                stages.push(StagePlan {
                    programmer: current_pgm,
                    commands: std::mem::take(&mut cmds),
                    pgm_rate: current_rate,
                    sector_size_kib: current_sec,
                });
                current_pgm = base.join(next_pgm);
                current_rate = pgm_rate;
                current_sec = sector_size_kib;
            } else {
                cmds.extend(op.compile(base)?);
            }
        }
        ensure!(
            !cmds.is_empty(),
            "trailing programmer stage has no operations"
        );
        for command in &cmds {
            validate(command)?;
        }
        stages.push(StagePlan {
            programmer: current_pgm,
            commands: cmds,
            pgm_rate: current_rate,
            sector_size_kib: current_sec,
        });
    }
    Ok((stages, file.device))
}
pub fn load_stages(path: &Path, name: &str) -> Result<(StageCommands, Device)> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("read task file {}", path.display()))?;
    parse_stages(&text, name, path.parent().unwrap_or_else(|| Path::new(".")))
}
pub fn parse(text: &str, name: &str, base: &Path) -> Result<(PathBuf, Vec<C>, Device)> {
    let (mut stages, device) = parse_stages(text, name, base)?;
    let stage = stages.remove(0);
    Ok((stage.programmer, stage.commands, device))
}
pub fn load(path: &Path, name: &str) -> Result<(PathBuf, Vec<C>, Device)> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("read task file {}", path.display()))?;
    parse(&text, name, path.parent().unwrap_or_else(|| Path::new(".")))
}
