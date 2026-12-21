use crate::{FlashConfig, FlashImage, JsFlashInfo, JsSectorInfo};
use dldtool_core::{
    CancellationToken, ChipTarget, DldContext, DldError, DualChipMode, ProgrammerBin,
};
use dldtool_transport::WebSerialTransport;
use js_sys::Function;
use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;
type Context = DldContext<WebSerialTransport>;

fn resolve_chip_target(chip: Option<u8>, default: ChipTarget) -> Result<ChipTarget, DldError> {
    let target = chip.map(ChipTarget::Index).unwrap_or(default);
    target.validate(default == ChipTarget::All)?;
    Ok(target)
}
fn require_confirmation(confirm: bool, action: &str) -> Result<(), DldError> {
    if confirm {
        Ok(())
    } else {
        Err(DldError::Protocol(format!(
            "{action} requires explicit confirmation (pass confirm = true)"
        )))
    }
}

#[wasm_bindgen]
pub struct DldTool {
    context: RefCell<Option<Context>>,
    busy: Cell<bool>,
    ready: Cell<bool>,
    cancellation: RefCell<Option<CancellationToken>>,
    error: RefCell<String>,
}
// Taking the session avoids holding a RefCell borrow across await. Shared API
// receivers let cancel() run while an operation is suspended in JavaScript.
struct Lease<'a> {
    owner: &'a DldTool,
    context: Option<Context>,
}
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        *self.owner.context.borrow_mut() = self.context.take();
        self.owner.busy.set(false);
    }
}
impl Lease<'_> {
    fn ctx(&mut self) -> &mut Context {
        self.context.as_mut().unwrap()
    }
}
impl DldTool {
    fn fail(&self, message: impl ToString) -> JsValue {
        let text = message.to_string();
        *self.error.borrow_mut() = text.clone();
        JsValue::from_str(&text)
    }
    fn lease(&self, required: bool) -> Result<Lease<'_>, JsValue> {
        if self.busy.get() {
            return Err(self.fail("another operation is in progress"));
        }
        if required && self.context.borrow().is_none() {
            return Err(self.fail("not connected"));
        }
        self.busy.set(true);
        Ok(Lease {
            owner: self,
            context: self.context.borrow_mut().take(),
        })
    }
    fn require_ready(&self) -> Result<(), JsValue> {
        if self.ready.get() {
            Ok(())
        } else {
            Err(self.fail("programmer is not ready"))
        }
    }
    async fn finish<R>(
        &self,
        mut lease: Lease<'_>,
        result: Result<R, DldError>,
    ) -> Result<R, JsValue> {
        match result {
            Ok(value) => {
                self.error.borrow_mut().clear();
                Ok(value)
            }
            Err(error) => {
                self.ready.set(false);
                let mut message = error.to_string();
                if let Some(ctx) = &mut lease.context {
                    match ctx.close().await {
                        Ok(()) => {
                            lease.context = None;
                        }
                        Err(cleanup) => message.push_str(&format!("; cleanup: {cleanup}")),
                    }
                }
                Err(self.fail(message))
            }
        }
    }
}
impl Default for DldTool {
    fn default() -> Self {
        Self::new()
    }
}
#[wasm_bindgen]
impl DldTool {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        console_error_panic_hook::set_once();
        Self {
            context: RefCell::new(None),
            busy: Cell::new(false),
            ready: Cell::new(false),
            cancellation: RefCell::new(None),
            error: RefCell::new(String::new()),
        }
    }
    pub async fn connect(&self, baud_rate: u32) -> Result<(), JsValue> {
        if baud_rate == 0 {
            return Err(self.fail("baud rate must be positive"));
        }
        let mut lease = self.lease(false)?;
        if lease.context.is_some() {
            return Err(self.fail("already connected"));
        }
        let result = async {
            let transport = WebSerialTransport::request().await?;
            let ctx = DldContext::new(transport);
            *self.cancellation.borrow_mut() = Some(ctx.cancellation_token());
            lease.context = Some(ctx);
            lease.ctx().open("", baud_rate).await
        }
        .await;
        self.ready.set(false);
        self.finish(lease, result).await
    }
    pub async fn sync(&self) -> Result<(), JsValue> {
        let mut lease = self.lease(true)?;
        let result = lease.ctx().sync_with_rom().await;
        self.finish(lease, result).await
    }
    pub async fn run_programmer(&self, data: Vec<u8>) -> Result<(), JsValue> {
        let programmer = ProgrammerBin::parse(&data).map_err(|e| self.fail(e))?;
        let mut lease = self.lease(true)?;
        let result = async {
            lease.ctx().auto_sector_size = true;
            lease.ctx().run_programmer(&programmer).await?;
            lease.ctx().programmer_sync().await?;
            lease.ctx().programmer_config().await?;
            Ok(())
        }
        .await;
        self.ready.set(result.is_ok());
        self.finish(lease, result).await
    }
    pub async fn burn_file(
        &self,
        addr: u32,
        data: Vec<u8>,
        progress: Option<Function>,
    ) -> Result<(), JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = burn_progress(lease.ctx(), addr, &data, progress.as_ref(), 0).await;
        self.finish(lease, result).await
    }
    pub async fn read32(&self, addr: u32) -> Result<u32, JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().read_mem32(addr).await;
        self.finish(lease, result).await
    }
    pub async fn write32(&self, addr: u32, value: u32) -> Result<(), JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().write_mem32(addr, value).await;
        self.finish(lease, result).await
    }
    pub async fn update32(&self, addr: u32, value: u32, mask: u32) -> Result<u32, JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = async {
            let old = lease.ctx().read_mem32(addr).await?;
            let updated = dldtool_core::MemOper::apply_mask(old, value, mask);
            lease.ctx().write_mem32(addr, updated).await?;
            Ok(updated)
        }
        .await;
        self.finish(lease, result).await
    }
    pub async fn bulk_read(&self, addr: u32, len: u32) -> Result<Vec<u8>, JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().bulk_read(addr, len).await;
        self.finish(lease, result).await
    }
    pub async fn sec_reg_read(
        &self,
        addr: u32,
        len: u8,
        chip: Option<u8>,
    ) -> Result<Vec<u8>, JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = async {
            if let Some(chip) = chip {
                lease
                    .ctx()
                    .set_dual_chip(chip, DualChipMode::FlashAndSecReg)
                    .await?;
            }
            lease.ctx().sec_reg_read(addr, len).await
        }
        .await;
        self.finish(lease, result).await
    }
    pub async fn sec_reg_erase(
        &self,
        addr: u32,
        len: u32,
        chip: Option<u8>,
    ) -> Result<(), JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = async {
            if let Some(chip) = chip {
                lease
                    .ctx()
                    .set_dual_chip(chip, DualChipMode::FlashAndSecReg)
                    .await?;
            }
            lease.ctx().sec_reg_erase(addr, len).await
        }
        .await;
        self.finish(lease, result).await
    }
    pub async fn sec_reg_burn(
        &self,
        addr: u32,
        data: Vec<u8>,
        chip: Option<u8>,
    ) -> Result<(), JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = async {
            if let Some(chip) = chip {
                lease
                    .ctx()
                    .set_dual_chip(chip, DualChipMode::FlashAndSecReg)
                    .await?;
            }
            lease.ctx().sec_reg_burn(addr, &data).await
        }
        .await;
        self.finish(lease, result).await
    }
    pub async fn sec_reg_lock(&self, addr: u32, len: u32, confirm: bool) -> Result<(), JsValue> {
        require_confirmation(confirm, "sec_reg_lock").map_err(|e| self.fail(e))?;
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().sec_reg_lock(addr, len).await;
        self.finish(lease, result).await
    }
    pub async fn erase_sector(&self, addr: u32, len: u32, chip: Option<u8>) -> Result<(), JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = async {
            if let Some(chip) = chip {
                let mode = lease.ctx().current_dual_mode.unwrap_or(DualChipMode::Flash);
                lease.ctx().set_dual_chip(chip, mode).await?;
            }
            lease.ctx().erase_sector(addr, len).await
        }
        .await;
        self.finish(lease, result).await
    }
    pub async fn erase_chip(&self, chip: Option<u8>, confirm: bool) -> Result<(), JsValue> {
        require_confirmation(confirm, "erase_chip").map_err(|e| self.fail(e))?;
        self.require_ready()?;
        let target = resolve_chip_target(chip, ChipTarget::Boot).map_err(|e| self.fail(e))?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().erase_target(target).await;
        self.finish(lease, result).await
    }
    pub async fn flash_id(&self, chip: Option<u8>) -> Result<Vec<u8>, JsValue> {
        self.require_ready()?;
        let target = resolve_chip_target(chip, ChipTarget::Boot).map_err(|e| self.fail(e))?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().get_flash_id(target).await.map(|id| id.to_vec());
        self.finish(lease, result).await
    }
    pub async fn flash_size(&self, chip: Option<u8>) -> Result<u32, JsValue> {
        self.require_ready()?;
        let target = resolve_chip_target(chip, ChipTarget::Boot).map_err(|e| self.fail(e))?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().get_flash_size(target).await;
        self.finish(lease, result).await
    }
    pub async fn flash_unique_id(&self, chip: Option<u8>) -> Result<Vec<u8>, JsValue> {
        self.require_ready()?;
        let target = resolve_chip_target(chip, ChipTarget::Boot).map_err(|e| self.fail(e))?;
        let mut lease = self.lease(true)?;
        let result = lease
            .ctx()
            .get_flash_unique_id(target)
            .await
            .map(|uid| uid.to_vec());
        self.finish(lease, result).await
    }
    pub async fn flash_info(&self, chip: Option<u8>) -> Result<JsValue, JsValue> {
        self.require_ready()?;
        let target = resolve_chip_target(chip, ChipTarget::All).map_err(|e| self.fail(e))?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().get_flash_info(target).await;
        let info = self.finish(lease, result).await?;
        serde_wasm_bindgen::to_value(&JsFlashInfo::from(info)).map_err(|e| self.fail(e))
    }
    pub async fn sector_info(&self, addr: u32) -> Result<JsValue, JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().get_sector_info(addr).await;
        let info = self.finish(lease, result).await?;
        serde_wasm_bindgen::to_value(&JsSectorInfo::from(info)).map_err(|e| self.fail(e))
    }
    pub async fn efuse_read(&self, page: u8) -> Result<u16, JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().efuse_read(page).await;
        self.finish(lease, result).await
    }
    pub async fn efuse_write(&self, page: u8, value: u16, confirm: bool) -> Result<(), JsValue> {
        require_confirmation(confirm, "efuse_write").map_err(|e| self.fail(e))?;
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().efuse_write(page, value).await;
        self.finish(lease, result).await
    }
    pub async fn get_bootmode(&self) -> Result<u32, JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().sys_cmd_get_bootmode().await;
        self.finish(lease, result).await
    }
    pub async fn set_bootmode(&self, mode: u32) -> Result<(), JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().sys_cmd_set_bootmode(mode).await;
        self.finish(lease, result).await
    }
    pub async fn clear_bootmode(&self, mode: u32) -> Result<(), JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().sys_cmd_clr_bootmode(mode).await;
        self.finish(lease, result).await
    }
    /// Images are [{addr, data: Uint8Array}]; progress(done, total, imageIndex).
    pub async fn flash_firmware(
        &self,
        data: Vec<u8>,
        images: JsValue,
        config: JsValue,
        progress: Option<Function>,
    ) -> Result<(), JsValue> {
        let programmer = ProgrammerBin::parse(&data).map_err(|e| self.fail(e))?;
        let images: Vec<FlashImage> =
            serde_wasm_bindgen::from_value(images).map_err(|e| self.fail(e))?;
        let config: FlashConfig = if config.is_null() || config.is_undefined() {
            FlashConfig::default()
        } else {
            serde_wasm_bindgen::from_value(config).map_err(|e| self.fail(e))?
        };
        config.validate(&images).map_err(|e| self.fail(e))?;
        let mut lease = self.lease(true)?;
        let result = async {
            let ctx = lease.ctx();
            ctx.auto_sector_size = config.sector_size_kib == 4;
            ctx.sector_size = config.sector_size_kib * 1024;
            if !config.no_sync {
                ctx.sync_with_rom().await?;
            }
            ctx.run_programmer(&programmer).await?;
            ctx.programmer_sync().await?;
            ctx.programmer_config().await?;
            if config.pgm_rate != ctx.active_baud {
                ctx.sys_cmd_set_dld_rate(config.pgm_rate).await?;
            }
            if let Some(chip) = &config.dual_chip {
                ctx.set_dual_chip(chip.id, DualChipMode::from_u8(chip.mode).unwrap())
                    .await?;
            }
            for (index, image) in images.iter().enumerate() {
                burn_progress(ctx, image.addr, &image.data, progress.as_ref(), index).await?;
            }
            if config.flash_boot {
                ctx.sys_cmd_flash_boot().await?;
            } else if config.reboot {
                ctx.sys_cmd_reboot().await?;
            } else if !config.no_shutdown {
                ctx.sys_cmd_shutdown().await?;
            }
            Ok(())
        }
        .await;
        self.ready
            .set(result.is_ok() && config.no_shutdown && !config.reboot && !config.flash_boot);
        self.finish(lease, result).await
    }
    pub async fn reboot(&self) -> Result<(), JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().sys_cmd_reboot().await;
        self.ready.set(false);
        self.finish(lease, result).await
    }
    pub async fn shutdown(&self) -> Result<(), JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().sys_cmd_shutdown().await;
        self.ready.set(false);
        self.finish(lease, result).await
    }
    pub async fn flash_boot(&self) -> Result<(), JsValue> {
        self.require_ready()?;
        let mut lease = self.lease(true)?;
        let result = lease.ctx().sys_cmd_flash_boot().await;
        self.ready.set(false);
        self.finish(lease, result).await
    }
    pub async fn close(&self) -> Result<(), JsValue> {
        let mut lease = self.lease(false)?;
        let result = if let Some(ctx) = &mut lease.context {
            ctx.close().await
        } else {
            Ok(())
        };
        if result.is_ok() {
            lease.context = None;
            self.cancellation.borrow_mut().take();
        }
        self.ready.set(false);
        self.finish(lease, result).await
    }
    pub fn cancel(&self) {
        if let Some(token) = self.cancellation.borrow().as_ref() {
            token.cancel();
        }
    }
    pub fn last_error(&self) -> String {
        self.error.borrow().clone()
    }
}
async fn burn_progress(
    ctx: &mut Context,
    addr: u32,
    data: &[u8],
    progress: Option<&Function>,
    index: usize,
) -> Result<(), DldError> {
    let cancellation = ctx.cancellation_token();
    let mut callback_error = None;
    let result = ctx
        .burn_file_with_progress(addr, data, &mut |done, total| {
            if let Some(callback) = progress
                && let Err(error) = callback.call3(
                    &JsValue::NULL,
                    &JsValue::from_f64(done as f64),
                    &JsValue::from_f64(total as f64),
                    &JsValue::from_f64(index as f64),
                )
            {
                callback_error = Some(DldError::Protocol(format!(
                    "progress callback failed: {error:?}"
                )));
                cancellation.cancel();
            }
        })
        .await;
    if let Some(error) = callback_error {
        Err(error)
    } else {
        result.and_then(|_| ctx.check_cancelled())
    }
}
#[wasm_bindgen]
pub fn get_version() -> String {
    env!("CARGO_PKG_VERSION").into()
}
#[wasm_bindgen]
pub fn is_web_serial_supported() -> bool {
    dldtool_transport::web_serial::is_web_serial_supported()
}
#[wasm_bindgen]
pub fn programmer_info(data: &[u8]) -> Result<JsValue, JsValue> {
    let info = crate::inspect_programmer(data).map_err(|e| JsValue::from_str(&e.to_string()))?;
    serde_wasm_bindgen::to_value(&info).map_err(|e| JsValue::from_str(&e.to_string()))
}
