//! Pure Rust, zero-dependency, `no_std`-compatible clean-room model of the
//! **NEC PC-98 Bus Mouse hardware** (Intel i8255A PPI at `0x7FD9`, `0x7FDB`,
//! `0x7FDD`, `0x7FDF` + timer IRQ divider at `0xBFDB`) and the **`INT 33h`
//! mouse driver state machine**.
//!
//! # Example
//!
//! ```rust
//! use pc98_busmouse::{BusMousePpi, Int33Driver, Int33Regs, PORT_CTRL};
//!
//! let mut ppi = BusMousePpi::new();
//! ppi.write_port(PORT_CTRL, 0x93);
//! ppi.add_motion(12, -8);
//! ppi.set_buttons(true, false);
//!
//! let mut driver = Int33Driver::new();
//! driver.poll_from_ppi(&mut ppi);
//!
//! let mut regs = Int33Regs::with_func(0x0003);
//! driver.handle_int33(&mut regs);
//! assert_eq!(regs.bx, 0x0001); // Left button pressed
//! assert_eq!(regs.cx, 332);    // 320 + 12
//! assert_eq!(regs.dx, 196);    // 200 - 4 (default Y ratio is 16 mickeys / 8 px)
//! ```

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod int33;
pub mod ppi;

pub use int33::{
    Int33Driver, Int33Regs, BUTTON_LEFT, BUTTON_MIDDLE, BUTTON_RIGHT,
    DEFAULT_DOUBLE_SPEED_THRESHOLD, DEFAULT_MAX_X, DEFAULT_MAX_Y, DEFAULT_MICKEY_RATIO_X,
    DEFAULT_MICKEY_RATIO_Y, DEFAULT_SENSITIVITY,
};
pub use ppi::{
    BusMousePpi, IrqRate, DEFAULT_MODE_CONTROL, PORT_A, PORT_A_LEFT_BTN, PORT_A_MIDDLE_BTN,
    PORT_A_RIGHT_BTN, PORT_B, PORT_C, PORT_CTRL, PORT_C_HC, PORT_C_INT_MASK, PORT_C_SHL,
    PORT_C_SXY, PORT_TIMER,
};
