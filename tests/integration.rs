use pc98_busmouse::{
    BusMousePpi, Int33Driver, Int33Regs, IrqRate, BUTTON_LEFT, BUTTON_MIDDLE, BUTTON_RIGHT, PORT_A,
    PORT_A_LEFT_BTN, PORT_A_MIDDLE_BTN, PORT_A_RIGHT_BTN, PORT_B, PORT_C, PORT_CTRL, PORT_C_HC,
    PORT_C_INT_MASK, PORT_C_SHL, PORT_C_SXY, PORT_TIMER,
};

/// Performs the standard PC-98 retail 4-nibble latch/read sequence via `0x7FDF` BSR + `0x7FD9`.
fn read_xy_via_bsr(ppi: &mut BusMousePpi) -> (i8, i8, u8) {
    // Rising edge HC (bit 7 = 1): latch X/Y counters.
    ppi.write_port(PORT_CTRL, 0x0F);

    // X low (SXY = 0, SHL = 0)
    ppi.write_port(PORT_CTRL, 0x0C);
    ppi.write_port(PORT_CTRL, 0x0A);
    let x_lo = ppi.read_port(PORT_A);

    // X high (SXY = 0, SHL = 1)
    ppi.write_port(PORT_CTRL, 0x0B);
    let x_hi = ppi.read_port(PORT_A);

    // Y low (SXY = 1, SHL = 0)
    ppi.write_port(PORT_CTRL, 0x0D);
    ppi.write_port(PORT_CTRL, 0x0A);
    let y_lo = ppi.read_port(PORT_A);

    // Y high (SXY = 1, SHL = 1)
    ppi.write_port(PORT_CTRL, 0x0B);
    let y_hi = ppi.read_port(PORT_A);

    // Falling edge HC (bit 7 = 0): clear accumulators.
    ppi.write_port(PORT_CTRL, 0x0E);

    let dx = (((x_hi & 0x0F) << 4) | (x_lo & 0x0F)) as i8;
    let dy = (((y_hi & 0x0F) << 4) | (y_lo & 0x0F)) as i8;
    (dx, dy, x_lo & 0xF0)
}

#[test]
fn ppi_retail_bsr_four_nibble_positive_and_negative() {
    let mut ppi = BusMousePpi::new();
    ppi.write_port(PORT_CTRL, 0x93);
    assert_eq!(ppi.mode_control(), 0x93);

    // Positive deltas
    ppi.add_motion(42, 105);
    let (dx, dy, btns) = read_xy_via_bsr(&mut ppi);
    assert_eq!((dx, dy), (42, 105));
    assert_eq!(btns, PORT_A_LEFT_BTN | PORT_A_MIDDLE_BTN | PORT_A_RIGHT_BTN);

    // Subsequent read without new motion returns (0, 0) because falling HC cleared accumulators.
    let (dx2, dy2, _) = read_xy_via_bsr(&mut ppi);
    assert_eq!((dx2, dy2), (0, 0));

    // Negative deltas (two's complement across low/high nibbles)
    ppi.add_motion(-19, -73);
    let (dx3, dy3, _) = read_xy_via_bsr(&mut ppi);
    assert_eq!((dx3, dy3), (-19, -73));
}

#[test]
fn ppi_motion_clamping_to_signed_8bit_bounds() {
    let mut ppi = BusMousePpi::new();

    // Positive overflow clamps to +127; negative overflow clamps to -128.
    ppi.add_motion(300, -450);
    let (dx, dy, _) = read_xy_via_bsr(&mut ppi);
    assert_eq!(dx, 127);
    assert_eq!(dy, -128);

    // Exact boundary values pass through unchanged.
    ppi.add_motion(-128, 127);
    let (dx2, dy2, _) = read_xy_via_bsr(&mut ppi);
    assert_eq!(dx2, -128);
    assert_eq!(dy2, 127);
}

#[test]
fn ppi_hc_hold_preserves_latched_values_until_falling_edge() {
    let mut ppi = BusMousePpi::new();
    ppi.add_motion(15, -25);

    // Latch via direct Port C write (HC = 1, SXY = 0, SHL = 0, INT masked).
    ppi.write_port(PORT_C, PORT_C_HC | PORT_C_INT_MASK);
    assert_eq!(ppi.latched_delta(), (15, -25));

    // Inject more motion while HC is still high; latched values must remain stable.
    ppi.add_motion(50, 50);
    assert_eq!(ppi.latched_delta(), (15, -25));

    let x_lo = ppi.read_port(PORT_A) & 0x0F;
    ppi.write_port(PORT_C, PORT_C_HC | PORT_C_SHL | PORT_C_INT_MASK);
    let x_hi = ppi.read_port(PORT_A) & 0x0F;
    assert_eq!((((x_hi << 4) | x_lo) as i8), 15);

    ppi.write_port(PORT_C, PORT_C_HC | PORT_C_SXY | PORT_C_INT_MASK);
    let y_lo = ppi.read_port(PORT_A) & 0x0F;
    ppi.write_port(
        PORT_C,
        PORT_C_HC | PORT_C_SXY | PORT_C_SHL | PORT_C_INT_MASK,
    );
    let y_hi = ppi.read_port(PORT_A) & 0x0F;
    assert_eq!((((y_hi << 4) | y_lo) as i8), -25);

    // Falling edge on HC returns to live readout without losing motion accumulated while HC=1.
    ppi.write_port(PORT_C, PORT_C_INT_MASK);
    assert_eq!(ppi.pending_delta(), (50, 50));

    // Verify AliceSoft-style HC=0 live-readout + HC=0->1 latch-and-clear sequence.
    let x_lo_live = ppi.read_port(PORT_A) & 0x0F;
    ppi.write_port(PORT_C, PORT_C_SHL | PORT_C_INT_MASK);
    let x_hi_live = ppi.read_port(PORT_A) & 0x0F;
    assert_eq!((((x_hi_live << 4) | x_lo_live) as i8), 50);

    ppi.write_port(PORT_C, PORT_C_SXY | PORT_C_INT_MASK);
    let y_lo_live = ppi.read_port(PORT_A) & 0x0F;
    ppi.write_port(
        PORT_C,
        PORT_C_HC | PORT_C_SXY | PORT_C_SHL | PORT_C_INT_MASK,
    );
    let y_hi_latched = ppi.read_port(PORT_A) & 0x0F;
    assert_eq!((((y_hi_latched << 4) | y_lo_live) as i8), 50);
    assert_eq!(ppi.pending_delta(), (0, 0));
}

#[test]
fn ppi_active_low_button_encoding() {
    let mut ppi = BusMousePpi::new();

    // No buttons pressed: bits 7, 6, 5 all high (0xE0).
    assert_eq!(ppi.read_port(PORT_A) & 0xF0, 0xE0);

    // Left pressed: bit 7 low, bits 6 & 5 high (0x60).
    ppi.set_buttons(true, false);
    assert_eq!(ppi.read_port(PORT_A) & 0xF0, 0x60);

    // Right pressed: bit 5 low, bits 7 & 6 high (0xC0).
    ppi.set_buttons(false, true);
    assert_eq!(ppi.read_port(PORT_A) & 0xF0, 0xC0);

    // Both left & right pressed: bits 7 & 5 low, bit 6 high (0x40).
    ppi.set_buttons(true, true);
    assert_eq!(ppi.read_port(PORT_A) & 0xF0, 0x40);

    // Middle pressed as well: bits 7, 6, 5 all low (0x00).
    ppi.set_middle_button(true);
    assert_eq!(ppi.read_port(PORT_A) & 0xF0, 0x00);

    // Port B reads 0x00; unmapped port reads 0xFF.
    assert_eq!(ppi.read_port(PORT_B), 0x00);
    assert_eq!(ppi.read_port(0x1234), 0xFF);
}

#[test]
fn ppi_timer_irq_rates_and_port_c_masking() {
    let mut ppi = BusMousePpi::new();

    // Default state: IRQ masked (bit 4 = 1), rate = 120 Hz.
    assert!(ppi.irq_masked());
    assert_eq!(ppi.irq_rate(), IrqRate::Hz120);
    assert_eq!(ppi.irq_rate_hz(), 120);

    // Ticking while masked must NOT fire IRQ13.
    assert_eq!(ppi.tick_microseconds(1_000_000), 0);
    assert!(!ppi.irq_pending());

    // Unmask IRQ13 via BSR reset bit 4 (0x08).
    ppi.write_port(PORT_CTRL, 0x08);
    assert!(!ppi.irq_masked());

    // Verify all 4 frequency dividers over exactly 1 second (1_000_000 us).
    for (reg, expected_hz) in [(0x00, 120), (0x01, 60), (0x02, 30), (0x03, 15)] {
        ppi.write_port(PORT_TIMER, reg);
        assert_eq!(ppi.read_port(PORT_TIMER), reg);
        assert_eq!(ppi.irq_rate_hz(), expected_hz);

        ppi.ack_irq();
        assert!(!ppi.irq_pending());

        let pulses = ppi.tick_microseconds(1_000_000);
        assert_eq!(pulses, expected_hz);
        assert!(ppi.irq_pending());

        ppi.ack_irq();
        assert!(!ppi.irq_pending());
    }

    // Verify sub-period drift-free accumulation at 60 Hz (16,666.67 us per tick).
    ppi.write_port(PORT_TIMER, 0x01);
    assert_eq!(ppi.tick_microseconds(16_666), 0);
    assert!(!ppi.irq_pending());
    assert_eq!(ppi.tick_microseconds(1), 1);
    assert!(ppi.irq_pending());

    // Masking IRQ13 via BSR set bit 4 (0x09) inhibits and clears pending IRQ.
    ppi.write_port(PORT_CTRL, 0x09);
    assert!(ppi.irq_masked());
    assert!(!ppi.irq_pending());
}

#[test]
fn int33_reset_cursor_visibility_and_position() {
    let mut drv = Int33Driver::new();

    // 0x00: Reset & detect.
    let mut regs = Int33Regs::with_func(0x0000);
    drv.handle_int33(&mut regs);
    assert_eq!(regs.ax, 0xFFFF);
    assert_eq!(regs.bx, 0x0002);
    assert_eq!(drv.position(), (320, 200));
    assert!(!drv.cursor_visible());
    assert_eq!(drv.cursor_counter(), -1);

    // 0x01: Show cursor (counter -1 -> 0, saturates at 0).
    let mut show = Int33Regs::with_func(0x0001);
    drv.handle_int33(&mut show);
    assert!(drv.cursor_visible());
    assert_eq!(drv.cursor_counter(), 0);
    drv.handle_int33(&mut show);
    assert_eq!(drv.cursor_counter(), 0);

    // 0x02: Hide cursor twice -> requires two 0x01 calls to become visible again.
    let mut hide = Int33Regs::with_func(0x0002);
    drv.handle_int33(&mut hide);
    drv.handle_int33(&mut hide);
    assert!(!drv.cursor_visible());
    assert_eq!(drv.cursor_counter(), -2);
    drv.handle_int33(&mut show);
    assert!(!drv.cursor_visible());
    drv.handle_int33(&mut show);
    assert!(drv.cursor_visible());

    // 0x04: Set position (with clamping to 0..=639, 0..=399).
    let mut set_pos = Int33Regs::new(0x0004, 0, 1000, (-20i16) as u16);
    drv.handle_int33(&mut set_pos);
    let mut get_pos = Int33Regs::with_func(0x0003);
    drv.handle_int33(&mut get_pos);
    assert_eq!(get_pos.cx, 639);
    assert_eq!(get_pos.dx, 0);
    assert_eq!(get_pos.bx, 0);
}

#[test]
fn int33_range_clamping_mickeys_and_ratio() {
    let mut drv = Int33Driver::new();

    // 0x07 / 0x08: Set X range 100..=200 (passed swapped) and Y range 50..=150.
    let mut rx = Int33Regs::new(0x0007, 0, 200, 100);
    drv.handle_int33(&mut rx);
    let mut ry = Int33Regs::new(0x0008, 0, 50, 150);
    drv.handle_int33(&mut ry);
    assert_eq!(drv.range_x(), (100, 200));
    assert_eq!(drv.range_y(), (50, 150));
    // Previous position (320, 200) must have been clamped immediately to (200, 150).
    assert_eq!(drv.position(), (200, 150));

    // 0x0F: Set 1:1 ratio on both axes (8 mickeys per 8 pixels).
    let mut ratio = Int33Regs::new(0x000F, 0, 8, 8);
    drv.handle_int33(&mut ratio);
    assert_eq!(drv.mickey_ratio(), (8, 8));

    // Zero values in 0x0F are ignored to prevent division by zero.
    let mut zero_ratio = Int33Regs::new(0x000F, 0, 0, 0);
    drv.handle_int33(&mut zero_ratio);
    assert_eq!(drv.mickey_ratio(), (8, 8));

    // Feed motion: (-30, -20) moves from (200, 150) to (170, 130).
    drv.add_mickeys(-30, -20);
    assert_eq!(drv.position(), (170, 130));

    // 0x0B: Read mickeys returns (-30, -20) and resets counters.
    let mut mickeys = Int33Regs::with_func(0x000B);
    drv.handle_int33(&mut mickeys);
    assert_eq!(mickeys.cx as i16, -30);
    assert_eq!(mickeys.dx as i16, -20);

    let mut mickeys2 = Int33Regs::with_func(0x000B);
    drv.handle_int33(&mut mickeys2);
    assert_eq!((mickeys2.cx, mickeys2.dx), (0, 0));
}

#[test]
fn int33_button_press_release_counters_and_sensitivity() {
    let mut drv = Int33Driver::new();

    // Move to (120, 80) and press left button.
    let mut pos = Int33Regs::new(0x0004, 0, 120, 80);
    drv.handle_int33(&mut pos);
    drv.set_buttons(true, false);

    // Move to (140, 90) and release left button, then press right button twice.
    let mut pos2 = Int33Regs::new(0x0004, 0, 140, 90);
    drv.handle_int33(&mut pos2);
    drv.set_buttons(false, true);
    drv.set_buttons(false, false);
    drv.set_buttons(false, true);

    // 0x05: Query left button presses (btn 0).
    let mut lp = Int33Regs::new(0x0005, 0, 0, 0);
    drv.handle_int33(&mut lp);
    assert_eq!(lp.ax, BUTTON_RIGHT);
    assert_eq!(lp.bx, 1);
    assert_eq!((lp.cx, lp.dx), (120, 80));

    // Second query clears count to 0.
    let mut lp2 = Int33Regs::new(0x0005, 0, 0, 0);
    drv.handle_int33(&mut lp2);
    assert_eq!(lp2.bx, 0);

    // 0x06: Query left button releases (btn 0).
    let mut lr = Int33Regs::new(0x0006, 0, 0, 0);
    drv.handle_int33(&mut lr);
    assert_eq!(lr.ax, BUTTON_RIGHT);
    assert_eq!(lr.bx, 1);
    assert_eq!((lr.cx, lr.dx), (140, 90));

    // 0x05: Query right button presses (btn 1) -> 2 presses.
    let mut rp = Int33Regs::new(0x0005, 1, 0, 0);
    drv.handle_int33(&mut rp);
    assert_eq!(rp.bx, 2);

    // Middle button press via set_button(2, true).
    drv.set_button(2, true);
    assert_eq!(drv.buttons(), BUTTON_RIGHT | BUTTON_MIDDLE);
    drv.set_button(0, true);
    assert_eq!(drv.buttons(), BUTTON_LEFT | BUTTON_RIGHT | BUTTON_MIDDLE);

    // 0x1A / 0x1B: Set and get sensitivity (clamped to 1..=100, threshold 0..=100).
    let mut set_sens = Int33Regs::new(0x001A, 0, 150, 200);
    drv.handle_int33(&mut set_sens);
    let mut get_sens = Int33Regs::with_func(0x001B);
    drv.handle_int33(&mut get_sens);
    assert_eq!((get_sens.bx, get_sens.cx, get_sens.dx), (1, 100, 100));

    // 0x21: Software reset restores defaults.
    let mut sw_reset = Int33Regs::with_func(0x0021);
    drv.handle_int33(&mut sw_reset);
    assert_eq!(sw_reset.ax, 0xFFFF);
    assert_eq!(sw_reset.bx, 0x0002);
    assert_eq!(drv.sensitivity(), (50, 50, 64));
}

#[test]
fn end_to_end_ppi_to_int33_polling() {
    let mut ppi = BusMousePpi::new();
    let mut drv = Int33Driver::new();

    ppi.write_port(PORT_CTRL, 0x93);
    ppi.add_motion(24, -16);
    ppi.set_buttons(true, true);

    drv.poll_from_ppi(&mut ppi);

    let mut regs = Int33Regs::with_func(0x0003);
    drv.handle_int33(&mut regs);
    assert_eq!(regs.bx, BUTTON_LEFT | BUTTON_RIGHT);
    assert_eq!(regs.cx, 344); // 320 + 24
    assert_eq!(regs.dx, 192); // 200 - 8 (default 16 mickeys / 8 px vertically)

    // Polling again with no new motion leaves coordinates unchanged.
    drv.poll_from_ppi(&mut ppi);
    assert_eq!(drv.position(), (344, 192));

    // Resetting PPI clears all state cleanly.
    ppi.reset();
    assert_eq!(ppi.buttons(), (false, false));
    assert_eq!(ppi.latched_delta(), (0, 0));
    assert!(ppi.irq_masked());
}
