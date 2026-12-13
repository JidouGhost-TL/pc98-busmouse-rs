//! NEC PC-98 Bus Mouse hardware interface (Intel i8255A PPI + timer IRQ divider).
//!
//! ## I/O Port Map
//!
//! | Port | Register | Direction | Purpose |
//! | --- | --- | --- | --- |
//! | `0x7FD9` | PPI Port A | Read | Buttons (`bits 7..5`, active-low) + selected 4-bit counter nibble (`bits 3..0`) |
//! | `0x7FDB` | PPI Port B | Read | Unused input port (returns `0x00`) |
//! | `0x7FDD` | PPI Port C | Read/Write | `HC` latch/clear (`bit 7`), `SXY` (`bit 6`), `SHL` (`bit 5`), `INT` mask (`bit 4`) |
//! | `0x7FDF` | PPI Control | Write | i8255A Mode Set (`bit 7 == 1`, e.g. `0x93`) or Port C Bit Set/Reset (`bit 7 == 0`) |
//! | `0xBFDB` | Timer Rate | Read/Write | IRQ13 (`INT 15h`) divider: `0` = 120 Hz, `1` = 60 Hz, `2` = 30 Hz, `3` = 15 Hz |

/// i8255A Port A: mouse counter nibble (bits `3..0`) and active-low buttons (bits `7..5`).
pub const PORT_A: u16 = 0x7FD9;

/// i8255A Port B: auxiliary input port.
pub const PORT_B: u16 = 0x7FDB;

/// i8255A Port C: counter hold/clear (`HC`), nibble select (`SXY`, `SHL`), and IRQ mask (`INT`).
pub const PORT_C: u16 = 0x7FDD;

/// i8255A Mode Control / Port C Bit Set-Reset (BSR) register.
pub const PORT_CTRL: u16 = 0x7FDF;

/// Bus mouse timer interrupt frequency divider register (IRQ13 / `INT 15h`).
pub const PORT_TIMER: u16 = 0xBFDB;

/// Port C bit 7 (`HC`): rising edge latches X/Y counters; falling edge clears accumulators.
pub const PORT_C_HC: u8 = 1 << 7;

/// Port C bit 6 (`SXY`): `0` selects X counter, `1` selects Y counter.
pub const PORT_C_SXY: u8 = 1 << 6;

/// Port C bit 5 (`SHL`): `0` selects low nibble (`bits 3..0`), `1` selects high nibble (`bits 7..4`).
pub const PORT_C_SHL: u8 = 1 << 5;

/// Port C bit 4 (`INT`): `0` enables IRQ13, `1` masks (inhibits) IRQ13.
pub const PORT_C_INT_MASK: u8 = 1 << 4;

/// Port A bit 7: left mouse button (active-low: `0` = pressed, `1` = released).
pub const PORT_A_LEFT_BTN: u8 = 1 << 7;

/// Port A bit 6: middle / unused mouse button (active-low: `0` = pressed, `1` = released).
pub const PORT_A_MIDDLE_BTN: u8 = 1 << 6;

/// Port A bit 5: right mouse button (active-low: `0` = pressed, `1` = released).
pub const PORT_A_RIGHT_BTN: u8 = 1 << 5;

/// Default i8255A mode control word used by PC-98 bus mouse software:
/// Mode 0, Port A input, Port B input, Port C upper output, Port C lower input.
pub const DEFAULT_MODE_CONTROL: u8 = 0x93;

const MICROS_PER_SECOND: u64 = 1_000_000;

/// Selectable IRQ13 (`INT 15h`) interrupt rates configured via port `0xBFDB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum IrqRate {
    /// `0x00`: 120 Hz (period 8,333.33 µs).
    #[default]
    Hz120 = 0,
    /// `0x01`: 60 Hz (period 16,666.67 µs).
    Hz60 = 1,
    /// `0x02`: 30 Hz (period 33,333.33 µs).
    Hz30 = 2,
    /// `0x03`: 15 Hz (period 66,666.67 µs).
    Hz15 = 3,
}

impl IrqRate {
    /// Decodes the low 2 bits of a `0xBFDB` register value into an [`IrqRate`].
    #[inline]
    pub const fn from_register(value: u8) -> Self {
        match value & 0x03 {
            0 => Self::Hz120,
            1 => Self::Hz60,
            2 => Self::Hz30,
            _ => Self::Hz15,
        }
    }

    /// Returns the interrupt frequency in hertz.
    #[inline]
    pub const fn hz(self) -> u32 {
        match self {
            Self::Hz120 => 120,
            Self::Hz60 => 60,
            Self::Hz30 => 30,
            Self::Hz15 => 15,
        }
    }
}

/// NEC PC-98 bus mouse interface backed by an Intel i8255A PPI and IRQ13 timer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusMousePpi {
    /// Unlatched horizontal motion accumulator.
    accum_x: i32,
    /// Unlatched vertical motion accumulator.
    accum_y: i32,
    /// Latched signed 8-bit X delta captured on `HC` rising edge (`0 -> 1`).
    latched_x: i8,
    /// Latched signed 8-bit Y delta captured on `HC` rising edge (`0 -> 1`).
    latched_y: i8,
    /// Left button pressed state (`true` = pressed, reported active-low on Port A bit 7).
    left_pressed: bool,
    /// Middle button pressed state (`true` = pressed, reported active-low on Port A bit 6).
    middle_pressed: bool,
    /// Right button pressed state (`true` = pressed, reported active-low on Port A bit 5).
    right_pressed: bool,
    /// Current Port C register value (`0x7FDD`).
    port_c: u8,
    /// Last Mode Set byte written to `0x7FDF` with bit 7 set.
    mode_control: u8,
    /// Current timer frequency divider (`0xBFDB`, bits `1..0`).
    timer_rate: IrqRate,
    /// Exact fractional timer accumulator in units of `1 / 1_000_000` of a timer period.
    timer_accum: u64,
    /// Pending IRQ13 (`INT 15h`) line state.
    irq_pending: bool,
}

impl Default for BusMousePpi {
    fn default() -> Self {
        Self::new()
    }
}

impl BusMousePpi {
    /// Creates a new PC-98 bus mouse PPI instance in its power-on reset state.
    ///
    /// On reset, IRQ13 is masked (`PORT_C_INT_MASK` set), timer rate is `120 Hz`
    /// (`0x00`), mode control is `0x93`, all buttons are released, and all motion
    /// counters are zeroed.
    pub const fn new() -> Self {
        Self {
            accum_x: 0,
            accum_y: 0,
            latched_x: 0,
            latched_y: 0,
            left_pressed: false,
            middle_pressed: false,
            right_pressed: false,
            port_c: PORT_C_INT_MASK,
            mode_control: DEFAULT_MODE_CONTROL,
            timer_rate: IrqRate::Hz120,
            timer_accum: 0,
            irq_pending: false,
        }
    }

    /// Resets the PPI registers, motion counters, buttons, and timer state to power-on defaults.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Injects host relative mouse motion (`dx`, `dy`).
    ///
    /// Motion accumulates in internal counters and is clamped to signed 8-bit
    /// (`-128..=127`) when latched by a rising edge on Port C bit 7 (`HC`).
    pub fn add_motion(&mut self, dx: i16, dy: i16) {
        self.accum_x = self.accum_x.saturating_add(i32::from(dx));
        self.accum_y = self.accum_y.saturating_add(i32::from(dy));
    }

    /// Sets the left and right mouse button states (`true` = pressed).
    pub fn set_buttons(&mut self, left: bool, right: bool) {
        self.left_pressed = left;
        self.right_pressed = right;
    }

    /// Sets the optional middle button state (`true` = pressed; active-low on Port A bit 6).
    pub fn set_middle_button(&mut self, middle: bool) {
        self.middle_pressed = middle;
    }

    /// Returns the current `(left, right)` button pressed states.
    #[inline]
    pub const fn buttons(&self) -> (bool, bool) {
        (self.left_pressed, self.right_pressed)
    }

    /// Returns the current latched `(x, y)` signed 8-bit deltas.
    #[inline]
    pub const fn latched_delta(&self) -> (i8, i8) {
        (self.latched_x, self.latched_y)
    }

    /// Returns the current unlatched `(x, y)` motion accumulators.
    #[inline]
    pub const fn pending_delta(&self) -> (i32, i32) {
        (self.accum_x, self.accum_y)
    }

    /// Returns the current i8255A mode control register value.
    #[inline]
    pub const fn mode_control(&self) -> u8 {
        self.mode_control
    }

    /// Returns `true` if IRQ13 (`INT 15h`) is currently masked (Port C bit 4 is `1`).
    #[inline]
    pub const fn irq_masked(&self) -> bool {
        (self.port_c & PORT_C_INT_MASK) != 0
    }

    /// Returns the configured IRQ13 timer rate.
    #[inline]
    pub const fn irq_rate(&self) -> IrqRate {
        self.timer_rate
    }

    /// Returns the configured IRQ13 frequency in hertz (`120`, `60`, `30`, or `15`).
    #[inline]
    pub const fn irq_rate_hz(&self) -> u32 {
        self.timer_rate.hz()
    }

    /// Returns `true` if an unacknowledged IRQ13 (`INT 15h`) is pending.
    #[inline]
    pub const fn irq_pending(&self) -> bool {
        self.irq_pending
    }

    /// Acknowledges and clears the pending IRQ13 flag.
    #[inline]
    pub fn ack_irq(&mut self) {
        self.irq_pending = false;
    }

    /// Advances the bus mouse timer by `us` microseconds.
    ///
    /// Returns the number of unmasked IRQ13 pulses that fired during this interval.
    /// Whenever at least one unmasked pulse fires, [`Self::irq_pending`] becomes `true`
    /// until [`Self::ack_irq`] is called (or IRQ13 is masked via Port C bit 4).
    pub fn tick_microseconds(&mut self, us: u32) -> u32 {
        let freq = u64::from(self.timer_rate.hz());
        let scaled = u64::from(us).saturating_mul(freq);
        self.timer_accum = self.timer_accum.saturating_add(scaled);

        let ticks = self.timer_accum / MICROS_PER_SECOND;
        self.timer_accum %= MICROS_PER_SECOND;

        if ticks > 0 && !self.irq_masked() {
            self.irq_pending = true;
            ticks.min(u64::from(u32::MAX)) as u32
        } else {
            0
        }
    }

    /// Reads an 8-bit value from a PC-98 bus mouse I/O port.
    ///
    /// Unrecognized ports return `0xFF`.
    pub fn read_port(&self, port: u16) -> u8 {
        match port {
            PORT_A => self.read_port_a(),
            PORT_B => 0x00,
            PORT_C => self.port_c,
            PORT_TIMER => self.timer_rate as u8,
            _ => 0xFF,
        }
    }

    /// Writes an 8-bit value to a PC-98 bus mouse I/O port.
    ///
    /// Writes to read-only ports (`0x7FD9`, `0x7FDB`) or unrecognized ports are ignored.
    pub fn write_port(&mut self, port: u16, value: u8) {
        match port {
            PORT_C => self.write_port_c(value),
            PORT_CTRL => self.write_control(value),
            PORT_TIMER => {
                self.timer_rate = IrqRate::from_register(value);
                self.timer_accum = 0;
            }
            _ => {}
        }
    }

    /// Encodes Port A (`0x7FD9`): active-low buttons in bits `7..5` and selected nibble in bits `3..0`.
    fn read_port_a(&self) -> u8 {
        let mut buttons = 0u8;
        if !self.left_pressed {
            buttons |= PORT_A_LEFT_BTN;
        }
        if !self.middle_pressed {
            buttons |= PORT_A_MIDDLE_BTN;
        }
        if !self.right_pressed {
            buttons |= PORT_A_RIGHT_BTN;
        }

        let select_y = (self.port_c & PORT_C_SXY) != 0;
        let select_high = (self.port_c & PORT_C_SHL) != 0;
        let held = (self.port_c & PORT_C_HC) != 0;
        let counter_byte = if held {
            if select_y {
                self.latched_y as u8
            } else {
                self.latched_x as u8
            }
        } else if select_y {
            self.accum_y.clamp(i32::from(i8::MIN), i32::from(i8::MAX)) as i8 as u8
        } else {
            self.accum_x.clamp(i32::from(i8::MIN), i32::from(i8::MAX)) as i8 as u8
        };

        let nibble = if select_high {
            (counter_byte >> 4) & 0x0F
        } else {
            counter_byte & 0x0F
        };

        buttons | nibble
    }

    /// Updates Port C (`0x7FDD`) and applies `HC` edge detection and IRQ masking.
    fn write_port_c(&mut self, value: u8) {
        let prev_hc = (self.port_c & PORT_C_HC) != 0;
        let next_hc = (value & PORT_C_HC) != 0;

        if !prev_hc && next_hc {
            // Rising edge (0 -> 1): latch current X/Y counters clamped to i8 and clear accumulators.
            self.latched_x = self.accum_x.clamp(i32::from(i8::MIN), i32::from(i8::MAX)) as i8;
            self.latched_y = self.accum_y.clamp(i32::from(i8::MIN), i32::from(i8::MAX)) as i8;
            self.accum_x = 0;
            self.accum_y = 0;
        }

        self.port_c = value;

        if self.irq_masked() {
            self.irq_pending = false;
        }
    }

    /// Handles i8255A Control Register (`0x7FDF`) writes:
    /// - `bit 7 == 1`: Mode Set command (stores mode word).
    /// - `bit 7 == 0`: Port C single-bit Set/Reset (BSR) command (`bits 3..1` = bit index, `bit 0` = value).
    fn write_control(&mut self, value: u8) {
        if (value & 0x80) != 0 {
            self.mode_control = value;
        } else {
            let bit_index = (value >> 1) & 0x07;
            let mask = 1u8 << bit_index;
            let next_port_c = if (value & 0x01) != 0 {
                self.port_c | mask
            } else {
                self.port_c & !mask
            };
            self.write_port_c(next_port_c);
        }
    }
}
