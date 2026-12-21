use super::{CommandResult, DldContext};
use crate::flash_cmd::*;
use crate::protocol::{CommState, burn_data_timeout_ms};
use crate::{
    DldCommand, DldError, DualChipMode, ErrCode, MsgType, ProgrammerBin, SysCmd, Transport,
};

fn range(addr: u32, len: usize) -> Result<u32, DldError> {
    let len = u32::try_from(len).map_err(|_| DldError::Protocol("range exceeds 32 bits".into()))?;
    if len == 0 || addr.checked_add(len - 1).is_none() {
        return Err(DldError::Protocol(
            "empty or overflowing address range".into(),
        ));
    }
    Ok(len)
}

impl<T: Transport> DldContext<T> {
    pub async fn programmer_config(&mut self) -> Result<Vec<u8>, DldError> {
        self.configure_flash().await
    }
    pub async fn sys_cmd_set_dld_rate(&mut self, rate: u32) -> Result<(), DldError> {
        if rate == 0 {
            return Err(DldError::Protocol("baud rate must be positive".into()));
        }
        if self.programmer_version < 0x0102 {
            return Err(DldError::UnsupportedByProgrammerVersion {
                version: self.programmer_version,
            });
        }
        self.send_packet_and_ack(MsgType::Sys, &crate::sys_cmd_set_dld_rate_payload(rate))
            .await?;
        self.transport.set_baud_rate(rate).await?;
        self.active_baud = rate;
        Ok(())
    }
    pub async fn sys_cmd_reboot(&mut self) -> Result<(), DldError> {
        let reply = self
            .request(CommState::CmdSend, MsgType::Sys, &[SysCmd::Reboot as u8])
            .await?;
        if !reply.is_empty() {
            return Err(DldError::Protocol(
                "reboot ACK contains unexpected data".into(),
            ));
        }
        Ok(())
    }
    pub async fn sys_cmd_shutdown(&mut self) -> Result<(), DldError> {
        let reply = self
            .request(CommState::CmdSend, MsgType::Sys, &[SysCmd::Shutdown as u8])
            .await?;
        if !reply.is_empty() {
            return Err(DldError::Protocol(
                "shutdown ACK contains unexpected data".into(),
            ));
        }
        Ok(())
    }
    pub async fn sys_cmd_flash_boot(&mut self) -> Result<(), DldError> {
        let reply = self
            .request(CommState::CmdSend, MsgType::Sys, &[SysCmd::FlashBoot as u8])
            .await?;
        if !reply.is_empty() {
            return Err(DldError::Protocol(
                "flash-boot ACK contains unexpected data".into(),
            ));
        }
        Ok(())
    }
    pub async fn sys_cmd_get_bootmode(&mut self) -> Result<u32, DldError> {
        let reply = self
            .request(
                CommState::CmdSend,
                MsgType::Sys,
                &[SysCmd::GetBootMode as u8],
            )
            .await?;
        Ok(u32::from_le_bytes(reply.try_into().map_err(|_| {
            DldError::Protocol("get-bootmode reply requires four bytes".into())
        })?))
    }
    pub async fn sys_cmd_set_bootmode(&mut self, mode: u32) -> Result<(), DldError> {
        let reply = self
            .request(
                CommState::CmdSend,
                MsgType::Sys,
                &crate::sys_cmd_set_bootmode_payload(mode),
            )
            .await?;
        if !reply.is_empty() {
            return Err(DldError::Protocol(
                "set-bootmode ACK contains unexpected data".into(),
            ));
        }
        Ok(())
    }
    pub async fn sys_cmd_clr_bootmode(&mut self, mode: u32) -> Result<(), DldError> {
        let reply = self
            .request(
                CommState::CmdSend,
                MsgType::Sys,
                &crate::sys_cmd_clr_bootmode_payload(mode),
            )
            .await?;
        if !reply.is_empty() {
            return Err(DldError::Protocol(
                "clear-bootmode ACK contains unexpected data".into(),
            ));
        }
        Ok(())
    }
    pub async fn set_dual_chip(&mut self, chip: u8, mode: DualChipMode) -> Result<(), DldError> {
        self.set_dual_chip_target(crate::ChipTarget::Index(chip), mode)
            .await
    }
    async fn select_chip(&mut self, chip: Option<u8>, security: bool) -> Result<(), DldError> {
        if let Some(chip) = chip {
            let mode = if security {
                DualChipMode::FlashAndSecReg
            } else {
                self.current_dual_mode.unwrap_or(DualChipMode::Flash)
            };
            if self.current_chip != Some(chip) || self.current_dual_mode != Some(mode) {
                self.set_dual_chip(chip, mode).await?;
            }
        }
        Ok(())
    }
    pub async fn erase_sector(&mut self, addr: u32, len: u32) -> Result<(), DldError> {
        range(addr, len as usize)?;
        self.request(
            CommState::EraseSector,
            MsgType::FlashCmd,
            &flash_cmd_erase_sector_payload(addr, len),
        )
        .await?;
        Ok(())
    }
    pub async fn erase_chip(&mut self) -> Result<(), DldError> {
        self.erase_target(crate::ChipTarget::Boot).await
    }
    pub async fn efuse_read(&mut self, page: u8) -> Result<u16, DldError> {
        let bytes = self
            .request(
                CommState::EfuseCmd,
                MsgType::EfuseCmd,
                &crate::efuse_read_payload(page),
            )
            .await?;
        Ok(u16::from_le_bytes(bytes.try_into().map_err(|_| {
            DldError::Protocol("eFuse read requires two bytes".into())
        })?))
    }
    pub async fn efuse_write(&mut self, page: u8, value: u16) -> Result<(), DldError> {
        self.request(
            CommState::EfuseCmd,
            MsgType::EfuseCmd,
            &crate::efuse_write_payload(page, value),
        )
        .await?;
        Ok(())
    }
    pub async fn read_mem32(&mut self, addr: u32) -> Result<u32, DldError> {
        range(addr, 4)?;
        let bytes = self
            .request(
                CommState::CmdSend,
                MsgType::Read,
                &crate::mem_read_payload(addr, 4),
            )
            .await?;
        Ok(u32::from_le_bytes(bytes.try_into().map_err(|_| {
            DldError::Protocol("memory read requires four bytes".into())
        })?))
    }
    pub async fn write_mem32(&mut self, addr: u32, value: u32) -> Result<(), DldError> {
        range(addr, 4)?;
        self.send_packet_and_ack(MsgType::Write, &crate::mem_write32_payload(addr, value))
            .await
    }
    pub async fn bulk_read(&mut self, addr: u32, len: u32) -> Result<Vec<u8>, DldError> {
        let len_usize =
            usize::try_from(len).map_err(|_| DldError::Protocol("range exceeds usize".into()))?;
        range(addr, len_usize)?;
        let reply = self
            .request(
                CommState::BulkRead,
                MsgType::BulkRead,
                &crate::mem_bulk_read_payload(addr, len),
            )
            .await?;
        if !reply.is_empty() {
            return Err(DldError::Protocol(
                "bulk-read ACK contains unexpected data".into(),
            ));
        }
        // As verified in vendor bulk_read_cmd (0x94d0) and flash_programmer.o (0x3a6):
        // after the 1-byte ERR_NONE ACK, the programmer streams raw bytes without a trailing CRC.
        let mut out = Vec::with_capacity(len_usize);
        let timeout = burn_data_timeout_ms(len_usize).max(self.timeout_ms);
        while out.len() < len_usize {
            self.check_cancelled()?;
            let chunk_len = (len_usize - out.len()).min(4096);
            out.extend(self.transport.read_exact(chunk_len, timeout).await?);
        }
        self.check_cancelled()?;
        Ok(out)
    }
    pub async fn sec_reg_read(&mut self, addr: u32, len: u8) -> Result<Vec<u8>, DldError> {
        if len == 0 || len > 16 {
            return Err(DldError::Protocol(
                "security-register read length must be 1..=16 bytes".into(),
            ));
        }
        range(addr, len as usize)?;
        let reply = self
            .request(
                CommState::CmdDone,
                MsgType::FlashCmd,
                &flash_cmd_sec_reg_read_payload(addr, len),
            )
            .await?;
        if reply.len() != len as usize {
            return Err(DldError::Protocol(
                "security-register read reply length mismatch".into(),
            ));
        }
        Ok(reply)
    }
    pub async fn sec_reg_erase(&mut self, addr: u32, len: u32) -> Result<(), DldError> {
        range(addr, len as usize)?;
        self.send_packet_and_ack(
            MsgType::FlashCmd,
            &flash_cmd_sec_reg_erase_payload(addr, len),
        )
        .await
    }
    pub async fn sec_reg_lock(&mut self, addr: u32, len: u32) -> Result<(), DldError> {
        range(addr, len as usize)?;
        self.send_packet_and_ack(
            MsgType::FlashCmd,
            &flash_cmd_sec_reg_lock_payload(addr, len),
        )
        .await
    }
    pub async fn sec_reg_burn(&mut self, addr: u32, data: &[u8]) -> Result<(), DldError> {
        self.burn_stream(addr, data, true, &mut |_, _| {}).await
    }
    pub async fn burn_file(&mut self, addr: u32, data: &[u8]) -> Result<(), DldError> {
        self.burn_file_with_progress(addr, data, &mut |_, _| {})
            .await
    }
    pub async fn burn_file_with_progress(
        &mut self,
        addr: u32,
        data: &[u8],
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<(), DldError> {
        self.burn_stream(addr, data, false, progress).await
    }
    async fn burn_stream(
        &mut self,
        addr: u32,
        data: &[u8],
        security: bool,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<(), DldError> {
        let len = range(addr, data.len())?;
        if !security && !matches!(self.sector_size, 4096 | 16384 | 32768 | 65536 | 131072) {
            return Err(DldError::Protocol("unsupported sector size".into()));
        }
        let sector_size = if security {
            data.len()
        } else {
            self.sector_size as usize
        };
        if !security && data.len().div_ceil(sector_size) > u16::MAX as usize {
            return Err(DldError::from_err_code(ErrCode::SectorSeqOverflow as u8));
        }
        let (start_state, data_state, start, kind) = if security {
            (
                CommState::SecBurnStart,
                CommState::SecBurnData,
                MsgType::SecRegEraseBurnStart,
                MsgType::SecRegEraseBurnData,
            )
        } else {
            (
                CommState::BurnFileStart,
                CommState::BurnData,
                MsgType::EraseBurnStart,
                MsgType::EraseBurnData,
            )
        };
        let mut info = addr.to_le_bytes().to_vec();
        info.extend(len.to_le_bytes());
        info.extend(if security { 0 } else { self.sector_size }.to_le_bytes());
        self.request(start_state, start, &info).await?;
        self.transition(data_state);
        progress(0, data.len());
        if !security && (self.serial_mode == crate::SerialMode::Usb || data.len() > sector_size) {
            return self.burn_usb_window(data, progress).await;
        }
        for (index, chunk) in data.chunks(sector_size).enumerate() {
            self.check_cancelled()?;
            let seq = if security {
                self.next_seq()
            } else {
                0xC1u8.wrapping_add(index as u8)
            };
            let mut header = (chunk.len() as u32).to_le_bytes().to_vec();
            header.extend(crate::crc32(chunk).to_le_bytes());
            header.extend((index as u16).to_le_bytes());
            header.push(0);
            self.write_frame(kind, seq, &header).await?;
            self.transport.write(chunk).await?;
            let reply = self
                .matching_reply(kind, seq, burn_data_timeout_ms(chunk.len()))
                .await?;
            if Self::status(&reply, ErrCode::BurnOk)? != (index as u16).to_le_bytes() {
                return Err(DldError::Protocol("burn ACK sector mismatch".into()));
            }
            progress(index * sector_size + chunk.len(), data.len());
        }
        self.transition(CommState::CmdDone);
        Ok(())
    }
    async fn burn_prepared_with_progress(
        &mut self,
        image: &crate::PreparedImage,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<(), DldError> {
        let data = image.masked_data()?;
        let len = data.len() as u32;
        if let Some(offset) = image.remap {
            self.send_packet_and_ack(
                MsgType::FlashCmd,
                &flash_cmd_enable_remap_payload(image.addr, len, offset, image.remap_both),
            )
            .await?;
        }
        let mut result = if image.security {
            self.burn_stream(image.addr, &data, true, progress).await
        } else {
            self.burn_file_with_progress(image.addr, &data, progress)
                .await
        };
        if result.is_ok() {
            for write in &image.magic {
                let payload = if image.security {
                    flash_cmd_sec_reg_burn_payload(write.addr, &write.value.to_le_bytes())
                } else {
                    flash_cmd_burn_data_payload(write.addr, &write.value.to_le_bytes())
                };
                result = self.send_packet_and_ack(MsgType::FlashCmd, &payload).await;
                if result.is_err() {
                    break;
                }
            }
        }
        if image.remap.is_some() && !self.cancellation.is_cancelled() {
            let cleanup = self
                .send_packet_and_ack(MsgType::FlashCmd, &flash_cmd_disable_remap_payload())
                .await;
            result = result.and(cleanup);
        }
        result
    }

    async fn burn_options(
        &mut self,
        addr: u32,
        data: &[u8],
        magic: Option<u32>,
        remap: Option<u32>,
        both: bool,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<(), DldError> {
        let len = range(addr, data.len())?;
        if both && remap.is_none() {
            return Err(DldError::Protocol("remap-both requires remap".into()));
        }
        if magic.is_some() && data.len() < 4 {
            return Err(DldError::Protocol(
                "magic requires at least four bytes".into(),
            ));
        }
        if let Some(offset) = remap {
            addr.checked_add(offset)
                .and_then(|a| a.checked_add(len - 1))
                .ok_or_else(|| DldError::Protocol("remap range overflow".into()))?;
            self.send_packet_and_ack(
                MsgType::FlashCmd,
                &flash_cmd_enable_remap_payload(addr, len, offset, both),
            )
            .await?;
        }
        // Defer boot magic until all sectors have been acknowledged.
        let mut image = data.to_vec();
        if magic.is_some() {
            image[..4].fill(0xFF);
        }
        let mut result = self.burn_file_with_progress(addr, &image, progress).await;
        if result.is_ok()
            && let Some(magic) = magic
        {
            result = self
                .send_packet_and_ack(
                    MsgType::FlashCmd,
                    &flash_cmd_burn_data_payload(addr, &magic.to_le_bytes()),
                )
                .await;
        }
        if remap.is_some() && !self.cancellation.is_cancelled() {
            let cleanup = self
                .send_packet_and_ack(MsgType::FlashCmd, &flash_cmd_disable_remap_payload())
                .await;
            result = result.and(cleanup);
        }
        result
    }
    pub async fn dispatch(&mut self, command: &DldCommand) -> Result<CommandResult, DldError> {
        self.dispatch_with_progress(command, &mut |_, _| {}).await
    }
    pub async fn dispatch_with_progress(
        &mut self,
        command: &DldCommand,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<CommandResult, DldError> {
        self.check_cancelled()?;
        command.validate()?;
        match command {
            DldCommand::EraseTarget { target } => self.erase_target(*target).await?,
            DldCommand::ConfigureDualChip { target, mode } => {
                self.set_dual_chip_target(*target, *mode).await?
            }
            DldCommand::FlashId { target } => {
                let resolved = if *target == crate::ChipTarget::Boot
                    && let Some(ctrl) = self.flash_controllers
                {
                    crate::ChipTarget::Index(ctrl.boot_index)
                } else {
                    *target
                };
                let id = self.get_flash_id(*target).await?;
                self.transition(CommState::CmdDone);
                return Ok(CommandResult::FlashId {
                    target: resolved,
                    id,
                });
            }
            DldCommand::FlashSize { target } => {
                let resolved = if *target == crate::ChipTarget::Boot
                    && let Some(ctrl) = self.flash_controllers
                {
                    crate::ChipTarget::Index(ctrl.boot_index)
                } else {
                    *target
                };
                let size = self.get_flash_size(*target).await?;
                self.transition(CommState::CmdDone);
                return Ok(CommandResult::FlashSize {
                    target: resolved,
                    size,
                });
            }
            DldCommand::FlashUniqueId { target } => {
                let resolved = if *target == crate::ChipTarget::Boot
                    && let Some(ctrl) = self.flash_controllers
                {
                    crate::ChipTarget::Index(ctrl.boot_index)
                } else {
                    *target
                };
                let unique_id = self.get_flash_unique_id(*target).await?;
                self.transition(CommState::CmdDone);
                return Ok(CommandResult::FlashUniqueId {
                    target: resolved,
                    unique_id,
                });
            }
            DldCommand::FlashInfo { target } => {
                let info = self.get_flash_info(*target).await?;
                self.transition(CommState::CmdDone);
                return Ok(CommandResult::FlashInfo(info));
            }
            DldCommand::SectorInfo { addr } => {
                let info = self.get_sector_info(*addr).await?;
                self.transition(CommState::CmdDone);
                return Ok(CommandResult::SectorInfo(info));
            }
            DldCommand::PreparedImage(image) => {
                self.select_chip(image.chip, image.security).await?;
                self.burn_prepared_with_progress(image, progress).await?;
            }
            DldCommand::LegacyImage(_) | DldCommand::ImageMagic { .. } => {
                return Err(DldError::Protocol(
                    "prepare the complete image queue before dispatch".into(),
                ));
            }
            DldCommand::BurnBytes {
                addr,
                data,
                chip,
                magic,
                remap,
                remap_both,
            } => {
                self.select_chip(*chip, false).await?;
                self.burn_options(*addr, data, *magic, *remap, *remap_both, progress)
                    .await?;
            }
            DldCommand::SecBurnBytes { addr, data, chip } => {
                self.select_chip(*chip, true).await?;
                self.burn_stream(*addr, data, true, progress).await?;
            }
            DldCommand::Burn { .. } | DldCommand::SecBurn { .. } => {
                return Err(DldError::Protocol(
                    "resolve file commands before dispatch".into(),
                ));
            }
            DldCommand::EraseSector { addr, len, chip } => {
                self.select_chip(*chip, false).await?;
                self.erase_sector(*addr, *len).await?;
            }
            DldCommand::EraseChip { chip } => {
                self.erase_target(
                    chip.map(crate::ChipTarget::Index)
                        .unwrap_or(crate::ChipTarget::Boot),
                )
                .await?;
            }
            DldCommand::SecErase { addr, len, chip } => {
                self.select_chip(*chip, true).await?;
                self.sec_reg_erase(*addr, *len).await?;
            }
            DldCommand::SecLock { addr, len } => self.sec_reg_lock(*addr, *len).await?,
            DldCommand::SecRegRead { addr, len, chip } => {
                self.select_chip(*chip, true).await?;
                let data = self.sec_reg_read(*addr, *len).await?;
                self.transition(CommState::CmdDone);
                return Ok(CommandResult::SecRegRead { addr: *addr, data });
            }
            DldCommand::SecMagic { addr, value } => {
                self.send_packet_and_ack(
                    MsgType::FlashCmd,
                    &flash_cmd_sec_reg_burn_payload(*addr, &value.to_le_bytes()),
                )
                .await?
            }
            DldCommand::Read32 { addr } => {
                let value = self.read_mem32(*addr).await?;
                self.transition(CommState::CmdDone);
                return Ok(CommandResult::Memory { addr: *addr, value });
            }
            DldCommand::BulkRead { addr, len } => {
                let data = self.bulk_read(*addr, *len).await?;
                self.transition(CommState::CmdDone);
                return Ok(CommandResult::BulkRead { addr: *addr, data });
            }
            DldCommand::EfuseRead { page } => {
                let value = self.efuse_read(*page).await?;
                self.transition(CommState::CmdDone);
                return Ok(CommandResult::Efuse { page: *page, value });
            }
            DldCommand::EfuseWrite { page, value } => self.efuse_write(*page, *value).await?,
            DldCommand::Write32 { addr, value } => self.write_mem32(*addr, *value).await?,
            DldCommand::Update32 { addr, value, mask } => {
                let old = self.read_mem32(*addr).await?;
                self.write_mem32(*addr, crate::MemOper::apply_mask(old, *value, *mask))
                    .await?;
            }
            DldCommand::SetDualChip { chip, mode } => self.set_dual_chip(*chip, *mode).await?,
            DldCommand::GetBootMode => {
                let mode = self.sys_cmd_get_bootmode().await?;
                self.transition(CommState::CmdDone);
                return Ok(CommandResult::BootMode { mode });
            }
            DldCommand::SetBootMode { mode } => self.sys_cmd_set_bootmode(*mode).await?,
            DldCommand::ClearBootMode { mode } => self.sys_cmd_clr_bootmode(*mode).await?,
            DldCommand::FlashBoot => {
                self.do_flash_boot = true;
                self.do_reboot = false;
                self.skip_shutdown = false;
            }
            DldCommand::Reboot => {
                self.do_reboot = true;
                self.do_flash_boot = false;
                self.skip_shutdown = false;
            }
            DldCommand::Shutdown => {
                self.do_reboot = false;
                self.do_flash_boot = false;
                self.skip_shutdown = false;
            }
            DldCommand::Ramrun => self.skip_shutdown = true,
        }
        self.transition(CommState::CmdDone);
        Ok(CommandResult::Done)
    }
    pub async fn main_loop(
        &mut self,
        commands: &[DldCommand],
        programmer: &ProgrammerBin,
    ) -> Result<Vec<CommandResult>, DldError> {
        self.main_loop_with_progress(commands, programmer, &mut |_, _, _, _, _| {})
            .await
    }
    pub async fn main_loop_with_progress(
        &mut self,
        commands: &[DldCommand],
        programmer: &ProgrammerBin,
        progress: &mut dyn FnMut(usize, usize, u32, usize, usize),
    ) -> Result<Vec<CommandResult>, DldError> {
        self.check_cancelled()?;
        let commands = DldCommand::resolve_files(commands)?;
        if self.pgm_rate == 0 || !matches!(self.sector_size, 4096 | 16384 | 32768 | 65536 | 131072)
        {
            return Err(DldError::Protocol("invalid session configuration".into()));
        }
        for command in &commands {
            command.validate()?;
            if !self.auto_sector_size {
                let flash_data = match command {
                    DldCommand::BurnBytes { data, .. } => Some(data),
                    DldCommand::PreparedImage(image) if !image.security => Some(&image.data),
                    _ => None,
                };
                if flash_data.is_some_and(|data| {
                    data.len().div_ceil(self.sector_size as usize) > u16::MAX as usize
                }) {
                    return Err(DldError::from_err_code(ErrCode::SectorSeqOverflow as u8));
                }
            }
        }
        if !self.skip_sync {
            self.sync_with_rom().await?;
        }
        self.run_programmer(programmer).await?;
        self.programmer_sync().await?;
        self.programmer_config().await?;
        for command in &commands {
            let flash_data = match command {
                DldCommand::BurnBytes { data, .. } => Some(data),
                DldCommand::PreparedImage(image) if !image.security => Some(&image.data),
                _ => None,
            };
            if flash_data.is_some_and(|data| {
                data.len().div_ceil(self.sector_size as usize) > u16::MAX as usize
            }) {
                return Err(DldError::from_err_code(ErrCode::SectorSeqOverflow as u8));
            }
        }
        self.preflight_device_commands(&commands)?;
        if self.pgm_rate != self.active_baud {
            self.sys_cmd_set_dld_rate(self.pgm_rate).await?;
        }
        let mut results = Vec::with_capacity(commands.len());
        let total_ops = commands.len();
        for (idx, command) in commands.iter().enumerate() {
            let burn_addr = match command {
                DldCommand::PreparedImage(img) => Some(img.addr),
                DldCommand::BurnBytes { addr, .. } | DldCommand::SecBurnBytes { addr, .. } => {
                    Some(*addr)
                }
                _ => None,
            };
            results.push(
                self.dispatch_with_progress(command, &mut |done, total| {
                    if let Some(addr) = burn_addr {
                        progress(idx + 1, total_ops, addr, done, total);
                    }
                })
                .await?,
            );
        }
        if self.do_flash_boot {
            self.sys_cmd_flash_boot().await?;
        } else if self.do_reboot {
            self.sys_cmd_reboot().await?;
        } else if !self.skip_shutdown {
            self.sys_cmd_shutdown().await?;
        }
        self.transition(CommState::CmdDone);
        Ok(results)
    }
}
