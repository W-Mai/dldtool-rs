//! Legacy image preparation is separate from raw, explicitly addressed images.
use crate::{BOOT_MAGIC_NUMBER, DldCommand, DldError};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MagicWrite {
    pub addr: u32,
    pub value: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyImage {
    pub file: PathBuf,
    pub addr: Option<u32>,
    pub security: bool,
    pub chip: Option<u8>,
    pub default_magic: bool,
    pub auto_magic: Option<u32>,
    pub remap: Option<u32>,
    pub remap_both: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedImage {
    pub addr: u32,
    pub data: Vec<u8>,
    pub security: bool,
    pub chip: Option<u8>,
    pub magic: Vec<MagicWrite>,
    pub remap: Option<u32>,
    pub remap_both: bool,
}

fn invalid(message: &str) -> DldError {
    DldError::Protocol(message.into())
}
fn checked_len(addr: u32, len: usize) -> Result<u32, DldError> {
    let len = u32::try_from(len).map_err(|_| invalid("image exceeds 32 bits"))?;
    if len == 0 || addr.checked_add(len - 1).is_none() {
        return Err(invalid("empty or overflowing image range"));
    }
    Ok(len)
}
impl LegacyImage {
    pub fn validate(&self) -> Result<(), DldError> {
        if self.file.as_os_str().is_empty()
            || self.chip.is_some_and(|n| n >= crate::MAX_FLASH_CONTROLLERS)
            || (self.remap_both && self.remap.is_none())
            || (self.security && self.remap.is_some())
        {
            return Err(invalid("invalid legacy image options"));
        }
        Ok(())
    }
    pub fn prepare(&self, mut bytes: Vec<u8>) -> Result<PreparedImage, DldError> {
        self.validate()?;
        let addr = match self.addr {
            Some(addr) => addr,
            None => {
                if bytes.len() <= 4 {
                    return Err(invalid(
                        "implicit image needs data followed by a four-byte address",
                    ));
                }
                let offset = bytes.len() - 4;
                let addr = u32::from_le_bytes(bytes[offset..].try_into().unwrap());
                // The address trailer is metadata, never part of the implicit image payload.
                bytes.truncate(offset);
                addr
            }
        };
        let mut image = PreparedImage {
            addr,
            data: bytes,
            security: self.security,
            chip: self.chip,
            magic: vec![],
            remap: self.remap,
            remap_both: self.remap_both,
        };
        let base_mask = if self.security {
            0x000F_FFFF
        } else {
            0x03FF_FFFF
        };
        if self.default_magic && addr & base_mask == 0 {
            image.add_magic(MagicWrite {
                addr,
                value: BOOT_MAGIC_NUMBER,
            })?;
        } else if let Some(value) = self.auto_magic {
            image.add_magic(MagicWrite { addr, value })?;
        }
        image.validate()?;
        Ok(image)
    }
}
impl PreparedImage {
    pub fn validate(&self) -> Result<(), DldError> {
        let len = checked_len(self.addr, self.data.len())?;
        if self.chip.is_some_and(|n| n >= crate::MAX_FLASH_CONTROLLERS)
            || (self.remap_both && self.remap.is_none())
            || (self.security && self.remap.is_some())
        {
            return Err(invalid("invalid prepared image options"));
        }
        if let Some(offset) = self.remap {
            self.addr
                .checked_add(offset)
                .and_then(|addr| addr.checked_add(len - 1))
                .ok_or_else(|| invalid("remapped image range overflows"))?;
        }
        for (i, write) in self.magic.iter().enumerate() {
            let offset = write
                .addr
                .checked_sub(self.addr)
                .ok_or_else(|| invalid("magic precedes image"))? as usize;
            if offset
                .checked_add(4)
                .is_none_or(|end| end > self.data.len())
            {
                return Err(invalid("magic word extends past image"));
            }
            if self.magic[..i]
                .iter()
                .any(|previous| previous.addr.abs_diff(write.addr) < 4)
            {
                return Err(invalid("overlapping magic words"));
            }
        }
        Ok(())
    }
    fn add_magic(&mut self, write: MagicWrite) -> Result<(), DldError> {
        if let Some(old) = self.magic.iter_mut().find(|old| old.addr == write.addr) {
            *old = write;
        } else {
            self.magic.push(write);
        }
        self.validate()
    }
    pub fn masked_data(&self) -> Result<Vec<u8>, DldError> {
        self.validate()?;
        let mut data = self.data.clone();
        for write in &self.magic {
            let offset = (write.addr - self.addr) as usize;
            data[offset..offset + 4].fill(0xFF);
        }
        Ok(data)
    }
}

pub(crate) fn prepare_commands(commands: &[DldCommand]) -> Result<Vec<DldCommand>, DldError> {
    let mut prepared = Vec::with_capacity(commands.len());
    for command in commands {
        command.validate()?;
        prepared.push(match command {
            DldCommand::LegacyImage(image) => {
                DldCommand::PreparedImage(image.prepare(std::fs::read(&image.file)?)?)
            }
            DldCommand::Burn {
                addr,
                file,
                chip,
                magic,
                remap,
                remap_both,
            } => DldCommand::BurnBytes {
                addr: *addr,
                data: std::fs::read(file)?,
                chip: *chip,
                magic: *magic,
                remap: *remap,
                remap_both: *remap_both,
            },
            DldCommand::SecBurn { addr, file, chip } => DldCommand::SecBurnBytes {
                addr: *addr,
                data: std::fs::read(file)?,
                chip: *chip,
            },
            other => other.clone(),
        });
    }
    // Address-scoped magic can appear before or after its image in the legacy argv.
    for command in commands {
        if let DldCommand::ImageMagic {
            security,
            addr,
            value,
        } = command
        {
            let mut matched = false;
            for (original, ready) in commands.iter().zip(&mut prepared) {
                if let (DldCommand::LegacyImage(options), DldCommand::PreparedImage(image)) =
                    (original, ready)
                    && image.security == *security
                    && *addr >= image.addr
                    && (*addr as u64) < image.addr as u64 + image.data.len() as u64
                {
                    matched = true;
                    let mask = if *security { 0x000F_FFFF } else { 0x03FF_FFFF };
                    // The vendor base-marker policy wins until no-default-magic is selected.
                    if !(options.default_magic && *addr == image.addr && *addr & mask == 0) {
                        image.add_magic(MagicWrite {
                            addr: *addr,
                            value: *value,
                        })?;
                    }
                }
            }
            if !matched {
                return Err(invalid("legacy magic address is not covered by an image"));
            }
        }
    }
    prepared.retain(|command| !matches!(command, DldCommand::ImageMagic { .. }));
    for command in &prepared {
        command.validate()?;
    }
    Ok(prepared)
}
