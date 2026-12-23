<div align="center">

# ⚡ `bes-dldtool` (Rust)

**A modern, memory-safe, bit-exact Rust & WebAssembly reimplementation of the BES SoC serial download and flash programming tool.**

[![CI](https://github.com/W-Mai/dldtool-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/W-Mai/dldtool-rs/actions/workflows/ci.yml)
[![Release](https://github.com/W-Mai/dldtool-rs/actions/workflows/release.yml/badge.svg)](https://github.com/W-Mai/dldtool-rs/actions/workflows/release.yml)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)
[![Rust Edition](https://img.shields.io/badge/Rust-2024_Edition-orange.svg)](Cargo.toml)
[![WebAssembly](https://img.shields.io/badge/WebAssembly-Web_Serial-654FF0.svg)](#browser--web-serial-sdk-dldtool-wasm)

</div>

---

## ✨ Highlights

- **100% Bit-Exact Wire Compatibility**: Verified frame-by-frame against the reference binary and physical BES SoC hardware (ROM handshake, `boot_struct` v1–v5, secure-boot RSA signature download, two-slot pipelined sector programming, and deferred boot-magic commit).
- **4 Ergonomic CLI Modes**:
  1. **Declarative subcommands** (`burn`, `sec-burn`, `erase-sector`, `erase-chip`, `flash-info`, `sector-info`, `bulk-read`, `sec-read`, `efuse-read`, `efuse-write`, `bootmode`, `flash-boot`, `ramrun`)
  2. **Ordered operation queues** (`run`) for mixed read/erase/burn/verify workflows
  3. **TOML task runner** (`task`) for reproducible CI and team flashing profiles
  4. **Legacy migration mode** (`legacy 1..8`) for drop-in script migration
- **Automatic Multi-Stage Programmer Batching**: Chain NOR and eMMC programmers in a single `burn`, `run`, or `task` invocation—intermediate stages automatically reboot into BROM and hand off to the next programmer with per-stage baud rate and sector size overrides.
- **Animated Terminal Progress UI**: Smooth 1/8-block Unicode progress bars (`█▉▊▋▌▍▎▏░`), Braille spinner, live throughput (`KiB/s`), and ETA on interactive TTYs, with automatic fallback to clean 10%-bucket structured logs on CI pipes.
- **Browser Web Serial Support**: Compile the exact same protocol state machine to WebAssembly (`264 KiB` stripped `.wasm`) and flash devices directly from Chromium-based browsers.
- **Compact Single-File Binary**: Size-optimized LTO release binary (`~1.16 MiB` stripped) with zero external runtime dependencies.

---

## 🏗️ Workspace Architecture

```mermaid
graph TD
    subgraph Interfaces
        CLI["dldtool-cli<br/>(bes-dldtool binary, TOML tasks, TTY UI)"]
        WASM["dldtool-wasm<br/>(wasm-bindgen DldTool browser API)"]
    end

    subgraph Transports ["dldtool-transport"]
        NATIVE["TokioSerialTransport<br/>(Linux / macOS / Windows UART & USB CDC)"]
        LOOP["LoopbackTransport<br/>(In-memory full-duplex simulator)"]
        WEBSER["WebSerialTransport<br/>(Browser navigator.serial streams)"]
    end

    subgraph Core ["dldtool-core"]
        PROTO["DldContext & State Machine<br/>(ROM Sync, Programmer Download, 2-Slot Burn Pipeline)"]
        IMAGE["Image & boot_struct v1–v5 Parser<br/>(Code/Signature extraction, Deferred Magic)"]
        CODEC["0xBE Frame Codec & IEEE 802.3 CRC32"]
    end

    CLI --> NATIVE
    CLI --> PROTO
    WASM --> WEBSER
    WASM --> PROTO
    NATIVE --> PROTO
    LOOP --> PROTO
    WEBSER --> PROTO
    PROTO --> IMAGE
    PROTO --> CODEC
```

| Crate | Responsibility |
|---|---|
| `crates/dldtool-core` | Transport-agnostic `0xBE` packet codec, dual-mode checksums, IEEE 802.3 CRC32, `boot_struct` v1–v5 & `programmer.bin` parser, 8-controller capability bitmaps, and async `DldContext` execution engine |
| `crates/dldtool-transport` | `Transport` trait implementations for native serial ports (`tokio-serial`), in-memory full-duplex channels (`LoopbackTransport`), and browser Web Serial (`WebSerialTransport`) |
| `crates/dldtool-cli` | `bes-dldtool` command-line executable, declarative/queue/legacy/TOML compilers, multi-stage programmer orchestrator, and animated terminal progress reporter |
| `crates/dldtool-wasm` | `wasm-bindgen` bindings exposing `DldTool` for browser-based flashing, inspection, and diagnostics |

---

## 📦 Installation & Building

### Download Prebuilt Binaries

Prebuilt binaries for **Linux** (`x86_64`, `aarch64`), **macOS** (`x86_64`, `aarch64` Apple Silicon), **Windows** (`x86_64`), and the **WebAssembly** browser bundle are published automatically on the [GitHub Releases](https://github.com/W-Mai/dldtool-rs/releases) page.

### Build from Source

```sh
# Build size-optimized release binary (~1.16 MiB)
cargo build --release -p dldtool-cli

# Binary location
./target/release/bes-dldtool --help
```

---

## 🚀 Quick Start (Native CLI)

### 1. Declarative Flash Burning (`burn`)

```sh
# Burn a single firmware image (automatically negotiates 32 KiB sector size)
bes-dldtool --pgm-rate 2000000 --reboot \
  burn /dev/ttyACM0 programmer.bin \
  --image 0x10040000:firmware.bin

# Burn multiple partitions across dual-chip and single-chip NOR controllers
bes-dldtool --retry 50 --pgm-rate 3000000 --sector-size-kib 64 --reboot \
  burn /dev/ttyACM0 programmer.bin \
  --image 0x30040000:bootloader2.bin,dual-chip=1,magic=0xBE57EC1C \
  --image 0x30100000:tee.bin \
  --image 0x30200000:ap.bin \
  --image 0x28000000:sensor.bin,dual-chip=0
```

On an interactive terminal, `bes-dldtool` renders live per-image progress bars:

```text
 ⠴ [1/3] tee.bin          @ 0x30100000 [███████████████░░░░░░░░░]  62.5% (640.0 KiB/1.00 MiB) 236.7 KiB/s ETA 00:02
 ✔ [1/3] tee.bin          @ 0x30100000 [████████████████████████] 100.0% (1.00 MiB) 236.7 KiB/s in 4.3s
 ✔ [2/3] ap.bin           @ 0x30200000 [████████████████████████] 100.0% (11.51 MiB) 268.1 KiB/s in 44.0s
 ✔ [3/3] sensor.bin       @ 0x28000000 [████████████████████████] 100.0% (2.40 MiB) 129.0 KiB/s in 19.1s
```

### 2. Multi-Stage Programmer Chaining (NOR + eMMC in One Command)

When a board stores core firmware in NOR Flash (`programmer_nor.bin`) and secondary images in eMMC (`programmer_emmc.bin`), chain two `burn` clauses or insert `--programmer` to run both sessions sequentially with per-stage sector/baud overrides:

```sh
bes-dldtool --retry 100 --pgm-rate 3000000 --sector-size-kib 64 --reboot \
  burn /dev/ttyACM0 programmer_nor.bin \
    --image 0x30100000:tee.bin,dual-chip=1 \
    --image 0x30200000:ap.bin \
    --image 0x28000000:sensor.bin,dual-chip=0 \
  burn /dev/ttyACM0 programmer_emmc.bin --sector-size-kib 32 \
    --image 2795557:cp_image.bin \
    --image 2816037:audio_image.bin
```

Add `--dry-run` to inspect all compiled stages without opening the serial port:

```sh
bes-dldtool --dry-run --pgm-rate 3000000 --sector-size-kib 64 --reboot \
  burn /dev/ttyACM0 programmer_nor.bin \
    --image 0x30100000:tee.bin,dual-chip=1 \
  --programmer programmer_emmc.bin --sector-size-kib 32 \
    --image 2795557:cp_image.bin
```

### 3. Reproducible TOML Tasks (`task`)

Define single-stage or multi-stage workflows in `tasks.toml` (all file paths resolve relative to the TOML file):

```toml
[device]
programmer = "buildtool/programmer_nor.bin"
pgm_rate = 3000000
sector_size_kib = 64

[[task]]
name = "full-update"

[[task.ops]]
kind = "burn"
addr = "0x30100000"
file = "tee/tee.bin"
dual_chip = 1

[[task.ops]]
kind = "burn"
addr = "0x30200000"
file = "ap/ap.bin"

[[task.ops]]
kind = "burn"
addr = "0x28000000"
file = "sensor/sensor.bin"
dual_chip = 0

# Switch to the eMMC programmer for stage 2 with a 32 KiB sector override
[[task.ops]]
kind = "programmer"
file = "buildtool/programmer_emmc.bin"
sector_size_kib = 32

[[task.ops]]
kind = "burn"
addr = 2795557
file = "cp/cp_image.bin"

[[task.ops]]
kind = "reboot"
```

Run the named task:

```sh
bes-dldtool --retry 100 task /dev/ttyACM0 full-update --file examples/tasks.toml
```

### 4. Ordered Mixed Operations (`run`) & Hardware Diagnostics

```sh
# Query all Flash controllers, JEDEC IDs, capacities, unique IDs, and sector geometry
bes-dldtool --pgm-rate 2000000 --reboot \
  run /dev/ttyACM0 programmer.bin \
  --flash-info \
  --sector-info 0x10000000 \
  --read32 0x40080004 \
  --bulk-read 0x30000000/32 \
  --efuse-read 0 \
  --get-bootmode
```

---

## 🧭 Detailed Reference

### Image & Controller Syntax

- Numbers accept decimal or `0x` hexadecimal. Invalid, negative, and overflowing values are rejected before I/O.
- Declarative image syntax: `ADDR:FILE[,chip=N][,dual-chip=0|1|2][,magic=N][,remap=N][,remap-both]`.
- Destructive operations (whole-chip erase, eFuse writes, and permanent security-register locks) require `--yes`.
- `--retry <N>` bounds ROM synchronization retries (`0..=100`). Flash writes are never replayed automatically after uncertain completion.
- Finalizers: `--flash-boot` (`0xF3`), `--reboot` (`0xF1`), `--no-shutdown` / `ramrun` (keep programmer running), or default shutdown (`0xF2`).

### Legacy Serial Image Options (`legacy MODE PORT PROGRAMMER ...`)

| Option | Behavior |
|---|---|
| `--addr ADDRESS`, bare file | Address applies to the next Flash file only. When omitted, the trailing 4-byte little-endian word supplies the address and is stripped from the payload. |
| `--sec-addr ADDRESS`, `--sec-file FILE` | Independent next-security-image address. Missing address extracts and strips the trailing address word. |
| `-M`, `--auto-magic VALUE` | Apply default boot magic (`0xBE57EC1C`) or a custom 32-bit value to the next Flash/security file only. |
| `--no-default-magic`, `--no-sec-default-magic` | Global policy disabling default base magic across all Legacy images in that address space. |
| `-m ADDRESS[/VALUE]`, `--sec-magic ADDRESS[/VALUE]` | Attach a deferred post-write magic word to a covering Flash/security image. |
| `--remap OFFSET`, `--remap-both OFFSET` | Apply Flash remap (`0x25` / `0x26`) to the next Flash image only. |

### Multi-Controller Addressing

| Option | Target & Minimum Programmer Version |
|---|---|
| `--erase-chip` | All valid controllers in `legacy`; boot controller in declarative `erase-chip` (`--yes` required) |
| `--erase-chip-index INDEX` | Advertised controller index, `-1` for boot, `-2` for all (`>= 0x0103`, `--yes` required) |
| `--erase-chip-addr ADDRESS` | Device-side address selection (`>= 0x0105`, `--yes` required) |
| `--set-dual-chip MODE` | Boot controller; `MODE` is `0` (disable), `1` (Flash), or `2` (Flash + SecReg) |
| `--set-dual-chip-index INDEX/MODE` | Explicit controller index or `-1` for boot (`>= 0x0105`) |
| `--set-dual-chip-addr ADDRESS/MODE` | Device-side address selection and dual-chip mode (`>= 0x0105`) |
| `--flash-info*`, `--flash-id*`, `--flash-size*`, `--flash-unique-id*` | Query controller bitmap (`>= 0x0103`), JEDEC ID, capacity, and unique ID (`>= 0x0101` boot, `>= 0x0103` index, `>= 0x0105` address) |
| `--sector-info ADDRESS` | Query enclosing Flash sector base address and byte length (`0x66`) |

---

## 🌐 Browser & Web Serial SDK (`dldtool-wasm`)

Build the WebAssembly package locally:

```sh
rustup target add wasm32-unknown-unknown --toolchain stable
cargo +stable install wasm-bindgen-cli --version 0.2.130 --locked --root target/wasm-tools
RUSTFLAGS="-D warnings" cargo +stable build --release -p dldtool-wasm --target wasm32-unknown-unknown
target/wasm-tools/bin/wasm-bindgen target/wasm32-unknown-unknown/release/dldtool_wasm.wasm \
  --target web --out-dir target/web-pkg
```

Use `DldTool` in a Chromium-based browser over HTTPS or `localhost`:

```js
import init, { DldTool } from './dldtool_wasm.js';

await init();
const tool = new DldTool();

// Must be triggered by a user gesture (e.g. button click)
await tool.connect(921600);
try {
  await tool.flash_firmware(
    programmerBytes,
    [{ addr: 0x30100000, data: firmwareBytes }],
    { pgm_rate: 2000000, reboot: true },
    (done, total, imageIndex) => {
      console.log(`Image ${imageIndex}: ${((done / total) * 100).toFixed(1)}%`);
    },
  );
} finally {
  await tool.close();
}
```

---

## 🧪 Quality Gates & Automated Releases

Run the full verification suite locally (formatting, unit/integration/PTY tests, native & WASM Clippy with `-D warnings`, WASM build, and Node.js Web Serial tests):

```sh
sh tests/check.sh
```

### Publishing to crates.io (`cargo xtask`)

The workspace publishes three crates in topological dependency order (`dldtool-core` → `dldtool-transport` → `dldtool-cli`, providing the `bes-dldtool` binary). `dldtool-wasm` (`publish = false`) is distributed as a prebuilt browser bundle via [GitHub Releases](https://github.com/W-Mai/dldtool-rs/releases), and `xtask` (`publish = false`) is an internal workspace tool.

```sh
# Inspect workspace version, publish order, git state, and live crates.io status
cargo xtask plan

# Validate manifest invariants, LICENSE/README packaging, fmt, Clippy, tests, and package dry-runs
cargo xtask check

# Preview or apply a workspace version bump across Cargo.toml and Cargo.lock
cargo xtask bump 1.0.1 --dry-run
cargo xtask bump 1.0.1

# Safe dry-run of the full publish sequence (default; does not upload anything)
cargo xtask publish

# Execute ordered crates.io publishing with sparse-index propagation waits
cargo xtask publish --execute
```

### GitHub Actions Workflows

- **Continuous Integration (`.github/workflows/ci.yml`)**: Runs on every push and pull request across Ubuntu, macOS, and Windows, plus the WebAssembly browser test suite on Node.js.
- **Automated Releases (`.github/workflows/release.yml`)**: Pushing a version tag (e.g. `git tag v0.1.0 && git push origin v0.1.0`) or triggering the workflow manually builds stripped release archives + `SHA256SUMS.txt` for:
  - `x86_64-unknown-linux-gnu`
  - `aarch64-unknown-linux-gnu`
  - `x86_64-apple-darwin`
  - `aarch64-apple-darwin`
  - `x86_64-pc-windows-msvc`
  - `bes-dldtool-wasm` (WebAssembly browser bundle)

---

## 📄 License

Licensed under the [Apache License, Version 2.0](LICENSE).
