//! WebAssembly bindings for BES dldtool.

use dldtool_core::{DldError, DualChipMode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlashImage {
    pub addr: u32,
    pub data: Vec<u8>,
}
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlashConfig {
    pub pgm_rate: u32,
    pub sector_size_kib: u32,
    pub reboot: bool,
    pub flash_boot: bool,
    pub no_shutdown: bool,
    pub no_sync: bool,
    pub dual_chip: Option<DualChipConfig>,
}
impl Default for FlashConfig {
    fn default() -> Self {
        Self {
            pgm_rate: 921600,
            sector_size_kib: 4,
            reboot: false,
            flash_boot: false,
            no_shutdown: false,
            no_sync: false,
            dual_chip: None,
        }
    }
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DualChipConfig {
    pub id: u8,
    pub mode: u8,
}
impl FlashConfig {
    pub fn validate(&self, images: &[FlashImage]) -> Result<(), DldError> {
        if self.pgm_rate == 0
            || !matches!(self.sector_size_kib, 4 | 16 | 32 | 64 | 128)
            || images.is_empty()
            || (self.reboot && self.flash_boot)
        {
            return Err(DldError::Protocol(
                "invalid flash configuration or empty image list".into(),
            ));
        }
        if let Some(chip) = &self.dual_chip
            && (chip.id >= dldtool_core::MAX_FLASH_CONTROLLERS
                || DualChipMode::from_u8(chip.mode).is_none())
        {
            return Err(DldError::Protocol("invalid dual-chip configuration".into()));
        }
        for image in images {
            let len = u32::try_from(image.data.len())
                .map_err(|_| DldError::Protocol("image exceeds 32 bits".into()))?;
            if len == 0
                || image.addr.checked_add(len - 1).is_none()
                || image
                    .data
                    .len()
                    .div_ceil(self.sector_size_kib as usize * 1024)
                    > u16::MAX as usize
            {
                return Err(DldError::Protocol(
                    "empty or overflowing image range".into(),
                ));
            }
        }
        Ok(())
    }
}
#[derive(Serialize)]
pub struct ImageInfo {
    pub version: u16,
    pub code_address: u32,
    pub code_len: usize,
    pub crc32: u32,
}
#[derive(Serialize)]
pub struct JsFlashControllers {
    pub count: u8,
    pub boot_index: u8,
    pub valid_map: u8,
}
#[derive(Serialize)]
pub struct JsFlashChipInfo {
    pub index: Option<u8>,
    pub address: Option<u32>,
    pub jedec_id: Option<[u8; 3]>,
    pub unique_id: Option<Vec<u8>>,
    pub size: Option<u32>,
}
#[derive(Serialize)]
pub struct JsFlashInfo {
    pub controllers: JsFlashControllers,
    pub chips: Vec<JsFlashChipInfo>,
}
#[derive(Serialize)]
pub struct JsSectorInfo {
    pub requested_addr: u32,
    pub sector_addr: u32,
    pub sector_len: u32,
}
impl From<dldtool_core::FlashInfo> for JsFlashInfo {
    fn from(info: dldtool_core::FlashInfo) -> Self {
        Self {
            controllers: JsFlashControllers {
                count: info.controllers.count,
                boot_index: info.controllers.boot_index,
                valid_map: info.controllers.valid_map,
            },
            chips: info
                .chips
                .into_iter()
                .map(|c| {
                    let (index, address) = match c.target {
                        dldtool_core::ChipTarget::Index(idx) => (Some(idx), None),
                        dldtool_core::ChipTarget::Address(addr) => (None, Some(addr)),
                        _ => (None, None),
                    };
                    JsFlashChipInfo {
                        index,
                        address,
                        jedec_id: c.jedec_id,
                        unique_id: c.unique_id.map(|u| u.to_vec()),
                        size: c.size,
                    }
                })
                .collect(),
        }
    }
}
impl From<dldtool_core::SectorInfo> for JsSectorInfo {
    fn from(info: dldtool_core::SectorInfo) -> Self {
        Self {
            requested_addr: info.requested_addr,
            sector_addr: info.sector_addr,
            sector_len: info.sector_len,
        }
    }
}
pub fn inspect_programmer(data: &[u8]) -> Result<ImageInfo, DldError> {
    let image = dldtool_core::ProgrammerBin::parse(data)?;
    Ok(ImageInfo {
        version: image.header.version,
        code_address: image.code_address,
        code_len: image.code.len(),
        crc32: image.code_crc,
    })
}

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
pub use browser::*;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flash_config_validates_before_io() {
        let mut config = FlashConfig::default();
        assert!(config.validate(&[]).is_err());
        let images = [FlashImage {
            addr: 0x10000000,
            data: vec![1, 2, 3],
        }];
        assert!(config.validate(&images).is_ok());
        config.dual_chip = Some(DualChipConfig {
            id: dldtool_core::MAX_FLASH_CONTROLLERS,
            mode: 1,
        });
        assert!(config.validate(&images).is_err());
        config.dual_chip = None;
        config.sector_size_kib = 0;
        assert!(config.validate(&images).is_err());
        assert!(
            FlashConfig::default()
                .validate(&[FlashImage {
                    addr: u32::MAX,
                    data: vec![0; 2]
                }])
                .is_err()
        );
    }
    #[test]
    fn image_inspection_uses_shared_parser() {
        let raw = dldtool_core::ProgrammerBin::build_synthetic(0x0410061C, &[1, 2, 3], "");
        let info = inspect_programmer(&raw).unwrap();
        assert_eq!(info.version, 5);
        assert_eq!(info.code_len, 3);
        assert_eq!(info.code_address, 0x0410061C);
    }
}
