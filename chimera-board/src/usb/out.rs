// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::console::{AnswerClock, Console, Out, Refusal, Request, Stalled};
use chimera_hal::Ms;
use usb_device::UsbError;

use super::{READ_BUDGET, Serial, UsbCore, UsbOut};

/// The port's bytes into `line`, up to `READ_BUDGET` (a flood without a
/// newline can't hold the UI): `Some` once one ends a request.
pub(super) fn read(serial: &mut Serial, line: &mut Console) -> Option<Result<Request, Refusal>> {
    let mut byte = [0u8; 1];
    for _ in 0..READ_BUDGET {
        if !matches!(serial.read(&mut byte), Ok(1)) {
            return None;
        }
        if let Some(req) = line.push(byte[0]) {
            return Some(req);
        }
    }
    None
}

impl UsbOut<'_> {
    /// One poll, unless the answer is out of time.
    fn pump(&mut self) -> Result<(), Stalled> {
        if self.clock.expired(crate::controls::now_ms()) {
            return Err(Stalled);
        }
        self.link.with(UsbCore::poll_all);
        Ok(())
    }

    /// The port's buffer out to the host, after the whole answer.
    pub(super) fn flush(&mut self) -> Result<(), Stalled> {
        loop {
            match self.link.with(|c| c.serial.flush()) {
                Ok(()) => return Ok(()),
                Err(UsbError::WouldBlock) => self.pump()?,
                Err(_) => return Err(Stalled),
            }
        }
    }
}

impl Out for UsbOut<'_> {
    fn put(&mut self, mut bytes: &[u8]) -> Result<(), Stalled> {
        while !bytes.is_empty() {
            match self.link.with(|c| c.serial.write(bytes)) {
                Ok(n) if n > 0 => {
                    bytes = bytes.get(n..).unwrap_or(&[]);
                    self.clock.progress(crate::controls::now_ms());
                }
                Ok(_) | Err(UsbError::WouldBlock) => self.pump()?,
                // Unconfigured or gone: nothing will take the rest.
                Err(_) => return Err(Stalled),
            }
        }
        Ok(())
    }

    fn fresh(&mut self) {
        self.clock = AnswerClock::start(crate::controls::now_ms());
    }

    /// Polls until a byte comes or `wait_ms` pass: `put`'s data, read in
    /// the UI loop while audio and MIDI run above it, a poll and a packet
    /// a hold, so a parked RX head waits one hold a packet, not one a byte.
    fn recv(&mut self, wait_ms: u32) -> Option<u8> {
        let start = crate::controls::now_ms();
        // `put`'s host sets its pace; each caller has its own deadline.
        crate::watchdog::ui_alive_now(self.thread);
        loop {
            if let Some(b) = self.rx.pop() {
                return Some(b);
            }
            let rx = &mut self.rx;
            if self.link.with(|c| {
                c.poll_all();
                rx.fill(|buf| c.serial.read(buf).ok())
            }) {
                continue;
            }
            if crate::controls::now_ms().since(start) >= wait_ms {
                return None;
            }
        }
    }

    fn now(&self) -> Ms {
        crate::controls::now_ms()
    }
}
