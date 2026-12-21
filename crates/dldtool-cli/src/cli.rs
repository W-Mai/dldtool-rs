use crate::queue::{image_with_dual, number, operation_queue, pair, parse_chip_target};
use anyhow::{Result, bail, ensure};
use clap::{Args, Parser, Subcommand};
use dldtool_core::{ChipTarget, DldCommand};
use std::path::PathBuf;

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
    #[arg(long = "image", required = true)]
    pub images: Vec<String>,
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
#[derive(Debug)]
pub struct Job {
    pub endpoint: Endpoint,
    pub commands: Vec<DldCommand>,
    pub options: Options,
}
impl Cli {
    pub fn compile(self) -> Result<Job> {
        let mut options = self.options;
        let (endpoint, commands) = match self.command {
            Command::Burn(args) => {
                let mut commands = Vec::with_capacity(args.images.len());
                for s in &args.images {
                    let (dual, cmd) = image_with_dual(s, false)?;
                    if let Some((target, mode)) = dual {
                        commands.push(DldCommand::ConfigureDualChip { target, mode });
                    }
                    commands.push(cmd);
                }
                (args.endpoint, commands)
            }
            Command::SecBurn(args) => {
                let mut commands = Vec::with_capacity(args.images.len());
                for s in &args.images {
                    let (dual, cmd) = image_with_dual(s, true)?;
                    if let Some((target, mode)) = dual {
                        commands.push(DldCommand::ConfigureDualChip { target, mode });
                    }
                    commands.push(cmd);
                }
                (args.endpoint, commands)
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
                (args.endpoint, commands)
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
                (args.endpoint, commands)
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
                (args.endpoint, commands)
            }
            Command::BulkRead { endpoint, ranges } => {
                let commands = ranges
                    .iter()
                    .map(|s| {
                        let (addr, len) = pair(s)?;
                        Ok(DldCommand::BulkRead { addr, len })
                    })
                    .collect::<Result<_>>()?;
                (endpoint, commands)
            }
            Command::EraseChip { endpoint, chip } => {
                (endpoint, vec![DldCommand::EraseChip { chip }])
            }
            Command::FlashInfo {
                endpoint,
                chip,
                addr,
            } => (
                endpoint,
                vec![DldCommand::FlashInfo {
                    target: parse_chip_target(chip, addr, false, ChipTarget::All, true)?,
                }],
            ),
            Command::SectorInfo { endpoint, addrs } => (
                endpoint,
                addrs
                    .iter()
                    .map(|s| Ok(DldCommand::SectorInfo { addr: number(s)? }))
                    .collect::<Result<_>>()?,
            ),
            Command::EfuseRead { endpoint, pages } => (
                endpoint,
                pages
                    .iter()
                    .map(|s| {
                        Ok(DldCommand::EfuseRead {
                            page: number(s)?.try_into()?,
                        })
                    })
                    .collect::<Result<_>>()?,
            ),
            Command::EfuseWrite { endpoint, writes } => (
                endpoint,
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
                (endpoint, commands)
            }
            Command::FlashBoot { endpoint } => (endpoint, vec![DldCommand::FlashBoot]),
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
                (endpoint, commands)
            }
            Command::Run(args) => (
                args.endpoint,
                operation_queue(&args.operations, None, &mut options)?,
            ),
            Command::Legacy { mode, queue } => {
                ensure!((1..=8).contains(&mode), "legacy mode must be 1..8");
                (
                    queue.endpoint,
                    operation_queue(&queue.operations, Some(mode), &mut options)?,
                )
            }
            Command::Task { port, name, file } => {
                let (programmer, commands, device) = crate::task::load(&file, &name)?;
                options.baud = options.baud.or(device.baud);
                options.pgm_rate = options.pgm_rate.or(device.pgm_rate);
                options.sector_size_kib = options.sector_size_kib.or(device.sector_size_kib);
                (Endpoint { port, programmer }, commands)
            }
        };
        options.validate()?;
        if commands.is_empty() {
            bail!("no operations requested");
        }
        for c in &commands {
            crate::queue::validate(c)?;
        }
        Ok(Job {
            endpoint,
            commands,
            options,
        })
    }
}
