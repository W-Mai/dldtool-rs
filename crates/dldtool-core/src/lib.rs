//! Core protocol primitives, binary parsers, and execution state machine for BES dldtool.

pub mod boot_struct;
pub mod checksum;
pub mod command;
pub mod context;
pub mod image;
pub use image::{LegacyImage, MagicWrite, PreparedImage};
pub mod protocol;
pub mod state;
pub mod transport;
pub use command::{DldCommand, DualChipMode};
pub use context::{CancellationToken, CommandResult, DldContext};
pub use protocol::{CommState, SerialMode};
pub use transport::Transport;
pub mod efuse_cmd;
pub mod error;
pub mod flash;
pub mod flash_cmd;
pub use flash::{
    ChipTarget, FlashChipInfo, FlashControllers, FlashInfo, MAX_FLASH_CONTROLLERS, SectorInfo,
    id_payload, sector_info_payload, size_payload, unique_id_payload,
};
pub mod mem_cmd;
pub mod msg_type;
pub mod packet;
pub mod programmer;
pub mod sys_cmd;

pub use boot_struct::{
    BOOT_HASH_TYPE_MD5, BOOT_HASH_TYPE_SHA256, BOOT_KEY_TYPE_ECDSA192, BOOT_KEY_TYPE_ECDSA256,
    BOOT_KEY_TYPE_RSA2048, BOOT_MAGIC_NUMBER, BOOT_NON_PROGRAMMER_MAGIC,
    BOOT_STRUCT_FLAG_SECURE_BOOT, BOOT_STRUCT_V1_SIGN_LEN, BOOT_STRUCT_V1_SIGN_OFFSET,
    BOOT_STRUCT_V3_SIGN_LEN, BOOT_STRUCT_V3_SIGN_OFFSET, BOOT_STRUCT_V4_SIGN_LEN,
    BOOT_STRUCT_V4_SIGN_OFFSET, BOOT_STRUCT_V4_SIZE, BootHdr, BootHdrV1, BootHdrV2, BootStruct,
    BootStructError, BuildInfo, CODE_OFFSET_V1, CODE_OFFSET_V2, CODE_OFFSET_V3, HashType, KeyType,
    MAX_KEY_HASH_LEN, MAX_KEY_LEN_V1, MAX_KEY_LEN_V4, MAX_SIG_LEN_V1, MAX_SIG_LEN_V4,
    SEC_KEY_V2_SIGN_LEN, SEC_KEY_V2_SIGN_OFFSET, parse_build_info, parse_header,
};
pub use checksum::{crc32, crc32_table_lookup, packet_checksum, verify_packet};
pub use efuse_cmd::{EfuseCmd, EfuseReadOp, EfuseWriteOp, efuse_read_payload, efuse_write_payload};
pub use error::{DldError, ErrCode, err_code_name, is_critical_err_code};
pub use flash_cmd::{
    FlashCmd, flash_cmd_burn_data_payload, flash_cmd_disable_remap_payload,
    flash_cmd_enable_remap_payload, flash_cmd_erase_chip_by_addr_payload,
    flash_cmd_erase_chip_payload, flash_cmd_erase_sector_payload, flash_cmd_sec_reg_burn_payload,
    flash_cmd_sec_reg_erase_payload, flash_cmd_sec_reg_lock_payload,
    flash_cmd_sec_reg_read_payload, flash_cmd_set_dual_chip_payload,
};
pub use mem_cmd::{
    MemOper, MemOperType, mem_bulk_read_payload, mem_read_payload, mem_write32_payload,
};
pub use msg_type::MsgType;
pub use packet::{
    HEADER_SIZE, MAX_PACKET_SIZE, MAX_PAYLOAD_LEN, MAX_TOOL_MSG_DATA_LEN, MIN_PACKET_SIZE, Message,
    MsgHdr, PREFIX_CHAR, Packet, PacketReader, ParseState,
};
pub use programmer::{ProgrammerBin, ProgrammerError};
pub use sys_cmd::{
    SysCmd, sys_cmd_clr_bootmode_payload, sys_cmd_payload, sys_cmd_set_bootmode_payload,
    sys_cmd_set_dld_rate_payload,
};
