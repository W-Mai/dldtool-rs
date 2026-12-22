use clap::Parser;
use dldtool_cli::cli::Cli;
use dldtool_core::{BOOT_MAGIC_NUMBER, DldCommand as C, LegacyImage, MagicWrite};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
fn parse(args: &[&str]) -> Vec<C> {
    Cli::try_parse_from(
        ["bes-dldtool", "legacy", "1", "unused", "pgm.bin"]
            .into_iter()
            .chain(args.iter().copied()),
    )
    .unwrap()
    .compile()
    .unwrap()
    .commands
}
fn image(command: &C) -> &LegacyImage {
    let C::LegacyImage(image) = command else {
        panic!("expected image")
    };
    image
}
struct Files(PathBuf);
impl Files {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "dldtool-images-{}-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, data).unwrap();
        path
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
#[test]
fn single_use_modifiers_and_global_skip_policies() {
    let commands = parse(&[
        "--addr",
        "16",
        "--sec-addr",
        "32",
        "-M",
        "--sec-file",
        "s.bin",
        "f.bin",
        "next.bin",
        "--auto-magic",
        "0x1234",
        "custom.bin",
        "--no-default-magic",
        "--no-sec-default-magic",
    ]);
    assert_eq!(commands.len(), 4);
    let s = image(&commands[0]);
    assert!(s.security);
    assert_eq!(s.addr, Some(32));
    assert_eq!(s.auto_magic, Some(BOOT_MAGIC_NUMBER));
    let f = image(&commands[1]);
    assert!(!f.security);
    assert_eq!(f.addr, Some(16));
    assert_eq!(f.auto_magic, None);
    assert_eq!(image(&commands[2]).addr, None);
    assert_eq!(image(&commands[2]).auto_magic, None);
    assert_eq!(image(&commands[3]).auto_magic, Some(0x1234));
    assert!(commands.iter().all(|c| !image(c).default_magic));
    let commands = parse(&["--no-default-magic", "f.bin", "--sec-file", "s.bin"]);
    assert!(!image(&commands[0]).default_magic);
    assert!(image(&commands[1]).default_magic);
}
#[test]
fn vendor_file_sequence_uses_each_files_own_address() {
    let commands = parse(&[
        "-M",
        "bl.bin",
        "--set-dual-chip",
        "1",
        "--addr",
        "0x10040000",
        "ap.bin",
        "cp.bin",
        "--pgm-rate",
        "2000000",
    ]);
    let images: Vec<_> = commands
        .iter()
        .filter_map(|c| {
            if let C::LegacyImage(i) = c {
                Some(i)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(images.len(), 3);
    assert_eq!(images[0].addr, None);
    assert_eq!(images[0].auto_magic, Some(BOOT_MAGIC_NUMBER));
    assert_eq!(images[1].addr, Some(0x10040000));
    assert_eq!(images[2].addr, None);
}
#[test]
fn address_scoped_magic_is_attached_after_atomic_file_loading() {
    let files = Files::new();
    let path = files.write("raw.bin", &[0; 12]);
    let commands = parse(&["--addr", "16", path.to_str().unwrap(), "-m", "20/0x1234"]);
    let prepared = C::resolve_files(&commands).unwrap();
    let C::PreparedImage(prepared) = &prepared[0] else {
        panic!()
    };
    assert_eq!(
        prepared.magic,
        [MagicWrite {
            addr: 20,
            value: 0x1234
        }]
    );
    assert_eq!(&prepared.masked_data().unwrap()[4..8], &[0xFF; 4]);
    let bad = parse(&["--addr", "16", path.to_str().unwrap(), "-m", "26"]);
    assert!(C::resolve_files(&bad).is_err());
    let missing = parse(&["--addr", "16", path.to_str().unwrap(), "--sec-magic", "16"]);
    assert!(C::resolve_files(&missing).is_err());
}
#[test]
fn modern_explicit_file_preserves_trailer_while_legacy_implicit_strips_it() {
    let files = Files::new();
    let mut bytes = vec![1, 2, 3, 4, 5, 6, 7, 8];
    bytes.extend(0x10040000u32.to_le_bytes());
    let path = files.write("with-address.bin", &bytes);
    let old = parse(&[path.to_str().unwrap()]);
    let ready = C::resolve_files(&old).unwrap();
    assert!(matches!(&ready[0],C::PreparedImage(i) if i.data==bytes[..8] && i.addr==0x10040000));
    let modern = C::Burn {
        addr: 0x10040000,
        file: path,
        chip: None,
        magic: None,
        remap: None,
        remap_both: false,
    };
    let ready = C::resolve_files(&[modern]).unwrap();
    assert!(matches!(&ready[0],C::BurnBytes{data,..} if data==&bytes));
}
#[test]
fn late_bad_image_fails_before_even_opening_the_serial_port() {
    let files = Files::new();
    let pgm = files.write(
        "pgm.bin",
        &dldtool_core::ProgrammerBin::build_synthetic(0x0410061c, &[1, 2, 3, 4], ""),
    );
    let mut bytes = vec![0; 8];
    bytes.extend(0x10040000u32.to_le_bytes());
    let good = files.write("good.bin", &bytes);
    let bad = files.write("bad.bin", &[0; 4]);
    let out = Command::new(env!("CARGO_BIN_EXE_bes-dldtool"))
        .args([
            "legacy",
            "1",
            "/no-such-device",
            pgm.to_str().unwrap(),
            good.to_str().unwrap(),
            bad.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("implicit image needs data"), "{stderr}");
    assert!(!stderr.contains("transport error"));
    assert!(Path::new(&pgm).exists());
}
