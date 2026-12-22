#![cfg(target_os = "linux")]
use dldtool_core::{Packet, ProgrammerBin};
use std::{
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    process::Stdio,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_serial::{SerialPort, SerialStream};
static NEXT_FIXTURE_ID: AtomicUsize = AtomicUsize::new(0);
static PTY_SESSION_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn allocate_pty() -> (SerialStream, std::fs::File, String) {
    let (device, mut held_slave) = SerialStream::pair().unwrap();
    held_slave.set_exclusive(false).unwrap();
    let port = held_slave.name().unwrap();
    // Keep the PTY alive with O_CLOEXEC so child processes do not inherit the slave fd.
    let slave_lifetime = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NOCTTY)
        .open(&port)
        .unwrap();
    drop(held_slave);
    (device, slave_lifetime, port)
}
struct Fixture(PathBuf);
impl Fixture {
    fn new(prefix: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}-{}",
            std::process::id(),
            NEXT_FIXTURE_ID.fetch_add(1, Ordering::Relaxed),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        Self(root)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
async fn receive(port: &mut SerialStream, kind: u8) -> Packet {
    let mut header = [0; 4];
    port.read_exact(&mut header).await.unwrap();
    let mut bytes = header.to_vec();
    let mut tail = vec![0; header[3] as usize + 1];
    port.read_exact(&mut tail).await.unwrap();
    bytes.extend(tail);
    let packet = Packet::parse_with_checksum_mode(&bytes, true).unwrap();
    assert_eq!(packet.msg_type, kind);
    packet
}
async fn reply(port: &mut SerialStream, kind: u8, seq: u8, payload: &[u8]) {
    port.write_all(
        &Packet::new_with_checksum_mode(kind, seq, payload, true)
            .unwrap()
            .to_bytes(),
    )
    .await
    .unwrap();
}
#[tokio::test]
async fn executable_reads_memory_through_a_real_pty() {
    assert_ramrun_session(&["ramrun"], &["--read32", "0x20000000"], true, None).await;
}

#[tokio::test]
async fn legacy_mode_six_reads_memory_without_shutdown() {
    assert_ramrun_session(&["legacy", "6"], &["--u4", "0x20000000"], true, None).await;
}

#[tokio::test]
async fn legacy_mode_six_without_operations_leaves_programmer_running() {
    assert_ramrun_session(&["legacy", "6"], &[], false, None).await;
}

#[tokio::test]
async fn legacy_mode_six_explicit_finalizers_override_initial_ramrun() {
    let cases: &[(&[&str], u8)] = &[
        (&["--u4", "0x20000000", "--shutdown"], 0xF2),
        (&["--u4", "0x20000000", "--reboot"], 0xF1),
        (&["--u4", "0x20000000", "--flash-boot"], 0xF3),
        (&["--u4", "0x20000000", "--reboot", "--shutdown"], 0xF2),
        (&["--u4", "0x20000000", "--shutdown", "--reboot"], 0xF1),
        (&["--u4", "0x20000000", "--reboot", "--flash-boot"], 0xF3),
        (&["--u4", "0x20000000", "--flash-boot", "--shutdown"], 0xF2),
    ];
    for (operations, finalizer) in cases {
        assert_ramrun_session(&["legacy", "6"], operations, true, Some(*finalizer)).await;
    }
    assert_ramrun_session(&["--reboot", "legacy", "6"], &[], false, Some(0xF1)).await;
    assert_ramrun_session(&["--flash-boot", "legacy", "6"], &[], false, Some(0xF3)).await;
    assert_ramrun_session(
        &["--reboot", "legacy", "6"],
        &["--shutdown"],
        false,
        Some(0xF2),
    )
    .await;
}

async fn assert_ramrun_session(
    mode: &[&str],
    operations: &[&str],
    read_memory: bool,
    finalizer: Option<u8>,
) {
    let _session_guard = PTY_SESSION_LOCK.lock().await;
    let fixture = Fixture::new("dldtool-cli");
    let path = fixture.0.join("programmer.bin");
    std::fs::write(
        &path,
        ProgrammerBin::build_synthetic(0x0410061c, &[1, 2, 3, 4], ""),
    )
    .unwrap();
    let (mut device, _slave_lifetime, port) = allocate_pty();
    let child = tokio::process::Command::new(env!("CARGO_BIN_EXE_bes-dldtool"))
        .arg("--no-sync")
        .args(mode)
        .args([port.as_str(), path.to_str().unwrap()])
        .args(operations)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let device_task = async {
        let info = receive(&mut device, 0x53).await;
        reply(&mut device, 0x53, info.seq, &[0]).await;
        let code = receive(&mut device, 0x54).await;
        assert_eq!(code.seq, 0xA2);
        let mut raw = [0; 4];
        device.read_exact(&mut raw).await.unwrap();
        assert_eq!(raw, [1, 2, 3, 4]);
        reply(&mut device, 0x54, code.seq, &[0x20]).await;
        receive(&mut device, 0x55).await;
        reply(&mut device, 0x50, 0, &[1, 2, 0, 0x10, 0, 0]).await;
        let config = receive(&mut device, 0x65).await;
        reply(&mut device, 0x65, config.seq, &[0, 1, 0, 1]).await;
        if read_memory {
            let read = receive(&mut device, 1).await;
            assert_eq!(read.payload, [0, 0, 0, 0x20, 4]);
            reply(&mut device, 1, read.seq, &[0, 0x78, 0x56, 0x34, 0x12]).await;
        }
        if let Some(expected) = finalizer {
            let command = receive(&mut device, 0).await;
            assert_eq!(command.payload, [expected]);
            reply(&mut device, 0, command.seq, &[0]).await;
        }
    };
    let process = async {
        let output = child.wait_with_output().await.unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    let (_, output) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(device_task, process)
    })
    .await
    .unwrap();
    if read_memory {
        assert!(String::from_utf8_lossy(&output.stdout).contains("ADDR=0x20000000 VAL=0x12345678"));
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(5), device.read_exact(&mut [0; 1]))
            .await
            .is_err(),
        "unexpected trailing command after RAM-run completion"
    );
}

#[tokio::test]
async fn executable_queries_flash_and_sector_info_through_a_real_pty() {
    let _session_guard = PTY_SESSION_LOCK.lock().await;
    let fixture = Fixture::new("dldtool-cli-info");
    let path = fixture.0.join("programmer.bin");
    std::fs::write(
        &path,
        ProgrammerBin::build_synthetic(0x0410061c, &[1, 2, 3, 4], ""),
    )
    .unwrap();
    let (mut device, _slave_lifetime, port) = allocate_pty();
    let child = tokio::process::Command::new(env!("CARGO_BIN_EXE_bes-dldtool"))
        .args([
            "--no-sync",
            "--no-shutdown",
            "run",
            port.as_str(),
            path.to_str().unwrap(),
            "--flash-info",
            "--sector-info",
            "0x10040100",
            "--bulk-read",
            "0x20000000/6",
            "--sec-read",
            "0x00001000/4",
            "--set-bootmode",
            "0x10000000",
            "--clr-bootmode",
            "0x00000001",
            "--get-bootmode",
            "--flash-boot",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let device_task = async {
        let info = receive(&mut device, 0x53).await;
        reply(&mut device, 0x53, info.seq, &[0]).await;
        let code = receive(&mut device, 0x54).await;
        let mut raw = [0; 4];
        device.read_exact(&mut raw).await.unwrap();
        reply(&mut device, 0x54, code.seq, &[0x20]).await;
        receive(&mut device, 0x55).await;
        reply(&mut device, 0x50, 0, &[5, 1, 0, 0x10, 0, 0]).await;
        let ctrl = receive(&mut device, 0x65).await;
        assert_eq!(ctrl.payload, [0x14]);
        reply(&mut device, 0x65, ctrl.seq, &[0, 2, 1, 0b10]).await;
        let jedec = receive(&mut device, 0x65).await;
        assert_eq!(jedec.payload, [0x11, 1, 0]);
        reply(&mut device, 0x65, jedec.seq, &[0, 0x85, 0x60, 0x18]).await;
        let uid = receive(&mut device, 0x65).await;
        assert_eq!(uid.payload, [0x12, 1, 0]);
        reply(
            &mut device,
            0x65,
            uid.seq,
            &[
                0, 0xAA, 0xBB, 0xCC, 0xDD, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
            ],
        )
        .await;
        let size = receive(&mut device, 0x65).await;
        assert_eq!(size.payload, [0x13, 1, 0]);
        reply(&mut device, 0x65, size.seq, &[0, 0, 0, 0x80, 0]).await;
        let sec = receive(&mut device, 0x66).await;
        assert_eq!(sec.payload, [0x00, 0x01, 0x04, 0x10]);
        reply(
            &mut device,
            0x66,
            sec.seq,
            &[0, 0, 0x00, 0x04, 0x10, 0, 0x10, 0, 0],
        )
        .await;
        let bulk = receive(&mut device, 0x03).await;
        assert_eq!(bulk.payload, [0, 0, 0, 0x20, 6, 0, 0, 0]);
        reply(&mut device, 0x03, bulk.seq, &[0]).await;
        device
            .write_all(&[0x10, 0x20, 0x30, 0x40, 0x50, 0x60])
            .await
            .unwrap();
        let sec_read = receive(&mut device, 0x65).await;
        assert_eq!(sec_read.payload, [0x44, 0, 0x10, 0, 0, 4]);
        reply(
            &mut device,
            0x65,
            sec_read.seq,
            &[0, 0xCA, 0xFE, 0xBA, 0xBE],
        )
        .await;
        let set_bm = receive(&mut device, 0x00).await;
        assert_eq!(set_bm.payload, [0xE1, 0, 0, 0, 0x10]);
        reply(&mut device, 0x00, set_bm.seq, &[0]).await;
        let clr_bm = receive(&mut device, 0x00).await;
        assert_eq!(clr_bm.payload, [0xE2, 1, 0, 0, 0]);
        reply(&mut device, 0x00, clr_bm.seq, &[0]).await;
        let get_bm = receive(&mut device, 0x00).await;
        assert_eq!(get_bm.payload, [0xE3]);
        reply(&mut device, 0x00, get_bm.seq, &[0, 0xFE, 0xCA, 0x00, 0x10]).await;
        let fboot = receive(&mut device, 0x00).await;
        assert_eq!(fboot.payload, [0xF3]);
        reply(&mut device, 0x00, fboot.seq, &[0]).await;
    };
    let process = async {
        let output = child.wait_with_output().await.unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    let (_, output) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(device_task, process)
    })
    .await
    .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("[FLASH_CTRL] COUNT=2 BOOT=1 VALID_MAP=0x02"),
        "{stdout}"
    );
    assert!(
        stdout.contains(
            "[FLASH_INFO] TARGET=1 JEDEC=85-60-18 SIZE=8388608 UID=AABBCCDD0102030405060708090A0B0C"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("[SECTOR_INFO] QUERY=0x10040100 ADDR=0x10040000 LEN=0x00001000"),
        "{stdout}"
    );
    assert!(
        stdout.contains("[BULK_READ] ADDR=0x20000000 LEN=6 DATA=102030405060"),
        "{stdout}"
    );
    assert!(
        stdout.contains("[SEC_READ] ADDR=0x00001000 LEN=4 DATA=CAFEBABE"),
        "{stdout}"
    );
    assert!(stdout.contains("[BOOTMODE] VAL=0x1000CAFE"), "{stdout}");
}
