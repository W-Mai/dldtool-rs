//! Command-line interface for BES dldtool.
use anyhow::{Context, Result, ensure};
use clap::Parser;
use dldtool_cli::cli::Cli;
use dldtool_core::{CommandResult, DldCommand, DldContext, DldError, ProgrammerBin};
use dldtool_transport::TokioSerialTransport;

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
    ctx.skip_shutdown = job.options.no_shutdown;
    ctx.sync_retries = if job.options.no_retry {
        0
    } else {
        job.options.retry.unwrap_or(3)
    };
    ctx.pgm_rate = job.options.pgm_rate.or(job.options.baud).unwrap_or(921600);
    ctx.serial_mode = job.options.serial_mode();
    ctx.sector_size = job.options.sector_size_kib.unwrap_or(4) * 1024;
    ctx.open(&job.endpoint.port, job.options.baud.unwrap_or(921600))
        .await?;
    tracing::info!(port=%job.endpoint.port, operations=commands.len(), "connected");
    let cancel = ctx.cancellation_token();
    let result = tokio::select! {
        result = ctx.main_loop(&commands, &programmer) => result,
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
            CommandResult::Done => {}
        }
    }
    tracing::info!("completed");
    Ok(())
}
