# BES dldtool (Rust)

A Rust workspace with shared BES protocol code, native serial and browser Web Serial transports, a command-line tool, and wasm-bindgen bindings.

## Native CLI

```sh
cargo build -p dldtool-cli
cargo run -p dldtool-cli -- --help
cargo run -p dldtool-cli -- --dry-run burn /dev/ttyUSB0 programmer.bin \
  --image 0x10040000:firmware.bin
cargo run -p dldtool-cli -- run /dev/ttyUSB0 programmer.bin \
  --erase-sector 0x10040000/4096 --burn 0x10040000:firmware.bin --read32 0x20000000
cargo run -p dldtool-cli -- --dry-run task /dev/ttyUSB0 flash --file examples/tasks.toml
cargo run -p dldtool-cli -- --dry-run legacy 1 /dev/ttyUSB0 programmer.bin \
  --addr 0x10040000 firmware.bin
cargo run -p dldtool-cli -- --dry-run burn /dev/ttyACM0 nor_programmer.bin \
  --image 0x30100000:tee.bin,dual-chip=1 \
  --image 0x30200000:ap.bin \
  --image 0x28000000:sensor.bin,dual-chip=0 \
  burn /dev/ttyACM0 emmc_programmer.bin \
  --image 2795557:cp_image.bin \
  --image 2816037:audio_image.bin
```

The declarative commands are `burn`, `erase-sector`, `erase-chip`, `flash-info`, `sector-info`, `sec-burn`, `sec-erase`, `sec-read`, `bulk-read`, `bootmode`, `flash-boot`, `ramrun`, `efuse-read`, and `efuse-write`. `run` preserves mixed operation order; `task` loads named TOML operations; `legacy` provides a conservative migration syntax. All compile to `Vec<DldCommand>`.

- Numbers accept decimal or `0x` hexadecimal. Invalid, negative and overflowing values fail.
- Image syntax is `ADDR:FILE[,chip=N][,magic=N][,remap=N][,remap-both]`.
- Task image/programmer paths are relative to the task file. Explicit CLI settings override `[device]` settings.
- `--dry-run` prints the queue without opening a port or loading images.
- Whole-chip erase, eFuse writes and permanent security-register locks require `--yes`.
- `--retry` bounds ROM synchronization retries only. Writes are never replayed automatically after uncertain completion.
- `--no-sync` skips only the initial ROM handshake, not programmer download.
- `--flash-boot` finalizes with direct Flash boot (`0xF3`), `--reboot` finalizes with reboot (`0xF1`); otherwise shutdown (`0xF2`) is the default. `--no-shutdown` or `ramrun` leaves the programmer running. Finalizer options later in a queue override earlier ones.
- Legacy uses the new `legacy MODE PORT PROGRAMMER [OPERATIONS]` interface, not the vendor tool's positional interface. In the vendor example `dldtool.exe 6 programmer.bin ...`, `6` is the COM port number, **not** a mode. The explicit mode in this Rust interface is separate; mode 6 keeps RAM-run as its initial policy.

### Legacy serial image options

| Options | Behavior |
|---|---|
| `--addr ADDRESS`, bare file | Address applies to the next Flash file only. Without it, the last little-endian word supplies the address and is removed from the payload. |
| `--sec-addr ADDRESS`, `--sec-file FILE` | Independent next-security-image address. A missing address uses and removes the file's trailing address word. |
| `-M`, `--auto-magic VALUE` | Apply the default boot magic or a custom value to the next Flash/security file only. |
| `--no-default-magic`, `--no-sec-default-magic` | Global policy for all Legacy images in the corresponding address space, including files earlier in argv. |
| `-m ADDRESS[/VALUE]`, `--sec-magic ADDRESS[/VALUE]` | Attach a post-write marker to a covering Flash/security image; omitted values use `0xBE57EC1C`. Uncovered or partially covered words fail preparation. |
| `--remap OFFSET`, `--remap-both OFFSET` | Apply to the next Flash image only; security-register images do not consume these modifiers. |

Default markers use `0xBE57EC1C` at Flash addresses with `(addr & 0x03FFFFFF) == 0` and security-register addresses with `(addr & 0x000FFFFF) == 0`. At those bases the vendor default policy takes precedence over custom markers; disable the respective default policy to use a custom value there. Planned marker words are masked to `0xFF` during data transfer and written only after successful data ACKs. Entire queues are loaded and validated before the first device write; a late malformed image or invalid marker aborts preparation.

Modern `burn --image ADDR:FILE` and `run --burn ADDR:FILE` remain raw, explicitly addressed operations: no implicit trailer stripping or Legacy default markers are added. Explicitly addressed Legacy files also retain all bytes. Implicit Flash trailer stripping is a deliberate safety difference from the inspected vendor Flash path, which reads the tail address without reducing the stored length. Security-register transfers use one raw data block and a zero START reserved field rather than Flash sector chunking.

### Controller addressing

| Legacy option | Target and syntax |
|---|---|
| `--erase-chip` | All controllers advertised in the valid bitmap. Modern `erase-chip` without `--chip` retains its boot-controller meaning. |
| `--erase-chip-index INDEX` | An advertised controller index, `-1` for boot or `-2` for all. |
| `--erase-chip-addr ADDRESS` | Device-side address selection; the programmer may fall back to its boot controller if the address is not mapped. |
| `--set-dual-chip MODE` | Boot controller; mode is `0`, `1` or `2`. |
| `--set-dual-chip-index INDEX/MODE` | Explicit index or `-1` for boot; all is not a dual-chip target. |
| `--set-dual-chip-addr ADDRESS/MODE` | Device-side address selection and dual-chip mode. |
| `--flash-info`, `--flash-info-index INDEX`, `--flash-info-addr ADDRESS` | Query controller capabilities plus JEDEC ID, unique ID, and capacity (when programmer `>= 0x0103`), sharing cached controller results across the session. |
| `--flash-id*`, `--flash-size*`, `--flash-unique-id*` | Query individual Flash properties by boot/index/address (`>= 0x0101` for ID/size/unique-id, `>= 0x0103` for multi-controller index, `>= 0x0105` for address). |
| `--sector-info ADDRESS` | Query enclosing Flash sector base and byte length (`TYPE_GET_SECTOR_INFO` `0x66`). |

Controller information is negotiated as count, boot index and an eight-bit valid map. Indices above 1 are supported when advertised; holes and out-of-range indices are rejected. Older programmers through `0x0103` use the vendor single-controller fallback. Indexed queries/erase use the extended payload from `0x0103`; address forms and both dual-chip forms require `0x0105`. Targets and version requirements for the complete queue are checked after negotiation, before destructive operations. Erase waits use queried Flash size (reusing cached capacity when available) and the vendor five-minutes-per-4-MiB timeout; writes are still never replayed automatically. All erase forms require `--yes`.

### Basic serial options and explicit limitations

| Option | Implemented behavior |
|---|---|
| `-b BAUD`, `--baud BAUD` | Initial serial rate. `-b` is **not** a no-sync alias. |
| `--no-sync` | Skip the initial ROM handshake only. |
| `--pgm-rate BAUD` | Change programmer rate after a successful ACK; omitted values inherit the initial rate. Requires programmer `0x0102` or later when a change is needed. |
| `--sec-boot-ver VERSION` | Override host CODE/SIG layout selection. Zero uses header detection; v1/v3 use `0x41C`, v2 `0x128`, later layouts `0x61C`. The raw header and ROM signature checks are unchanged. |
| `--force-uart` | Select conservative one-sector-at-a-time ACK pacing (also the default). |
| `--force-usb` | Select a bounded two-sector serial window with sector/sequence validation and out-of-order ACK support. Mutually exclusive with `--force-uart`. |
| `-v`, `--verbose`, `--usb-verbose` | Enable actual debug diagnostics. The USB spelling is a functional alias here, although the inspected vendor setter was empty. |
| `--w4 ADDRESS/VALUE` | Queue a four-byte memory write. |
| `--u4 ADDRESS/VALUE/MASK` | Queue a masked memory update. `--u4 ADDRESS` remains a Rust compatibility extension for reading, not the vendor syntax. |
| `--bulk-read ADDRESS/LEN` | Queue a `TYPE_BULK_READ` (`0x03`) stream read and print the hex bytes. Verified against vendor `bulk_read_cmd` and `flash_programmer.o`: after a 1-byte `ERR_NONE` ACK, the programmer streams raw bytes without a trailing CRC. |
| `--sec-read ADDRESS/LEN` | Queue a `FLASH_CMD_SEC_REG_READ` (`0x44`) read for `1..=16` bytes and print the hex bytes. |
| `--get-bootmode`, `--set-bootmode MASK`, `--clr-bootmode MASK`, `--flash-boot` | Query, set, or clear software bootmode flags (`0xE3`/`0xE1`/`0xE2`), or finalize with direct Flash boot (`0xF3`). |
| `--waddr` | Explicitly rejected before I/O: the inspected ELF sets and stores this flag but has no consuming write path. No write semantics are invented. Use an explicit image address when the entire file must be preserved. |

Forced USB is a scheduling choice over the same serial framing, **not** a `TYPE_CONN`, Bluetooth or native USB download implementation. UART uses stricter stop-and-wait pacing rather than reproducing every vendor timing heuristic. Both modes retain the same data frames and CRC validation. This tool keeps explicit queue ordering and the existing mode-6 RAM-run policy; it does not pretend to be the vendor's positional parser. The default sector size remains 4 KiB; choose `--sector-size-kib 32` to request the inspected vendor default. Unsupported/unknown flags fail clearly. No physical-device timing or USB driver behavior has been validated.

## Browser package

Requires Rust with the `wasm32-unknown-unknown` target and a wasm-bindgen CLI version matching `Cargo.lock`. The following commands use a local tool installation:

```sh
rustup target add wasm32-unknown-unknown --toolchain stable
cargo +stable install wasm-bindgen-cli --version 0.2.130 --locked --root target/wasm-tools
RUSTFLAGS="-D warnings" cargo +stable build -p dldtool-wasm --target wasm32-unknown-unknown
target/wasm-tools/bin/wasm-bindgen target/wasm32-unknown-unknown/debug/dldtool_wasm.wasm \
  --target web --out-dir target/web-pkg
```

Serve `target/web-pkg` over HTTPS or localhost. Web Serial must be supported, and `connect()` must be initiated by a user gesture.

```js
import init, { DldTool } from './dldtool_wasm.js';
await init();
const tool = new DldTool();
// In a click handler:
await tool.connect(921600);
try {
  await tool.flash_firmware(programmerBytes,
    [{ addr: 0x10040000, data: firmwareBytes }],
    { pgm_rate: 2000000, sector_size_kib: 4, reboot: true },
    (done, total, imageIndex) => console.log({ done, total, imageIndex }));
} finally {
  await tool.close();
}
```

Staged operations are `sync()`, `run_programmer(bytes)`, `burn_file(addr, bytes, callback)`, `erase_sector(addr, len, chip?)`, `erase_chip(chip?, confirm)`, `flash_info(chip?)`, `flash_id(chip?)`, `flash_size(chip?)`, `flash_unique_id(chip?)`, `sector_info(addr)`, `read32(addr)`, `write32(addr, value)`, `update32(addr, value, mask)`, `bulk_read(addr, len)`, `sec_reg_read(addr, len, chip?)`, `sec_reg_erase(addr, len, chip?)`, `sec_reg_burn(addr, bytes, chip?)`, `sec_reg_lock(addr, len, confirm)`, `efuse_read(page)`, `efuse_write(page, value, confirm)`, `get_bootmode()`, `set_bootmode(mode)`, `clear_bootmode(mode)`, `reboot()`, `shutdown()`, and `flash_boot()`. Irreversible browser operations (`erase_chip`, `efuse_write`, `sec_reg_lock`) require `confirm = true`. Session exit commands (`reboot`, `shutdown`, `flash_boot`) mark the programmer session non-ready while leaving the serial port open until `close()`. Helpers include `programmer_info(bytes)`, `get_version()`, and `is_web_serial_supported()`.

`cancel()` remains callable during an asynchronous operation; cancellation is observed at I/O boundaries and stops subsequent writes. It cannot undo a completed flash write. Concurrent operations are rejected. Protocol errors close the port; reconnect to begin a fresh session. `last_error()` preserves the failure reason. Always `await close()` before freeing the tool. Browser baud changes release stream locks, close/reopen the same authorized port and restore RTS/DTR settings.

## Protocol and image compatibility

The execution engine was cross-checked against the vendor tool's packet construction, programmer preparation, signature transfer, code download, sector transfer, memory operations and eFuse reads.

- Transmitted frames include `0xBE` in the additive checksum. The packet codec also exposes the prefix-excluding variant; receive parsing accepts both conventions.
- Programmer code offsets: v1/v3 `0x41C`, v2 `0x128`, v4+ `0x61C`. The final file word is the RAM load address; the code CRC is computed over the transferred segment, excluding that trailing address.
- CODE_INFO contains address, length, CRC. CODE and SIG use a control frame followed by raw bytes. RUN is sent without consuming a separate ACK; the following 6-byte programmer startup frame carries `TYPE_SECTOR_SIZE` (`0x60`, with `TYPE_SYNC` `0x50` also accepted for simulator compatibility).
- Flash sectors carry byte length, CRC and sector index followed by raw bytes. ACK type, sequence, status and sector index are validated.
- Cryptographic signature validation belongs to the ROM. Host parsing is not a cryptographic authenticity check.

## Verification and limitations

```sh
RUSTFLAGS="-D warnings" cargo test --workspace --all-targets
cargo +stable clippy --workspace --all-targets -- -D warnings
cargo +stable clippy -p dldtool-wasm --target wasm32-unknown-unknown -- -D warnings
node --test crates/dldtool-transport/tests/web_serial.mjs crates/dldtool-wasm/tests/browser.mjs
```

The WASM tests require the generated package above. `sh tests/check.sh` runs the complete gate with that local wasm-bindgen installation. Tests include packet vectors, malformed images, fatal ACKs, cancellation, signature transfer, full channel-loopback flashing, a real CLI subprocess over a Unix PTY, Web Serial stream cleanup, and execution of the generated WASM through a JavaScript device simulator.

**No physical BES device was used for validation.** Hardware timing, browser permission UI, secure-boot keys, flash protection and chip-specific programmer versions still need board-level validation. Browser simulations do not prove physical USB-UART driver behavior. The current protocol targets the serial NOR programmer workflow; eMMC/USB-connectivity commands and every vendor-specific extension are not implemented. CRC/ACK verification is not an independent flash read-back comparison. Do not use on production devices until validated with recoverable test hardware.
