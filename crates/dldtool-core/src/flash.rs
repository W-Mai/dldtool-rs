//! Controller capabilities and versioned serial Flash command addressing.
use crate::{DldError, DualChipMode};
pub const MAX_FLASH_CONTROLLERS: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipTarget {
    Boot,
    All,
    Index(u8),
    Address(u32),
}
impl ChipTarget {
    pub fn validate(self, allow_all: bool) -> Result<(), DldError> {
        if matches!(self, Self::Index(n) if n >= MAX_FLASH_CONTROLLERS)
            || (!allow_all && self == Self::All)
        {
            return Err(DldError::Protocol("invalid controller target".into()));
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlashControllers {
    pub count: u8,
    pub boot_index: u8,
    pub valid_map: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlashChipInfo {
    pub target: ChipTarget,
    pub jedec_id: Option<[u8; 3]>,
    pub unique_id: Option<[u8; 16]>,
    pub size: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlashInfo {
    pub controllers: FlashControllers,
    pub chips: Vec<FlashChipInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectorInfo {
    pub requested_addr: u32,
    pub sector_addr: u32,
    pub sector_len: u32,
}
impl FlashControllers {
    pub const fn legacy() -> Self {
        Self {
            count: 1,
            boot_index: 0,
            valid_map: 1,
        }
    }
    pub fn parse(bytes: &[u8]) -> Result<Self, DldError> {
        let [count, boot_index, valid_map] = bytes else {
            return Err(DldError::Protocol(
                "controller reply requires three bytes".into(),
            ));
        };
        let info = Self {
            count: *count,
            boot_index: *boot_index,
            valid_map: *valid_map,
        };
        if info.count > MAX_FLASH_CONTROLLERS
            || (info.valid_map as u16) >> info.count != 0
            || (info.count > 0
                && (info.boot_index >= info.count || info.valid_map & (1 << info.boot_index) == 0))
        {
            return Err(DldError::Protocol(
                "invalid controller capability reply".into(),
            ));
        }
        Ok(info)
    }
    pub fn resolve(self, target: ChipTarget) -> Result<Vec<ChipTarget>, DldError> {
        Self::parse(&[self.count, self.boot_index, self.valid_map])?;
        target.validate(true)?;
        if self.valid_map == 0 {
            return Err(DldError::Protocol("no Flash controllers available".into()));
        }
        let target = if target == ChipTarget::Boot {
            ChipTarget::Index(self.boot_index)
        } else {
            target
        };
        match target {
            ChipTarget::Index(n) if n >= self.count || self.valid_map & (1 << n) == 0 => Err(
                DldError::Protocol("controller is not present in the device valid map".into()),
            ),
            ChipTarget::All => Ok((0..self.count)
                .filter(|n| self.valid_map & (1 << n) != 0)
                .map(ChipTarget::Index)
                .collect()),
            other => Ok(vec![other]),
        }
    }
}
fn unsupported(version: u16) -> DldError {
    DldError::UnsupportedByProgrammerVersion { version }
}
fn address_bytes(target: ChipTarget, version: u16) -> Result<Vec<u8>, DldError> {
    match target {
        ChipTarget::Index(index) => Ok(vec![index]),
        ChipTarget::Address(addr) if version >= 0x0105 => Ok(addr.to_le_bytes().to_vec()),
        ChipTarget::Address(_) => Err(unsupported(version)),
        _ => Err(DldError::Protocol(
            "resolve boot/all targets before encoding".into(),
        )),
    }
}
pub fn erase_payload(target: ChipTarget, version: u16) -> Result<Vec<u8>, DldError> {
    target.validate(false)?;
    if version < 0x0103 {
        return if target == ChipTarget::Index(0) {
            Ok(vec![0x31])
        } else {
            Err(unsupported(version))
        };
    }
    let mut data = vec![0x31];
    data.extend(address_bytes(target, version)?);
    data.push(0);
    Ok(data)
}
pub fn size_payload(target: ChipTarget, version: u16) -> Result<Vec<u8>, DldError> {
    if version < 0x0101 {
        return Err(unsupported(version));
    }
    let mut data = erase_payload(target, version)?;
    data[0] = 0x13;
    Ok(data)
}
pub fn id_payload(target: ChipTarget, version: u16) -> Result<Vec<u8>, DldError> {
    if version < 0x0101 {
        return Err(unsupported(version));
    }
    let mut data = erase_payload(target, version)?;
    data[0] = 0x11;
    Ok(data)
}
pub fn unique_id_payload(target: ChipTarget, version: u16) -> Result<Vec<u8>, DldError> {
    if version < 0x0101 {
        return Err(unsupported(version));
    }
    let mut data = erase_payload(target, version)?;
    data[0] = 0x12;
    Ok(data)
}
pub fn sector_info_payload(addr: u32) -> [u8; 4] {
    addr.to_le_bytes()
}
pub fn dual_payload(
    target: ChipTarget,
    mode: DualChipMode,
    version: u16,
) -> Result<Vec<u8>, DldError> {
    target.validate(false)?;
    if version < 0x0105 {
        return Err(unsupported(version));
    }
    let mut data = vec![0x61];
    data.extend(address_bytes(target, version)?);
    let (flash, security) = mode.flags();
    data.extend([flash, security]);
    Ok(data)
}
pub fn erase_timeout_ms(size: u32) -> u32 {
    (size as u64)
        .div_ceil(4 * 1024 * 1024)
        .max(1)
        .saturating_mul(300_000)
        .min(u32::MAX as u64) as u32
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versioned_index_and_address_payloads() {
        assert_eq!(erase_payload(ChipTarget::Index(0), 0x0102).unwrap(), [0x31]);
        assert!(erase_payload(ChipTarget::Index(2), 0x0102).is_err());
        assert_eq!(
            erase_payload(ChipTarget::Index(3), 0x0103).unwrap(),
            [0x31, 3, 0]
        );
        assert!(erase_payload(ChipTarget::Address(0x10000000), 0x0104).is_err());
        assert_eq!(
            erase_payload(ChipTarget::Address(0x10000000), 0x0105).unwrap(),
            [0x31, 0, 0, 0, 0x10, 0]
        );
        assert_eq!(
            size_payload(ChipTarget::Address(0x10000000), 0x0105).unwrap(),
            [0x13, 0, 0, 0, 0x10, 0]
        );
        assert!(id_payload(ChipTarget::Index(0), 0x0100).is_err());
        assert_eq!(id_payload(ChipTarget::Index(0), 0x0102).unwrap(), [0x11]);
        assert_eq!(
            id_payload(ChipTarget::Index(2), 0x0103).unwrap(),
            [0x11, 2, 0]
        );
        assert_eq!(
            id_payload(ChipTarget::Address(0x10000000), 0x0105).unwrap(),
            [0x11, 0, 0, 0, 0x10, 0]
        );
        assert_eq!(
            unique_id_payload(ChipTarget::Index(0), 0x0102).unwrap(),
            [0x12]
        );
        assert_eq!(
            unique_id_payload(ChipTarget::Index(3), 0x0103).unwrap(),
            [0x12, 3, 0]
        );
        assert_eq!(
            unique_id_payload(ChipTarget::Address(0x10000000), 0x0105).unwrap(),
            [0x12, 0, 0, 0, 0x10, 0]
        );
        assert_eq!(sector_info_payload(0x0C010204), [4, 2, 1, 0x0C]);
        assert!(dual_payload(ChipTarget::Index(0), DualChipMode::Flash, 0x0104).is_err());
        assert_eq!(
            dual_payload(ChipTarget::Index(3), DualChipMode::FlashAndSecReg, 0x0105).unwrap(),
            [0x61, 3, 1, 1]
        );
        assert_eq!(
            dual_payload(ChipTarget::Address(0x10000000), DualChipMode::Flash, 0x0105).unwrap(),
            [0x61, 0, 0, 0, 0x10, 1, 0]
        );
    }
    #[test]
    fn capability_map_not_a_fixed_two_chip_limit() {
        let info = FlashControllers::parse(&[4, 3, 0b1001]).unwrap();
        assert_eq!(
            info.resolve(ChipTarget::Boot).unwrap(),
            [ChipTarget::Index(3)]
        );
        assert_eq!(
            info.resolve(ChipTarget::All).unwrap(),
            [ChipTarget::Index(0), ChipTarget::Index(3)]
        );
        assert!(info.resolve(ChipTarget::Index(1)).is_err());
        assert!(info.resolve(ChipTarget::Index(4)).is_err());
        assert!(FlashControllers::parse(&[9, 0, 1]).is_err());
        assert!(FlashControllers::parse(&[2, 0, 4]).is_err());
        assert!(FlashControllers::parse(&[2, 1, 1]).is_err());
        assert!(
            FlashControllers::parse(&[0, 0, 0])
                .unwrap()
                .resolve(ChipTarget::Boot)
                .is_err()
        );
        assert_eq!(erase_timeout_ms(0), 300_000);
        assert_eq!(erase_timeout_ms(8 * 1024 * 1024), 600_000);
    }
}
