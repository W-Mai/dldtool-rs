//! Transport layer backends for BES dldtool.

pub use dldtool_core::Transport;
#[cfg(not(target_arch = "wasm32"))]
pub mod loopback;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use loopback::LoopbackTransport;
#[cfg(not(target_arch = "wasm32"))]
pub use native::TokioSerialTransport;
#[cfg(target_arch = "wasm32")]
pub mod web_serial;
#[cfg(target_arch = "wasm32")]
pub use web_serial::WebSerialTransport;
