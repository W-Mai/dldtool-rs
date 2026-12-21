//! Command-line interface for BES dldtool.
use anyhow::{Context, Result, ensure};
use clap::Parser;
use dldtool_cli::cli::Cli;
use dldtool_core::{ChipTarget, CommandResult, DldCommand, DldContext, DldError, ProgrammerBin};
use dldtool_transport::TokioSerialTransport;

fn format_target(target: ChipTarget) -> String {
    match target {
        ChipTarget::Boot => "boot".into(),
        ChipTarget::All => "all".into(),
        ChipTarget::Index(index) => index.to_string(),
        ChipTarget::Address(addr) => format!("0x{addr:08X}"),
    }
}
fn format_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

#[tokio::main]
async fn main() -> Result<()> {
    let job = Cli::parse().compile()?;
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(if job.options.verbose {
            tracing::Level::DEBUG
        } else {
            tracing::Level::INFO
        })
        .init();
    tracing::debug!(?job.options, mode=?job.options.serial_mode(), "serial options");
    if job.options.dry_run {
        println!(
            "Port: {}\nProgrammer: {}",
            job.endpoint.port,
            job.endpoint.programmer.display()
        );
        println!(
            "Baud: {} -> {}",
            job.options.baud.unwrap_or(921600),
            job.options.pgm_rate.or(job.options.baud).unwrap_or(921600)
        );
        println!(
            "Serial mode: {:?}; layout override: {:?}",
            job.options.serial_mode(),
            job.options.sec_boot_ver
        );
        for (index, command) in job.commands.iter().enumerate() {
            println!("{}: {command:?}", index + 1);
        }
        return Ok(());
    }
    let irreversible = job.commands.iter().any(|cmd| {
        matches!(
            cmd,
            DldCommand::EfuseWrite { .. }
                | DldCommand::SecLock { .. }
                | DldCommand::EraseChip { .. }
                | DldCommand::EraseTarget { .. }
        )
    });
    ensure!(
        !irreversible || job.options.yes,
        "this operation requires --yes; inspect --dry-run first"
    );
    let programmer = ProgrammerBin::parse_with_version(
        &std::fs::read(&job.endpoint.programmer)
            .with_context(|| format!("read programmer {}", job.endpoint.programmer.display()))?,
        job.options.sec_boot_ver,
    )?;
    let commands = DldCommand::resolve_files(&job.commands)?;
    let mut ctx = DldContext::new(TokioSerialTransport::new());
    ctx.skip_sync = job.options.no_sync;
    ctx.do_reboot = job.options.reboot;
    ctx.do_flash_boot = job.options.flash_boot;
    ctx.skip_shutdown = job.options.no_shutdown;
    ctx.sync_retries = if job.options.no_retry {
        0
    } else {
        job.options.retry.unwrap_or(3)
    };
    ctx.pgm_rate = job.options.pgm_rate.or(job.options.baud).unwrap_or(921600);
    ctx.serial_mode = job.options.serial_mode();
    ctx.auto_sector_size = job.options.sector_size_kib.is_none();
    ctx.sector_size = job.options.sector_size_kib.unwrap_or(4) * 1024;
    ctx.open(&job.endpoint.port, job.options.baud.unwrap_or(921600))
        .await?;
    tracing::info!(port=%job.endpoint.port, operations=commands.len(), "connected");
    let cancel = ctx.cancellation_token();
    let mut last_bucket = None;
    let mut progress = |op_idx: usize, op_total: usize, addr: u32, done: usize, total: usize| {
        let pct = if total == 0 {
            100
        } else {
            (done * 100) / total
        };
        let bucket = (op_idx, if done == total { 101 } else { pct / 10 });
        if done == 0 || done == total || last_bucket != Some(bucket) {
            last_bucket = Some(bucket);
            tracing::info!(
                step = %format!("{op_idx}/{op_total}"),
                addr = %format!("0x{addr:08X}"),
                done,
                total,
                progress = %format!("{pct}%"),
                "burning"
            );
        }
    };
    let result = tokio::select! {
        result = ctx.main_loop_with_progress(&commands, &programmer, &mut progress) => result,
        signal = tokio::signal::ctrl_c() => { cancel.cancel(); match signal { Ok(()) => Err(DldError::Cancelled), Err(e) => Err(e.into()) } },
    };
    let closed = ctx.close().await;
    if let Err(error) = &closed {
        tracing::error!(%error, "serial cleanup failed");
    }
    let results = result?;
    closed?;
    for result in results {
        match result {
            CommandResult::Memory { addr, value } => {
                println!("[MEM_READ] ADDR=0x{addr:08X} VAL=0x{value:08X}")
            }
            CommandResult::Efuse { page, value } => {
                println!("[EFUSE_READ] PAGE={page} VAL=0x{value:04X}")
            }
            CommandResult::FlashId { target, id } => {
                println!(
                    "[FLASH_ID] TARGET={} JEDEC={:02X}-{:02X}-{:02X}",
                    format_target(target),
                    id[0],
                    id[1],
                    id[2]
                );
            }
            CommandResult::FlashSize { target, size } => {
                println!("[FLASH_SIZE] TARGET={} SIZE={size}", format_target(target));
            }
            CommandResult::FlashUniqueId { target, unique_id } => {
                println!(
                    "[FLASH_UNIQUE_ID] TARGET={} UID={}",
                    format_target(target),
                    format_hex(&unique_id)
                );
            }
            CommandResult::FlashInfo(info) => {
                println!(
                    "[FLASH_CTRL] COUNT={} BOOT={} VALID_MAP=0x{:02X}",
                    info.controllers.count, info.controllers.boot_index, info.controllers.valid_map
                );
                for chip in info.chips {
                    let jedec = chip
                        .jedec_id
                        .map(|id| format!("{:02X}-{:02X}-{:02X}", id[0], id[1], id[2]))
                        .unwrap_or_else(|| "none".into());
                    let size = chip
                        .size
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "unsupported".into());
                    let uid = chip
                        .unique_id
                        .map(|u| format_hex(&u))
                        .unwrap_or_else(|| "none".into());
                    println!(
                        "[FLASH_INFO] TARGET={} JEDEC={jedec} SIZE={size} UID={uid}",
                        format_target(chip.target)
                    );
                }
            }
            CommandResult::SectorInfo(info) => {
                println!(
                    "[SECTOR_INFO] QUERY=0x{:08X} ADDR=0x{:08X} LEN=0x{:08X}",
                    info.requested_addr, info.sector_addr, info.sector_len
                );
            }
            CommandResult::BulkRead { addr, data } => {
                println!(
                    "[BULK_READ] ADDR=0x{addr:08X} LEN={} DATA={}",
                    data.len(),
                    format_hex(&data)
                );
            }
            CommandResult::SecRegRead { addr, data } => {
                println!(
                    "[SEC_READ] ADDR=0x{addr:08X} LEN={} DATA={}",
                    data.len(),
                    format_hex(&data)
                );
            }
            CommandResult::BootMode { mode } => {
                println!("[BOOTMODE] VAL=0x{mode:08X}");
            }
            CommandResult::Done => {}
        }
    }
    tracing::info!("completed");
    Ok(())
}
