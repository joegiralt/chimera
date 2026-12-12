// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding the unit: the environment's target, the kernel's USB devices
//! and ttys in sysfs (Linux), and the port the console is on.

use super::link::{self, Answer, Conn, Port, Target};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The desktop simulator's console (developers).
const SIM_HOST: &str = "127.0.0.1";
const SIM_PORT: u16 = 7341;
/// The udev rule's symlink.
pub const UDEV_LINK: &str = "/dev/chimera";
const UDEV_HINT: &str = "echo 'SUBSYSTEM==\"tty\", ATTRS{idVendor}==\"0483\", ATTRS{idProduct}==\"5740\", ENV{ID_MM_DEVICE_IGNORE}=\"1\", TAG+=\"uaccess\", SYMLINK+=\"chimera\"' | sudo tee /etc/udev/rules.d/70-chimera.rules && sudo udevadm control --reload && sudo udevadm trigger";
pub const ACCESS_HINT: &str = "add yourself to the dialout group (sudo usermod -aG dialout $USER, then log out and in), or on Linux run: ";

/// A one-line reason the command stopped, for stderr (exit 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure(pub String);

/// The access hint, its first letter as a sentence's.
pub fn access_hint(capital: bool) -> String {
    let hint = format!("{ACCESS_HINT}{UDEV_HINT}");
    if capital {
        let mut chars = hint.chars();
        chars.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(chars).collect()
        })
    } else {
        hint
    }
}

/// The environment the tool was run in, a snapshot.
#[derive(Clone, Debug, Default)]
pub struct Env(BTreeMap<String, String>);

impl Env {
    pub fn from_os() -> Self {
        Self(std::env::vars().collect())
    }

    #[cfg(test)]
    pub fn with(mut self, key: &str, value: &str) -> Self {
        self.0.insert(key.to_owned(), value.to_owned());
        self
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    /// `key` in seconds, `default` when unset.
    pub fn seconds(&self, key: &str, default: f64) -> Result<Duration, Failure> {
        self.get(key).map_or(Ok(default), str::parse).map_or_else(
            |_| Err(Failure(format!("{key} takes seconds"))),
            |secs: f64| {
                Duration::try_from_secs_f64(secs)
                    .map_err(|_| Failure(format!("{key} takes seconds")))
            },
        )
    }

    fn sysfs(&self) -> PathBuf {
        PathBuf::from(self.get("CHIMERA_SYSFS").unwrap_or("/sys"))
    }

    pub fn has_sysfs(&self) -> bool {
        self.sysfs().join("bus/usb/devices").is_dir()
    }
}

/// A USB device's vendor and product id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UsbId {
    vendor: u16,
    product: u16,
}

impl UsbId {
    pub const fn new(vendor: u16, product: u16) -> Self {
        Self { vendor, product }
    }

    #[cfg(test)]
    pub const fn parts(self) -> (u16, u16) {
        (self.vendor, self.product)
    }
}

/// Chimera and the stock PreenFM3 share this USB id.
pub const CONSOLE_ID: UsbId = UsbId::new(0x0483, 0x5740);
/// ST's system memory loader.
pub const ROM_DFU_ID: UsbId = UsbId::new(0x0483, 0xDF11);

fn read_hex(path: &Path) -> Option<u16> {
    u16::from_str_radix(std::fs::read_to_string(path).ok()?.trim(), 16).ok()
}

fn read_id(device: &Path) -> Option<UsbId> {
    Some(UsbId::new(
        read_hex(&device.join("idVendor"))?,
        read_hex(&device.join("idProduct"))?,
    ))
}

/// The ids of every USB device the kernel lists. Linux's sysfs only: the
/// players' tool finds the unit elsewhere.
pub fn usb_devices(env: &Env) -> Result<BTreeSet<UsbId>, Failure> {
    if !env.has_sysfs() {
        return Err(Failure(
            "no /sys here: chimera-tools usb finds the unit through Linux's sysfs (CHIMERA_SYSFS)"
                .to_owned(),
        ));
    }
    let entries = std::fs::read_dir(env.sysfs().join("bus/usb/devices"))
        .map_err(|error| Failure(format!("sysfs: {}", link::reason(&error))))?;
    // Interfaces and hubs without ids, or a device leaving mid-read: skipped.
    Ok(entries
        .filter_map(|entry| read_id(&entry.ok()?.path()))
        .collect())
}

/// A tty whose USB device has the console's id, its USB serial and
/// product string (None when the device has none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitPort {
    pub path: PathBuf,
    pub serial: Option<String>,
    pub product: Option<String>,
}

fn read_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_owned())
}

/// The console's ports now, by USB id from sysfs's ttys; never a guessed
/// path. None without sysfs.
pub fn unit_ports(env: &Env) -> Vec<UnitPort> {
    let Ok(entries) = std::fs::read_dir(env.sysfs().join("class/tty")) else {
        return Vec::new();
    };
    let mut ttys: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect();
    ttys.sort();
    ttys.iter()
        .filter_map(|tty| {
            // The interface's parent: the USB device. A virtual console has none.
            let usb = std::fs::canonicalize(tty.join("device"))
                .ok()?
                .parent()?
                .to_path_buf();
            let name = tty.file_name()?;
            (read_id(&usb)? == CONSOLE_ID).then(|| UnitPort {
                path: Path::new("/dev").join(name),
                serial: read_text(&usb.join("serial")),
                product: read_text(&usb.join("product")),
            })
        })
        .collect()
}

/// The port `CHIMERA_USB` names: `sim`, `tcp:HOST:PORT` or a device path;
/// unset, the console's tty as `default_port` finds it.
pub fn target(
    env: &Env,
    udev_link: &Path,
    is_chimera: &dyn Fn(&Target) -> bool,
) -> Result<Target, Failure> {
    match env.get("CHIMERA_USB") {
        None if env.has_sysfs() => default_port(env, udev_link, is_chimera),
        None => Ok(Target::Tty(mac_port())),
        Some("sim") => Ok(Target::Tcp {
            host: SIM_HOST.to_owned(),
            port: SIM_PORT,
        }),
        Some(named) => match named.strip_prefix("tcp:") {
            Some(address) => {
                let bad = || Failure(format!("CHIMERA_USB={named}: tcp:HOST:PORT"));
                let (host, port) = address.rsplit_once(':').ok_or_else(bad)?;
                Ok(Target::Tcp {
                    host: host.to_owned(),
                    port: port.parse().map_err(|_| bad())?,
                })
            }
            None => Ok(Target::Tty(PathBuf::from(named))),
        },
    }
}

/// No sysfs (macOS): the first /dev/cu.usbmodem*, else /dev/ttyACM0.
fn mac_port() -> PathBuf {
    let mut found: Vec<PathBuf> = std::fs::read_dir("/dev")
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            path.file_name()?
                .to_str()?
                .starts_with("cu.usbmodem")
                .then_some(path)
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("/dev/ttyACM0"))
}

fn several(ports: &[&UnitPort]) -> Failure {
    let paths: Vec<String> = ports
        .iter()
        .map(|port| port.path.display().to_string())
        .collect();
    Failure(format!(
        "several units on USB ({}): set CHIMERA_USB=<port> to pick one",
        paths.join(", ")
    ))
}

/// Linux, no CHIMERA_USB: the udev link; else the tty whose USB id is the
/// console's, one named Chimera before others with that id (a stock
/// PreenFM3 shares it), never a guessed /dev/ttyACM0. One found only by
/// its id must answer `status` as Chimera first.
fn default_port(
    env: &Env,
    udev_link: &Path,
    is_chimera: &dyn Fn(&Target) -> bool,
) -> Result<Target, Failure> {
    if udev_link.exists() {
        return Ok(Target::Tty(udev_link.to_path_buf()));
    }
    let ports = unit_ports(env);
    let named: Vec<&UnitPort> = ports
        .iter()
        .filter(|port| {
            port.product
                .as_deref()
                .is_some_and(|product| product.to_lowercase().contains("chimera"))
        })
        .collect();
    let pool: Vec<&UnitPort> = if named.is_empty() {
        ports.iter().collect()
    } else {
        named.clone()
    };
    match pool.as_slice() {
        [] => Ok(Target::Tty(udev_link.to_path_buf())),
        [one] => {
            let found = Target::Tty(one.path.clone());
            if named.is_empty() && !is_chimera(&found) {
                return Err(Failure(format!(
                    "{found} has the console's USB id but doesn't answer as Chimera: set CHIMERA_USB=<port>"
                )));
            }
            Ok(found)
        }
        many => Err(several(many)),
    }
}

/// `target` answers `status` with Chimera's `firmware` line.
pub fn is_chimera(target: &Target) -> bool {
    let Ok(mut conn) = Conn::open(target) else {
        return false;
    };
    matches!(link::request(&mut conn, "status"), Ok(Answer::Ok(body))
        if body.split(|&byte| byte == b'\n').any(|line| line.starts_with(b"firmware ")))
}

/// A connection, or the one-line reason there is none.
pub fn open_conn(target: &Target) -> Result<Conn, Failure> {
    Conn::open(target).map_err(|error| {
        if error.kind() == std::io::ErrorKind::PermissionDenied {
            Failure(format!("no access to {target}. {}", access_hint(true)))
        } else {
            Failure(format!(
                "no console at {target}: {}. Is the unit on, running Chimera, and connected by USB? CHIMERA_USB=<port> picks another port.",
                link::reason(&error)
            ))
        }
    })
}

/// The serial of the unit `target` talks to now, so a wait after a
/// restart knows it among others; None for a tcp target or when it can't
/// tell.
pub fn unit_serial(target: &Target, env: &Env) -> Option<String> {
    let Target::Tty(path) = target else {
        return None;
    };
    let mut ports = unit_ports(env);
    if env.get("CHIMERA_USB").is_some() {
        ports.retain(|port| same_file(&port.path, path));
    }
    match ports.as_slice() {
        [one] => one.serial.clone(),
        _ => None,
    }
}

/// The two paths resolve to one file (or are equal where neither resolves).
pub fn same_file(left: &Path, right: &Path) -> bool {
    let resolve = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    resolve(left) == resolve(right)
}

/// What the waits need of the world: the bus, the ports, a clock. Tests
/// fake it.
pub trait Bus {
    fn devices(&self) -> Result<BTreeSet<UsbId>, Failure>;
    fn ports(&self) -> Vec<UnitPort>;
    fn open(&self, target: &Target) -> std::io::Result<Box<dyn Port>>;
    /// Time since the bus was made.
    fn now(&self) -> Duration;
    fn sleep(&self, wait: Duration);
}

/// The real bus: sysfs, the ports themselves, the wall clock.
pub struct SystemBus<'env> {
    env: &'env Env,
    start: Instant,
}

impl<'env> SystemBus<'env> {
    pub fn new(env: &'env Env) -> Self {
        Self {
            env,
            start: Instant::now(),
        }
    }
}

impl Bus for SystemBus<'_> {
    fn devices(&self) -> Result<BTreeSet<UsbId>, Failure> {
        usb_devices(self.env)
    }

    fn ports(&self) -> Vec<UnitPort> {
        unit_ports(self.env)
    }

    fn open(&self, target: &Target) -> std::io::Result<Box<dyn Port>> {
        Conn::open(target).map(|conn| Box::new(conn) as Box<dyn Port>)
    }

    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn sleep(&self, wait: Duration) {
        std::thread::sleep(wait);
    }
}
