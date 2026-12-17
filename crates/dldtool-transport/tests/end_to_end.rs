use dldtool_core::*;
use dldtool_transport::LoopbackTransport;

async fn receive(io: &mut LoopbackTransport, kind: u8) -> Packet {
    let mut wire = io.read_exact(4, 500).await.unwrap();
    wire.extend(io.read_exact(wire[3] as usize + 1, 500).await.unwrap());
    assert!(checksum::verify_packet_with_mode(&wire, true));
    let packet = Packet::parse_with_checksum_mode(&wire, true).unwrap();
    assert_eq!(packet.msg_type, kind);
    packet
}
async fn reply(io: &mut LoopbackTransport, kind: u8, seq: u8, data: &[u8]) {
    let wire = Packet::new_with_checksum_mode(kind, seq, data, true)
        .unwrap()
        .to_bytes();
    // Exercise partial headers and coalesced payloads, not packet-sized reads.
    for chunk in wire.chunks(3) {
        io.write(chunk).await.unwrap();
    }
}
#[tokio::test]
async fn legacy_image_wire_bytes_defer_magic_and_never_send_the_address_trailer() {
    for security in [false, true] {
        for fail in [false, true] {
            let addr = if security {
                0x00100000u32
            } else {
                0x10000000u32
            };
            let original = vec![0xA5; if security { 4101 } else { 12 }];
            let mut file = original.clone();
            file.extend(addr.to_le_bytes());
            let image = LegacyImage {
                file: "image.bin".into(),
                addr: None,
                security,
                chip: None,
                default_magic: true,
                auto_magic: None,
                remap: None,
                remap_both: false,
            }
            .prepare(file)
            .unwrap();
            let (host, mut device) = LoopbackTransport::pair();
            let mut ctx = DldContext::new(host);
            let simulator = async {
                let start_kind = if security { 0x67 } else { 0x61 };
                let data_kind = if security { 0x68 } else { 0x62 };
                let start = receive(&mut device, start_kind).await;
                assert_eq!(&start.payload[..4], &addr.to_le_bytes());
                assert_eq!(&start.payload[4..8], &(original.len() as u32).to_le_bytes());
                assert_eq!(
                    &start.payload[8..],
                    &if security { 0u32 } else { 4096 }.to_le_bytes()
                );
                reply(&mut device, start_kind, start.seq, &[0]).await;
                let header = receive(&mut device, data_kind).await;
                assert_eq!(header.seq, if security { 1 } else { 0xC1 });
                assert_eq!(&header.payload[..4], &(original.len() as u32).to_le_bytes());
                let bytes = device.read_exact(original.len(), 500).await.unwrap();
                assert_eq!(&bytes[..4], &[0xFF; 4]);
                assert_eq!(&bytes[4..], &original[4..]);
                assert_eq!(&header.payload[4..8], &crc32(&bytes).to_le_bytes());
                reply(
                    &mut device,
                    data_kind,
                    header.seq,
                    &[if fail { 0x65 } else { 0x60 }, 0, 0],
                )
                .await;
                if !fail {
                    let magic = receive(&mut device, 0x65).await;
                    assert_eq!(magic.payload[0], if security { 0x42 } else { 0x22 });
                    assert_eq!(&magic.payload[1..5], &addr.to_le_bytes());
                    assert_eq!(&magic.payload[5..], &BOOT_MAGIC_NUMBER.to_le_bytes());
                    reply(&mut device, 0x65, magic.seq, &[0]).await;
                }
                assert!(
                    device.read_exact(1, 500).await.is_err(),
                    "unexpected extra data or magic"
                );
            };
            let sender = async {
                let result = ctx.dispatch(&DldCommand::PreparedImage(image)).await;
                ctx.close().await.unwrap();
                result
            };
            let (result, ()) = tokio::join!(sender, simulator);
            assert_eq!(result.is_err(), fail);
        }
    }
}

#[tokio::test]
async fn controller_targets_follow_capabilities_and_versioned_wire_formats() {
    let (host, mut device) = LoopbackTransport::pair();
    let mut ctx = DldContext::new(host);
    ctx.programmer_version = 0x0105;
    let commands = [
        DldCommand::ConfigureDualChip {
            target: ChipTarget::Boot,
            mode: DualChipMode::Flash,
        },
        DldCommand::EraseTarget {
            target: ChipTarget::All,
        },
        DldCommand::EraseTarget {
            target: ChipTarget::Address(0x20000000),
        },
    ];
    let simulator = async {
        let expected = [
            vec![0x14],
            vec![0x61, 3, 1, 0],
            vec![0x13, 0, 0],
            vec![0x31, 0, 0],
            vec![0x13, 3, 0],
            vec![0x31, 3, 0],
            vec![0x13, 0, 0, 0, 0x20, 0],
            vec![0x31, 0, 0, 0, 0x20, 0],
        ];
        for payload in expected {
            let request = receive(&mut device, 0x65).await;
            assert_eq!(request.payload, payload);
            let response = match payload[0] {
                0x14 => vec![0, 4, 3, 9],
                0x13 => vec![0, 0, 0, 0x40, 0],
                _ => vec![0],
            };
            reply(&mut device, 0x65, request.seq, &response).await;
        }
        assert!(device.read_exact(1, 500).await.is_err());
    };
    let sender = async {
        ctx.programmer_config().await.unwrap();
        ctx.preflight_device_commands(&commands).unwrap();
        for command in &commands {
            ctx.dispatch(command).await.unwrap();
        }
        ctx.close().await.unwrap();
        assert_eq!(ctx.flash_controllers, None);
    };
    tokio::join!(sender, simulator);
}

#[tokio::test]
async fn complete_rom_download_burn_read_and_reboot() {
    let (host, mut device) = LoopbackTransport::pair();
    let code = vec![0xAA; 123];
    let programmer =
        ProgrammerBin::parse(&ProgrammerBin::build_synthetic(0x0410061C, &code, "")).unwrap();
    let image = vec![0x5A; 4101];
    let commands = vec![
        DldCommand::SetDualChip {
            chip: 0,
            mode: DualChipMode::FlashAndSecReg,
        },
        DldCommand::BurnBytes {
            addr: 0x10000000,
            data: image.clone(),
            chip: Some(0),
            magic: Some(BOOT_MAGIC_NUMBER),
            remap: Some(0x10000),
            remap_both: true,
        },
        DldCommand::Read32 { addr: 0x20000000 },
        DldCommand::EfuseRead { page: 2 },
        DldCommand::Reboot,
    ];
    let mut ctx = DldContext::new(host);
    ctx.pgm_rate = 2_000_000;
    let simulator = async {
        reply(&mut device, 0x50, 9, &[0, 5, 0]).await;
        assert_eq!(
            device.read_exact(6, 500).await.unwrap(),
            [0xBE, 0x50, 9, 1, 1, 0xE6]
        );
        reply(&mut device, 0x50, 9, &[2]).await;
        let info = receive(&mut device, 0x53).await;
        assert_eq!(&info.payload[..4], &0x0410061Cu32.to_le_bytes());
        assert_eq!(&info.payload[4..8], &123u32.to_le_bytes());
        assert_eq!(&info.payload[8..], &crc32(&code).to_le_bytes());
        reply(&mut device, 0x53, info.seq, &[0]).await;
        let header = receive(&mut device, 0x54).await;
        assert_eq!(header.seq, 0xA2);
        assert_eq!(header.payload, [0, 0, 0]);
        assert_eq!(device.read_exact(code.len(), 500).await.unwrap(), code);
        reply(&mut device, 0x54, 0xA2, &[0x20]).await;
        assert!(receive(&mut device, 0x55).await.payload.is_empty());
        reply(&mut device, 0x50, 0, &[1, 2, 0, 0x10, 0, 0]).await;
        let config = receive(&mut device, 0x65).await;
        assert_eq!(config.payload, [0x14]);
        reply(&mut device, 0x65, config.seq, &[0, 1, 0, 1]).await;
        let rate = receive(&mut device, 0).await;
        assert_eq!(rate.payload, [0xD1, 0x80, 0x84, 0x1E, 0]);
        reply(&mut device, 0, rate.seq, &[0]).await;
        let dual = receive(&mut device, 0x65).await;
        assert_eq!(dual.payload, [0x61, 0, 1, 1]);
        reply(&mut device, 0x65, dual.seq, &[0]).await;
        let remap = receive(&mut device, 0x65).await;
        assert_eq!(remap.payload[0], 0x51);
        assert_eq!(remap.payload[13], 1);
        reply(&mut device, 0x65, remap.seq, &[0]).await;
        let start = receive(&mut device, 0x61).await;
        assert_eq!(start.payload, [0, 0, 0, 0x10, 5, 0x10, 0, 0, 0, 0x10, 0, 0]);
        reply(&mut device, 0x61, start.seq, &[0]).await;
        let mut burned = vec![];
        for index in 0..2u16 {
            let packet = receive(&mut device, 0x62).await;
            assert_eq!(&packet.payload[8..10], &index.to_le_bytes());
            let len = u32::from_le_bytes(packet.payload[..4].try_into().unwrap()) as usize;
            let data = device.read_exact(len, 500).await.unwrap();
            assert_eq!(&packet.payload[4..8], &crc32(&data).to_le_bytes());
            burned.extend(data);
            reply(&mut device, 0x62, packet.seq, &[0x60, index as u8, 0]).await;
        }
        assert_eq!(&burned[..4], &[0xFF; 4]);
        assert_eq!(burned[4..], image[4..]);
        let magic = receive(&mut device, 0x65).await;
        assert_eq!(magic.payload, [0x22, 0, 0, 0, 0x10, 0x1C, 0xEC, 0x57, 0xBE]);
        reply(&mut device, 0x65, magic.seq, &[0]).await;
        let remap = receive(&mut device, 0x65).await;
        assert_eq!(remap.payload, [0x52]);
        reply(&mut device, 0x65, remap.seq, &[0]).await;
        let read = receive(&mut device, 1).await;
        reply(&mut device, 1, read.seq, &[0, 0x78, 0x56, 0x34, 0x12]).await;
        let efuse = receive(&mut device, 0x84).await;
        assert_eq!(efuse.payload, [1, 2]);
        reply(&mut device, 0x84, efuse.seq, &[0, 0x34, 0x12]).await;
        let reboot = receive(&mut device, 0).await;
        assert_eq!(reboot.payload, [0xF1]);
        reply(&mut device, 0, reboot.seq, &[0]).await;
    };
    let (result, ()) = tokio::join!(ctx.main_loop(&commands, &programmer), simulator);
    let results = result.unwrap();
    assert_eq!(
        results[2],
        CommandResult::Memory {
            addr: 0x20000000,
            value: 0x12345678
        }
    );
    assert_eq!(
        results[3],
        CommandResult::Efuse {
            page: 2,
            value: 0x1234
        }
    );
    assert_eq!(ctx.transport.baud, 2_000_000);
    assert_eq!(ctx.comm_state, CommState::CmdDone);
    ctx.close().await.unwrap();
}
