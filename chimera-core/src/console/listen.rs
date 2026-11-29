// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a host's console socket may listen: the simulator's console and
//! the editor's bridge to it. Loopback only: the console writes and
//! removes card files, so it is never on the LAN.

use core::fmt;
use core::net::{AddrParseError, SocketAddr};

/// Why an address can't take a console socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotLoopback {
    /// Not an IP address and port (a host name is not one).
    Unparsed(AddrParseError),
    /// An address other hosts can reach.
    Reachable(SocketAddr),
}

impl fmt::Display for NotLoopback {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unparsed(err) => write!(out, "{err}"),
            Self::Reachable(_) => {
                write!(out, "not loopback; the console writes and removes files")
            }
        }
    }
}

/// `addr` if it is a loopback IP address and port.
pub fn loopback(addr: &str) -> Result<SocketAddr, NotLoopback> {
    let parsed: SocketAddr = addr.parse().map_err(NotLoopback::Unparsed)?;
    if parsed.ip().is_loopback() {
        Ok(parsed)
    } else {
        Err(NotLoopback::Reachable(parsed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_loopback_address_takes_a_console_socket() {
        assert!(loopback("127.0.0.1:7341").is_ok());
        assert!(loopback("127.8.9.10:7341").is_ok());
        assert!(loopback("[::1]:7341").is_ok());
        assert!(matches!(
            loopback("0.0.0.0:7341"),
            Err(NotLoopback::Reachable(_))
        ));
        assert!(matches!(
            loopback("[::]:7341"),
            Err(NotLoopback::Reachable(_))
        ));
        assert!(matches!(
            loopback("203.0.113.5:7341"),
            Err(NotLoopback::Reachable(_))
        ));
        // A name is not an address: it could resolve anywhere.
        assert!(matches!(
            loopback("localhost:7341"),
            Err(NotLoopback::Unparsed(_))
        ));
        assert!(matches!(
            loopback("127.0.0.1"),
            Err(NotLoopback::Unparsed(_))
        ));
    }
}
