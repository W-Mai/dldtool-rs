//! Core protocol primitives, binary parsers, and execution state machine for BES dldtool.

pub mod checksum;
pub mod error;
pub mod packet;

pub use checksum::{crc32, crc32_table_lookup, packet_checksum, verify_packet};
pub use error::{DldError, ErrCode, err_code_name, is_critical_err_code};
pub use packet::{
    HEADER_SIZE, MAX_PACKET_SIZE, MAX_PAYLOAD_LEN, MAX_TOOL_MSG_DATA_LEN, MIN_PACKET_SIZE,
    Message, MsgHdr, PREFIX_CHAR, Packet, PacketReader, ParseState,
};
