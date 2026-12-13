//! PC-98 / DOS `INT 33h` mouse driver state machine.
//!
//! Provides a register-level [`Int33Regs`] dispatcher implementing the standard
//! `INT 33h` functions used by NEC PC-98 and DOS mouse software, defaulting to
//! the PC-98 standard `640x400` coordinate space.
//!
//! ## Supported `INT 33h` Functions
//!
//! | `AX` | Function |
//! | --- | --- |
//! | `0x0000` | Reset driver and detect mouse (`AX = 0xFFFF`, `BX = 2`) |
//! | `0x0001` | Show cursor (increment visibility counter up to `0`) |
//! | `0x0002` | Hide cursor (decrement visibility counter) |
//! | `0x0003` | Get cursor position (`CX`, `DX`) and button mask (`BX`) |
//! | `0x0004` | Set cursor position (`CX`, `DX`), clamped to active range |
//! | `0x0005` | Get button press count & last press coordinates (clears count) |
//! | `0x0006` | Get button release count & last release coordinates (clears count) |
//! | `0x0007` | Set horizontal range (`CX` = min, `DX` = max) |
//! | `0x0008` | Set vertical range (`CX` = min, `DX` = max) |
//! | `0x000B` | Read raw mickey motion counters (`CX`, `DX`) and reset them |
//! | `0x000F` | Set mickey-to-pixel ratio (`CX` horiz, `DX` vert per 8 pixels) |
//! | `0x001A` | Set mouse sensitivity (`BX` horiz, `CX` vert, `DX` threshold) |
//! | `0x001B` | Get mouse sensitivity (`BX`, `CX`, `DX`) |
//! | `0x0021` | Software reset (`AX = 0xFFFF`, `BX = 2`) |

use crate::ppi::{BusMousePpi, PORT_A, PORT_A_LEFT_BTN, PORT_A_RIGHT_BTN, PORT_CTRL};

/// Default PC-98 horizontal range maximum (`0..=639`).
pub const DEFAULT_MAX_X: i16 = 639;

/// Default PC-98 vertical range maximum (`0..=399`).
pub const DEFAULT_MAX_Y: i16 = 399;

/// Default horizontal mickey-to-pixel ratio (8 mickeys per 8 pixels = 1:1).
pub const DEFAULT_MICKEY_RATIO_X: u16 = 8;

/// Default vertical mickey-to-pixel ratio (16 mickeys per 8 pixels = 2:1).
pub const DEFAULT_MICKEY_RATIO_Y: u16 = 16;

/// Default horizontal and vertical sensitivity setting (`1..=100`).
pub const DEFAULT_SENSITIVITY: u16 = 50;

/// Default double-speed threshold (`0..=100`).
pub const DEFAULT_DOUBLE_SPEED_THRESHOLD: u16 = 64;

/// Button mask bit 0: left button pressed.
pub const BUTTON_LEFT: u16 = 1 << 0;

/// Button mask bit 1: right button pressed.
pub const BUTTON_RIGHT: u16 = 1 << 1;

/// Button mask bit 2: middle button pressed.
pub const BUTTON_MIDDLE: u16 = 1 << 2;

const NUM_BUTTONS: usize = 3;

/// CPU register snapshot passed into and returned from [`Int33Driver::handle_int33`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Int33Regs {
    /// `AX`: function selector on entry; status or button mask on exit.
    pub ax: u16,
    /// `BX`: button selector, count, button mask, or horizontal sensitivity.
    pub bx: u16,
    /// `CX`: X coordinate, horizontal range/ratio/mickeys, or vertical sensitivity.
    pub cx: u16,
    /// `DX`: Y coordinate, vertical range/ratio/mickeys, or double-speed threshold.
    pub dx: u16,
}

impl Int33Regs {
    /// Constructs a register block with the given `AX`, `BX`, `CX`, and `DX` values.
    #[inline]
    pub const fn new(ax: u16, bx: u16, cx: u16, dx: u16) -> Self {
        Self { ax, bx, cx, dx }
    }

    /// Constructs a register block with `AX = func` and `BX = CX = DX = 0`.
    #[inline]
    pub const fn with_func(func: u16) -> Self {
        Self {
            ax: func,
            bx: 0,
            cx: 0,
            dx: 0,
        }
    }
}

/// Stateful `INT 33h` mouse driver model for NEC PC-98 / DOS software.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Int33Driver {
    min_x: i16,
    max_x: i16,
    min_y: i16,
    max_y: i16,
    x: i16,
    y: i16,
    cursor_counter: i16,
    buttons: u16,
    press_count: [u16; NUM_BUTTONS],
    last_press_x: [i16; NUM_BUTTONS],
    last_press_y: [i16; NUM_BUTTONS],
    release_count: [u16; NUM_BUTTONS],
    last_release_x: [i16; NUM_BUTTONS],
    last_release_y: [i16; NUM_BUTTONS],
    mickey_x: i32,
    mickey_y: i32,
    mickey_rem_x: i32,
    mickey_rem_y: i32,
    mickey_ratio_x: u16,
    mickey_ratio_y: u16,
    sensitivity_x: u16,
    sensitivity_y: u16,
    double_speed_threshold: u16,
}

impl Default for Int33Driver {
    fn default() -> Self {
        Self::new()
    }
}

impl Int33Driver {
    /// Creates a new `INT 33h` driver initialized to PC-98 defaults (`640x400`, centered at `(320, 200)`).
    pub const fn new() -> Self {
        Self {
            min_x: 0,
            max_x: DEFAULT_MAX_X,
            min_y: 0,
            max_y: DEFAULT_MAX_Y,
            x: 320,
            y: 200,
            cursor_counter: -1,
            buttons: 0,
            press_count: [0; NUM_BUTTONS],
            last_press_x: [0; NUM_BUTTONS],
            last_press_y: [0; NUM_BUTTONS],
            release_count: [0; NUM_BUTTONS],
            last_release_x: [0; NUM_BUTTONS],
            last_release_y: [0; NUM_BUTTONS],
            mickey_x: 0,
            mickey_y: 0,
            mickey_rem_x: 0,
            mickey_rem_y: 0,
            mickey_ratio_x: DEFAULT_MICKEY_RATIO_X,
            mickey_ratio_y: DEFAULT_MICKEY_RATIO_Y,
            sensitivity_x: DEFAULT_SENSITIVITY,
            sensitivity_y: DEFAULT_SENSITIVITY,
            double_speed_threshold: DEFAULT_DOUBLE_SPEED_THRESHOLD,
        }
    }

    /// Resets the driver state to power-on defaults (preserving physical button state is not
    /// required by `INT 33h` reset; all counters, ranges, and cursor position are reset).
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Returns the current cursor `(x, y)` coordinates.
    #[inline]
    pub const fn position(&self) -> (i16, i16) {
        (self.x, self.y)
    }

    /// Returns the current button bitmask (`bit 0` = left, `bit 1` = right, `bit 2` = middle).
    #[inline]
    pub const fn buttons(&self) -> u16 {
        self.buttons
    }

    /// Returns `true` when the cursor visibility counter is `>= 0`.
    #[inline]
    pub const fn cursor_visible(&self) -> bool {
        self.cursor_counter >= 0
    }

    /// Returns the raw cursor visibility counter (`-1` on reset, `0` when visible).
    #[inline]
    pub const fn cursor_counter(&self) -> i16 {
        self.cursor_counter
    }

    /// Returns the active horizontal clamping range `(min_x, max_x)`.
    #[inline]
    pub const fn range_x(&self) -> (i16, i16) {
        (self.min_x, self.max_x)
    }

    /// Returns the active vertical clamping range `(min_y, max_y)`.
    #[inline]
    pub const fn range_y(&self) -> (i16, i16) {
        (self.min_y, self.max_y)
    }

    /// Returns the configured mickey-to-pixel ratios `(mickeys_per_8px_x, mickeys_per_8px_y)`.
    #[inline]
    pub const fn mickey_ratio(&self) -> (u16, u16) {
        (self.mickey_ratio_x, self.mickey_ratio_y)
    }

    /// Returns the configured `(sensitivity_x, sensitivity_y, double_speed_threshold)`.
    #[inline]
    pub const fn sensitivity(&self) -> (u16, u16, u16) {
        (
            self.sensitivity_x,
            self.sensitivity_y,
            self.double_speed_threshold,
        )
    }

    /// Feeds raw relative mickey motion into the driver.
    ///
    /// Updates both the `0x0B` raw mickey counters and the scaled cursor `(x, y)`
    /// coordinates (clamped to the active horizontal/vertical ranges).
    pub fn add_mickeys(&mut self, dx: i16, dy: i16) {
        self.mickey_x = self.mickey_x.saturating_add(i32::from(dx));
        self.mickey_y = self.mickey_y.saturating_add(i32::from(dy));

        let ratio_x = i32::from(self.mickey_ratio_x.max(1));
        let ratio_y = i32::from(self.mickey_ratio_y.max(1));

        let num_x = self.mickey_rem_x.saturating_add(i32::from(dx) * 8);
        let px_dx = num_x / ratio_x;
        self.mickey_rem_x = num_x % ratio_x;

        let num_y = self.mickey_rem_y.saturating_add(i32::from(dy) * 8);
        let px_dy = num_y / ratio_y;
        self.mickey_rem_y = num_y % ratio_y;

        self.x = (i32::from(self.x).saturating_add(px_dx))
            .clamp(i32::from(self.min_x), i32::from(self.max_x)) as i16;
        self.y = (i32::from(self.y).saturating_add(px_dy))
            .clamp(i32::from(self.min_y), i32::from(self.max_y)) as i16;
    }

    /// Updates left and right button states (`true` = pressed), recording press/release edges.
    pub fn set_buttons(&mut self, left: bool, right: bool) {
        self.set_button(0, left);
        self.set_button(1, right);
    }

    /// Updates a single button (`0` = left, `1` = right, `2` = middle), recording
    /// press/release counts and coordinates on state transitions.
    pub fn set_button(&mut self, index: usize, pressed: bool) {
        if index >= NUM_BUTTONS {
            return;
        }
        let mask = 1u16 << index;
        let was_pressed = (self.buttons & mask) != 0;

        if pressed && !was_pressed {
            self.buttons |= mask;
            self.press_count[index] = self.press_count[index].saturating_add(1);
            self.last_press_x[index] = self.x;
            self.last_press_y[index] = self.y;
        } else if !pressed && was_pressed {
            self.buttons &= !mask;
            self.release_count[index] = self.release_count[index].saturating_add(1);
            self.last_release_x[index] = self.x;
            self.last_release_y[index] = self.y;
        }
    }

    /// Polls a [`BusMousePpi`] using the standard PC-98 4-nibble BSR latch/read sequence
    /// and feeds the sampled `(dx, dy)` and `(left, right)` button states into this driver.
    pub fn poll_from_ppi(&mut self, ppi: &mut BusMousePpi) {
        // 1. Latch counters: BSR set bit 7 (HC = 1).
        ppi.write_port(PORT_CTRL, 0x0F);

        // 2. Select X low (SXY = 0, SHL = 0) and read Port A.
        ppi.write_port(PORT_CTRL, 0x0C); // bit 6 = 0 (X)
        ppi.write_port(PORT_CTRL, 0x0A); // bit 5 = 0 (Low)
        let x_lo = ppi.read_port(PORT_A);

        // 3. Select X high (SXY = 0, SHL = 1) and read Port A.
        ppi.write_port(PORT_CTRL, 0x0B); // bit 5 = 1 (High)
        let x_hi = ppi.read_port(PORT_A);

        // 4. Select Y low (SXY = 1, SHL = 0) and read Port A.
        ppi.write_port(PORT_CTRL, 0x0D); // bit 6 = 1 (Y)
        ppi.write_port(PORT_CTRL, 0x0A); // bit 5 = 0 (Low)
        let y_lo = ppi.read_port(PORT_A);

        // 5. Select Y high (SXY = 1, SHL = 1) and read Port A.
        ppi.write_port(PORT_CTRL, 0x0B); // bit 5 = 1 (High)
        let y_hi = ppi.read_port(PORT_A);

        // 6. Release latch & clear accumulators: BSR reset bit 7 (HC = 0).
        ppi.write_port(PORT_CTRL, 0x0E);

        let dx = (((x_hi & 0x0F) << 4) | (x_lo & 0x0F)) as i8;
        let dy = (((y_hi & 0x0F) << 4) | (y_lo & 0x0F)) as i8;
        let left = (x_lo & PORT_A_LEFT_BTN) == 0;
        let right = (x_lo & PORT_A_RIGHT_BTN) == 0;

        self.add_mickeys(i16::from(dx), i16::from(dy));
        self.set_buttons(left, right);
    }

    /// Dispatches an `INT 33h` call, mutating `regs` with the return values.
    pub fn handle_int33(&mut self, regs: &mut Int33Regs) {
        match regs.ax {
            0x0000 | 0x0021 => {
                self.reset();
                regs.ax = 0xFFFF;
                regs.bx = 0x0002;
            }
            0x0001 => {
                if self.cursor_counter < 0 {
                    self.cursor_counter += 1;
                }
            }
            0x0002 => {
                self.cursor_counter = self.cursor_counter.saturating_sub(1);
            }
            0x0003 => {
                regs.bx = self.buttons;
                regs.cx = self.x as u16;
                regs.dx = self.y as u16;
            }
            0x0004 => {
                self.x = (regs.cx as i16).clamp(self.min_x, self.max_x);
                self.y = (regs.dx as i16).clamp(self.min_y, self.max_y);
            }
            0x0005 => {
                let idx = usize::from(regs.bx);
                regs.ax = self.buttons;
                if idx < NUM_BUTTONS {
                    regs.bx = self.press_count[idx];
                    self.press_count[idx] = 0;
                    regs.cx = self.last_press_x[idx] as u16;
                    regs.dx = self.last_press_y[idx] as u16;
                } else {
                    regs.bx = 0;
                    regs.cx = 0;
                    regs.dx = 0;
                }
            }
            0x0006 => {
                let idx = usize::from(regs.bx);
                regs.ax = self.buttons;
                if idx < NUM_BUTTONS {
                    regs.bx = self.release_count[idx];
                    self.release_count[idx] = 0;
                    regs.cx = self.last_release_x[idx] as u16;
                    regs.dx = self.last_release_y[idx] as u16;
                } else {
                    regs.bx = 0;
                    regs.cx = 0;
                    regs.dx = 0;
                }
            }
            0x0007 => {
                let a = regs.cx as i16;
                let b = regs.dx as i16;
                self.min_x = a.min(b);
                self.max_x = a.max(b);
                self.x = self.x.clamp(self.min_x, self.max_x);
            }
            0x0008 => {
                let a = regs.cx as i16;
                let b = regs.dx as i16;
                self.min_y = a.min(b);
                self.max_y = a.max(b);
                self.y = self.y.clamp(self.min_y, self.max_y);
            }
            0x000B => {
                let mx =
                    self.mickey_x
                        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
                let my =
                    self.mickey_y
                        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
                regs.cx = mx as u16;
                regs.dx = my as u16;
                self.mickey_x = 0;
                self.mickey_y = 0;
            }
            0x000F => {
                if regs.cx > 0 {
                    self.mickey_ratio_x = regs.cx;
                }
                if regs.dx > 0 {
                    self.mickey_ratio_y = regs.dx;
                }
            }
            0x001A => {
                self.sensitivity_x = regs.bx.clamp(1, 100);
                self.sensitivity_y = regs.cx.clamp(1, 100);
                self.double_speed_threshold = regs.dx.min(100);
            }
            0x001B => {
                regs.bx = self.sensitivity_x;
                regs.cx = self.sensitivity_y;
                regs.dx = self.double_speed_threshold;
            }
            _ => {}
        }
    }
}
