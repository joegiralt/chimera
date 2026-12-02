// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(not(feature = "sd-probe"))]
use super::SynthParts;
use super::display::Stm32Display;
use super::{Board, STRAP_SETTLE_US, fp_flush_to_zero};
#[cfg(feature = "usb-console")]
use crate::usb;
#[cfg(not(feature = "sd-probe"))]
use crate::{bank2, probe, shared};
use crate::{cache, clocks, dfu, display, sd};
use chimera_core::board::{BoardId, Port};
use chimera_core::ui::theme_settings::{ThemeSettings, duty, palette};
use stm32h7xx_hal::gpio::Speed;
use stm32h7xx_hal::{pac, prelude::*, spi};

pub fn boot(mut cp: cortex_m::Peripherals, dp: pac::Peripherals, checked: dfu::Checked) -> Board {
    // SAFETY: the first thing `boot` does: no interrupt is enabled yet.
    #[cfg(not(feature = "sd-probe"))]
    unsafe {
        probe::paint_stack()
    };
    fp_flush_to_zero(&mut cp.FPU);
    // The probe never enters DFU: the check ran, nothing writes the marker.
    #[cfg(feature = "sd-probe")]
    let _ = checked.seen();

    // `dfu::after_reset` read RCC_RSR and cleared it for the next reset.
    #[cfg(all(not(feature = "sd-probe"), feature = "usb-console"))]
    let seen = checked.seen();
    #[cfg(not(feature = "sd-probe"))]
    let reset_cause = checked.cause();

    cache::enable_d2_sram();
    let rev = clocks::read_rev(&dp.DBGMCU);
    let (ccdr, clk) = clocks::freeze(dp.PWR, dp.RCC, &dp.SYSCFG, rev);
    #[cfg(feature = "usb-console")]
    let ccdr = usb::route_kernel_clock(ccdr);
    cache::init(&mut cp.MPU, &mut cp.SCB, &mut cp.CPUID);
    // ITCM's state word-zeroed before anything builds into it (ADR 0286),
    // at full clock. The probe has none.
    // SAFETY: once: `main` takes the core's and the chip's peripherals
    // (`take().unwrap()`, a second take panics) and hands them to this one
    // call of `boot`, which consumes them. Here no interrupt is enabled yet
    // and nothing is in ITCM.
    #[cfg(not(feature = "sd-probe"))]
    let itcm = unsafe { shared::zero_itcm() };
    // SAFETY: once, before audio and the rings' owner exist, so the eight
    // words (8 KiB apart, so in different lines) are nothing else's yet.
    #[cfg(not(feature = "sd-probe"))]
    chimera_core::console::SRAM4
        .store(unsafe { cache::sram4_self_test(&mut cp.SCB, &shared::sram4_words()) });
    #[cfg(not(feature = "sd-probe"))]
    shared::zero_rings(itcm);
    // SAFETY: `main`'s thread, which `synth` and its UI loop never leave.
    let thread = unsafe { crate::ui_thread::UiThread::claim() };
    // Bank 2 judged before anything could call into it (ADR 0137), a
    // fault's mark first; the cycle counter bounds its erase.
    #[cfg(not(feature = "sd-probe"))]
    let _ = clocks::enable_cycle_counter(&mut cp.DCB, &mut cp.DWT);
    #[cfg(not(feature = "sd-probe"))]
    let bank2 = bank2::boot_judge(&dp.RTC, clk.cpu_hz, thread);
    #[cfg(not(feature = "sd-probe"))]
    shared::build_waves();

    let gpioa = dp.GPIOA.split(ccdr.peripheral.GPIOA);
    let gpiod = dp.GPIOD.split(ccdr.peripheral.GPIOD);
    let gpioe = dp.GPIOE.split(ccdr.peripheral.GPIOE);
    let gpiob = dp.GPIOB.split(ccdr.peripheral.GPIOB);
    #[cfg(feature = "midi-din")]
    let _midi_rx = gpiob.pb7.into_alternate::<7>();
    // Open drain: DIN OUT's loop runs from +5 V (220 R to pin 4, PB6 by
    // 220 R to pin 5), so a 3.3 V high still lit the receiver's opto.
    // PB6 is 5 V tolerant; released, the loop floats to 5 V.
    #[cfg(all(feature = "midi-din", feature = "midi-map"))]
    let _midi_tx = gpiob.pb6.into_alternate_open_drain::<7>();
    // The board's strap before its HC165 pins (ADR 0140): PD0..PD3 pulled
    // up, left to settle, read once. They stay pulled-up inputs.
    let straps = (
        gpiod.pd0.into_pull_up_input(),
        gpiod.pd1.into_pull_up_input(),
        gpiod.pd2.into_pull_up_input(),
        gpiod.pd3.into_pull_up_input(),
    );
    clocks::delay_us(clk.cpu_hz, STRAP_SETTLE_US);
    let board_id = BoardId::from_pins([
        straps.0.is_high(),
        straps.1.is_high(),
        straps.2.is_high(),
        straps.3.is_high(),
    ]);
    // The pins `board_id.hc165()` names; the LQFP100 has no port F.
    match board_id.hc165().port {
        Port::A => {
            let _hc_data = gpioa.pa0.into_floating_input();
            let _hc_load = gpioa.pa1.into_push_pull_output();
            let _hc_clk = gpioa.pa2.into_push_pull_output();
        }
        Port::F => {
            let gpiof = dp.GPIOF.split(ccdr.peripheral.GPIOF);
            let _hc_data = gpiof.pf2.into_floating_input();
            let _hc_load = gpiof.pf1.into_push_pull_output();
            let _hc_clk = gpiof.pf0.into_push_pull_output();
        }
    }

    // The front-panel LED between D and E: low from boot, never floating.
    // A plain GPIO; TIM3_CH4 is its pin for a later fade (private #307). Without
    // ORBIT it just stays low.
    let mut beat_led = gpiob.pb1.into_push_pull_output();
    beat_led.set_low();
    let mut led = gpioe.pe1.into_push_pull_output();
    // TIM1 CH2 PWM, above hearing so the backlight driver cannot whine.
    // Full brightness lifts a TN panel's blacks; SETTINGS › THEME's BRIGHT
    // sets the duty: the default until SYSTEM is read.
    let mut backlight = dp.TIM1.pwm(
        gpioe.pe11.into_alternate::<1>(),
        20.kHz(),
        ccdr.peripheral.TIM1,
        &ccdr.clocks,
    );
    let theme = ThemeSettings::DEFAULT;
    backlight.set_duty(duty(theme.bright, backlight.get_max_duty()));
    backlight.enable();

    let mut sai_mclk = gpioe.pe2.into_alternate::<6>();
    let mut sai_fs = gpioe.pe4.into_alternate::<6>();
    let mut sai_sck = gpioe.pe5.into_alternate::<6>();
    let mut sai_sd_a1 = gpioe.pe6.into_alternate::<6>();
    // MCLK is 12.288 MHz, the edge of the low-speed GPIO range.
    sai_mclk.set_speed(Speed::Medium);
    sai_fs.set_speed(Speed::Medium);
    sai_sck.set_speed(Speed::Medium);
    sai_sd_a1.set_speed(Speed::Medium);
    let mut sai_sd_b1 = gpioe.pe3.into_alternate::<6>();
    let mut sai_sd_a2 = gpiod.pd11.into_alternate::<10>();
    sai_sd_b1.set_speed(Speed::Medium);
    sai_sd_a2.set_speed(Speed::Medium);
    led.set_high();

    let mut sck = gpioa.pa5.into_alternate::<5>();
    let mut mosi = gpioa.pa7.into_alternate::<5>();
    // The panel's SDO, read back by the health check (ADR 0326), as stock wires it.
    let miso = gpioa.pa6.into_alternate::<5>();
    sck.set_speed(Speed::High);
    mosi.set_speed(Speed::High);
    let dc = gpiod.pd8.into_push_pull_output();
    let reset = gpiod.pd9.into_push_pull_output();
    let cs = gpiod.pd10.into_push_pull_output();

    let spi = dp.SPI1.spi(
        (sck, miso, mosi),
        // Transmit-only: `display::put` streams without draining RX; the
        // health check's read turns full duplex for its two bytes (ADR 0326).
        spi::Config::new(spi::MODE_0).communication_mode(spi::CommunicationMode::Transmitter),
        50.MHz(),
        ccdr.peripheral.SPI1,
        &ccdr.clocks,
    );

    let fb = display::take_framebuffer().expect("framebuffer taken once");
    let mut display = Stm32Display::new(spi, dc, reset, cs, fb);
    clocks::delay_us(clk.cpu_hz, 250_000);
    display.init(clk.cpu_hz);
    // The boot theme is no longer the panel's own reset state (PUNCH, not
    // PANEL; ground −2, not 0), so push it explicitly instead of waiting for
    // the first change the main loop notices.
    display.set_gamma(theme.gamma);
    display.set_palette(palette(&theme));
    Board {
        thread,
        cp,
        clk,
        display,
        clocks: ccdr.clocks,
        #[cfg(not(feature = "sd-probe"))]
        synth: SynthParts {
            reset_cause,
            bank2,
            board_id,
            led,
            beat_led,
            backlight,
            theme,
            iwdg: dp.IWDG,
            dbgmcu: dp.DBGMCU,
            marker: dfu::Marker::new(checked, dp.RTC),
            itcm,
            #[cfg(feature = "usb-console")]
            usb: usb::UsbParts {
                dm: gpioa.pa11.into_alternate(),
                dp: gpioa.pa12.into_alternate(),
                global: dp.OTG2_HS_GLOBAL,
                device: dp.OTG2_HS_DEVICE,
                pwrclk: dp.OTG2_HS_PWRCLK,
                rec: ccdr.peripheral.USB2OTG,
                crs: dp.CRS,
                crs_rec: ccdr.peripheral.CRS,
                boot: seen,
                sweep: None,
                board: board_id,
                itcm,
                thread,
            },
        },
        sd: sd::SdParts {
            spi2: dp.SPI2,
            rec: ccdr.peripheral.SPI2,
            sck: gpioa.pa9,
            miso: gpiob.pb14,
            mosi: gpiob.pb15,
            cs: gpioe.pe12,
        },
    }
}
