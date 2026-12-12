// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The console's wire: a raw byte stream (a tty in raw mode or a TCP
//! socket), its lines and answers, and `ERR busy`'s retry. The unit's
//! answers are untrusted bytes: they become an `Answer` here.

use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

/// Silence after the first byte, and before it for most requests.
pub const SILENCE: Duration = Duration::from_secs(2);
/// `card` measures before it answers: ~5 s, ~15 s writing its test file.
pub const CARD_WAIT: Duration = Duration::from_secs(60);
/// A cold card acquire, then one listing under the card's 10 s cap.
pub const LS_WAIT: Duration = Duration::from_secs(15);
/// A cold acquire, then the mark's one write; the unit restarts after OK.
pub const SWEEP_WAIT: Duration = Duration::from_secs(15);
const DRAIN_QUIET: Duration = Duration::from_millis(50);
const BUSY_TRIES: u32 = 5;
/// The first wait after `ERR busy`, doubling after each.
pub const BUSY_WAIT: Duration = Duration::from_millis(200);
const READ_MAX: usize = 65536;

/// Why a request got no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    /// The silence ran out with no byte from the unit.
    NoAnswer,
    /// The port closed under us: the unit reset or was unplugged.
    Vanished,
}

impl std::fmt::Display for Lost {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::NoAnswer => "no answer",
            Self::Vanished => "went away",
        })
    }
}

/// A byte stream to the unit.
pub trait Port {
    /// Some bytes, or none after `wait` of silence. Err(Vanished) once
    /// the stream is gone.
    fn read(&mut self, wait: Duration) -> Result<Vec<u8>, Lost>;
    fn write(&mut self, data: &[u8]) -> Result<(), Lost>;
}

/// Where the console is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Tcp { host: String, port: u16 },
    Tty(std::path::PathBuf),
}

impl std::fmt::Display for Target {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tcp { host, port } => write!(out, "{host}:{port}"),
            Self::Tty(path) => write!(out, "{}", path.display()),
        }
    }
}

enum Stream {
    Tcp(TcpStream),
    Tty(File),
}

/// A raw byte stream to the unit: a tty in raw mode or a socket.
pub struct Conn(Stream);

impl Conn {
    /// The stream `target` names, open (a tty set raw: its echo would send
    /// the unit's answers back as requests).
    pub fn open(target: &Target) -> io::Result<Self> {
        match target {
            Target::Tcp { host, port } => {
                let mut last = io::Error::new(io::ErrorKind::NotFound, "no address");
                for addr in (host.as_str(), *port).to_socket_addrs()? {
                    match TcpStream::connect_timeout(&addr, SILENCE) {
                        Ok(stream) => return Ok(Self(Stream::Tcp(stream))),
                        Err(error) => last = error,
                    }
                }
                Err(last)
            }
            Target::Tty(path) => open_raw(path).map(|file| Self(Stream::Tty(file))),
        }
    }

    fn fd(&self) -> RawFd {
        match &self.0 {
            Stream::Tcp(stream) => stream.as_raw_fd(),
            Stream::Tty(file) => file.as_raw_fd(),
        }
    }
}

fn open_raw(path: &Path) -> io::Result<File> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(path)?;
    // Not a terminal: `file` drops, so the fd doesn't leak.
    set_raw(file.as_raw_fd())?;
    Ok(file)
}

fn set_raw(fd: RawFd) -> io::Result<()> {
    let mut term = std::mem::MaybeUninit::<libc::termios>::uninit();
    // SAFETY: `fd` is open and `term` is writable for one termios.
    if unsafe { libc::tcgetattr(fd, term.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: tcgetattr returned 0, so it filled `term`.
    let mut term = unsafe { term.assume_init() };
    // SAFETY: `term` is a valid termios.
    unsafe { libc::cfmakeraw(&raw mut term) };
    // SAFETY: `fd` is open and `term` a valid termios.
    if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &raw const term) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Whether `fd` has bytes (or its end) within `wait`.
fn readable(fd: RawFd, wait: Duration) -> bool {
    let millis = i32::try_from(wait.as_millis()).unwrap_or(i32::MAX);
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        // SAFETY: one valid pollfd, and the count says one.
        let ready = unsafe { libc::poll(&raw mut poll, 1, millis) };
        if ready >= 0 {
            return ready > 0;
        }
        if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            // A fault on the fd: let the read say it went away.
            return true;
        }
    }
}

impl Port for Conn {
    fn read(&mut self, wait: Duration) -> Result<Vec<u8>, Lost> {
        if !readable(self.fd(), wait) {
            return Ok(Vec::new());
        }
        let mut buf = vec![0; READ_MAX];
        let got = match &mut self.0 {
            Stream::Tcp(stream) => stream.read(&mut buf),
            Stream::Tty(file) => file.read(&mut buf),
        };
        match got {
            Ok(0) | Err(_) => Err(Lost::Vanished),
            Ok(len) => {
                buf.truncate(len);
                Ok(buf)
            }
        }
    }

    fn write(&mut self, data: &[u8]) -> Result<(), Lost> {
        let done = match &mut self.0 {
            Stream::Tcp(stream) => stream.write_all(data),
            Stream::Tty(file) => file.write_all(data),
        };
        done.map_err(|_| Lost::Vanished)
    }
}

/// An OS error's words without Rust's ` (os error N)`, as `strerror` says.
pub fn reason(error: &io::Error) -> String {
    let text = error.to_string();
    match text.rfind(" (os error ") {
        Some(at) => text[..at].to_owned(),
        None => text,
    }
}

/// Lines and exact byte counts over a port, failing after `wait` of
/// silence before the first byte and `SILENCE` after.
pub struct Reader<'port> {
    port: &'port mut dyn Port,
    buf: Vec<u8>,
    /// The silence the next read may take; callers set it again before a
    /// slow step.
    pub wait: Duration,
}

impl<'port> Reader<'port> {
    pub fn new(port: &'port mut dyn Port, first: Duration) -> Self {
        Self {
            port,
            buf: Vec::new(),
            wait: first,
        }
    }

    /// The port, to write through between reads.
    pub fn port(&mut self) -> &mut dyn Port {
        &mut *self.port
    }

    fn more(&mut self) -> Result<(), Lost> {
        let data = self.port.read(self.wait)?;
        if data.is_empty() {
            return Err(Lost::NoAnswer);
        }
        self.buf.extend_from_slice(&data);
        self.wait = SILENCE;
        Ok(())
    }

    /// The next line, its `\r\n` or `\n` off.
    pub fn line(&mut self) -> Result<Vec<u8>, Lost> {
        loop {
            if let Some(end) = self.buf.iter().position(|&byte| byte == b'\n') {
                let mut line: Vec<u8> = self.buf.drain(..=end).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(line);
            }
            self.more()?;
        }
    }
}

/// Drop a stalled earlier answer's tail: read until 50 ms of quiet.
fn drain(port: &mut dyn Port) -> Result<(), Lost> {
    let deadline = Instant::now() + SILENCE;
    while !port.read(DRAIN_QUIET)?.is_empty() && Instant::now() < deadline {}
    Ok(())
}

/// Drain a stalled tail, then send one request line.
pub fn send(port: &mut dyn Port, line: &str) -> Result<(), Lost> {
    drain(port)?;
    port.write(format!("{line}\n").as_bytes())
}

/// The unit's answer to a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// `OK` and the body before it (an `OK <words>` line ends the body too,
    /// and stays in it: the line is the news).
    Ok(Vec<u8>),
    /// An ERR line, and what the answer sent ahead of it (what a `card`
    /// measured before it stopped).
    Err { line: Vec<u8>, before: Vec<u8> },
}

/// An answer that may be `ERR busy` (the unit's card work pending).
pub trait MaybeBusy {
    fn is_busy(&self) -> bool;
}

impl MaybeBusy for Answer {
    fn is_busy(&self) -> bool {
        matches!(self, Self::Err { line, .. } if line == b"ERR busy")
    }
}

pub fn is_ok_line(line: &[u8]) -> bool {
    line == b"OK" || line.starts_with(b"OK ")
}

pub fn is_err_line(line: &[u8]) -> bool {
    line == b"ERR" || line.starts_with(b"ERR ")
}

/// A listing's `<name> <size>` row: a file may be named OK or ERR.
fn is_row(line: &[u8]) -> bool {
    let mut words = line.splitn(2, |&byte| byte == b' ');
    let (Some(name), Some(size)) = (words.next(), words.next()) else {
        return false;
    };
    !name.is_empty()
        && !name.iter().any(u8::is_ascii_whitespace)
        && !size.is_empty()
        && size.iter().all(u8::is_ascii_digit)
}

/// Whether an answer's rows are `<name> <size>`, never its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rows {
    Listing,
    Plain,
}

/// The answer, its first byte waited for up to `first`.
pub fn answer(port: &mut dyn Port, first: Duration, rows: Rows) -> Result<Answer, Lost> {
    let mut reader = Reader::new(port, first);
    let mut body = Vec::new();
    loop {
        let line = reader.line()?;
        if rows == Rows::Listing && is_row(&line) {
            body.extend_from_slice(&line);
            body.push(b'\n');
            continue;
        }
        if line == b"OK" {
            return Ok(Answer::Ok(body));
        }
        if line.starts_with(b"OK ") {
            body.extend_from_slice(&line);
            body.push(b'\n');
            return Ok(Answer::Ok(body));
        }
        if is_err_line(&line) {
            return Ok(Answer::Err { line, before: body });
        }
        body.extend_from_slice(&line);
        body.push(b'\n');
    }
}

/// `ask` until it isn't `ERR busy`: five tries at most, waiting
/// `BUSY_WAIT` and doubling between them. The last answer.
pub fn retry_busy<T: MaybeBusy, E>(mut ask: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    let mut wait = BUSY_WAIT;
    for _ in 1..BUSY_TRIES {
        let got = ask()?;
        if !got.is_busy() {
            return Ok(got);
        }
        std::thread::sleep(wait);
        wait *= 2;
    }
    ask()
}

/// How long a request's first byte may take, by its first word.
pub fn first_wait(line: &str) -> Duration {
    match line
        .split_whitespace()
        .next()
        .map(str::to_lowercase)
        .as_deref()
    {
        Some("card") => CARD_WAIT,
        Some("ls" | "rm" | "get") => LS_WAIT,
        Some("sweep") => SWEEP_WAIT,
        _ => SILENCE,
    }
}

/// `send`, then `answer`, again while the unit says `ERR busy`.
pub fn request(port: &mut dyn Port, line: &str) -> Result<Answer, Lost> {
    let rows = if line
        .split_whitespace()
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("ls"))
    {
        Rows::Listing
    } else {
        Rows::Plain
    };
    retry_busy(|| {
        send(port, line)?;
        answer(port, first_wait(line), rows)
    })
}
