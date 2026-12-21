//! Command-line interface for BES dldtool.
use anyhow::{Context, Result, ensure};
use clap::Parser;
use dldtool_cli::cli::{Cli, StagePlan};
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

fn print_results(results: Vec<CommandResult>) {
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
}

async fn run_stage(
    stage: &StagePlan,
    stage_idx: usize,
    total_stages: usize,
    port: &str,
    options: &dldtool_cli::cli::Options,
    programmer: &ProgrammerBin,
    commands: &[DldCommand],
) -> Result<Vec<CommandResult>> {
    let is_last = stage_idx + 1 == total_stages;
    let mut ctx = DldContext::new(TokioSerialTransport::new());
    ctx.skip_sync = options.no_sync && stage_idx == 0;
    // Intermediate stages in a multi-programmer pipeline must reboot back into BROM
    // so the next programmer can be loaded and synchronized.
    ctx.do_reboot = if is_last { options.reboot } else { true };
    ctx.do_flash_boot = is_last && options.flash_boot;
    ctx.skip_shutdown = is_last && options.no_shutdown;
    ctx.sync_retries = if options.no_retry {
        0
    } else {
        options.retry.unwrap_or(3)
    };
    ctx.pgm_rate = stage
        .pgm_rate
        .or(options.pgm_rate)
        .or(options.baud)
        .unwrap_or(921600);
    ctx.serial_mode = options.serial_mode();
    let effective_sec_kib = stage.sector_size_kib.or(options.sector_size_kib);
    ctx.auto_sector_size = effective_sec_kib.is_none();
    ctx.sector_size = effective_sec_kib.unwrap_or(4) * 1024;
    ctx.open(port, options.baud.unwrap_or(921600)).await?;
    if total_stages > 1 {
        tracing::info!(
            stage = %format!("{}/{total_stages}", stage_idx + 1),
            programmer = %stage.programmer.display(),
            pgm_rate = ctx.pgm_rate,
            sector_kib = effective_sec_kib.unwrap_or(32),
            port = %port,
            operations = commands.len(),
            "connected"
        );
    } else {
        tracing::info!(port = %port, operations = commands.len(), "connected");
    }
    let cancel = ctx.cancellation_token();
    let mut reporter = dldtool_cli::progress::BurnProgressReporter::new(&stage.commands);
    let result = {
        let mut progress =
            |op_idx: usize, op_total: usize, addr: u32, done: usize, total: usize| {
                reporter.update(op_idx, op_total, addr, done, total);
            };
        tokio::select! {
            result = ctx.main_loop_with_progress(commands, programmer, &mut progress) => result,
            signal = tokio::signal::ctrl_c() => {
                cancel.cancel();
                match signal {
                    Ok(()) => Err(DldError::Cancelled),
                    Err(e) => Err(e.into()),
                }
            },
        }
    };
    if result.is_err() {
        reporter.finish_aborted();
    }
    let closed = ctx.close().await;
    if let Err(error) = &closed {
        tracing::error!(%error, "serial cleanup failed");
    }
    let results = result?;
    closed?;
    Ok(results)
}

#[tokio::main(flavor = "current_thread")]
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
        if job.stages.len() == 1 {
            for (index, command) in job.commands.iter().enumerate() {
                println!("{}: {command:?}", index + 1);
            }
        } else {
            for (stage_idx, stage) in job.stages.iter().enumerate() {
                let rate = stage
                    .pgm_rate
                    .or(job.options.pgm_rate)
                    .or(job.options.baud)
                    .unwrap_or(921600);
                let sec = stage
                    .sector_size_kib
                    .or(job.options.sector_size_kib)
                    .unwrap_or(32);
                println!(
                    "Stage {}/{} ({}, pgm_rate={}, sector={}KiB):",
                    stage_idx + 1,
                    job.stages.len(),
                    stage.programmer.display(),
                    rate,
                    sec,
                );
                for (index, command) in stage.commands.iter().enumerate() {
                    println!("  {}: {command:?}", index + 1);
                }
            }
        }
        return Ok(());
    }
    let irreversible = job.stages.iter().flat_map(|s| &s.commands).any(|cmd| {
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

    // Preload and validate all programmers and image files across every stage
    // before opening the serial port or writing to the device.
    let mut prepared_stages = Vec::with_capacity(job.stages.len());
    for stage in &job.stages {
        let programmer = ProgrammerBin::parse_with_version(
            &std::fs::read(&stage.programmer)
                .with_context(|| format!("read programmer {}", stage.programmer.display()))?,
            job.options.sec_boot_ver,
        )?;
        let commands = DldCommand::resolve_files(&stage.commands)?;
        prepared_stages.push((stage, programmer, commands));
    }

    let total_stages = prepared_stages.len();
    for (stage_idx, (stage, programmer, commands)) in prepared_stages.into_iter().enumerate() {
        let results = run_stage(
            stage,
            stage_idx,
            total_stages,
            &job.endpoint.port,
            &job.options,
            &programmer,
            &commands,
        )
        .await?;
        print_results(results);
    }
    tracing::info!("completed");
    Ok(())
}
