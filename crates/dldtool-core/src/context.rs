//! Runtime-independent protocol session. Device writes are never retried implicitly.

use crate::protocol::{CommState, DEFAULT_TIMEOUT_MS, check_msg_hdr};
use crate::{DldError, ErrCode, MsgType, Packet, ProgrammerBin, Transport};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

mod flash;
mod operations;
mod usb;

#[derive(Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);
impl CancellationToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandResult {
    Done,
    Memory {
        addr: u32,
        value: u32,
    },
    Efuse {
        page: u8,
        value: u16,
    },
    FlashId {
        target: crate::ChipTarget,
        id: [u8; 3],
    },
    FlashSize {
        target: crate::ChipTarget,
        size: u32,
    },
    FlashUniqueId {
        target: crate::ChipTarget,
        unique_id: [u8; 16],
    },
    FlashInfo(crate::FlashInfo),
    SectorInfo(crate::SectorInfo),
    BulkRead {
        addr: u32,
        data: Vec<u8>,
    },
    SecRegRead {
        addr: u32,
        data: Vec<u8>,
    },
    BootMode {
        mode: u32,
    },
}

pub struct DldContext<T: Transport> {
    pub transport: T,
    pub comm_state: CommState,
    pub send_seq: u8,
    pub programmer_version: u16,
    pub flash_controllers: Option<crate::FlashControllers>,
    pub flash_chips: [Option<crate::FlashChipInfo>; crate::MAX_FLASH_CONTROLLERS as usize],
    pub current_chip: Option<u8>,
    pub current_dual_mode: Option<crate::DualChipMode>,
    pub do_reboot: bool,
    pub do_flash_boot: bool,
    pub skip_shutdown: bool,
    pub skip_sync: bool,
    pub pgm_rate: u32,
    pub active_baud: u32,
    pub serial_mode: crate::SerialMode,
    pub sector_size: u32,
    pub auto_sector_size: bool,
    pub sync_retries: u32,
    pub timeout_ms: u32,
    pub secure_boot: bool,
    cancellation: CancellationToken,
}

impl<T: Transport> DldContext<T> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            comm_state: CommState::SyncInit,
            send_seq: 0,
            programmer_version: 0,
            flash_controllers: None,
            flash_chips: std::array::from_fn(|_| None),
            current_chip: None,
            current_dual_mode: None,
            do_reboot: false,
            do_flash_boot: false,
            skip_shutdown: false,
            skip_sync: false,
            pgm_rate: 921600,
            active_baud: 921600,
            serial_mode: crate::SerialMode::Uart,
            sector_size: 4096,
            auto_sector_size: false,
            sync_retries: 3,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            secure_boot: false,
            cancellation: CancellationToken::default(),
        }
    }

    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancellation.clone()
    }
    pub fn check_cancelled(&self) -> Result<(), DldError> {
        if self.cancellation.is_cancelled() {
            Err(DldError::Cancelled)
        } else {
            Ok(())
        }
    }
    pub fn transition(&mut self, state: CommState) {
        self.comm_state = state;
    }
    pub fn next_seq(&mut self) -> u8 {
        let seq = self.send_seq;
        self.send_seq = seq.wrapping_add(1);
        seq
    }
    pub async fn open(&mut self, path: &str, baud: u32) -> Result<(), DldError> {
        self.transport.open(path, baud).await?;
        self.active_baud = baud;
        Ok(())
    }
    pub async fn close(&mut self) -> Result<(), DldError> {
        self.flash_controllers = None;
        self.flash_chips = std::array::from_fn(|_| None);
        self.current_chip = None;
        self.current_dual_mode = None;
        self.programmer_version = 0;
        self.transport.close().await
    }

    async fn write_frame(&mut self, kind: MsgType, seq: u8, data: &[u8]) -> Result<(), DldError> {
        self.check_cancelled()?;
        // The vendor construct_packet sums from send_msg[0], including 0xBE.
        let packet = Packet::new_with_checksum_mode(kind as u8, seq, data, true)?;
        self.transport.write(&packet.to_bytes()).await
    }
    pub async fn send_packet(&mut self, kind: MsgType, data: &[u8]) -> Result<u8, DldError> {
        self.check_cancelled()?;
        let seq = self.next_seq();
        self.write_frame(kind, seq, data).await?;
        Ok(seq)
    }

    pub async fn recv_reply(&mut self, timeout_ms: u32) -> Result<Packet, DldError> {
        // Bound boot-log scanning and asynchronous notification frames.
        let mut notifications = 0usize;
        for _ in 0..4096 {
            self.check_cancelled()?;
            let prefix = self.transport.read_exact(1, timeout_ms).await?;
            if prefix != [0xBE] {
                continue;
            }
            let mut frame = vec![0xBE];
            frame.extend(self.transport.read_exact(3, timeout_ms).await?);
            if frame.len() != 4 {
                return Err(DldError::Protocol("short header".into()));
            }
            let len = frame[3] as usize;
            if len > crate::MAX_PAYLOAD_LEN {
                continue;
            }
            frame.extend(self.transport.read_exact(len + 1, timeout_ms).await?);
            self.check_cancelled()?;
            let packet = Packet::parse_with_checksum_mode(&frame, true)?;
            check_msg_hdr(self.comm_state, packet.msg_type, packet.payload.len() as u8)?;
            if packet.msg_type == MsgType::Notif as u8 {
                notifications += 1;
                if notifications >= 32 {
                    return Err(DldError::Protocol("notification flood".into()));
                }
                continue;
            }
            return Ok(packet);
        }
        Err(DldError::SyncError("too much serial noise".into()))
    }

    async fn matching_reply(
        &mut self,
        kind: MsgType,
        seq: u8,
        timeout: u32,
    ) -> Result<Packet, DldError> {
        for _ in 0..32 {
            let reply = self.recv_reply(timeout).await?;
            if reply.msg_type == MsgType::Notif as u8 {
                continue;
            }
            if reply.msg_type != kind as u8 {
                return Err(DldError::UnexpectedMessage {
                    state: self.comm_state as u8,
                    msg_type: reply.msg_type,
                    msg_len: reply.payload.len() as u8,
                });
            }
            if reply.seq != seq {
                return Err(DldError::SeqMismatch {
                    expected: seq,
                    got: reply.seq,
                });
            }
            return Ok(reply);
        }
        Err(DldError::Protocol("notification flood".into()))
    }

    fn status(reply: &Packet, expected: ErrCode) -> Result<&[u8], DldError> {
        let (&code, data) = reply
            .payload
            .split_first()
            .ok_or_else(|| DldError::Protocol("missing ACK status".into()))?;
        if code != expected as u8 {
            return Err(DldError::from_err_code(code));
        }
        Ok(data)
    }

    pub async fn request(
        &mut self,
        state: CommState,
        kind: MsgType,
        data: &[u8],
    ) -> Result<Vec<u8>, DldError> {
        self.request_with_timeout(state, kind, data, self.timeout_ms)
            .await
    }
    async fn request_with_timeout(
        &mut self,
        state: CommState,
        kind: MsgType,
        data: &[u8],
        timeout_ms: u32,
    ) -> Result<Vec<u8>, DldError> {
        self.transition(state);
        let seq = self.send_packet(kind, data).await?;
        let reply = self.matching_reply(kind, seq, timeout_ms).await?;
        Ok(Self::status(&reply, ErrCode::None)?.to_vec())
    }
    pub async fn send_packet_and_ack(
        &mut self,
        kind: MsgType,
        data: &[u8],
    ) -> Result<(), DldError> {
        self.request(CommState::CmdSend, kind, data)
            .await
            .map(|_| ())
    }

    pub async fn sync_with_rom(&mut self) -> Result<(), DldError> {
        for attempt in 0..=self.sync_retries {
            self.transition(CommState::SyncInit);
            let result = self.sync_once().await;
            match result {
                Ok(()) => return Ok(()),
                Err(e)
                    if attempt < self.sync_retries
                        && matches!(
                            e,
                            DldError::Timeout(_)
                                | DldError::ChecksumMismatch
                                | DldError::SeqMismatch { .. }
                                | DldError::SyncError(_)
                        ) =>
                {
                    self.transport.flush_input().await?;
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }
    async fn sync_once(&mut self) -> Result<(), DldError> {
        let sync = self.recv_reply(self.timeout_ms).await?;
        if sync.msg_type != MsgType::Sync as u8 {
            return Err(DldError::SyncError("expected ROM SYNC".into()));
        }
        let mut word = sync
            .payload
            .first()
            .copied()
            .ok_or_else(|| DldError::SyncError("empty ROM SYNC".into()))?;
        let mut seq = sync.seq;
        self.secure_boot = matches!(word, 0x55 | 0x57);
        if matches!(word, 0 | 0x55) {
            for _ in 0..32 {
                self.write_frame(
                    MsgType::Sync,
                    seq,
                    &[if self.secure_boot { 0x56 } else { 1 }],
                )
                .await?;
                let reply = self
                    .matching_reply(MsgType::Sync, seq, self.timeout_ms)
                    .await?;
                let next_word = reply
                    .payload
                    .first()
                    .copied()
                    .ok_or_else(|| DldError::SyncError("empty ROM SYNC".into()))?;
                if next_word == if self.secure_boot { 0x57 } else { 2 } {
                    word = next_word;
                    break;
                } else if matches!(next_word, 0 | 0x55) {
                    seq = reply.seq;
                    self.secure_boot = next_word == 0x55;
                    continue;
                } else {
                    return Err(DldError::SyncError("invalid ROM confirmation".into()));
                }
            }
        }
        if !matches!(word, 2 | 0x57) {
            return Err(DldError::SyncError(format!("unknown sync word {word:#x}")));
        }
        self.transition(CommState::SyncConfirmed);
        Ok(())
    }

    pub async fn programmer_sync(&mut self) -> Result<(), DldError> {
        self.flash_controllers = None;
        self.flash_chips = std::array::from_fn(|_| None);
        self.current_chip = None;
        self.current_dual_mode = None;
        self.programmer_version = 0;
        self.transition(CommState::PgmSyncStart);
        let sync = self.recv_reply(self.timeout_ms).await?;
        if !matches!(sync.msg_type, x if x == MsgType::SectorSize as u8 || x == MsgType::Sync as u8)
            || sync.payload.len() != 6
        {
            return Err(DldError::SyncError(
                "programmer SYNC requires version and sector mask".into(),
            ));
        }
        self.programmer_version = u16::from_le_bytes(sync.payload[..2].try_into().unwrap());
        let supported = u32::from_le_bytes(sync.payload[2..6].try_into().unwrap());
        if self.auto_sector_size {
            for candidate in [32_768, 65_536, 16_384, 4_096, 131_072] {
                if supported & candidate != 0 {
                    self.sector_size = candidate;
                    break;
                }
            }
        }
        if supported & self.sector_size == 0 {
            return Err(DldError::from_err_code(ErrCode::SectorSize as u8));
        }
        self.transition(CommState::PgmSyncDone);
        Ok(())
    }

    async fn raw_transfer(
        &mut self,
        kind: MsgType,
        seq: u8,
        data: &[u8],
        success: ErrCode,
    ) -> Result<(), DldError> {
        self.write_frame(kind, seq, &[0, 0, 0]).await?;
        for chunk in data.chunks(4096) {
            self.check_cancelled()?;
            self.transport.write(chunk).await?;
        }
        let reply = self
            .matching_reply(kind, seq, crate::protocol::burn_data_timeout_ms(data.len()))
            .await?;
        Self::status(&reply, success)?;
        Ok(())
    }

    pub async fn run_programmer(&mut self, programmer: &ProgrammerBin) -> Result<(), DldError> {
        if self.secure_boot {
            if programmer.header.security & 1 == 0 {
                return Err(DldError::from_err_code(0x12));
            }
            let len = u16::try_from(programmer.signature.len())
                .map_err(|_| DldError::InvalidProgrammer("signature too large".into()))?;
            let mut info = len.to_le_bytes().to_vec();
            info.extend(crate::crc32(&programmer.signature).to_le_bytes());
            self.request(CommState::SigStage, MsgType::SigInfo, &info)
                .await?;
            self.raw_transfer(MsgType::Sig, 0xA1, &programmer.signature, ErrCode::None)
                .await?;
        }
        let len = u32::try_from(programmer.code.len())
            .map_err(|_| DldError::InvalidProgrammer("code too large".into()))?;
        let mut info = programmer.code_address.to_le_bytes().to_vec();
        info.extend(len.to_le_bytes());
        info.extend(programmer.computed_code_crc().to_le_bytes());
        self.request(CommState::CodeInfo, MsgType::CodeInfo, &info)
            .await?;
        self.transition(CommState::CodeSending);
        self.raw_transfer(MsgType::Code, 0xA2, &programmer.code, ErrCode::CodeOk)
            .await?;
        self.transition(CommState::CodeRun);
        // RUN has no ACK: the next frame belongs to the newly started programmer.
        self.send_packet(MsgType::Run, &[]).await?;
        Ok(())
    }
}
