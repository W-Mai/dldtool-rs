use crate::cli::{Options, StagePlan};
use anyhow::{Context, Result, bail, ensure};
use dldtool_core::{ChipTarget, DldCommand as C, DualChipMode};
use std::path::{Path, PathBuf};

pub fn number(s: &str) -> Result<u32> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16)
    } else {
        s.parse()
    }
    .with_context(|| format!("invalid unsigned 32-bit number: {s}"))
}
pub fn pair(s: &str) -> Result<(u32, u32)> {
    let (a, b) = s.split_once('/').context("expected A/B")?;
    Ok((number(a)?, number(b)?))
}
fn controller_index(s: &str, allow_all: bool) -> Result<ChipTarget> {
    let value = match s {
        "-1" => u32::MAX,
        "-2" => u32::MAX - 1,
        _ => number(s)?,
    };
    let target = match value {
        u32::MAX => ChipTarget::Boot,
        n if n == u32::MAX - 1 && allow_all => ChipTarget::All,
        n if n < dldtool_core::MAX_FLASH_CONTROLLERS as u32 => ChipTarget::Index(n as u8),
        _ => bail!("invalid controller index; use a bitmap index, -1 for boot or -2 for erase-all"),
    };
    Ok(target)
}
pub fn parse_chip_target(
    chip: Option<u8>,
    addr: Option<u32>,
    all: bool,
    default: ChipTarget,
    allow_all: bool,
) -> Result<ChipTarget> {
    ensure!(
        (chip.is_some() as u8) + (addr.is_some() as u8) + (all as u8) <= 1,
        "conflicting controller target selectors"
    );
    ensure!(
        !all || allow_all,
        "all controllers target is not supported for this operation"
    );
    let target = if all {
        ChipTarget::All
    } else if let Some(addr) = addr {
        ChipTarget::Address(addr)
    } else if let Some(index) = chip {
        ChipTarget::Index(index)
    } else {
        default
    };
    target.validate(allow_all)?;
    Ok(target)
}

pub fn image(s: &str, security: bool) -> Result<C> {
    image_with_dual(s, security).map(|(dual, cmd)| {
        debug_assert!(dual.is_none());
        cmd
    })
}
pub fn image_with_dual(s: &str, security: bool) -> Result<(Option<(ChipTarget, DualChipMode)>, C)> {
    let (addr, rest) = s.split_once(':').context(
        "expected ADDR:FILE[,chip=N][,dual-chip=0|1|2][,magic=N][,remap=N][,remap-both]",
    )?;
    let addr = number(addr)?;
    let mut fields = rest.split(',');
    let file = fields.next().unwrap();
    ensure!(!file.is_empty(), "image path is empty");
    let (mut chip, mut dual_mode, mut magic, mut remap, mut both) = (None, None, None, None, false);
    for field in fields {
        if let Some(v) = field.strip_prefix("chip=") {
            ensure!(chip.is_none(), "duplicate chip");
            chip = Some(number(v)?.try_into()?);
        } else if let Some(v) = field
            .strip_prefix("dual-chip=")
            .or_else(|| field.strip_prefix("dual="))
        {
            ensure!(dual_mode.is_none(), "duplicate dual-chip");
            let mode = number(v)?;
            dual_mode = Some(
                DualChipMode::from_u8(mode.try_into()?)
                    .context("dual-chip mode must be 0,1 or 2")?,
            );
        } else if let Some(v) = field.strip_prefix("magic=") {
            ensure!(magic.is_none(), "duplicate magic");
            magic = Some(number(v)?);
        } else if let Some(v) = field.strip_prefix("remap=") {
            ensure!(remap.is_none(), "duplicate remap");
            remap = Some(number(v)?);
        } else if field == "remap-both" {
            both = true;
        } else {
            bail!("unknown image option: {field}");
        }
    }
    ensure!(
        !security || (magic.is_none() && remap.is_none() && !both),
        "security images do not accept remap/magic options"
    );
    let dual = dual_mode.map(|mode| {
        let target = chip.map(ChipTarget::Index).unwrap_or(ChipTarget::Boot);
        (target, mode)
    });
    let cmd_chip = if dual_mode.is_some() { None } else { chip };
    let cmd = if security {
        C::SecBurn {
            addr,
            file: file.into(),
            chip: cmd_chip,
        }
    } else {
        C::Burn {
            addr,
            file: file.into(),
            chip: cmd_chip,
            magic,
            remap,
            remap_both: both,
        }
    };
    Ok((dual, cmd))
}
pub fn validate(c: &C) -> Result<()> {
    c.validate()?;
    match c {
        C::Burn {
            chip,
            remap,
            remap_both,
            ..
        }
        | C::BurnBytes {
            chip,
            remap,
            remap_both,
            ..
        } => {
            ensure!(
                chip.is_none_or(|n| n < dldtool_core::MAX_FLASH_CONTROLLERS),
                "chip must fit the eight-bit controller capability map"
            );
            ensure!(!remap_both || remap.is_some(), "remap-both requires remap");
        }
        C::EraseSector { addr, len, chip } | C::SecErase { addr, len, chip } => {
            ensure!(
                *len > 0 && addr.checked_add(len - 1).is_some(),
                "empty or overflowing range"
            );
            ensure!(
                chip.is_none_or(|n| n < dldtool_core::MAX_FLASH_CONTROLLERS),
                "chip must fit the eight-bit controller capability map"
            );
        }
        C::EraseChip { chip } | C::SecBurn { chip, .. } | C::SecBurnBytes { chip, .. } => {
            ensure!(
                chip.is_none_or(|n| n < dldtool_core::MAX_FLASH_CONTROLLERS),
                "chip must fit the eight-bit controller capability map"
            )
        }
        C::SetDualChip { chip, .. } => ensure!(
            *chip < dldtool_core::MAX_FLASH_CONTROLLERS,
            "chip must fit the eight-bit controller capability map"
        ),
        C::SecLock { addr, len } => ensure!(
            *len > 0 && addr.checked_add(len - 1).is_some(),
            "empty or overflowing range"
        ),
        C::BulkRead { addr, len } => ensure!(
            *len > 0 && addr.checked_add(len - 1).is_some(),
            "empty or overflowing range"
        ),
        C::SecRegRead { addr, len, chip } => {
            ensure!(
                (1..=16).contains(len) && addr.checked_add(*len as u32 - 1).is_some(),
                "security-register read length must be 1..=16 and not overflow"
            );
            ensure!(
                chip.is_none_or(|n| n < dldtool_core::MAX_FLASH_CONTROLLERS),
                "chip must fit the eight-bit controller capability map"
            );
        }
        _ => {}
    }
    Ok(())
}
pub fn operation_queue(
    args: &[String],
    legacy: Option<u8>,
    options: &mut Options,
) -> Result<Vec<C>> {
    let stages = staged_operation_queue(Path::new(""), args, legacy, options)?;
    ensure!(
        stages.len() == 1,
        "use Job::stages or staged_operation_queue when multiple programmers are specified"
    );
    Ok(stages.into_iter().next().unwrap().commands)
}
pub fn staged_operation_queue(
    initial_programmer: &Path,
    args: &[String],
    legacy: Option<u8>,
    options: &mut Options,
) -> Result<Vec<StagePlan>> {
    // The mode sets the initial policy; explicit finalizers later in the queue override it.
    let mut stages: Vec<StagePlan> = Vec::new();
    let mut current_programmer = initial_programmer.to_path_buf();
    let mut current_rate = None;
    let mut current_sec = None;
    let mut out = if legacy == Some(6) {
        vec![C::Ramrun]
    } else {
        Vec::new()
    };
    let mut i = 0;
    let (mut addr, mut magic, mut remap, mut both, mut chip) = (None, None, None, false, None);
    let mut sec_addr = None;
    let (mut no_default_magic, mut no_sec_default_magic) = (false, false);
    while i < args.len() {
        let flag = args[i].as_str();
        i += 1;
        let mut value = || -> Result<&str> {
            let v = args
                .get(i)
                .with_context(|| format!("missing value for {flag}"))?;
            i += 1;
            Ok(v)
        };
        match flag {
            "--programmer" | "--pgm" => {
                ensure!(
                    addr.is_none() && sec_addr.is_none() && magic.is_none() && remap.is_none(),
                    "unconsumed image modifier before --programmer"
                );
                let next_pgm: PathBuf = value()?.into();
                ensure!(!next_pgm.as_os_str().is_empty(), "programmer path is empty");
                ensure!(
                    !out.is_empty(),
                    "--programmer requires at least one operation in the preceding stage"
                );
                stages.push(StagePlan {
                    programmer: current_programmer,
                    commands: std::mem::take(&mut out),
                    pgm_rate: current_rate.take(),
                    sector_size_kib: current_sec.take(),
                });
                current_programmer = next_pgm;
                chip = None;
            }
            "-m" | "--sec-magic" if legacy.is_some() => {
                let argument = value()?;
                let (addr, value) = if argument.contains('/') {
                    pair(argument)?
                } else {
                    (number(argument)?, dldtool_core::BOOT_MAGIC_NUMBER)
                };
                out.push(C::ImageMagic {
                    security: flag == "--sec-magic",
                    addr,
                    value,
                });
            }
            "--sec-addr" if legacy.is_some() => {
                ensure!(sec_addr.is_none(), "unconsumed --sec-addr");
                sec_addr = Some(number(value()?)?);
            }
            "--sec-file" if legacy.is_some() => {
                out.push(C::LegacyImage(dldtool_core::LegacyImage {
                    file: value()?.into(),
                    addr: sec_addr.take(),
                    security: true,
                    chip,
                    default_magic: true,
                    auto_magic: magic.take(),
                    remap: None,
                    remap_both: false,
                }))
            }
            "--no-default-magic" if legacy.is_some() => no_default_magic = true,
            "--no-sec-default-magic" if legacy.is_some() => no_sec_default_magic = true,
            "--burn" | "--sec-burn" => {
                let (dual, mut command) = image_with_dual(value()?, flag == "--sec-burn")?;
                if let Some((target, mode)) = dual {
                    let target = match (target, chip) {
                        (ChipTarget::Boot, Some(c)) => ChipTarget::Index(c),
                        (other, _) => other,
                    };
                    out.push(C::ConfigureDualChip { target, mode });
                } else {
                    match &mut command {
                        C::Burn { chip: selected, .. } | C::SecBurn { chip: selected, .. } => {
                            *selected = selected.or(chip);
                        }
                        _ => unreachable!(),
                    }
                }
                out.push(command);
            }
            "--erase-sector" | "-e" | "--sec-erase" | "--sec-lock" | "--sec-magic" => {
                let (a, b) = pair(value()?)?;
                out.push(match flag {
                    "--sec-erase" => C::SecErase {
                        addr: a,
                        len: b,
                        chip,
                    },
                    "--sec-lock" => C::SecLock { addr: a, len: b },
                    "--sec-magic" => C::SecMagic { addr: a, value: b },
                    _ => C::EraseSector {
                        addr: a,
                        len: b,
                        chip,
                    },
                });
            }
            "--erase-chip-index" => out.push(C::EraseTarget {
                target: controller_index(value()?, true)?,
            }),
            "--erase-chip-addr" => out.push(C::EraseTarget {
                target: ChipTarget::Address(number(value()?)?),
            }),
            "--erase-chip" if legacy.is_some() => out.push(C::EraseTarget {
                target: chip.map(ChipTarget::Index).unwrap_or(ChipTarget::All),
            }),
            "--erase-chip" => out.push(C::EraseChip { chip }),
            "--flash-info" => out.push(C::FlashInfo {
                target: chip.map(ChipTarget::Index).unwrap_or(ChipTarget::All),
            }),
            "--flash-info-index" => out.push(C::FlashInfo {
                target: controller_index(value()?, true)?,
            }),
            "--flash-info-addr" => out.push(C::FlashInfo {
                target: ChipTarget::Address(number(value()?)?),
            }),
            "--flash-id" => out.push(C::FlashId {
                target: chip.map(ChipTarget::Index).unwrap_or(ChipTarget::Boot),
            }),
            "--flash-id-index" => out.push(C::FlashId {
                target: controller_index(value()?, false)?,
            }),
            "--flash-id-addr" => out.push(C::FlashId {
                target: ChipTarget::Address(number(value()?)?),
            }),
            "--flash-size" => out.push(C::FlashSize {
                target: chip.map(ChipTarget::Index).unwrap_or(ChipTarget::Boot),
            }),
            "--flash-size-index" => out.push(C::FlashSize {
                target: controller_index(value()?, false)?,
            }),
            "--flash-size-addr" => out.push(C::FlashSize {
                target: ChipTarget::Address(number(value()?)?),
            }),
            "--flash-unique-id" => out.push(C::FlashUniqueId {
                target: chip.map(ChipTarget::Index).unwrap_or(ChipTarget::Boot),
            }),
            "--flash-unique-id-index" => out.push(C::FlashUniqueId {
                target: controller_index(value()?, false)?,
            }),
            "--flash-unique-id-addr" => out.push(C::FlashUniqueId {
                target: ChipTarget::Address(number(value()?)?),
            }),
            "--sector-info" => out.push(C::SectorInfo {
                addr: number(value()?)?,
            }),
            "--read32" => out.push(C::Read32 {
                addr: number(value()?)?,
            }),
            "--bulk-read" => {
                let (addr, len) = pair(value()?)?;
                out.push(C::BulkRead { addr, len });
            }
            "--sec-read" | "--sec-reg-read" => {
                let (addr, len) = pair(value()?)?;
                ensure!(
                    (1..=16).contains(&len),
                    "security-register read length must be 1..=16 bytes"
                );
                out.push(C::SecRegRead {
                    addr,
                    len: len as u8,
                    chip,
                });
            }
            "--u4" => {
                let fields = value()?
                    .split('/')
                    .map(number)
                    .collect::<Result<Vec<_>>>()?;
                out.push(match fields.as_slice() {
                    [addr] => C::Read32 { addr: *addr },
                    [addr, value, mask] => C::Update32 {
                        addr: *addr,
                        value: *value,
                        mask: *mask,
                    },
                    _ => bail!("--u4 expects ADDRESS or ADDRESS/VALUE/MASK"),
                });
            }
            "--write32" | "--w4" | "--update32" => {
                let parts = value()?
                    .split('/')
                    .map(number)
                    .collect::<Result<Vec<_>>>()?;
                out.push(match parts.as_slice() {
                    [addr, value] if flag != "--update32" => C::Write32 {
                        addr: *addr,
                        value: *value,
                    },
                    [addr, value, mask] => C::Update32 {
                        addr: *addr,
                        value: *value,
                        mask: *mask,
                    },
                    _ => bail!("expected address/value[/mask]"),
                });
            }
            "--efuse-read" => out.push(C::EfuseRead {
                page: number(value()?)?.try_into()?,
            }),
            "--efuse-write" => {
                let (p, v) = pair(value()?)?;
                out.push(C::EfuseWrite {
                    page: p.try_into()?,
                    value: v.try_into()?,
                });
            }
            "--set-dual-chip" | "--set-dual-chip-index" | "--set-dual-chip-addr" => {
                let argument = value()?;
                let (target, mode) = if flag == "--set-dual-chip" {
                    (
                        chip.map(ChipTarget::Index).unwrap_or(ChipTarget::Boot),
                        number(argument)?,
                    )
                } else {
                    let (target, mode) = argument
                        .split_once('/')
                        .context("expected INDEX/MODE or ADDRESS/MODE")?;
                    let target = if flag == "--set-dual-chip-index" {
                        controller_index(target, false)?
                    } else {
                        ChipTarget::Address(number(target)?)
                    };
                    (target, number(mode)?)
                };
                let mode =
                    DualChipMode::from_u8(mode.try_into()?).context("mode must be 0,1 or 2")?;
                out.push(C::ConfigureDualChip { target, mode });
            }
            "--chip" => chip = Some(number(value()?)?.try_into()?),
            "--get-bootmode" => out.push(C::GetBootMode),
            "--set-bootmode" => out.push(C::SetBootMode {
                mode: number(value()?)?,
            }),
            "--clr-bootmode" | "--clear-bootmode" => out.push(C::ClearBootMode {
                mode: number(value()?)?,
            }),
            "--flash-boot" => out.push(C::FlashBoot),
            "--reboot" => out.push(C::Reboot),
            "--shutdown" => out.push(C::Shutdown),
            "--ramrun" => out.push(C::Ramrun),
            "--sec-boot-ver" => options.sec_boot_ver = Some(number(value()?)?.try_into()?),
            "--force-uart" => options.force_uart = true,
            "--force-usb" => options.force_usb = true,
            "--waddr" => options.waddr = true,
            "--baud" | "-b" => options.baud = Some(number(value()?)?),
            "--pgm-rate" => {
                let rate = number(value()?)?;
                ensure!(rate > 0, "baud rate must be positive");
                current_rate = Some(rate);
                if stages.is_empty() {
                    options.pgm_rate = Some(rate);
                }
            }
            "--sector-size-kib" => {
                let sec = number(value()?)?;
                ensure!(
                    matches!(sec, 4 | 16 | 32 | 64 | 128),
                    "sector size must be 4,16,32,64 or 128 KiB"
                );
                current_sec = Some(sec);
                if stages.is_empty() {
                    options.sector_size_kib = Some(sec);
                }
            }
            "--retry" => options.retry = Some(number(value()?)?),
            "--no-retry" => options.no_retry = true,
            "--no-sync" => options.no_sync = true,
            "--no-shutdown" => options.no_shutdown = true,
            "--dry-run" => options.dry_run = true,
            "--yes" => options.yes = true,
            "--verbose" | "--usb-verbose" | "-v" => options.verbose = true,
            "--addr" if legacy.is_some() => {
                ensure!(addr.is_none(), "unconsumed --addr");
                addr = Some(number(value()?)?);
            }
            "-M" if legacy.is_some() => magic = Some(dldtool_core::BOOT_MAGIC_NUMBER),
            "--auto-magic" if legacy.is_some() => magic = Some(number(value()?)?),
            "--remap" | "--remap-both" if legacy.is_some() => {
                remap = Some(number(value()?)?);
                both = flag == "--remap-both";
            }
            _ if legacy.is_some() && !flag.starts_with('-') => {
                let security = legacy == Some(4);
                let address = if security {
                    sec_addr.take().or_else(|| addr.take())
                } else {
                    addr.take()
                };
                out.push(C::LegacyImage(dldtool_core::LegacyImage {
                    addr: address,
                    file: flag.into(),
                    chip,
                    security,
                    default_magic: true,
                    auto_magic: magic.take(),
                    remap: if security { None } else { remap.take() },
                    remap_both: !security && both,
                }));
                if !security {
                    both = false;
                }
            }
            _ => bail!("unknown or unsupported operation: {flag}"),
        }
    }
    ensure!(
        addr.is_none() && sec_addr.is_none() && magic.is_none() && remap.is_none(),
        "unconsumed image modifier"
    );
    if out.is_empty() && stages.is_empty() && legacy == Some(3) {
        out.push(C::EraseTarget {
            target: chip.map(ChipTarget::Index).unwrap_or(ChipTarget::All),
        });
    }
    ensure!(
        !out.is_empty() || stages.is_empty(),
        "trailing --programmer stage has no operations"
    );
    stages.push(StagePlan {
        programmer: current_programmer,
        commands: out,
        pgm_rate: current_rate,
        sector_size_kib: current_sec,
    });
    for stage in &mut stages {
        for command in &mut stage.commands {
            if let C::LegacyImage(image) = command {
                image.default_magic = if image.security {
                    !no_sec_default_magic
                } else {
                    !no_default_magic
                };
            }
        }
    }
    Ok(stages)
}
