//! Core protocol primitives, binary parsers, and execution state machine for BES dldtool.

pub mod checksum;
pub mod efuse_cmd;
pub mod error;
pub mod flash_cmd;
pub mod mem_cmd;
pub mod msg_type;
pub mod packet;
pub mod sys_cmd;

pub use checksum::{crc32, crc32_table_lookup, packet_checksum, verify_packet};
pub use efuse_cmd::{EfuseCmd, EfuseReadOp, EfuseWriteOp, efuse_read_payload, efuse_write_payload};
pub use error::{DldError, ErrCode, err_code_name, is_critical_err_code};
pub use flash_cmd::{
    FlashCmd, flash_cmd_burn_data_payload, flash_cmd_disable_remap_payload,
    flash_cmd_enable_remap_payload, flash_cmd_erase_chip_by_addr_payload,
    flash_cmd_erase_chip_payload, flash_cmd_erase_sector_payload, flash_cmd_sec_reg_burn_payload,
    flash_cmd_sec_reg_erase_payload, flash_cmd_sec_reg_lock_payload, flash_cmd_sec_reg_read_payload,
    flash_cmd_set_dual_chip_payload,
};
pub use mem_cmd::{
    MemOper, MemOperType, mem_bulk_read_payload, mem_read_payload, mem_write32_payload,
};
pub use msg_type::MsgType;
pub use packet::{
    HEADER_SIZE, MAX_PACKET_SIZE, MAX_PAYLOAD_LEN, MAX_TOOL_MSG_DATA_LEN, MIN_PACKET_SIZE,
    Message, MsgHdr, PREFIX_CHAR, Packet, PacketReader, ParseState,
};
pub use sys_cmd::{
    SysCmd, sys_cmd_clr_bootmode_payload, sys_cmd_payload, sys_cmd_set_bootmode_payload,
    sys_cmd_set_dld_rate_payload,
};
