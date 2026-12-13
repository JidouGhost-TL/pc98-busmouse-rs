# pc98-busmouse

**Pure Rust, zero-dependency, `no_std`-compatible clean-room model of the NEC PC-98 Bus Mouse hardware (Intel i8255A PPI + timer IRQ divider) and `INT 33h` mouse driver state machine.**

[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg)](#license)
[![no_std](https://img.shields.io/badge/no__std-compatible-success.svg)](#features)

`pc98-busmouse` models both the hardware-level **NEC PC-98 Bus Mouse Interface** (`0x7FD9`, `0x7FDB`, `0x7FDD`, `0x7FDF`, and `0xBFDB` IRQ13 timer) and a register-level **`INT 33h`** mouse driver state machine defaulting to the PC-98 `640x400` coordinate space.

---

## Features

- **Zero dependencies**: `[dependencies]` is empty.
- **`#![no_std]`**: `default = ["std"]`, works cleanly with `--no-default-features` and requires no allocator.
- **`#![forbid(unsafe_code)]`** and **`#![warn(missing_docs)]`**.
- **i8255A PPI Bus Mouse (`src/ppi.rs`)**:
  - `0x7FD9` (Port A): 4-bit counter nibble (`bits 3..0`) selected by Port C `SXY`/`SHL` (`bits 6..5`) + active-low buttons (`bit 7` = left, `bit 6` = middle/unused, `bit 5` = right).
  - `0x7FDB` (Port B) & `0x7FDD` (Port C): `HC` (`bit 7`) latches signed 8-bit X/Y deltas on rising edge (`0 -> 1`) and clears internal motion accumulators on falling edge (`1 -> 0`); `INT` (`bit 4`) masks/unmasks IRQ13.
  - `0x7FDF` (Control): supports both i8255A Mode Set (`bit 7 == 1`, e.g. `0x93`) and Port C Bit Set/Reset (`bit 7 == 0`, `bits 3..1` = bit index, `bit 0` = value).
  - `0xBFDB` (Timer Rate): 120 / 60 / 30 / 15 Hz IRQ13 (`INT 15h`) divider with drift-free integer microsecond accumulation (`tick_microseconds`).
- **`INT 33h` Driver State Machine (`src/int33.rs`)**:
  - Register-level `Int33Regs { ax, bx, cx, dx }` handler implementing functions `0x00`, `0x01`, `0x02`, `0x03`, `0x04`, `0x05`, `0x06`, `0x07`, `0x08`, `0x0B`, `0x0F`, `0x1A`, `0x1B`, and `0x21`.
  - Built-in `Int33Driver::poll_from_ppi` bridge performing the full 4-nibble BSR hardware read sequence.

---

## Quickstart

```rust
use pc98_busmouse::{BusMousePpi, Int33Driver, Int33Regs, PORT_CTRL};

let mut ppi = BusMousePpi::new();
ppi.write_port(PORT_CTRL, 0x93);
ppi.add_motion(12, -8);
ppi.set_buttons(true, false);

let mut driver = Int33Driver::new();
driver.poll_from_ppi(&mut ppi);

let mut regs = Int33Regs::with_func(0x0003);
driver.handle_int33(&mut regs);
assert_eq!(regs.bx, 0x0001); // Left button pressed
assert_eq!(regs.cx, 332);
assert_eq!(regs.dx, 196);
```

---

## Accuracy, honestly

| Part | Status | Source |
| --- | --- | --- |
| i8255A port map (`0x7FD9`/`0x7FDB`/`0x7FDD`/`0x7FDF`), Mode Set (`0x93`), and Port C BSR (`bit 7 == 0`) | **datasheet-exact** | Intel 8255A PPI datasheet; NEC PC-9801 bus mouse hardware specification |
| 4-nibble X/Y counter latch (`HC` rising edge `0 -> 1`) and accumulator clear (`HC` falling edge `1 -> 0`) | **spec-exact** | NEC PC-9801 bus mouse interface specification |
| Active-low Port A button bits (`bit 7` left, `bit 6` middle/unused, `bit 5` right) | **spec-exact** | NEC PC-9801 bus mouse interface specification |
| `0xBFDB` timer IRQ13 (`INT 15h`) divider (`0`=120 Hz, `1`=60 Hz, `2`=30 Hz, `3`=15 Hz) and Port C bit 4 mask | **spec-exact** | NEC PC-9801 bus mouse timer specification; exact rational microsecond accumulator |
| `INT 33h` functions (`0x00`–`0x08`, `0x0B`, `0x0F`, `0x1A`, `0x1B`, `0x21`) | **modelled** | Standard Microsoft / NEC PC-98 `INT 33h` mouse driver API (`640x400` default range); user callback hooks (`0x0C`) and hardware cursor rendering are intentionally left to the host |
| Double-speed threshold (`0x1A`/`0x1B`) | **stored, not applied** | Stored and returned by `0x1A`/`0x1B`; motion scaling currently uses the `0x0F` mickey-to-pixel ratio only |

Nothing here was measured on real NEC silicon. Clean-room implementation derived solely from public hardware datasheets and standard `INT 33h` specifications.

---

## License

Licensed under either of:
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))
