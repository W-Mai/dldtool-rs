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
