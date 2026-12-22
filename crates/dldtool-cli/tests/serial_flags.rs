use clap::Parser;
use dldtool_cli::cli::{Cli, Job};
use dldtool_core::SerialMode;
use std::process::Command;
static SPAWN_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
fn parse(args: &[&str]) -> anyhow::Result<Job> {
    Cli::try_parse_from(
        ["bes-dldtool", "legacy", "6", "unused", "pgm.bin"]
            .into_iter()
            .chain(args.iter().copied()),
    )?
    .compile()
}
#[test]
fn serial_flags_work_before_and_after_operation_tokens() {
    let job = parse(&[
        "-b",
        "115200",
        "--sec-boot-ver",
        "2",
        "--force-uart",
        "--usb-verbose",
    ])
    .unwrap();
    assert_eq!(job.options.baud, Some(115200));
    assert!(!job.options.no_sync);
    assert_eq!(job.options.sec_boot_ver, Some(2));
    assert!(job.options.verbose);
    assert_eq!(job.options.serial_mode(), SerialMode::Uart);
    let job = parse(&[
        "--u4",
        "16",
        "-b",
        "2000000",
        "--sec-boot-ver",
        "0x3",
        "--force-usb",
        "--usb-verbose",
    ])
    .unwrap();
    assert_eq!(job.options.baud, Some(2000000));
    assert_eq!(job.options.sec_boot_ver, Some(3));
    assert!(job.options.verbose);
    assert_eq!(job.options.serial_mode(), SerialMode::Usb);
    for args in [
        vec!["-b"],
        vec!["--sec-boot-ver", "65536"],
        vec!["--force-uart", "--force-usb"],
        vec!["--u4", "16", "--force-usb", "--force-uart"],
    ] {
        assert!(parse(&args).is_err());
    }
}
#[test]
fn vendor_update_form_and_single_address_compatibility_are_distinct() {
    use dldtool_core::DldCommand as C;
    let job = parse(&["--u4", "16/0x1234/0xFFFF", "--u4", "16"]).unwrap();
    assert_eq!(
        job.commands,
        [
            C::Ramrun,
            C::Update32 {
                addr: 16,
                value: 0x1234,
                mask: 0xFFFF
            },
            C::Read32 { addr: 16 }
        ]
    );
    assert!(parse(&["--u4", "16/2"]).is_err());
}

#[tokio::test]
async fn unsupported_write_address_is_explicit_and_verbose_alias_is_effective() {
    let _guard = SPAWN_LOCK.lock().await;
    let bin = env!("CARGO_BIN_EXE_bes-dldtool");
    let out = Command::new(bin)
        .args(["--waddr", "legacy", "6", "/no-port", "missing.bin"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--waddr is unsupported"));
    let out = Command::new(bin)
        .args([
            "--usb-verbose",
            "--dry-run",
            "legacy",
            "6",
            "unused",
            "missing.bin",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("serial options"));
}

#[cfg(target_os = "linux")]
mod pty {
    use super::SPAWN_LOCK;
    use dldtool_core::{BOOT_MAGIC_NUMBER, Packet, ProgrammerBin, crc32};
    use std::{
        os::unix::fs::OpenOptionsExt,
        path::PathBuf,
        process::Stdio,
        sync::atomic::{AtomicUsize, Ordering},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_serial::{SerialPort, SerialStream};
    static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
    struct Files(PathBuf);
    impl Files {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "dldtool-flags-{}-{}-{}",
                std::process::id(),
                NEXT_ID.fetch_add(1, Ordering::Relaxed),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir(&p).unwrap();
            Self(p)
        }
        fn write(&self, name: &str, data: &[u8]) -> PathBuf {
            let p = self.0.join(name);
            std::fs::write(&p, data).unwrap();
            p
        }
    }
    impl Drop for Files {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn pair() -> (SerialStream, std::fs::File, String) {
        let (master, mut slave) = SerialStream::pair().unwrap();
        slave.set_exclusive(false).unwrap();
        let name = slave.name().unwrap();
        let hold = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_CLOEXEC | libc::O_NOCTTY)
            .open(&name)
            .unwrap();
        drop(slave);
        (master, hold, name)
    }
    async fn receive(io: &mut SerialStream, kind: u8) -> Packet {
        let mut header = [0; 4];
        io.read_exact(&mut header).await.unwrap();
        let mut tail = vec![0; header[3] as usize + 1];
        io.read_exact(&mut tail).await.unwrap();
        let mut wire = header.to_vec();
        wire.extend(tail);
        let p = Packet::parse_with_checksum_mode(&wire, true).unwrap();
        assert_eq!(p.msg_type, kind);
        p
    }
    async fn reply(io: &mut SerialStream, p: &Packet, data: &[u8]) {
        io.write_all(
            &Packet::new_with_checksum_mode(p.msg_type, p.seq, data, true)
                .unwrap()
                .to_bytes(),
        )
        .await
        .unwrap();
    }
    async fn bootstrap(io: &mut SerialStream) {
        let info = receive(io, 0x53).await;
        assert_eq!(&info.payload[4..8], &4u32.to_le_bytes());
        reply(io, &info, &[0]).await;
        let code = receive(io, 0x54).await;
        let mut bytes = [0; 4];
        io.read_exact(&mut bytes).await.unwrap();
        assert_eq!(bytes, [1, 2, 3, 4]);
        reply(io, &code, &[0x20]).await;
        receive(io, 0x55).await;
        io.write_all(
            &Packet::new_with_checksum_mode(0x60, 0, &[5, 1, 0, 0x10, 0, 0], true)
                .unwrap()
                .to_bytes(),
        )
        .await
        .unwrap();
        let config = receive(io, 0x65).await;
        assert_eq!(config.payload, [0x14]);
        reply(io, &config, &[0, 1, 0, 1]).await;
    }
    async fn finish(child: tokio::process::Child) -> std::process::Output {
        let out = child.wait_with_output().await.unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }
    #[tokio::test]
    async fn layout_override_and_return_to_default_baud_are_sent_by_cli() {
        let _guard = SPAWN_LOCK.lock().await;
        let files = Files::new();
        let mut bytes = vec![0; 0x128];
        bytes[..4].copy_from_slice(&BOOT_MAGIC_NUMBER.to_le_bytes());
        bytes[6..8].copy_from_slice(&5u16.to_le_bytes());
        bytes.extend([1, 2, 3, 4]);
        bytes.extend(0x0410061Cu32.to_le_bytes());
        let pgm = files.write("pgm.bin", &bytes);
        let (mut device, _hold, name) = pair();
        let child = tokio::process::Command::new(env!("CARGO_BIN_EXE_bes-dldtool"))
            .args([
                "--no-sync",
                "-b",
                "115200",
                "--pgm-rate",
                "921600",
                "--sec-boot-ver",
                "2",
                "ramrun",
                &name,
                pgm.to_str().unwrap(),
                "--read32",
                "16",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let simulator = async {
            bootstrap(&mut device).await;
            let rate = receive(&mut device, 0).await;
            assert_eq!(rate.payload, [0xD1, 0, 0x10, 0x0E, 0]);
            reply(&mut device, &rate, &[0]).await;
            let read = receive(&mut device, 1).await;
            reply(&mut device, &read, &[0, 7, 0, 0, 0]).await;
        };
        let (_, out) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(simulator, finish(child))
        })
        .await
        .unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("VAL=0x00000007"));
    }
    #[tokio::test]
    async fn forced_usb_sends_two_sectors_before_ack_and_accepts_out_of_order_ack() {
        let _guard = SPAWN_LOCK.lock().await;
        let files = Files::new();
        let pgm = files.write(
            "pgm.bin",
            &ProgrammerBin::build_synthetic(0x0410061C, &[1, 2, 3, 4], ""),
        );
        let image = vec![0xA5; 8200];
        let path = files.write("image.bin", &image);
        let spec = format!("0x10040000:{}", path.display());
        let (mut device, _hold, name) = pair();
        let child = tokio::process::Command::new(env!("CARGO_BIN_EXE_bes-dldtool"))
            .args([
                "--no-sync",
                "--no-shutdown",
                "--force-usb",
                "burn",
                &name,
                pgm.to_str().unwrap(),
                "--image",
                &spec,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let simulator = async {
            bootstrap(&mut device).await;
            let start = receive(&mut device, 0x61).await;
            reply(&mut device, &start, &[0]).await;
            let first = receive(&mut device, 0x62).await;
            let mut data = vec![0; 4096];
            device.read_exact(&mut data).await.unwrap();
            assert_eq!(data, image[..4096]);
            assert_eq!(&first.payload[4..8], &crc32(&data).to_le_bytes());
            let second = receive(&mut device, 0x62).await;
            device.read_exact(&mut data).await.unwrap();
            assert_eq!(data, image[4096..8192]);
            assert_eq!(second.seq, 0xC2);
            reply(&mut device, &second, &[0x60, 1, 0]).await;
            assert!(
                tokio::time::timeout(Duration::from_millis(5), device.read_exact(&mut [0; 1]))
                    .await
                    .is_err(),
                "window advanced before its oldest sector completed"
            );
            reply(&mut device, &first, &[0x60, 0, 0]).await;
            let third = receive(&mut device, 0x62).await;
            let mut tail = [0; 8];
            device.read_exact(&mut tail).await.unwrap();
            assert_eq!(tail, image[8192..]);
            assert_eq!(third.seq, 0xC3);
            reply(&mut device, &third, &[0x60, 2, 0]).await;
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(simulator, finish(child))
        })
        .await
        .unwrap();
    }
}
