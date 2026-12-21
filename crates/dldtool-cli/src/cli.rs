use crate::queue::{image_with_dual, number, pair, parse_chip_target, staged_operation_queue};
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Parser, Subcommand};
use dldtool_core::{ChipTarget, DldCommand};
use std::path::{Path, PathBuf};

#[derive(Parser, Debug)]
#[command(name = "bes-dldtool", version, about = "BES serial download tool")]
pub struct Cli {
    #[command(flatten)]
    pub options: Options,
    #[command(subcommand)]
    pub command: Command,
}
#[derive(Args, Debug, Clone, Default)]
pub struct Options {
    #[arg(short = 'b', long, global = true, value_parser = number)]
    pub baud: Option<u32>,
    #[arg(long, global = true)]
    pub pgm_rate: Option<u32>,
    #[arg(long, global = true)]
    pub sector_size_kib: Option<u32>,
    /// Maximum ROM synchronization retries; writes are not replayed.
    #[arg(long, global = true, conflicts_with = "no_retry")]
    pub retry: Option<u32>,
    #[arg(long, global = true)]
    pub no_retry: bool,
    #[arg(long, global = true)]
    pub no_sync: bool,
    #[arg(long, global = true, value_parser = parse_version)]
    pub sec_boot_ver: Option<u16>,
    #[arg(long, global = true, conflicts_with = "force_usb")]
    pub force_uart: bool,
    #[arg(long, global = true, conflicts_with = "force_uart")]
    pub force_usb: bool,
    #[arg(long, global = true)]
    pub waddr: bool,
    #[arg(long, global = true)]
    pub reboot: bool,
    #[arg(long, global = true, conflicts_with = "reboot")]
    pub flash_boot: bool,
    #[arg(long, global = true)]
    pub no_shutdown: bool,
    #[arg(short = 'v', long, visible_alias = "usb-verbose", global = true)]
    pub verbose: bool,
    /// Show the command queue without opening a serial port or reading images.
    #[arg(long, global = true)]
    pub dry_run: bool,
    /// Confirm whole-chip erase, permanent lock and eFuse writes.
    #[arg(long, global = true)]
    pub yes: bool,
}
fn parse_version(value: &str) -> std::result::Result<u16, String> {
    let value = number(value).map_err(|error| error.to_string())?;
    u16::try_from(value).map_err(|_| "secure boot version must fit 16 bits".into())
}
impl Options {
    pub fn serial_mode(&self) -> dldtool_core::SerialMode {
        if self.force_usb {
            dldtool_core::SerialMode::Usb
        } else {
            dldtool_core::SerialMode::Uart
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !(self.reboot && self.flash_boot),
            "--reboot conflicts with --flash-boot"
        );
        ensure!(
            !(self.force_uart && self.force_usb),
            "--force-uart conflicts with --force-usb"
        );
        ensure!(
            !self.waddr,
            "--waddr is unsupported: no consuming write path was found in the inspected vendor ELF; use an explicit image address to retain file bytes"
        );
        ensure!(
            self.baud.unwrap_or(921600) > 0 && self.pgm_rate.unwrap_or(921600) > 0,
            "baud rate must be positive"
        );
        ensure!(
            matches!(self.sector_size_kib.unwrap_or(4), 4 | 16 | 32 | 64 | 128),
            "sector size must be 4,16,32,64 or 128 KiB"
        );
        ensure!(
            !(self.no_retry && self.retry.is_some()),
            "--retry conflicts with --no-retry"
        );
        ensure!(
            self.retry.unwrap_or(3) <= 100,
            "retry limit must not exceed 100"
        );
        Ok(())
    }
}
#[derive(Args, Debug)]
pub struct Endpoint {
    pub port: String,
    pub programmer: PathBuf,
}
#[derive(Args, Debug)]
pub struct Images {
    #[command(flatten)]
    pub endpoint: Endpoint,
    #[arg(trailing_var_arg = true, allow_hyphen_values = true, required = true)]
    pub args: Vec<String>,
}
#[derive(Args, Debug)]
pub struct Ranges {
    #[command(flatten)]
    pub endpoint: Endpoint,
    #[arg(long = "range", required = true)]
    pub ranges: Vec<String>,
    #[arg(long)]
    pub chip: Option<u8>,
}
#[derive(Args, Debug)]
pub struct Queue {
    #[command(flatten)]
    pub endpoint: Endpoint,
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub operations: Vec<String>,
}
#[derive(Subcommand, Debug)]
pub enum Command {
    Burn(Images),
    SecBurn(Images),
    EraseSector(Ranges),
    SecErase(Ranges),
    SecRead(Ranges),
    BulkRead {
        #[command(flatten)]
        endpoint: Endpoint,
        #[arg(long = "range", required = true)]
        ranges: Vec<String>,
    },
    EraseChip {
        #[command(flatten)]
        endpoint: Endpoint,
        #[arg(long)]
        chip: Option<u8>,
    },
    FlashInfo {
        #[command(flatten)]
        endpoint: Endpoint,
        #[arg(long)]
        chip: Option<u8>,
        #[arg(long, value_parser = number)]
        addr: Option<u32>,
    },
    SectorInfo {
        #[command(flatten)]
        endpoint: Endpoint,
        #[arg(long = "addr", required = true)]
        addrs: Vec<String>,
    },
    EfuseRead {
        #[command(flatten)]
        endpoint: Endpoint,
        #[arg(long = "page", required = true)]
        pages: Vec<String>,
    },
    EfuseWrite {
        #[command(flatten)]
        endpoint: Endpoint,
        #[arg(long = "write", required = true)]
        writes: Vec<String>,
    },
    Bootmode {
        #[command(flatten)]
        endpoint: Endpoint,
        #[arg(long)]
        get: bool,
        #[arg(long = "set", value_parser = number)]
        sets: Vec<u32>,
        #[arg(long = "clear", visible_alias = "clr", value_parser = number)]
        clears: Vec<u32>,
    },
    FlashBoot {
        #[command(flatten)]
        endpoint: Endpoint,
    },
    Ramrun {
        #[command(flatten)]
        endpoint: Endpoint,
        #[arg(long = "read32")]
        reads: Vec<String>,
        #[arg(long = "write32")]
        writes: Vec<String>,
    },
    /// Ordered operations such as --erase-sector A/L --burn A:FILE --read32 A.
    Run(Queue),
    /// Migration syntax: legacy MODE PORT PROGRAMMER [OPTIONS].
    Legacy {
        mode: u8,
        #[command(flatten)]
        queue: Queue,
    },
    Task {
        port: String,
        name: String,
        #[arg(long, default_value = "tasks.toml")]
        file: PathBuf,
    },
}
#[derive(Debug, Clone, PartialEq)]
pub struct StagePlan {
    pub programmer: PathBuf,
    pub commands: Vec<DldCommand>,
    pub pgm_rate: Option<u32>,
    pub sector_size_kib: Option<u32>,
}
#[derive(Debug)]
pub struct Job {
    pub endpoint: Endpoint,
    pub commands: Vec<DldCommand>,
    pub stages: Vec<StagePlan>,
    pub options: Options,
}
fn parse_burn_stages(
    initial_programmer: &Path,
    args: &[String],
    security: bool,
) -> Result<Vec<StagePlan>> {
    let mut stages = Vec::new();
    let mut current_pgm = initial_programmer.to_path_buf();
    let mut current_rate = None;
    let mut current_sec = None;
    let mut commands = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let token = args[i].as_str();
        i += 1;
        match token {
            "--image" => {
                let spec = args.get(i).context("missing value for --image")?;
                i += 1;
                let (dual, cmd) = image_with_dual(spec, security)?;
                if let Some((target, mode)) = dual {
                    commands.push(DldCommand::ConfigureDualChip { target, mode });
                }
                commands.push(cmd);
            }
            "--pgm-rate" => {
                let val = args.get(i).context("missing value for --pgm-rate")?;
                i += 1;
                let rate = number(val)?;
                ensure!(rate > 0, "baud rate must be positive");
                current_rate = Some(rate);
            }
            "--sector-size-kib" => {
                let val = args.get(i).context("missing value for --sector-size-kib")?;
                i += 1;
                let sec = number(val)?;
                ensure!(
                    matches!(sec, 4 | 16 | 32 | 64 | 128),
                    "sector size must be 4,16,32,64 or 128 KiB"
                );
                current_sec = Some(sec);
            }
            "--programmer" | "--pgm" => {
                let next = args
                    .get(i)
                    .with_context(|| format!("missing value for {token}"))?;
                i += 1;
                let next_pgm = PathBuf::from(next);
                ensure!(!next_pgm.as_os_str().is_empty(), "programmer path is empty");
                ensure!(
                    !commands.is_empty(),
                    "{token} requires at least one --image in the preceding stage"
                );
                stages.push(StagePlan {
                    programmer: current_pgm,
                    commands: std::mem::take(&mut commands),
                    pgm_rate: current_rate.take(),
                    sector_size_kib: current_sec.take(),
                });
                current_pgm = next_pgm;
            }
            "burn" if !security => {
                // Allow chaining a second `burn [PORT] <PROGRAMMER> --image ...` clause inline.
                let first = args
                    .get(i)
                    .context("chained burn requires a programmer path")?;
                let next_pgm = if let Some(second) = args.get(i + 1)
                    && !second.starts_with('-')
                {
                    i += 2;
                    PathBuf::from(second)
                } else {
                    i += 1;
                    PathBuf::from(first)
                };
                ensure!(!next_pgm.as_os_str().is_empty(), "programmer path is empty");
                ensure!(
                    !commands.is_empty(),
                    "chained burn requires at least one --image in the preceding stage"
                );
                stages.push(StagePlan {
                    programmer: current_pgm,
                    commands: std::mem::take(&mut commands),
                    pgm_rate: current_rate.take(),
                    sector_size_kib: current_sec.take(),
                });
                current_pgm = next_pgm;
            }
            "sec-burn" if security => {
                let first = args
                    .get(i)
                    .context("chained sec-burn requires a programmer path")?;
                let next_pgm = if let Some(second) = args.get(i + 1)
                    && !second.starts_with('-')
                {
                    i += 2;
                    PathBuf::from(second)
                } else {
                    i += 1;
                    PathBuf::from(first)
                };
                ensure!(!next_pgm.as_os_str().is_empty(), "programmer path is empty");
                ensure!(
                    !commands.is_empty(),
                    "chained sec-burn requires at least one --image in the preceding stage"
                );
                stages.push(StagePlan {
                    programmer: current_pgm,
                    commands: std::mem::take(&mut commands),
                    pgm_rate: current_rate.take(),
                    sector_size_kib: current_sec.take(),
                });
                current_pgm = next_pgm;
            }
            other => bail!("unexpected argument in burn command: {other}"),
        }
    }
    ensure!(
        !commands.is_empty(),
        "trailing programmer stage has no --image operations"
    );
    stages.push(StagePlan {
        programmer: current_pgm,
        commands,
        pgm_rate: current_rate,
        sector_size_kib: current_sec,
    });
    Ok(stages)
}
fn single_stage(programmer: PathBuf, commands: Vec<DldCommand>) -> Vec<StagePlan> {
    vec![StagePlan {
        programmer,
        commands,
        pgm_rate: None,
        sector_size_kib: None,
    }]
}
impl Cli {
    pub fn compile(self) -> Result<Job> {
        let mut options = self.options;
        let (port, stages): (String, Vec<StagePlan>) = match self.command {
            Command::Burn(args) => {
                let stages = parse_burn_stages(&args.endpoint.programmer, &args.args, false)?;
                (args.endpoint.port, stages)
            }
            Command::SecBurn(args) => {
                let stages = parse_burn_stages(&args.endpoint.programmer, &args.args, true)?;
                (args.endpoint.port, stages)
            }
            Command::EraseSector(args) => {
                let commands = args
                    .ranges
                    .iter()
                    .map(|s| {
                        let (addr, len) = pair(s)?;
                        Ok(DldCommand::EraseSector {
                            addr,
                            len,
                            chip: args.chip,
                        })
                    })
                    .collect::<Result<_>>()?;
                (
                    args.endpoint.port,
                    single_stage(args.endpoint.programmer, commands),
                )
            }
            Command::SecErase(args) => {
                let commands = args
                    .ranges
                    .iter()
                    .map(|s| {
                        let (addr, len) = pair(s)?;
                        Ok(DldCommand::SecErase {
                            addr,
                            len,
                            chip: args.chip,
                        })
                    })
                    .collect::<Result<_>>()?;
                (
                    args.endpoint.port,
                    single_stage(args.endpoint.programmer, commands),
                )
            }
            Command::SecRead(args) => {
                let commands = args
                    .ranges
                    .iter()
                    .map(|s| {
                        let (addr, len) = pair(s)?;
                        ensure!(
                            (1..=16).contains(&len),
                            "security-register read length must be 1..=16 bytes"
                        );
                        Ok(DldCommand::SecRegRead {
                            addr,
                            len: len as u8,
                            chip: args.chip,
                        })
                    })
                    .collect::<Result<_>>()?;
                (
                    args.endpoint.port,
                    single_stage(args.endpoint.programmer, commands),
                )
            }
            Command::BulkRead { endpoint, ranges } => {
                let commands = ranges
                    .iter()
                    .map(|s| {
                        let (addr, len) = pair(s)?;
                        Ok(DldCommand::BulkRead { addr, len })
                    })
                    .collect::<Result<_>>()?;
                (endpoint.port, single_stage(endpoint.programmer, commands))
            }
            Command::EraseChip { endpoint, chip } => (
                endpoint.port,
                single_stage(endpoint.programmer, vec![DldCommand::EraseChip { chip }]),
            ),
            Command::FlashInfo {
                endpoint,
                chip,
                addr,
            } => (
                endpoint.port,
                single_stage(
                    endpoint.programmer,
                    vec![DldCommand::FlashInfo {
                        target: parse_chip_target(chip, addr, false, ChipTarget::All, true)?,
                    }],
                ),
            ),
            Command::SectorInfo { endpoint, addrs } => (
                endpoint.port,
                single_stage(
                    endpoint.programmer,
                    addrs
                        .iter()
                        .map(|s| Ok(DldCommand::SectorInfo { addr: number(s)? }))
                        .collect::<Result<_>>()?,
                ),
            ),
            Command::EfuseRead { endpoint, pages } => (
                endpoint.port,
                single_stage(
                    endpoint.programmer,
                    pages
                        .iter()
                        .map(|s| {
                            Ok(DldCommand::EfuseRead {
                                page: number(s)?.try_into()?,
                            })
                        })
                        .collect::<Result<_>>()?,
                ),
            ),
            Command::EfuseWrite { endpoint, writes } => (
                endpoint.port,
                single_stage(
                    endpoint.programmer,
                    writes
                        .iter()
                        .map(|s| {
                            let (p, v) = pair(s)?;
                            Ok(DldCommand::EfuseWrite {
                                page: p.try_into()?,
                                value: v.try_into()?,
                            })
                        })
                        .collect::<Result<_>>()?,
                ),
            ),
            Command::Bootmode {
                endpoint,
                get,
                sets,
                clears,
            } => {
                let mut commands = Vec::new();
                for mode in sets {
                    commands.push(DldCommand::SetBootMode { mode });
                }
                for mode in clears {
                    commands.push(DldCommand::ClearBootMode { mode });
                }
                if get || commands.is_empty() {
                    commands.push(DldCommand::GetBootMode);
                }
                (endpoint.port, single_stage(endpoint.programmer, commands))
            }
            Command::FlashBoot { endpoint } => (
                endpoint.port,
                single_stage(endpoint.programmer, vec![DldCommand::FlashBoot]),
            ),
            Command::Ramrun {
                endpoint,
                reads,
                writes,
            } => {
                let mut commands = vec![DldCommand::Ramrun];
                for s in reads {
                    commands.push(DldCommand::Read32 { addr: number(&s)? });
                }
                for s in writes {
                    let (addr, value) = pair(&s)?;
                    commands.push(DldCommand::Write32 { addr, value });
                }
                (endpoint.port, single_stage(endpoint.programmer, commands))
            }
            Command::Run(args) => {
                let stages = staged_operation_queue(
                    &args.endpoint.programmer,
                    &args.operations,
                    None,
                    &mut options,
                )?;
                (args.endpoint.port, stages)
            }
            Command::Legacy { mode, queue } => {
                ensure!((1..=8).contains(&mode), "legacy mode must be 1..8");
                let stages = staged_operation_queue(
                    &queue.endpoint.programmer,
                    &queue.operations,
                    Some(mode),
                    &mut options,
                )?;
                (queue.endpoint.port, stages)
            }
            Command::Task { port, name, file } => {
                let (stages, device) = crate::task::load_stages(&file, &name)?;
                options.baud = options.baud.or(device.baud);
                options.pgm_rate = options.pgm_rate.or(device.pgm_rate);
                options.sector_size_kib = options.sector_size_kib.or(device.sector_size_kib);
                (port, stages)
            }
        };
        options.validate()?;
        ensure!(!stages.is_empty(), "no operations requested");
        if stages.len() > 1 {
            ensure!(
                !options.no_sync,
                "multi-stage execution requires ROM synchronization for every stage"
            );
            ensure!(
                !options.flash_boot,
                "multi-stage execution requires reboot between programmer stages; --flash-boot is unsupported"
            );
        }
        for stage in &stages {
            if stage.commands.is_empty() {
                bail!("no operations requested");
            }
            for c in &stage.commands {
                crate::queue::validate(c)?;
            }
        }
        let first = &stages[0];
        Ok(Job {
            endpoint: Endpoint {
                port,
                programmer: first.programmer.clone(),
            },
            commands: first.commands.clone(),
            stages,
            options,
        })
    }
}
