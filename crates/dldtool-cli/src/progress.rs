//! Interactive terminal progress bar and non-TTY fallback reporter.

use dldtool_core::DldCommand;
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::time::{Duration, Instant};

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const SUB_BLOCKS: [char; 8] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'];
const BAR_WIDTH: usize = 24;

#[derive(Debug, Clone)]
pub struct ImageMeta {
    pub index: usize,
    pub total_images: usize,
    pub label: String,
}

/// Extract display metadata for burn operations in the command queue.
pub fn collect_image_meta(commands: &[DldCommand]) -> Vec<Option<ImageMeta>> {
    let total_images = commands
        .iter()
        .filter(|cmd| {
            matches!(
                cmd,
                DldCommand::Burn { .. }
                    | DldCommand::SecBurn { .. }
                    | DldCommand::BurnBytes { .. }
                    | DldCommand::SecBurnBytes { .. }
                    | DldCommand::LegacyImage(_)
                    | DldCommand::PreparedImage(_)
            )
        })
        .count();
    let mut seq = 0usize;
    commands
        .iter()
        .map(|cmd| {
            let file_name = match cmd {
                DldCommand::Burn { file, .. } | DldCommand::SecBurn { file, .. } => {
                    short_name(file)
                }
                DldCommand::LegacyImage(img) => short_name(&img.file),
                DldCommand::PreparedImage(_)
                | DldCommand::BurnBytes { .. }
                | DldCommand::SecBurnBytes { .. } => "image.bin".into(),
                _ => return None,
            };
            seq += 1;
            Some(ImageMeta {
                index: seq,
                total_images,
                label: file_name,
            })
        })
        .collect()
}

fn short_name(path: &Path) -> String {
    path.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("image.bin")
        .to_string()
}

pub fn format_bytes(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_duration(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "--:--".into();
    }
    let total = secs.round() as u64;
    let mins = total / 60;
    let rem = total % 60;
    format!("{mins:02}:{rem:02}")
}

/// Render a high-resolution Unicode progress bar (`width` characters wide).
pub fn render_unicode_bar(done: usize, total: usize, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let ratio = if total == 0 {
        1.0
    } else {
        (done as f64 / total as f64).clamp(0.0, 1.0)
    };
    let eighths = (ratio * (width * 8) as f64).round() as usize;
    let full = (eighths / 8).min(width);
    let rem = eighths % 8;
    let mut bar = String::with_capacity(width * 4);
    for _ in 0..full {
        bar.push('█');
    }
    if full < width {
        if rem > 0 {
            bar.push(SUB_BLOCKS[rem]);
        } else {
            bar.push('░');
        }
        for _ in (full + 1)..width {
            bar.push('░');
        }
    }
    bar
}

pub struct BurnProgressReporter {
    is_tty: bool,
    meta: Vec<Option<ImageMeta>>,
    active_op: Option<usize>,
    op_started: Instant,
    tick: usize,
    last_bucket: Option<(usize, usize)>,
    line_open: bool,
}

impl BurnProgressReporter {
    pub fn new(raw_commands: &[DldCommand]) -> Self {
        Self::with_tty(raw_commands, std::io::stderr().is_terminal())
    }

    pub fn with_tty(raw_commands: &[DldCommand], is_tty: bool) -> Self {
        Self {
            is_tty,
            meta: collect_image_meta(raw_commands),
            active_op: None,
            op_started: Instant::now(),
            tick: 0,
            last_bucket: None,
            line_open: false,
        }
    }

    pub fn update(&mut self, op_idx: usize, op_total: usize, addr: u32, done: usize, total: usize) {
        if self.active_op != Some(op_idx) {
            self.active_op = Some(op_idx);
            self.op_started = Instant::now();
            self.tick = 0;
        } else {
            self.tick = self.tick.wrapping_add(1);
        }

        let elapsed = self.op_started.elapsed();
        let meta = self
            .meta
            .get(op_idx.saturating_sub(1))
            .and_then(|m| m.as_ref());

        if self.is_tty {
            let line = format_tty_line(
                meta, op_idx, op_total, addr, done, total, elapsed, self.tick,
            );
            let mut err = std::io::stderr().lock();
            if done >= total && total > 0 {
                let _ = writeln!(err, "\r\x1b[2K{line}");
                self.line_open = false;
            } else {
                let _ = write!(err, "\r\x1b[2K{line}");
                let _ = err.flush();
                self.line_open = true;
            }
        } else {
            let pct = if total == 0 {
                100
            } else {
                (done * 100) / total
            };
            let bucket = (op_idx, if done == total { 101 } else { pct / 10 });
            if done == 0 || done == total || self.last_bucket != Some(bucket) {
                self.last_bucket = Some(bucket);
                let step_str = meta
                    .map(|m| format!("{}/{} {}", m.index, m.total_images, m.label))
                    .unwrap_or_else(|| format!("{op_idx}/{op_total}"));
                let secs = elapsed.as_secs_f64();
                let rate_kib = if secs > 0.001 {
                    (done as f64 / 1024.0) / secs
                } else {
                    0.0
                };
                tracing::info!(
                    image = %step_str,
                    addr = %format!("0x{addr:08X}"),
                    progress = %format!("{pct:>3}% ({}/{})", format_bytes(done), format_bytes(total)),
                    speed = %format!("{rate_kib:.1} KiB/s"),
                    "burning"
                );
            }
        }
    }

    pub fn finish_aborted(&mut self) {
        if self.is_tty && self.line_open {
            let mut err = std::io::stderr().lock();
            let _ = writeln!(err);
            self.line_open = false;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn format_tty_line(
    meta: Option<&ImageMeta>,
    op_idx: usize,
    op_total: usize,
    addr: u32,
    done: usize,
    total: usize,
    elapsed: Duration,
    tick: usize,
) -> String {
    let pct = if total == 0 {
        100.0
    } else {
        (done as f64 * 100.0 / total as f64).clamp(0.0, 100.0)
    };
    let bar = render_unicode_bar(done, total, BAR_WIDTH);
    let secs = elapsed.as_secs_f64();
    let speed_kib = if secs > 0.005 && done > 0 {
        (done as f64 / 1024.0) / secs
    } else {
        0.0
    };
    let (idx, count, name) = match meta {
        Some(m) => (m.index, m.total_images, m.label.as_str()),
        None => (op_idx, op_total, "image.bin"),
    };

    if done >= total && total > 0 {
        format!(
            " \x1b[1;32m✔\x1b[0m \x1b[1m[{idx}/{count}]\x1b[0m \x1b[1;36m{name:<16}\x1b[0m \x1b[2m@ 0x{addr:08X}\x1b[0m \x1b[32m[{bar}]\x1b[0m \x1b[1;32m100.0%\x1b[0m ({}) \x1b[33m{speed_kib:>5.1} KiB/s\x1b[0m in {:.1}s",
            format_bytes(total),
            secs
        )
    } else {
        let spin = SPINNER[tick % SPINNER.len()];
        let eta = if speed_kib > 0.1 && total > done {
            format_duration(((total - done) as f64 / 1024.0) / speed_kib)
        } else {
            "--:--".into()
        };
        format!(
            " \x1b[1;36m{spin}\x1b[0m \x1b[1m[{idx}/{count}]\x1b[0m \x1b[1;36m{name:<16}\x1b[0m \x1b[2m@ 0x{addr:08X}\x1b[0m \x1b[36m[{bar}]\x1b[0m \x1b[1m{pct:>5.1}%\x1b[0m ({}/{}) \x1b[33m{speed_kib:>5.1} KiB/s\x1b[0m ETA {eta}",
            format_bytes(done),
            format_bytes(total),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn unicode_bar_renders_smooth_sub_blocks_and_bounds() {
        let empty = render_unicode_bar(0, 100, 10);
        assert_eq!(empty.chars().count(), 10);
        assert!(empty.chars().all(|c| c == '░'));

        let half = render_unicode_bar(50, 100, 10);
        assert_eq!(half.chars().count(), 10);
        assert!(half.starts_with("█████"));

        let full = render_unicode_bar(100, 100, 10);
        assert_eq!(full, "██████████");
    }

    #[test]
    fn collects_image_names_and_formats_tty_line() {
        let cmds = vec![
            DldCommand::ConfigureDualChip {
                target: dldtool_core::ChipTarget::Boot,
                mode: dldtool_core::DualChipMode::Flash,
            },
            DldCommand::Burn {
                addr: 0x30040000,
                file: PathBuf::from("/tmp/bootloader2.bin"),
                chip: None,
                magic: Some(0xBE57EC1C),
                remap: None,
                remap_both: false,
            },
        ];
        let meta = collect_image_meta(&cmds);
        assert!(meta[0].is_none());
        let m = meta[1].as_ref().unwrap();
        assert_eq!(m.index, 1);
        assert_eq!(m.total_images, 1);
        assert_eq!(m.label, "bootloader2.bin");

        let active = format_tty_line(
            Some(m),
            2,
            2,
            0x30040000,
            245_760,
            490_540,
            Duration::from_secs(2),
            1,
        );
        assert!(active.contains("bootloader2.bin"));
        assert!(active.contains("0x30040000"));
        assert!(active.contains("50.1%"));

        let done = format_tty_line(
            Some(m),
            2,
            2,
            0x30040000,
            490_540,
            490_540,
            Duration::from_millis(2500),
            10,
        );
        assert!(done.contains("✔"));
        assert!(done.contains("100.0%"));
        assert!(done.contains("2.5s"));
    }
}
