use clap::Parser;
use dldtool_cli::cli::Cli;
use dldtool_core::{ChipTarget as T, DldCommand as C, DualChipMode};
use std::process::Command;
fn parse(args: &[&str]) -> anyhow::Result<Vec<C>> {
    Ok(Cli::try_parse_from(
        ["bes-dldtool", "legacy", "1", "unused", "pgm.bin"]
            .into_iter()
            .chain(args.iter().copied()),
    )?
    .compile()?
    .commands)
}
#[test]
fn erase_boot_all_index_and_address_are_distinct() {
    assert_eq!(
        parse(&["--erase-chip"]).unwrap(),
        [C::EraseTarget { target: T::All }]
    );
    assert_eq!(
        parse(&["--erase-chip-index", "-1"]).unwrap(),
        [C::EraseTarget { target: T::Boot }]
    );
    assert_eq!(
        parse(&["--erase-chip-index", "-2"]).unwrap(),
        [C::EraseTarget { target: T::All }]
    );
    assert_eq!(
        parse(&["--erase-chip-index", "3"]).unwrap(),
        [C::EraseTarget {
            target: T::Index(3)
        }]
    );
    assert_eq!(
        parse(&["--erase-chip-addr", "0x10000000"]).unwrap(),
        [C::EraseTarget {
            target: T::Address(0x10000000)
        }]
    );
}
#[test]
fn dual_plain_mode_and_explicit_target_mode_syntax() {
    assert_eq!(
        parse(&["--set-dual-chip", "1"]).unwrap(),
        [C::ConfigureDualChip {
            target: T::Boot,
            mode: DualChipMode::Flash
        }]
    );
    assert_eq!(
        parse(&["--set-dual-chip-index", "-1/2"]).unwrap(),
        [C::ConfigureDualChip {
            target: T::Boot,
            mode: DualChipMode::FlashAndSecReg
        }]
    );
    assert_eq!(
        parse(&["--set-dual-chip-index", "3/0"]).unwrap(),
        [C::ConfigureDualChip {
            target: T::Index(3),
            mode: DualChipMode::Disabled
        }]
    );
    assert_eq!(
        parse(&["--set-dual-chip-addr", "0x10000000/2"]).unwrap(),
        [C::ConfigureDualChip {
            target: T::Address(0x10000000),
            mode: DualChipMode::FlashAndSecReg
        }]
    );
    for args in [
        ["--erase-chip-index", "8"],
        ["--erase-chip-index", "-3"],
        ["--set-dual-chip-index", "-2/1"],
        ["--set-dual-chip-index", "1/3"],
        ["--set-dual-chip", "1/2"],
        ["--set-dual-chip-addr", "0x100000000/1"],
    ] {
        assert!(parse(&args).is_err(), "{args:?}");
    }
}
#[test]
fn new_erase_forms_cannot_bypass_confirmation() {
    for option in ["--erase-chip-index", "--erase-chip-addr"] {
        let out = Command::new(env!("CARGO_BIN_EXE_bes-dldtool"))
            .args(["legacy", "1", "/no-device", "missing.bin", option, "0"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("requires --yes"));
    }
}

#[test]
fn flash_and_sector_info_parse_across_declarative_run_legacy_and_task() {
    let job = Cli::try_parse_from([
        "bes-dldtool",
        "flash-info",
        "unused",
        "pgm.bin",
        "--chip",
        "2",
    ])
    .unwrap()
    .compile()
    .unwrap();
    assert_eq!(
        job.commands,
        [C::FlashInfo {
            target: T::Index(2)
        }]
    );

    let job = Cli::try_parse_from([
        "bes-dldtool",
        "sector-info",
        "unused",
        "pgm.bin",
        "--addr",
        "0x10000000",
    ])
    .unwrap()
    .compile()
    .unwrap();
    assert_eq!(job.commands, [C::SectorInfo { addr: 0x10000000 }]);

    assert_eq!(
        parse(&[
            "--flash-info",
            "--flash-id-index",
            "-1",
            "--flash-size-addr",
            "0x10000000",
            "--flash-unique-id-index",
            "3",
            "--sector-info",
            "0x10001000",
        ])
        .unwrap(),
        [
            C::FlashInfo { target: T::All },
            C::FlashId { target: T::Boot },
            C::FlashSize {
                target: T::Address(0x10000000)
            },
            C::FlashUniqueId {
                target: T::Index(3)
            },
            C::SectorInfo { addr: 0x10001000 },
        ]
    );

    let toml = r#"
[device]
programmer = "pgm.bin"
[[task]]
name = "inspect"
ops = [
  { kind = "flash-info" },
  { kind = "flash-id", chip = 1 },
  { kind = "flash-size", addr = "0x10000000" },
  { kind = "flash-unique-id" },
  { kind = "sector-info", addr = "0x10002000" },
]
"#;
    let (_, commands, _) =
        dldtool_cli::task::parse(toml, "inspect", std::path::Path::new(".")).unwrap();
    assert_eq!(
        commands,
        [
            C::FlashInfo { target: T::All },
            C::FlashId {
                target: T::Index(1)
            },
            C::FlashSize {
                target: T::Address(0x10000000)
            },
            C::FlashUniqueId { target: T::Boot },
            C::SectorInfo { addr: 0x10002000 },
        ]
    );

    let job = Cli::try_parse_from([
        "bes-dldtool",
        "sec-read",
        "unused",
        "pgm.bin",
        "--chip",
        "1",
        "--range",
        "0x1000/16",
    ])
    .unwrap()
    .compile()
    .unwrap();
    assert_eq!(
        job.commands,
        [C::SecRegRead {
            addr: 0x1000,
            len: 16,
            chip: Some(1)
        }]
    );

    let job = Cli::try_parse_from([
        "bes-dldtool",
        "bulk-read",
        "unused",
        "pgm.bin",
        "--range",
        "0x20000000/64",
    ])
    .unwrap()
    .compile()
    .unwrap();
    assert_eq!(
        job.commands,
        [C::BulkRead {
            addr: 0x20000000,
            len: 64
        }]
    );

    assert_eq!(
        parse(&[
            "--chip",
            "2",
            "--sec-read",
            "0x1000/8",
            "--bulk-read",
            "0x30000000/32"
        ])
        .unwrap(),
        [
            C::SecRegRead {
                addr: 0x1000,
                len: 8,
                chip: Some(2)
            },
            C::BulkRead {
                addr: 0x30000000,
                len: 32
            }
        ]
    );
    assert!(parse(&["--sec-read", "0x1000/0"]).is_err());
    assert!(parse(&["--sec-read", "0x1000/17"]).is_err());
    assert!(parse(&["--bulk-read", "0x30000000/0"]).is_err());

    let job = Cli::try_parse_from([
        "bes-dldtool",
        "bootmode",
        "unused",
        "pgm.bin",
        "--set",
        "0x10",
        "--clear",
        "0x02",
        "--get",
    ])
    .unwrap()
    .compile()
    .unwrap();
    assert_eq!(
        job.commands,
        [
            C::SetBootMode { mode: 0x10 },
            C::ClearBootMode { mode: 0x02 },
            C::GetBootMode
        ]
    );

    let job = Cli::try_parse_from(["bes-dldtool", "flash-boot", "unused", "pgm.bin"])
        .unwrap()
        .compile()
        .unwrap();
    assert_eq!(job.commands, [C::FlashBoot]);

    assert!(
        Cli::try_parse_from([
            "bes-dldtool",
            "--reboot",
            "--flash-boot",
            "flash-boot",
            "unused",
            "pgm.bin"
        ])
        .is_err()
    );

    let toml = r#"
[device]
programmer = "pgm.bin"
[[task]]
name = "boot"
ops = [
  { kind = "set-bootmode", mode = "0x12345678" },
  { kind = "clr-bootmode", mode = 1 },
  { kind = "get-bootmode" },
  { kind = "flash-boot" },
]
"#;
    let (_, commands, _) =
        dldtool_cli::task::parse(toml, "boot", std::path::Path::new(".")).unwrap();
    assert_eq!(
        commands,
        [
            C::SetBootMode { mode: 0x12345678 },
            C::ClearBootMode { mode: 1 },
            C::GetBootMode,
            C::FlashBoot,
        ]
    );
}
