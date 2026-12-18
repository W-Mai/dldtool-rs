use super::DldContext;
use crate::flash::{
    dual_payload, erase_payload, erase_timeout_ms, id_payload, sector_info_payload, size_payload,
    unique_id_payload,
};
use crate::protocol::CommState;
use crate::{
    ChipTarget, DldCommand, DldError, DualChipMode, FlashChipInfo, FlashControllers, FlashInfo,
    MsgType, SectorInfo, Transport,
};

impl<T: Transport> DldContext<T> {
    pub async fn configure_flash(&mut self) -> Result<Vec<u8>, DldError> {
        self.flash_controllers = None;
        self.flash_chips = std::array::from_fn(|_| None);
        self.current_chip = None;
        self.current_dual_mode = None;
        let bytes = if self.programmer_version <= 0x0103 {
            vec![1, 0, 1]
        } else {
            self.request(CommState::CmdSend, MsgType::FlashCmd, &[0x14])
                .await?
        };
        self.flash_controllers = Some(FlashControllers::parse(&bytes)?);
        Ok(bytes)
    }
    fn resolve_target(&self, target: ChipTarget) -> Result<Vec<ChipTarget>, DldError> {
        self.flash_controllers
            .ok_or_else(|| {
                DldError::Protocol("Flash controller information is not initialized".into())
            })?
            .resolve(target)
    }
    fn chip_slot(&mut self, index: u8) -> &mut FlashChipInfo {
        self.flash_chips[index as usize].get_or_insert(FlashChipInfo {
            target: ChipTarget::Index(index),
            jedec_id: None,
            unique_id: None,
            size: None,
        })
    }
    pub async fn get_flash_id(&mut self, target: ChipTarget) -> Result<[u8; 3], DldError> {
        target.validate(false)?;
        let resolved = self.resolve_target(target)?[0];
        if let ChipTarget::Index(index) = resolved
            && let Some(id) = self.flash_chips[index as usize]
                .as_ref()
                .and_then(|c| c.jedec_id)
        {
            return Ok(id);
        }
        let payload = id_payload(resolved, self.programmer_version)?;
        let reply = self
            .request(CommState::CmdDone, MsgType::FlashCmd, &payload)
            .await?;
        let id: [u8; 3] = reply
            .try_into()
            .map_err(|_| DldError::Protocol("flash JEDEC ID reply requires three bytes".into()))?;
        if let ChipTarget::Index(index) = resolved {
            self.chip_slot(index).jedec_id = Some(id);
        }
        Ok(id)
    }
    pub async fn get_flash_unique_id(&mut self, target: ChipTarget) -> Result<[u8; 16], DldError> {
        target.validate(false)?;
        let resolved = self.resolve_target(target)?[0];
        if let ChipTarget::Index(index) = resolved
            && let Some(uid) = self.flash_chips[index as usize]
                .as_ref()
                .and_then(|c| c.unique_id)
        {
            return Ok(uid);
        }
        let payload = unique_id_payload(resolved, self.programmer_version)?;
        let reply = self
            .request(CommState::CmdDone, MsgType::FlashCmd, &payload)
            .await?;
        let uid: [u8; 16] = reply.try_into().map_err(|_| {
            DldError::Protocol("flash unique ID reply requires sixteen bytes".into())
        })?;
        if let ChipTarget::Index(index) = resolved {
            self.chip_slot(index).unique_id = Some(uid);
        }
        Ok(uid)
    }
    pub async fn get_flash_size(&mut self, target: ChipTarget) -> Result<u32, DldError> {
        target.validate(false)?;
        let resolved = self.resolve_target(target)?[0];
        if let ChipTarget::Index(index) = resolved
            && let Some(size) = self.flash_chips[index as usize]
                .as_ref()
                .and_then(|c| c.size)
        {
            return Ok(size);
        }
        let payload = size_payload(resolved, self.programmer_version)?;
        let reply = self
            .request(CommState::CmdDone, MsgType::FlashCmd, &payload)
            .await?;
        let size = u32::from_le_bytes(
            reply
                .try_into()
                .map_err(|_| DldError::Protocol("flash-size reply requires four bytes".into()))?,
        );
        if let ChipTarget::Index(index) = resolved {
            self.chip_slot(index).size = Some(size);
        }
        Ok(size)
    }
    pub async fn get_flash_info(&mut self, target: ChipTarget) -> Result<FlashInfo, DldError> {
        let controllers = self.flash_controllers.ok_or_else(|| {
            DldError::Protocol("Flash controller information is not initialized".into())
        })?;
        let targets = self.resolve_target(target)?;
        for resolved in &targets {
            id_payload(*resolved, self.programmer_version)?;
        }
        let mut chips = Vec::with_capacity(targets.len());
        for resolved in targets {
            let jedec_id = Some(self.get_flash_id(resolved).await?);
            let unique_id = Some(self.get_flash_unique_id(resolved).await?);
            // Following vendor programmer_config: get_flash_size is gated at > 0x0102
            // when sweeping controller capabilities, while explicit get_flash_size works down to 0x0101.
            let size = if self.programmer_version >= 0x0103 {
                Some(self.get_flash_size(resolved).await?)
            } else {
                None
            };
            chips.push(FlashChipInfo {
                target: resolved,
                jedec_id,
                unique_id,
                size,
            });
        }
        Ok(FlashInfo { controllers, chips })
    }
    pub async fn get_sector_info(&mut self, addr: u32) -> Result<SectorInfo, DldError> {
        // Vendor get_sector_info sets comm_state = 0x11 and expects 9 payload bytes (status + addr + len).
        let reply = self
            .request(
                CommState::SigStage,
                MsgType::GetSectorInfo,
                &sector_info_payload(addr),
            )
            .await?;
        let bytes: [u8; 8] = reply.try_into().map_err(|_| {
            DldError::Protocol("sector-info reply requires eight data bytes".into())
        })?;
        Ok(SectorInfo {
            requested_addr: addr,
            sector_addr: u32::from_le_bytes(bytes[..4].try_into().unwrap()),
            sector_len: u32::from_le_bytes(bytes[4..8].try_into().unwrap()),
        })
    }
    pub fn preflight_device_commands(&self, commands: &[DldCommand]) -> Result<(), DldError> {
        for command in commands {
            command.validate()?;
            match command {
                DldCommand::EraseTarget { target } => {
                    for target in self.resolve_target(*target)? {
                        erase_payload(target, self.programmer_version)?;
                    }
                }
                DldCommand::EraseChip { chip } => {
                    for target in self
                        .resolve_target(chip.map(ChipTarget::Index).unwrap_or(ChipTarget::Boot))?
                    {
                        erase_payload(target, self.programmer_version)?;
                    }
                }
                DldCommand::ConfigureDualChip { target, mode } => {
                    for target in self.resolve_target(*target)? {
                        dual_payload(target, *mode, self.programmer_version)?;
                    }
                }
                DldCommand::FlashId { target } => {
                    for target in self.resolve_target(*target)? {
                        id_payload(target, self.programmer_version)?;
                    }
                }
                DldCommand::FlashUniqueId { target } => {
                    for target in self.resolve_target(*target)? {
                        unique_id_payload(target, self.programmer_version)?;
                    }
                }
                DldCommand::FlashSize { target } => {
                    for target in self.resolve_target(*target)? {
                        size_payload(target, self.programmer_version)?;
                    }
                }
                DldCommand::FlashInfo { target } => {
                    for target in self.resolve_target(*target)? {
                        id_payload(target, self.programmer_version)?;
                        unique_id_payload(target, self.programmer_version)?;
                        if self.programmer_version >= 0x0103 {
                            size_payload(target, self.programmer_version)?;
                        }
                    }
                }
                other => {
                    let chip = match other {
                        DldCommand::SetDualChip { chip, .. } => Some(*chip),
                        DldCommand::Burn { chip, .. }
                        | DldCommand::BurnBytes { chip, .. }
                        | DldCommand::SecBurn { chip, .. }
                        | DldCommand::SecBurnBytes { chip, .. }
                        | DldCommand::EraseSector { chip, .. }
                        | DldCommand::SecErase { chip, .. }
                        | DldCommand::SecRegRead { chip, .. } => *chip,
                        DldCommand::PreparedImage(image) => image.chip,
                        DldCommand::LegacyImage(image) => image.chip,
                        _ => None,
                    };
                    if let Some(chip) = chip {
                        for target in self.resolve_target(ChipTarget::Index(chip))? {
                            dual_payload(target, DualChipMode::Disabled, self.programmer_version)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
    pub async fn set_dual_chip_target(
        &mut self,
        target: ChipTarget,
        mode: DualChipMode,
    ) -> Result<(), DldError> {
        target.validate(false)?;
        let target = self.resolve_target(target)?[0];
        let payload = dual_payload(target, mode, self.programmer_version)?;
        self.current_chip = None;
        self.current_dual_mode = None;
        let response = self
            .request(CommState::CmdSend, MsgType::FlashCmd, &payload)
            .await?;
        if !response.is_empty() {
            return Err(DldError::Protocol(
                "dual-chip ACK contains unexpected data".into(),
            ));
        }
        // An address can fall back to the boot controller inside the programmer.
        // Do not cache it as if the host knew which controller was configured.
        self.current_chip = if let ChipTarget::Index(index) = target {
            Some(index)
        } else {
            None
        };
        self.current_dual_mode = if self.current_chip.is_some() {
            Some(mode)
        } else {
            None
        };
        Ok(())
    }
    pub async fn erase_target(&mut self, target: ChipTarget) -> Result<(), DldError> {
        let targets = self.resolve_target(target)?;
        let payloads = targets
            .iter()
            .map(|target| erase_payload(*target, self.programmer_version))
            .collect::<Result<Vec<_>, _>>()?;
        for (target, payload) in targets.into_iter().zip(payloads) {
            let size = if self.programmer_version >= 0x0103 {
                self.get_flash_size(target).await?
            } else {
                0
            };
            let response = self
                .request_with_timeout(
                    CommState::EraseChip,
                    MsgType::FlashCmd,
                    &payload,
                    erase_timeout_ms(size),
                )
                .await?;
            if !response.is_empty() {
                return Err(DldError::Protocol(
                    "erase ACK contains unexpected data".into(),
                ));
            }
        }
        Ok(())
    }
}
