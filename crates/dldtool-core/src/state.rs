//! Protocol communication state machine re-exports (`CommState`).

pub use crate::protocol::{
    CommState, DEFAULT_TIMEOUT_MS, burn_data_timeout, burn_data_timeout_ms, check_msg_hdr,
};
