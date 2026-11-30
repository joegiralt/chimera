// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::boot::{UsbOff, wait_until};
use chimera_core::console::serial_hex;
use cortex_m::peripheral::DWT;
use stm32h7xx_hal::pac;
use stm32h7xx_hal::rcc::rec::{UsbClkSel, UsbClkSelGetter};
use stm32h7xx_hal::rcc::{CoreClocks, ResetEnable};
use stm32h7xx_hal::signature::Uid;
use stm32h7xx_hal::usb_hs::UsbBus;
use usb_device::bus::UsbBusAllocator;
use usbd_serial::SerialPort;

use super::port::MidiSinks;
use super::{Otg2, READY_WAIT_MS, USB33_WAIT_MS, Unconnected, UsbParts};

/// The port's preconditions held, each checked with a bounded wait: only
/// `preflight` makes one, and `init` takes it with the parts.
#[must_use]
pub struct Ready(UsbParts);

/// The port's bring-up, each wait bounded, interrupts on: HSI48RDY (the
/// kernel clock), USB33DEN then USB33RDY (VDD33USB), the OTG clock, then
/// AHBIDL and a core soft reset (CSRST) on the FS PHY. The last two are
/// what `connect`'s enable (synopsys-usb-otg `UsbBus::enable`) spins on
/// with interrupts masked and no timeout. `Err` names the first that
/// never came true and hands the parts back for the next try.
pub fn preflight(parts: UsbParts, cpu_hz: u32) -> Result<Ready, (UsbParts, UsbOff)> {
    match check(&parts, cpu_hz) {
        Ok(()) => Ok(Ready(parts)),
        Err(why) => Err((parts, why)),
    }
}

fn check(parts: &UsbParts, cpu_hz: u32) -> Result<(), UsbOff> {
    let limit = READY_WAIT_MS * (cpu_hz / 1000);
    let wait = |ready: &mut dyn FnMut() -> bool| wait_until(limit, DWT::cycle_count, ready);
    // SAFETY: RCC and PWR are owned by the HAL after `freeze`; this reads
    // HSI48RDY, sets PWR_CR3.USB33DEN (bit 24), the bit the HAL's own
    // `USB2::enable` sets the same way, reads USB33RDY (bit 26, RM0433
    // PWR_CR3; the PAC's `usb33rdy`), and sets AHB1ENR's USB2OTGEN, this
    // port's own clock bit. Both registers are shared, and these
    // read-modify-writes run outside a critical section: sound because no
    // interrupt handler writes RCC or PWR.
    let (rcc, pwr) = unsafe { (&*pac::RCC::ptr(), &*pac::PWR::ptr()) };
    if !wait(&mut || rcc.cr.read().hsi48rdy().is_ready()) {
        return Err(UsbOff::Hsi48);
    }
    // VDD33USB seen before the core reset, as the ROM loader leaves it.
    pwr.cr3.modify(|_, w| w.usb33den().set_bit());
    let usb33 = USB33_WAIT_MS * (cpu_hz / 1000);
    if !wait_until(usb33, DWT::cycle_count, || {
        pwr.cr3.read().usb33rdy().bit_is_set()
    }) {
        return Err(UsbOff::Usb33);
    }
    rcc.ahb1enr.modify(|_, w| w.usb2otgen().set_bit());
    let global = &parts.global;
    // The HAL's order: PHYSEL (the FS PHY's 48 MHz), ≥ 10 PHY clocks, then
    // AHBIDL and CSRST. Back to back, CSRST sticks from cold (private #331 test).
    global.gusbcfg.modify(|_, w| w.physel().set_bit());
    crate::clocks::delay_us(cpu_hz, 10);
    if !wait(&mut || global.grstctl.read().ahbidl().bit_is_set()) {
        return Err(UsbOff::AhbIdle);
    }
    global.grstctl.modify(|_, w| w.csrst().set_bit());
    if !wait(&mut || global.grstctl.read().csrst().bit_is_clear()) {
        return Err(UsbOff::CoreReset);
    }
    Ok(())
}

/// Sets the port up, once: the CRS trimming HSI48 from the host's SOF, the
/// OTG core and the CDC-ACM class. Nothing connects yet (`connect`).
pub fn init(ready: Ready, midi: MidiSinks, clocks: &CoreClocks, cpu_hz: u32) -> Unconnected {
    let Ready(parts) = ready;
    let UsbParts {
        dm,
        dp,
        global,
        device,
        pwrclk,
        rec,
        crs,
        crs_rec,
        boot,
        sweep,
        board,
        itcm,
        thread,
    } = parts;
    crs_rec.enable();
    // SAFETY: SYNCSRC is a 2-bit field and 0b11 is a defined value, USB2
    // OTG FS SOF (RM0433 CRS_CFGR); CEN is still clear, so it may be written.
    crs.cfgr.modify(|_, w| unsafe { w.syncsrc().bits(0b11) });
    crs.cr
        .modify(|_, w| w.autotrimen().set_bit().cen().set_bit());

    // Without its 48 MHz the core never leaves CSRST and `connect` spins
    // there, interrupts off.
    assert_eq!(rec.get_kernel_clk_mux(), UsbClkSel::Hsi48);
    // PA11/PA12 are AF10 already; holding them keeps them so.
    let _pins = (dm, dp);
    let usb = Otg2 {
        _global: global,
        _device: device,
        _pwrclk: pwrclk,
        hclk: clocks.hclk().raw(),
    };
    // EP OUT packets only (EP0's, the console's bulk OUT and MIDI's, 64
    // bytes each); the TX FIFOs live in the core's own RAM.
    let ep_memory = cortex_m::singleton!(: [u32; 256] = [0; 256]).expect("EP memory taken once");
    let bus = UsbBus::new(usb, ep_memory);
    // Here, so the device and the class can both borrow it for 'static.
    let bus: &'static UsbBusAllocator<UsbBus<Otg2>> =
        cortex_m::singleton!(: UsbBusAllocator<UsbBus<Otg2>> = bus).expect("USB bus taken once");

    let serial = SerialPort::new(bus);
    // The chip's 96-bit UID: a stable /dev/serial/by-id name per unit.
    let uid = cortex_m::singleton!(: chimera_core::console::SerialNumber = serial_hex(Uid::read()))
        .expect("serial number taken once");
    // USB MIDI only if bank 2's door is open now: this boot's layout.
    #[cfg(feature = "midi-usb")]
    let midi = crate::usb_midi::Midi::alloc(bus, midi, uid.as_str());
    #[cfg(not(feature = "midi-usb"))]
    let () = midi;
    Unconnected {
        bus,
        serial,
        #[cfg(feature = "midi-usb")]
        midi,
        uid: uid.as_str(),
        cpu_hz,
        boot,
        sweep,
        board,
        itcm,
        thread,
    }
}
