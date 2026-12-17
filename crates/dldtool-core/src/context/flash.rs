use super::DldContext;
use crate::flash::{dual_payload, erase_payload, erase_timeout_ms, size_payload};
use crate::protocol::CommState;
use crate::{ChipTarget, DldCommand, DldError, DualChipMode, FlashControllers, MsgType, Transport};

impl<T: Transport> DldContext<T> {
    pub async fn configure_flash(&mut self) -> Result<Vec<u8>, DldError> {
        self.flash_controllers = None;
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
                other => {
                    let chip = match other {
                        DldCommand::SetDualChip { chip, .. } => Some(*chip),
                        DldCommand::Burn { chip, .. }
                        | DldCommand::BurnBytes { chip, .. }
                        | DldCommand::SecBurn { chip, .. }
                        | DldCommand::SecBurnBytes { chip, .. }
                        | DldCommand::EraseSector { chip, .. }
                        | DldCommand::SecErase { chip, .. } => *chip,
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
                let reply = self
                    .request(
                        CommState::CmdSend,
                        MsgType::FlashCmd,
                        &size_payload(target, self.programmer_version)?,
                    )
                    .await?;
                u32::from_le_bytes(reply.try_into().map_err(|_| {
                    DldError::Protocol("flash-size reply requires four bytes".into())
                })?)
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
