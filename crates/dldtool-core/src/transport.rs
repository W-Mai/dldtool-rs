//! Abstract asynchronous serial transport trait for the BES protocol layer.
//!
//! Pluggable implementations include:
//! - Native serial port (`TokioSerialTransport` in `dldtool-transport`)
//! - In-memory channel loopback (`LoopbackTransport` for deterministic tests)
//! - Browser Web Serial API (`WebSerialTransport` on `wasm32`)

use crate::error::DldError;
use async_trait::async_trait;

/// Abstract transport interface for sending and receiving `0xBE` frames and raw code streams.
#[cfg_attr(target_arch = "wasm32", async_trait(?Send))]
#[cfg_attr(not(target_arch = "wasm32"), async_trait)]
pub trait Transport {
    /// Open the underlying serial port or channel at the initial baud rate.
    async fn open(&mut self, path: &str, baud: u32) -> Result<(), DldError>;

    /// Close the transport and release OS/browser handles.
    async fn close(&mut self) -> Result<(), DldError>;

    /// Write raw bytes to the serial output stream.
    async fn write(&mut self, data: &[u8]) -> Result<(), DldError>;

    /// Read exactly `len` bytes within `timeout_ms` milliseconds.
    async fn read_exact(&mut self, len: usize, timeout_ms: u32) -> Result<Vec<u8>, DldError>;

    /// Read up to `len` bytes in a single read operation within `timeout_ms` milliseconds
    /// (matching `UART_Recv` / `recv_data` semantics). Returns the bytes actually read;
    /// an empty vector indicates timeout or no available data.
    async fn read(&mut self, len: usize, timeout_ms: u32) -> Result<Vec<u8>, DldError>;

    /// Switch the serial baud rate in-place without closing the port (when supported).
    async fn set_baud_rate(&mut self, baud: u32) -> Result<(), DldError>;

    /// Flush/drain any unread bytes sitting in the input buffer.
    async fn flush_input(&mut self) -> Result<(), DldError>;

    /// Assert or deassert the RTS control line.
    async fn set_rts(&mut self, asserted: bool) -> Result<(), DldError>;

    /// Assert or deassert the DTR control line.
    async fn set_dtr(&mut self, asserted: bool) -> Result<(), DldError>;

    /// Delay for `ms` milliseconds to pace multi-sector transfers on physical serial links.
    async fn delay_ms(&mut self, ms: u32) -> Result<(), DldError>;
}
