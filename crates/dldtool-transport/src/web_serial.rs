//! Browser transport. JS owns stream locks and a single persistent pending read.
use async_trait::async_trait;
use dldtool_core::{DldError, Transport};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/web_serial.js")]
extern "C" {
    #[wasm_bindgen(js_name = SerialConnection)]
    type Connection;
    #[wasm_bindgen(js_name = supported)]
    pub fn is_web_serial_supported() -> bool;
    #[wasm_bindgen(catch, js_name = requestPort)]
    async fn request_port() -> Result<Connection, JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn open(this: &Connection, baud: u32) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn close(this: &Connection) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn baud(this: &Connection, rate: u32) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn signal(this: &Connection, name: &str, value: bool) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn write(this: &Connection, data: &[u8]) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn read(
        this: &Connection,
        len: u32,
        timeout: u32,
        exact: bool,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn flush(this: &Connection) -> Result<JsValue, JsValue>;
}
fn error(value: JsValue) -> DldError {
    let text = js_sys::Reflect::get(&value, &JsValue::from_str("message"))
        .ok()
        .and_then(|s| s.as_string())
        .or_else(|| value.as_string())
        .unwrap_or_else(|| format!("{value:?}"));
    DldError::Transport(text)
}
pub struct WebSerialTransport {
    connection: Connection,
}
impl WebSerialTransport {
    pub async fn request() -> Result<Self, DldError> {
        Ok(Self {
            connection: request_port().await.map_err(error)?,
        })
    }
    async fn receive(
        &mut self,
        len: usize,
        timeout: u32,
        exact: bool,
    ) -> Result<Vec<u8>, DldError> {
        let len = u32::try_from(len).map_err(|_| DldError::Transport("read too large".into()))?;
        let data = self
            .connection
            .read(len, timeout, exact)
            .await
            .map_err(|e| {
                let e = error(e);
                if matches!(&e, DldError::Transport(s) if s == "DLD_READ_TIMEOUT") {
                    DldError::Timeout(timeout)
                } else {
                    e
                }
            })?;
        Ok(js_sys::Uint8Array::new(&data).to_vec())
    }
}
#[async_trait(?Send)]
impl Transport for WebSerialTransport {
    async fn open(&mut self, _: &str, baud: u32) -> Result<(), DldError> {
        self.connection.open(baud).await.map(|_| ()).map_err(error)
    }
    async fn close(&mut self) -> Result<(), DldError> {
        self.connection.close().await.map(|_| ()).map_err(error)
    }
    async fn write(&mut self, data: &[u8]) -> Result<(), DldError> {
        self.connection.write(data).await.map(|_| ()).map_err(error)
    }
    async fn read_exact(&mut self, len: usize, timeout: u32) -> Result<Vec<u8>, DldError> {
        self.receive(len, timeout, true).await
    }
    async fn read(&mut self, len: usize, timeout: u32) -> Result<Vec<u8>, DldError> {
        self.receive(len, timeout, false).await
    }
    async fn set_baud_rate(&mut self, rate: u32) -> Result<(), DldError> {
        self.connection.baud(rate).await.map(|_| ()).map_err(error)
    }
    async fn flush_input(&mut self) -> Result<(), DldError> {
        self.connection.flush().await.map(|_| ()).map_err(error)
    }
    async fn set_rts(&mut self, value: bool) -> Result<(), DldError> {
        self.connection
            .signal("requestToSend", value)
            .await
            .map(|_| ())
            .map_err(error)
    }
    async fn set_dtr(&mut self, value: bool) -> Result<(), DldError> {
        self.connection
            .signal("dataTerminalReady", value)
            .await
            .map(|_| ())
            .map_err(error)
    }
    async fn delay_ms(&mut self, _: u32) -> Result<(), DldError> {
        Ok(())
    }
}
