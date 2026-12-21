use clap::Parser;
use dldtool_cli::{cli::Cli, queue::number, task};
use dldtool_core::{ChipTarget, DldCommand as C, DualChipMode};
use std::{path::Path, process::Command};
fn compile(args: &[&str]) -> anyhow::Result<dldtool_cli::cli::Job> {
    Cli::try_parse_from(std::iter::once("bes-dldtool").chain(args.iter().copied()))?.compile()
}
#[test]
fn declarative_run_legacy_and_task_burn_have_parity() {
    let a = compile(&["burn", "COM3", "pgm.bin", "--image", "0x1000:fw.bin"]).unwrap();
    let b = compile(&["run", "COM3", "pgm.bin", "--burn", "0x1000:fw.bin"]).unwrap();
    let dual = compile(&[
        "burn",
        "COM3",
        "pgm.bin",
        "--image",
        "0x30040000:bl2.bin,dual-chip=1,magic=0xBE57EC1C",
        "--image",
        "0x28000000:sensor.bin,dual-chip=0",
    ])
    .unwrap();
    assert_eq!(
        dual.commands[0],
        C::ConfigureDualChip {
            target: dldtool_core::ChipTarget::Boot,
            mode: dldtool_core::DualChipMode::Flash,
        }
    );
    assert_eq!(
        dual.commands[2],
        C::ConfigureDualChip {
            target: dldtool_core::ChipTarget::Boot,
            mode: dldtool_core::DualChipMode::Disabled,
        }
    );
    let c = compile(&[
        "legacy", "1", "COM3", "pgm.bin", "--addr", "0x1000", "fw.bin",
    ])
    .unwrap();
    assert_eq!(a.commands, b.commands);
    let C::LegacyImage(image) = &c.commands[0] else {
        panic!("expected a legacy image")
    };
    let prepared = image.prepare(vec![1, 2, 3, 4]).unwrap();
    assert_eq!(prepared.addr, 0x1000);
    assert_eq!(prepared.data, [1, 2, 3, 4]);
    assert!(prepared.magic.is_empty());
    let text = "[device]\nprogrammer='pgm.bin'\n[[task]]\nname='flash'\n[[task.ops]]\nkind='burn'\naddr='0x1000'\nfile='fw.bin'\n";
    let (_, d, _) = task::parse(text, "flash", Path::new("")).unwrap();
    assert_eq!(a.commands, d);
}
#[test]
fn legacy_mode_six_matches_declarative_ramrun_with_and_without_operations() {
    for (modern_ops, legacy_ops) in [
        (vec![], vec![]),
        (vec!["--read32", "0x20000000"], vec!["--u4", "0x20000000"]),
        (vec!["--write32", "16/5"], vec!["--w4", "16/5"]),
        (
            vec!["--read32", "16", "--write32", "16/5"],
            vec!["--u4", "16", "--w4", "16/5"],
        ),
    ] {
        let mut modern = vec!["ramrun", "COM3", "pgm.bin"];
        modern.extend(modern_ops);
        let mut legacy = vec!["legacy", "6", "COM3", "pgm.bin"];
        legacy.extend(legacy_ops);
        let modern = compile(&modern).unwrap();
        let legacy = compile(&legacy).unwrap();
        assert_eq!(modern.commands, legacy.commands);
        assert_eq!(legacy.commands.first(), Some(&C::Ramrun));
        assert!(!legacy.options.no_shutdown);
    }
}

#[test]
fn legacy_mode_six_places_initial_ramrun_before_explicit_finalizers() {
    for (suffix, finalizers) in [
        (vec!["--shutdown"], vec![C::Shutdown]),
        (vec!["--reboot"], vec![C::Reboot]),
        (vec!["--reboot", "--shutdown"], vec![C::Reboot, C::Shutdown]),
        (vec!["--shutdown", "--reboot"], vec![C::Shutdown, C::Reboot]),
    ] {
        let mut args = vec!["legacy", "6", "COM3", "pgm.bin", "--u4", "16"];
        args.extend(suffix);
        let mut expected = vec![C::Ramrun, C::Read32 { addr: 16 }];
        expected.extend(finalizers);
        assert_eq!(compile(&args).unwrap().commands, expected);
    }
    let job = compile(&["legacy", "6", "COM3", "pgm.bin", "--shutdown"]).unwrap();
    assert_eq!(job.commands, [C::Ramrun, C::Shutdown]);
    let job = compile(&["--reboot", "legacy", "6", "COM3", "pgm.bin"]).unwrap();
    assert_eq!(job.commands, [C::Ramrun]);
    assert!(job.options.reboot);
}

#[test]
fn run_preserves_mixed_order_and_global_options() {
    let job = compile(&[
        "run",
        "COM3",
        "pgm.bin",
        "--write32",
        "16/5",
        "--read32",
        "16",
        "--write32",
        "16/9",
        "--pgm-rate",
        "2000000",
        "--no-shutdown",
    ])
    .unwrap();
    assert_eq!(
        job.commands,
        [
            C::Write32 { addr: 16, value: 5 },
            C::Read32 { addr: 16 },
            C::Write32 { addr: 16, value: 9 }
        ]
    );
    assert_eq!(job.options.pgm_rate, Some(2_000_000));
    assert!(job.options.no_shutdown);
}
#[test]
fn chip_scope_and_task_option_precedence() {
    let job = compile(&[
        "run",
        "COM3",
        "p",
        "--chip",
        "1",
        "--burn",
        "16:f",
        "--sec-burn",
        "0:s,chip=0",
    ])
    .unwrap();
    assert!(matches!(job.commands[0], C::Burn { chip: Some(1), .. }));
    assert!(matches!(job.commands[1], C::SecBurn { chip: Some(0), .. }));
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tasks.toml");
    let job = compile(&[
        "--pgm-rate",
        "115200",
        "task",
        "COM3",
        "flash",
        "--file",
        path.to_str().unwrap(),
    ])
    .unwrap();
    assert_eq!(job.options.pgm_rate, Some(115200));
    assert_eq!(job.options.sector_size_kib, Some(4));
}

#[test]
fn multi_stage_burn_run_and_task_compile_to_identical_stages() {
    let chained_burn = compile(&[
        "burn",
        "/dev/ttyACM0",
        "nor_pgm.bin",
        "--image",
        "0x30100000:tee.bin,dual-chip=1",
        "--image",
        "0x30200000:ap.bin",
        "burn",
        "/dev/ttyACM0",
        "emmc_pgm.bin",
        "--image",
        "2795557:cp.bin",
    ])
    .unwrap();
    let flag_burn = compile(&[
        "burn",
        "/dev/ttyACM0",
        "nor_pgm.bin",
        "--image",
        "0x30100000:tee.bin,dual-chip=1",
        "--image",
        "0x30200000:ap.bin",
        "--programmer",
        "emmc_pgm.bin",
        "--image",
        "2795557:cp.bin",
    ])
    .unwrap();
    let staged_run = compile(&[
        "run",
        "/dev/ttyACM0",
        "nor_pgm.bin",
        "--burn",
        "0x30100000:tee.bin,dual-chip=1",
        "--burn",
        "0x30200000:ap.bin",
        "--programmer",
        "emmc_pgm.bin",
        "--burn",
        "2795557:cp.bin",
    ])
    .unwrap();
    assert_eq!(chained_burn.stages.len(), 2);
    assert_eq!(chained_burn.stages, flag_burn.stages);
    assert_eq!(chained_burn.stages, staged_run.stages);
    assert_eq!(chained_burn.stages[0].programmer, Path::new("nor_pgm.bin"));
    assert_eq!(chained_burn.stages[1].programmer, Path::new("emmc_pgm.bin"));
    assert_eq!(chained_burn.stages[0].commands.len(), 3);
    assert_eq!(chained_burn.stages[1].commands.len(), 1);

    let toml_ops = "[device]\nprogrammer='nor_pgm.bin'\npgm_rate=3000000\nsector_size_kib=64\n[[task]]\nname='all'\n[[task.ops]]\nkind='burn'\naddr=0x30100000\nfile='tee.bin'\ndual_chip=1\n[[task.ops]]\nkind='burn'\naddr=0x30200000\nfile='ap.bin'\n[[task.ops]]\nkind='programmer'\nfile='emmc_pgm.bin'\nsector_size_kib=32\n[[task.ops]]\nkind='burn'\naddr=2795557\nfile='cp.bin'\n";
    let (stages_from_ops, _) = task::parse_stages(toml_ops, "all", Path::new("")).unwrap();
    let toml_stages = "[device]\nprogrammer='nor_pgm.bin'\npgm_rate=3000000\nsector_size_kib=64\n[[task]]\nname='all'\n[[task.stages]]\nprogrammer='nor_pgm.bin'\n[[task.stages.ops]]\nkind='burn'\naddr=0x30100000\nfile='tee.bin'\ndual_chip=1\n[[task.stages.ops]]\nkind='burn'\naddr=0x30200000\nfile='ap.bin'\n[[task.stages]]\nprogrammer='emmc_pgm.bin'\nsector_size_kib=32\n[[task.stages.ops]]\nkind='burn'\naddr=2795557\nfile='cp.bin'\n";
    let (stages_from_table, _) = task::parse_stages(toml_stages, "all", Path::new("")).unwrap();
    assert_eq!(stages_from_ops, stages_from_table);
    assert_eq!(stages_from_ops[0].commands, chained_burn.stages[0].commands);
    assert_eq!(stages_from_ops[1].commands, chained_burn.stages[1].commands);
    assert_eq!(stages_from_ops[0].sector_size_kib, None);
    assert_eq!(stages_from_ops[1].sector_size_kib, Some(32));
}

#[test]
fn malformed_numbers_options_and_overflows_fail() {
    for bad in ["nope", "-1", "0x", "4294967296"] {
        assert!(number(bad).is_err());
    }
    for args in [
        vec!["run", "COM3", "p", "--read32"],
        vec!["run", "COM3", "p", "--unknown"],
        vec!["efuse-write", "COM3", "p", "--write", "256/1"],
        vec!["efuse-write", "COM3", "p", "--write", "1/65536"],
        vec!["burn", "COM3", "p", "--image", "0x10:"],
        vec!["burn", "COM3", "p", "--image", "16:f,remap-both"],
        vec!["legacy", "1", "COM3", "p", "--addr", "1"],
        vec!["legacy", "1", "COM3", "p", "--sec-addr", "16"],
        vec!["--sector-size-kib", "3", "ramrun", "COM3", "p"],
    ] {
        assert!(compile(&args).is_err(), "{args:?}");
    }
}
#[test]
fn task_paths_and_strict_schema() {
    let text = "[device]\nprogrammer='pgm.bin'\npgm_rate=2000000\n[[task]]\nname='flash'\n[[task.ops]]\nkind='burn'\naddr=4096\nfile='fw.bin'\ndual_chip=1\n[[task.ops]]\nkind='set-dual-chip'\nmode=0\n";
    let (pgm, cmds, config) = task::parse(text, "flash", Path::new("nested")).unwrap();
    assert_eq!(pgm, Path::new("nested/pgm.bin"));
    assert_eq!(config.pgm_rate, Some(2000000));
    assert!(matches!(
        &cmds[0],
        C::ConfigureDualChip {
            target: ChipTarget::Boot,
            mode: DualChipMode::Flash
        }
    ));
    assert!(matches!(&cmds[1],C::Burn{file,..} if file==Path::new("nested/fw.bin")));
    assert!(matches!(
        &cmds[2],
        C::ConfigureDualChip {
            target: ChipTarget::Boot,
            mode: DualChipMode::Disabled
        }
    ));
    assert!(
        task::parse(
            &text.replace("addr=4096", "addr='oops'"),
            "flash",
            Path::new("")
        )
        .is_err()
    );
    assert!(
        task::parse(
            &text.replace("addr=4096", "addr=4096\ntyop=1"),
            "flash",
            Path::new("")
        )
        .is_err()
    );
    assert!(
        task::parse(
            &format!("{text}\n[[task]]\nname='flash'\nops=[]"),
            "flash",
            Path::new("")
        )
        .is_err()
    );
}
#[test]
fn all_declarative_modes_compile() {
    for tail in [
        vec!["erase-chip"],
        vec!["erase-sector", "--range", "4096/4096"],
        vec!["sec-burn", "--image", "0:sec.bin"],
        vec!["sec-erase", "--range", "0/4096"],
        vec!["ramrun", "--read32", "16"],
        vec!["efuse-read", "--page", "1"],
        vec!["efuse-write", "--write", "1/2"],
    ] {
        let mut args = vec![tail[0], "COM3", "pgm.bin"];
        args.extend_from_slice(&tail[1..]);
        assert!(compile(&args).is_ok(), "{args:?}");
    }
}
#[test]
fn executable_dry_run_and_irreversible_guard_do_not_open_port() {
    let bin = env!("CARGO_BIN_EXE_bes-dldtool");
    let out = Command::new(bin)
        .args([
            "--dry-run",
            "run",
            "/missing-port",
            "missing.bin",
            "--read32",
            "0x20",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Read32 { addr: 32 }"));
    let out = Command::new(bin)
        .args([
            "efuse-write",
            "/missing-port",
            "missing.bin",
            "--write",
            "1/2",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("requires --yes"));
}
