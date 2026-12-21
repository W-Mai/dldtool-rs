use async_trait::async_trait;
use dldtool_core::*;
use std::collections::VecDeque;
#[derive(Default)]
struct Script {
    input: VecDeque<u8>,
    writes: Vec<Vec<u8>>,
    unread_at_write: Vec<usize>,
    baud: u32,
    flushes: u32,
}
impl Script {
    fn reply(&mut self, kind: u8, seq: u8, payload: &[u8]) {
        self.input.extend(
            Packet::new_with_checksum_mode(kind, seq, payload, true)
                .unwrap()
                .to_bytes(),
        );
    }
}
#[async_trait]
impl Transport for Script {
    async fn open(&mut self, _: &str, baud: u32) -> Result<(), DldError> {
        self.baud = baud;
        Ok(())
    }
    async fn close(&mut self) -> Result<(), DldError> {
        Ok(())
    }
    async fn write(&mut self, bytes: &[u8]) -> Result<(), DldError> {
        self.writes.push(bytes.to_vec());
        self.unread_at_write.push(self.input.len());
        Ok(())
    }
    async fn read_exact(&mut self, len: usize, timeout: u32) -> Result<Vec<u8>, DldError> {
        if self.input.len() < len {
            return Err(DldError::Timeout(timeout));
        }
        Ok(self.input.drain(..len).collect())
    }
    async fn read(&mut self, len: usize, timeout: u32) -> Result<Vec<u8>, DldError> {
        self.read_exact(len, timeout).await
    }
    async fn set_baud_rate(&mut self, baud: u32) -> Result<(), DldError> {
        self.baud = baud;
        Ok(())
    }
    async fn flush_input(&mut self) -> Result<(), DldError> {
        self.flushes += 1;
        Ok(())
    }
    async fn set_rts(&mut self, _: bool) -> Result<(), DldError> {
        Ok(())
    }
    async fn set_dtr(&mut self, _: bool) -> Result<(), DldError> {
        Ok(())
    }
    async fn delay_ms(&mut self, _: u32) -> Result<(), DldError> {
        Ok(())
    }
}
#[tokio::test]
async fn controller_query_boot_resolution_and_failed_ack_cache() {
    let mut io = Script::default();
    io.reply(0x65, 0, &[0, 4, 3, 9]);
    io.reply(0x65, 1, &[0]);
    io.reply(0x65, 2, &[0x6A]);
    let mut ctx = DldContext::new(io);
    ctx.programmer_version = 0x0105;
    ctx.programmer_config().await.unwrap();
    ctx.set_dual_chip_target(ChipTarget::Boot, DualChipMode::FlashAndSecReg)
        .await
        .unwrap();
    assert_eq!(ctx.current_chip, Some(3));
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[1], true)
            .unwrap()
            .payload,
        [0x61, 3, 1, 1]
    );
    assert!(
        ctx.set_dual_chip_target(ChipTarget::Address(0x10000000), DualChipMode::Flash)
            .await
            .is_err()
    );
    assert_eq!(ctx.current_chip, None);
    assert_eq!(ctx.current_dual_mode, None);
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[2], true)
            .unwrap()
            .payload,
        [0x61, 0, 0, 0, 0x10, 1, 0]
    );
    assert!(ctx.set_dual_chip(1, DualChipMode::Flash).await.is_err());
    assert_eq!(ctx.transport.writes.len(), 3);
    ctx.close().await.unwrap();
    assert_eq!(ctx.flash_controllers, None);
}

#[tokio::test]
async fn version_and_device_preflight_reject_late_bad_targets_without_writes() {
    let mut ctx = DldContext::new(Script::default());
    ctx.programmer_version = 0x0104;
    ctx.flash_controllers = Some(FlashControllers::parse(&[4, 0, 9]).unwrap());
    assert!(matches!(
        ctx.set_dual_chip(3, DualChipMode::Flash).await,
        Err(DldError::UnsupportedByProgrammerVersion { .. })
    ));
    assert!(
        ctx.erase_target(ChipTarget::Address(0x10000000))
            .await
            .is_err()
    );
    ctx.programmer_version = 0x0105;
    assert!(
        ctx.preflight_device_commands(&[
            DldCommand::EraseTarget {
                target: ChipTarget::All
            },
            DldCommand::ConfigureDualChip {
                target: ChipTarget::Index(1),
                mode: DualChipMode::Flash
            }
        ])
        .is_err()
    );
    assert!(ctx.transport.writes.is_empty());
    ctx.programmer_version = 0x0103;
    ctx.programmer_config().await.unwrap();
    assert_eq!(ctx.flash_controllers, Some(FlashControllers::legacy()));
    assert!(ctx.transport.writes.is_empty());
}

#[tokio::test]
async fn address_erase_queries_size_and_uses_a_separate_timeout() {
    let mut io = Script::default();
    io.reply(0x65, 0, &[0, 0, 0, 0x80, 0]);
    let mut ctx = DldContext::new(io);
    ctx.programmer_version = 0x0105;
    ctx.flash_controllers = Some(FlashControllers::legacy());
    assert!(matches!(
        ctx.erase_target(ChipTarget::Address(0x10000000)).await,
        Err(DldError::Timeout(600000))
    ));
    assert_eq!(ctx.timeout_ms, 2000);
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[0], true)
            .unwrap()
            .payload,
        [0x13, 0, 0, 0, 0x10, 0]
    );
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[1], true)
            .unwrap()
            .payload,
        [0x31, 0, 0, 0, 0x10, 0]
    );
}

#[tokio::test]
async fn flash_info_shares_cached_queries_and_reuses_size_for_erase() {
    let mut io = Script::default();
    let uid = [
        0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E,
        0x1F,
    ];
    let mut uid_reply = vec![0];
    uid_reply.extend(uid);
    io.reply(0x65, 0, &[0, 4, 2, 0b0101]);
    io.reply(0x65, 1, &[0, 0x85, 0x60, 0x18]);
    io.reply(0x65, 2, &uid_reply);
    io.reply(0x65, 3, &[0, 0, 0, 0x40, 0]);
    io.reply(0x65, 4, &[0]);
    io.reply(0x66, 5, &[0, 0, 0, 0x20, 0x0C, 0, 0x10, 0, 0]);
    let mut ctx = DldContext::new(io);
    ctx.programmer_version = 0x0105;
    ctx.programmer_config().await.unwrap();
    let info = ctx
        .dispatch(&DldCommand::FlashInfo {
            target: ChipTarget::Boot,
        })
        .await
        .unwrap();
    assert_eq!(
        info,
        CommandResult::FlashInfo(FlashInfo {
            controllers: FlashControllers {
                count: 4,
                boot_index: 2,
                valid_map: 0b0101,
            },
            chips: vec![FlashChipInfo {
                target: ChipTarget::Index(2),
                jedec_id: Some([0x85, 0x60, 0x18]),
                unique_id: Some(uid),
                size: Some(4 * 1024 * 1024),
            }],
        })
    );
    // Subsequent queries and erase on the same controller index reuse the cached values without extra I/O.
    assert_eq!(
        ctx.dispatch(&DldCommand::FlashId {
            target: ChipTarget::Boot
        })
        .await
        .unwrap(),
        CommandResult::FlashId {
            target: ChipTarget::Index(2),
            id: [0x85, 0x60, 0x18]
        }
    );
    assert_eq!(
        ctx.dispatch(&DldCommand::FlashSize {
            target: ChipTarget::Index(2)
        })
        .await
        .unwrap(),
        CommandResult::FlashSize {
            target: ChipTarget::Index(2),
            size: 4 * 1024 * 1024
        }
    );
    ctx.erase_target(ChipTarget::Boot).await.unwrap();
    assert_eq!(ctx.transport.writes.len(), 5);
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[1], true)
            .unwrap()
            .payload,
        [0x11, 2, 0]
    );
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[2], true)
            .unwrap()
            .payload,
        [0x12, 2, 0]
    );
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[3], true)
            .unwrap()
            .payload,
        [0x13, 2, 0]
    );
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[4], true)
            .unwrap()
            .payload,
        [0x31, 2, 0]
    );
    let sector = ctx
        .dispatch(&DldCommand::SectorInfo { addr: 0x0C200123 })
        .await
        .unwrap();
    assert_eq!(
        sector,
        CommandResult::SectorInfo(SectorInfo {
            requested_addr: 0x0C200123,
            sector_addr: 0x0C200000,
            sector_len: 0x1000,
        })
    );
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[5], true)
            .unwrap()
            .payload,
        [0x23, 0x01, 0x20, 0x0C]
    );
}

#[tokio::test]
async fn flash_info_old_version_gates_and_malformed_replies_fail_explicitly() {
    let mut io = Script::default();
    io.reply(0x65, 0, &[0, 0xEF, 0x40, 0x16]);
    io.reply(0x65, 1, &[0; 17]);
    let mut ctx = DldContext::new(io);
    ctx.programmer_version = 0x0102;
    ctx.programmer_config().await.unwrap();
    // On 0x0102, FlashInfo skips size (returning None) and uses 1-byte [0x11]/[0x12] payloads.
    let CommandResult::FlashInfo(info) = ctx
        .dispatch(&DldCommand::FlashInfo {
            target: ChipTarget::All,
        })
        .await
        .unwrap()
    else {
        panic!("expected FlashInfo");
    };
    assert_eq!(info.chips[0].size, None);
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[0], true)
            .unwrap()
            .payload,
        [0x11]
    );
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[1], true)
            .unwrap()
            .payload,
        [0x12]
    );
    // Version 0x0100 rejects Flash ID/UniqueId/Size queries before writing.
    ctx.programmer_version = 0x0100;
    ctx.flash_chips = std::array::from_fn(|_| None);
    assert!(matches!(
        ctx.get_flash_id(ChipTarget::Boot).await,
        Err(DldError::UnsupportedByProgrammerVersion { version: 0x0100 })
    ));
    assert_eq!(ctx.transport.writes.len(), 2);

    // Malformed reply lengths fail rather than returning fabricated data.
    let mut bad = Script::default();
    bad.reply(0x65, 0, &[0, 1, 2]); // 2 bytes instead of 3 for JEDEC ID
    bad.reply(0x66, 1, &[0, 1, 2, 3, 4]); // 4 bytes instead of 8 for SectorInfo
    let mut ctx = DldContext::new(bad);
    ctx.programmer_version = 0x0105;
    ctx.flash_controllers = Some(FlashControllers::legacy());
    assert!(ctx.get_flash_id(ChipTarget::Boot).await.is_err());
    assert!(ctx.get_sector_info(0x10000000).await.is_err());
}

#[tokio::test]
async fn bulk_read_and_sec_reg_read_enforce_exact_wire_protocol_and_bounds() {
    let mut io = Script::default();
    let bulk_payload: Vec<u8> = (0..5000).map(|i| (i & 0xFF) as u8).collect();
    io.reply(0x03, 0, &[0]);
    io.input.extend(&bulk_payload);
    io.reply(0x65, 1, &[0]);
    io.reply(0x65, 2, &[0, 0xDE, 0xAD, 0xBE, 0xEF, 0x55]);
    let mut ctx = DldContext::new(io);
    ctx.programmer_version = 0x0105;
    ctx.flash_controllers = Some(FlashControllers::parse(&[2, 0, 0b11]).unwrap());

    assert_eq!(
        ctx.dispatch(&DldCommand::BulkRead {
            addr: 0x30000000,
            len: 5000
        })
        .await
        .unwrap(),
        CommandResult::BulkRead {
            addr: 0x30000000,
            data: bulk_payload,
        }
    );
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[0], true)
            .unwrap()
            .payload,
        [0, 0, 0, 0x30, 0x88, 0x13, 0, 0]
    );

    assert_eq!(
        ctx.dispatch(&DldCommand::SecRegRead {
            addr: 0x00001000,
            len: 5,
            chip: Some(1),
        })
        .await
        .unwrap(),
        CommandResult::SecRegRead {
            addr: 0x00001000,
            data: vec![0xDE, 0xAD, 0xBE, 0xEF, 0x55],
        }
    );
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[1], true)
            .unwrap()
            .payload,
        [0x61, 1, 1, 1]
    );
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[2], true)
            .unwrap()
            .payload,
        [0x44, 0, 0x10, 0, 0, 5]
    );

    // Invalid ranges/lengths send nothing.
    let mut ctx = DldContext::new(Script::default());
    assert!(ctx.bulk_read(0x20000000, 0).await.is_err());
    assert!(ctx.bulk_read(u32::MAX, 2).await.is_err());
    assert!(ctx.sec_reg_read(0x1000, 0).await.is_err());
    assert!(ctx.sec_reg_read(0x1000, 17).await.is_err());
    assert!(ctx.sec_reg_read(u32::MAX, 2).await.is_err());
    assert!(ctx.transport.writes.is_empty());

    // Truncated raw stream, bad ACK status, sequence mismatch, and short sec_reg_read reply fail.
    let mut truncated = Script::default();
    truncated.reply(0x03, 0, &[0]);
    truncated.input.extend([1, 2, 3]);
    let mut ctx = DldContext::new(truncated);
    assert!(matches!(
        ctx.bulk_read(0x30000000, 8).await,
        Err(DldError::Timeout(2000))
    ));

    let mut bad_seq = Script::default();
    bad_seq.reply(0x03, 9, &[0]);
    let mut ctx = DldContext::new(bad_seq);
    assert!(matches!(
        ctx.bulk_read(0x30000000, 4).await,
        Err(DldError::SeqMismatch {
            expected: 0,
            got: 9
        })
    ));

    let mut short_sec = Script::default();
    short_sec.reply(0x65, 0, &[0, 1, 2, 3]);
    let mut ctx = DldContext::new(short_sec);
    assert!(ctx.sec_reg_read(0x1000, 4).await.is_err());
}

#[tokio::test]
async fn bootmode_get_set_clear_and_flash_boot_finalizer_wire_semantics() {
    let mut io = Script::default();
    io.reply(0x00, 0, &[0, 0x78, 0x56, 0x34, 0x12]);
    io.reply(0x00, 1, &[0]);
    io.reply(0x00, 2, &[0]);
    let mut ctx = DldContext::new(io);
    assert_eq!(
        ctx.dispatch(&DldCommand::GetBootMode).await.unwrap(),
        CommandResult::BootMode { mode: 0x12345678 }
    );
    ctx.dispatch(&DldCommand::SetBootMode { mode: 0xABCDEF01 })
        .await
        .unwrap();
    ctx.dispatch(&DldCommand::ClearBootMode { mode: 0x00000001 })
        .await
        .unwrap();
    ctx.dispatch(&DldCommand::FlashBoot).await.unwrap();
    assert!(ctx.do_flash_boot);
    assert!(!ctx.do_reboot);
    assert!(!ctx.skip_shutdown);
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[0], true)
            .unwrap()
            .payload,
        [0xE3]
    );
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[1], true)
            .unwrap()
            .payload,
        [0xE1, 0x01, 0xEF, 0xCD, 0xAB]
    );
    assert_eq!(
        Packet::parse_with_checksum_mode(&ctx.transport.writes[2], true)
            .unwrap()
            .payload,
        [0xE2, 0x01, 0x00, 0x00, 0x00]
    );
    // Short get-bootmode reply fails rather than fabricating zero.
    let mut bad = Script::default();
    bad.reply(0x00, 0, &[0, 1, 2]);
    let mut ctx = DldContext::new(bad);
    assert!(ctx.sys_cmd_get_bootmode().await.is_err());
}

#[tokio::test]
async fn usb_window_waits_for_contiguous_completion_before_sliding() {
    let mut io = Script::default();
    io.reply(0x61, 0, &[0]);
    io.reply(0x62, 0xC2, &[0x60, 1, 0]);
    io.reply(0x62, 0xC1, &[0x60, 0, 0]);
    io.reply(0x62, 0xC3, &[0x60, 2, 0]);
    let mut ctx = DldContext::new(io);
    ctx.serial_mode = SerialMode::Usb;
    ctx.burn_file(0x10040000, &vec![0; 8200]).await.unwrap();
    assert_eq!(ctx.transport.writes[3][2], 0xC2);
    assert_eq!(ctx.transport.unread_at_write[3], 24);
    assert_eq!(ctx.transport.writes[5][2], 0xC3);
    assert_eq!(ctx.transport.unread_at_write[5], 8);
}

#[tokio::test]
async fn usb_window_rejects_bad_ack_without_committing_magic() {
    for (seq, payload) in [
        (0xC1, vec![0x65, 0, 0]),
        (0xC1, vec![0x60, 9, 0]),
        (0xC2, vec![0x60, 0, 0]),
    ] {
        let mut io = Script::default();
        io.reply(0x61, 0, &[0]);
        io.reply(0x62, seq, &payload);
        let mut ctx = DldContext::new(io);
        ctx.serial_mode = SerialMode::Usb;
        let image = LegacyImage {
            file: "unused.bin".into(),
            addr: Some(0x10000000),
            security: false,
            chip: None,
            default_magic: true,
            auto_magic: None,
            remap: None,
            remap_both: false,
        }
        .prepare(vec![0; 8200])
        .unwrap();
        assert!(
            ctx.dispatch(&DldCommand::PreparedImage(image))
                .await
                .is_err()
        );
        assert_eq!(ctx.transport.writes.len(), 5);
        assert_eq!(ctx.transport.writes[1][1], 0x62);
        assert_eq!(ctx.transport.writes[3][1], 0x62);
    }
}

#[tokio::test]
async fn old_programmer_rejects_rate_change_before_io() {
    let mut ctx = DldContext::new(Script::default());
    ctx.programmer_version = 0x0101;
    assert!(matches!(
        ctx.sys_cmd_set_dld_rate(2_000_000).await,
        Err(DldError::UnsupportedByProgrammerVersion { .. })
    ));
    assert!(ctx.transport.writes.is_empty());
    assert_eq!(ctx.active_baud, 921600);
}

#[tokio::test]
async fn ack_errors_stop_without_replaying_writes() {
    for (kind, seq, payload) in [
        (0x84, 0, vec![0x17]),
        (0x84, 1, vec![0]),
        (0x50, 0, vec![0]),
        (0x84, 0, vec![]),
    ] {
        let mut io = Script::default();
        io.reply(kind, seq, &payload);
        let mut ctx = DldContext::new(io);
        assert!(ctx.efuse_write(1, 1).await.is_err());
        assert_eq!(ctx.transport.writes.len(), 1);
    }
}
#[tokio::test]
async fn cancellation_and_invalid_ranges_send_nothing() {
    let mut ctx = DldContext::new(Script::default());
    assert!(ctx.burn_file(u32::MAX, &[1, 2]).await.is_err());
    assert!(ctx.burn_file(0, &[]).await.is_err());
    ctx.cancellation_token().cancel();
    assert!(matches!(
        ctx.sys_cmd_reboot().await,
        Err(DldError::Cancelled)
    ));
    assert!(ctx.transport.writes.is_empty());
}
#[tokio::test]
async fn baud_ack_sequence_wrap_and_read_results() {
    let mut io = Script::default();
    io.reply(0, 255, &[0]);
    io.reply(0, 0, &[0x32]);
    io.reply(0x84, 1, &[0, 0x34, 0x12]);
    io.reply(1, 2, &[0, 1]);
    let mut ctx = DldContext::new(io);
    ctx.send_seq = 255;
    ctx.programmer_version = 0x0102;
    ctx.sys_cmd_set_dld_rate(2_000_000).await.unwrap();
    assert!(ctx.sys_cmd_set_dld_rate(115200).await.is_err());
    assert_eq!(ctx.transport.baud, 2_000_000);
    assert_eq!(
        ctx.dispatch(&DldCommand::EfuseRead { page: 3 })
            .await
            .unwrap(),
        CommandResult::Efuse {
            page: 3,
            value: 0x1234
        }
    );
    assert!(ctx.read_mem32(0x20000000).await.is_err());
}
#[tokio::test]
async fn programmer_download_wire_format() {
    let raw = ProgrammerBin::build_synthetic(0x0410061c, &[1, 2, 3, 4], "");
    let pgm = ProgrammerBin::parse(&raw).unwrap();
    let mut io = Script::default();
    io.reply(0x53, 0, &[0]);
    io.reply(0x54, 0xA2, &[0x20]);
    let mut ctx = DldContext::new(io);
    ctx.run_programmer(&pgm).await.unwrap();
    let packets = &ctx.transport.writes;
    let info = Packet::parse_with_checksum_mode(&packets[0], true).unwrap();
    assert_eq!(&info.payload[..8], &[0x1c, 6, 0x10, 4, 4, 0, 0, 0]);
    assert_eq!(&info.payload[8..], &crc32(&[1, 2, 3, 4]).to_le_bytes());
    assert_eq!(&packets[1][..7], &[0xBE, 0x54, 0xA2, 3, 0, 0, 0]);
    assert_eq!(packets[2], [1, 2, 3, 4]);
    assert_eq!(&packets[3][..4], &[0xBE, 0x55, 1, 0]);
}
#[tokio::test]
async fn sector_crc_length_index_and_progress() {
    let data = vec![0xA5; 4099];
    let mut io = Script::default();
    io.reply(0x61, 0, &[0]);
    io.reply(0x62, 0xC1, &[0x60, 0, 0]);
    io.reply(0x62, 0xC2, &[0x60, 1, 0]);
    let mut ctx = DldContext::new(io);
    let mut progress = vec![];
    ctx.burn_file_with_progress(0x10000000, &data, &mut |d, t| progress.push((d, t)))
        .await
        .unwrap();
    assert_eq!(progress, [(0, 4099), (4096, 4099), (4099, 4099)]);
    let first = Packet::parse_with_checksum_mode(&ctx.transport.writes[1], true).unwrap();
    assert_eq!(&first.payload[..4], &4096u32.to_le_bytes());
    assert_eq!(&first.payload[4..8], &crc32(&data[..4096]).to_le_bytes());
    assert_eq!(&first.payload[8..], &[0, 0, 0]);
    assert_eq!(ctx.transport.writes[2], data[..4096]);
    assert_eq!(ctx.transport.writes[4], data[4096..]);
}
#[tokio::test]
async fn invalid_later_command_fails_before_any_device_write() {
    let programmer =
        ProgrammerBin::parse(&ProgrammerBin::build_synthetic(0x0410061c, &[1, 2, 3], "")).unwrap();
    let commands = [
        DldCommand::EraseChip { chip: None },
        DldCommand::BurnBytes {
            addr: 0,
            data: vec![],
            chip: None,
            magic: None,
            remap: None,
            remap_both: false,
        },
    ];
    let mut ctx = DldContext::new(Script::default());
    assert!(matches!(
        ctx.main_loop(&commands, &programmer).await,
        Err(DldError::Protocol(_))
    ));
    assert!(ctx.transport.writes.is_empty());
}

#[tokio::test]
async fn secure_signature_transfer_and_fatal_error() {
    let pgm =
        ProgrammerBin::parse(&ProgrammerBin::build_synthetic(0x0410061c, &[1, 2, 3], "")).unwrap();
    let mut io = Script::default();
    io.reply(0x51, 0, &[0]);
    io.reply(0x52, 0xA1, &[0]);
    io.reply(0x53, 1, &[0]);
    io.reply(0x54, 0xA2, &[0x20]);
    let mut ctx = DldContext::new(io);
    ctx.secure_boot = true;
    ctx.run_programmer(&pgm).await.unwrap();
    let info = Packet::parse_with_checksum_mode(&ctx.transport.writes[0], true).unwrap();
    assert_eq!(&info.payload[..2], &0x61Cu16.to_le_bytes());
    assert_eq!(&info.payload[2..], &crc32(&pgm.signature).to_le_bytes());
    assert_eq!(ctx.transport.writes[2], pgm.signature);
    let mut io = Script::default();
    io.reply(0x51, 0, &[0x17]);
    let mut ctx = DldContext::new(io);
    ctx.secure_boot = true;
    assert!(ctx.run_programmer(&pgm).await.unwrap_err().is_critical());
    assert_eq!(ctx.transport.writes.len(), 1);
}

#[tokio::test]
async fn handshake_and_bounded_retries() {
    let mut io = Script::default();
    io.input.extend(b"boot log\n");
    io.reply(0x50, 7, &[0, 5, 0]);
    io.reply(0x50, 7, &[2, 5, 0]);
    // Real BES2800BP RAM programmer emits a 0x10 notification frame before 0x60 sector-size sync.
    io.reply(0x10, 0, &[0x00, 0x02, 0x03, 0x00, 0x00, 0x00]);
    io.reply(0x60, 1, &[5, 1, 0, 0xD0, 0x03, 0]);
    io.reply(0x50, 0, &[1, 2, 0, 0x10, 0, 0]);
    let mut ctx = DldContext::new(io);
    ctx.sync_with_rom().await.unwrap();
    assert_eq!(&ctx.transport.writes[0][..5], &[0xBE, 0x50, 7, 1, 1]);
    // Real RAM programmer emits MsgType::SectorSize (0x60) with 6-byte [version, sector_mask].
    ctx.programmer_sync().await.unwrap();
    assert_eq!(ctx.programmer_version, 0x0105);
    // Legacy simulator MsgType::Sync (0x50) remains accepted for compatibility.
    ctx.programmer_sync().await.unwrap();
    assert_eq!(ctx.programmer_version, 0x0201);
    ctx.sync_retries = 2;
    assert!(matches!(
        ctx.sync_with_rom().await,
        Err(DldError::Timeout(_))
    ));
    assert_eq!(ctx.transport.flushes, 2);

    // When auto_sector_size is enabled, programmer_sync prefers the vendor default
    // 32KiB (0x8000) even when 4KiB (0x1000) is also present in the mask (0x0003D000),
    // because dual-chip NOR flash requires >= 32KiB erase/burn alignment.
    let mut auto_io = Script::default();
    auto_io.reply(0x60, 0, &[5, 1, 0, 0xD0, 0x03, 0]);
    let mut auto_ctx = DldContext::new(auto_io);
    auto_ctx.auto_sector_size = true;
    auto_ctx.programmer_sync().await.unwrap();
    assert_eq!(auto_ctx.sector_size, 32_768);
}

#[test]
fn parses_external_or_synthetic_multi_version_programmer_artifacts() {
    for entry in [0x2001_0644u32, 0x0405_0844u32, 0x0410_061Cu32] {
        let raw = ProgrammerBin::build_synthetic(entry, &[0x12, 0x34, 0x56, 0x78], "BUILD=OK");
        let parsed = ProgrammerBin::parse(&raw).unwrap();
        assert_eq!(parsed.header.version, 5);
        assert_eq!(parsed.code_address, entry);
        assert_eq!(parsed.computed_code_crc(), parsed.code_crc);
        assert!(!parsed.code.is_empty());
    }
    if let Ok(dir) = std::env::var("BES_TEST_PROGRAMMER_DIR") {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "bin")
                && let Ok(raw) = std::fs::read(&path)
                && let Ok(parsed) = ProgrammerBin::parse(&raw)
            {
                assert_eq!(parsed.computed_code_crc(), parsed.code_crc);
            }
        }
    }
}
