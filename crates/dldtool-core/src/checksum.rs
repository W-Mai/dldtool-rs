//! Checksum and IEEE 802.3 CRC32 verification primitives.
//!
//! BES serial packets use a 1-byte bitwise-inverted additive checksum:
//! `checksum = !(sum(bytes)) & 0xFF`.
//! - During normal communication with the RAM programmer, the sum starts at
//!   byte index 1 (`type`, `seq`, `len`, and `payload`), skipping the `0xBE` prefix.
//! - During initial ROM bootloader communication, the ROM includes the `0xBE`
//!   prefix byte in the additive sum.
//!
//! Firmware and programmer code segments are verified with standard IEEE 802.3
//! CRC32 (polynomial `0xEDB88320`, initial value `0xFFFFFFFF`, final XOR `0xFFFFFFFF`).

/// Compute the 1-byte bitwise-inverted additive checksum over an arbitrary byte slice.
#[inline]
pub fn compute(data: &[u8]) -> u8 {
    let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    !sum
}

/// Compute the standard packet checksum (`type`, `seq`, `len`, and `payload`),
/// excluding the leading `0xBE` prefix byte.
#[inline]
pub fn packet_checksum(msg_type: u8, seq: u8, len: u8, payload: &[u8]) -> u8 {
    let sum = msg_type
        .wrapping_add(seq)
        .wrapping_add(len)
        .wrapping_add(payload.iter().fold(0u8, |acc, &b| acc.wrapping_add(b)));
    !sum
}

/// Compute the ROM bootloader packet checksum, which includes the `0xBE` prefix byte.
#[inline]
pub fn packet_checksum_with_prefix(
    prefix: u8,
    msg_type: u8,
    seq: u8,
    len: u8,
    payload: &[u8],
) -> u8 {
    let sum = prefix
        .wrapping_add(msg_type)
        .wrapping_add(seq)
        .wrapping_add(len)
        .wrapping_add(payload.iter().fold(0u8, |acc, &b| acc.wrapping_add(b)));
    !sum
}

/// Verify a complete wire packet (`[0xBE, type, seq, len, payload..., checksum]`)
/// using the standard rule (checksum excludes `0xBE`).
pub fn verify_packet(buf: &[u8]) -> bool {
    verify_packet_with_mode(buf, false)
}

/// Verify a complete wire packet, optionally including the `0xBE` prefix byte
/// in the checksum calculation (for ROM bootloader replies).
pub fn verify_packet_with_mode(buf: &[u8], include_prefix: bool) -> bool {
    if buf.len() < 5 || buf[0] != 0xBE {
        return false;
    }
    let payload_len = buf[3] as usize;
    let total_len = 5 + payload_len;
    if buf.len() < total_len {
        return false;
    }
    let start = if include_prefix { 0 } else { 1 };
    let expected = compute(&buf[start..4 + payload_len]);
    buf[4 + payload_len] == expected
}

/// Compute IEEE 802.3 CRC32 using SIMD-accelerated `crc32fast`.
#[inline]
pub fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

/// Compile-time generated 256-entry IEEE 802.3 CRC32 lookup table (`0xEDB88320`).
pub const CRC32_TABLE: [u32; 256] = generate_crc32_table();

const fn generate_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut j = 0;
        while j < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

/// Compute IEEE 802.3 CRC32 using the explicit lookup table (matches the
/// decompiled table-driven implementation byte-for-byte).
pub const fn crc32_table_lookup(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    let mut i = 0;
    while i < data.len() {
        let idx = ((crc ^ (data[i] as u32)) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
        i += 1;
    }
    crc ^ 0xFFFF_FFFF
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_standard_sync_packet_checksum() {
        // [0xBE, 0x50, 0x00, 0x00, 0xAF] -> !(0x50 + 0x00 + 0x00) = 0xAF
        let ck = packet_checksum(0x50, 0x00, 0x00, &[]);
        assert_eq!(ck, 0xAF);
        assert!(verify_packet(&[0xBE, 0x50, 0x00, 0x00, 0xAF]));
        assert!(!verify_packet(&[0xBE, 0x50, 0x00, 0x00, 0xAE]));
    }

    #[test]
    fn test_rom_prefix_checksum() {
        // Including 0xBE: !(0xBE + 0x50 + 0x00 + 0x01 + 0x00) = !(0x0F) = 0xF0
        let ck = packet_checksum_with_prefix(0xBE, 0x50, 0x00, 0x01, &[0x00]);
        assert_eq!(ck, 0xF0);
        let wire = [0xBE, 0x50, 0x00, 0x01, 0x00, 0xF0];
        assert!(verify_packet_with_mode(&wire, true));
        assert!(!verify_packet_with_mode(&wire, false));
    }

    #[test]
    fn test_crc32_standard_vectors_and_table_parity() {
        assert_eq!(crc32(b""), 0x0000_0000);
        assert_eq!(crc32_table_lookup(b""), 0x0000_0000);

        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32_table_lookup(b"123456789"), 0xCBF4_3926);

        // Verify first 16 table entries against standard IEEE 802.3 table
        let expected_head: [u32; 16] = [
            0x0000_0000,
            0x7707_3096,
            0xEE0E_612C,
            0x9909_51BA,
            0x076D_C419,
            0x706A_F48F,
            0xE963_A535,
            0x9E64_95A3,
            0x0EDB_8832,
            0x79DC_B8A4,
            0xE0D5_E91E,
            0x97D2_D988,
            0x09B6_4C2B,
            0x7EB1_7CBD,
            0xE7B8_2D07,
            0x90BF_1D91,
        ];
        assert_eq!(&CRC32_TABLE[..16], &expected_head);

        let sample: Vec<u8> = (0..=255).cycle().take(4096).collect();
        assert_eq!(crc32(&sample), crc32_table_lookup(&sample));
    }
}
