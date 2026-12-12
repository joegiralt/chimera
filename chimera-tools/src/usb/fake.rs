// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Test doubles for the console: a unit on 127.0.0.1:<free port> that
//! answers canned lines or speaks `put`, a sysfs under a temp folder, and
//! the tool run in-process with its stdout, stderr and exit. Never a real
//! port.

use super::bus::{CONSOLE_ID, Env, UsbId};
use super::files::PUT_CHUNK;
use super::wire::{base64_decode, crc32};
use super::{Exit, Io, run};
use crate::testdir::TestDir;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// A connection's lines as the unit reads them, and its replies.
pub struct LineConn {
    stream: TcpStream,
    buf: Vec<u8>,
    stop: Arc<AtomicBool>,
}

impl LineConn {
    /// The next line, its `\n` off; None once the client hangs up or the
    /// server stops.
    pub fn line(&mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(end) = self.buf.iter().position(|&byte| byte == b'\n') {
                let mut line: Vec<u8> = self.buf.drain(..=end).collect();
                line.pop();
                return Some(line);
            }
            if self.stop.load(Ordering::Relaxed) {
                return None;
            }
            let mut chunk = [0; 65536];
            match self.stream.read(&mut chunk) {
                Ok(0) => return None,
                Ok(len) => self.buf.extend_from_slice(&chunk[..len]),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => return None,
            }
        }
    }

    pub fn send(&mut self, bytes: &[u8]) {
        drop(self.stream.write_all(bytes));
    }
}

/// A console on a free local port, one connection at a time; `serve`
/// runs for each. Stops when dropped.
pub struct Server {
    pub target: String,
    pub requests: Arc<Mutex<Vec<Vec<u8>>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(
        mut serve: impl FnMut(&mut LineConn, &Mutex<Vec<Vec<u8>>>) + Send + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        listener.set_nonblocking(true).expect("nonblocking");
        let target = format!(
            "tcp:127.0.0.1:{}",
            listener.local_addr().expect("an address").port()
        );
        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let thread = {
            let (stop, requests) = (Arc::clone(&stop), Arc::clone(&requests));
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let Ok((stream, _)) = listener.accept() else {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    };
                    stream.set_nonblocking(false).expect("blocking");
                    stream
                        .set_read_timeout(Some(Duration::from_millis(100)))
                        .expect("a timeout");
                    let mut conn = LineConn {
                        stream,
                        buf: Vec::new(),
                        stop: Arc::clone(&stop),
                    };
                    serve(&mut conn, &requests);
                }
            })
        };
        Self {
            target,
            requests,
            stop,
            thread: Some(thread),
        }
    }

    /// The request lines so far, `\n` off.
    pub fn requests(&self) -> Vec<Vec<u8>> {
        self.requests.lock().expect("the lock").clone()
    }

    pub fn count(&self, prefix: &[u8]) -> usize {
        self.requests()
            .iter()
            .filter(|line| line.starts_with(prefix))
            .count()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            drop(thread.join());
        }
    }
}

/// What the canned unit does with a request.
pub enum Reply {
    Send(Vec<u8>),
    /// Drop the connection, as a unit resetting would.
    HangUp,
    Silent,
}

/// A unit answering each request line by `answer` (silence for none),
/// `preamble` sent as a client connects (a stalled answer's tail).
pub fn canned(
    preamble: &'static [u8],
    mut answer: impl FnMut(&[u8]) -> Reply + Send + 'static,
) -> Server {
    Server::start(move |conn, requests| {
        conn.send(preamble);
        while let Some(line) = conn.line() {
            requests.lock().expect("the lock").push(line.clone());
            match answer(&line) {
                Reply::Send(bytes) => conn.send(&bytes),
                Reply::HangUp => return,
                Reply::Silent => {}
            }
        }
    })
}

/// A unit with a fixed answer per line.
pub fn answers(pairs: &[(&str, &[u8])]) -> Server {
    let pairs: Vec<(Vec<u8>, Vec<u8>)> = pairs
        .iter()
        .map(|(line, answer)| (line.as_bytes().to_vec(), answer.to_vec()))
        .collect();
    canned(b"", move |line| {
        pairs
            .iter()
            .find(|(asked, _)| asked == line)
            .map_or(Reply::Silent, |(_, answer)| Reply::Send(answer.clone()))
    })
}

/// How the `put` unit behaves.
#[derive(Clone, Default)]
pub struct PutScript {
    /// Answered instead of READY.
    pub refuse: Option<Vec<u8>>,
    /// Replaces the answer after the data.
    pub after: Option<Vec<u8>>,
    /// Nothing after READY.
    pub silent: bool,
    /// `ls`'s answer.
    pub listing: Option<Vec<u8>>,
    /// `OK PRESENT` before any data.
    pub present: bool,
    /// The chunk (from 1) answered `ERR put: chunk`.
    pub bad_chunk: Option<usize>,
    /// The first this many puts answer `ERR busy`.
    pub busy: usize,
    /// Other request lines' answers.
    pub answers: Vec<(Vec<u8>, Vec<u8>)>,
}

/// What the `put` unit received: every put's bytes in turn, the chunk ends.
#[derive(Default)]
pub struct Received {
    pub data: Vec<u8>,
    pub ends: Vec<Vec<u8>>,
}

/// A console that speaks `put` as the unit does: `READY`, base64 lines
/// until the size is in, then `OK` if the CRC matches, else
/// `ERR put: CRC mismatch`. A TAPES path takes its data in chunks, each
/// ended by `end <crc32>` and answered `ACK <bytes so far>`.
pub fn put_unit(script: PutScript) -> (Server, Arc<Mutex<Received>>) {
    let received = Arc::new(Mutex::new(Received::default()));
    let got = Arc::clone(&received);
    let mut busy = script.busy;
    let server = Server::start(move |conn, requests| {
        while let Some(line) = conn.line() {
            requests.lock().expect("the lock").push(line.clone());
            let words: Vec<&[u8]> = line.split(|&byte| byte == b' ').collect();
            if words.first() == Some(&&b"ls"[..]) {
                conn.send(script.listing.as_deref().unwrap_or(b"OK\n"));
            }
            if let Some((_, answer)) = script.answers.iter().find(|(asked, _)| *asked == line) {
                conn.send(answer);
            }
            if words.first() != Some(&&b"put"[..]) {
                continue;
            }
            if busy > 0 {
                busy -= 1;
                conn.send(b"ERR busy\n");
                continue;
            }
            if let Some(refusal) = &script.refuse {
                conn.send(refusal);
                continue;
            }
            if script.present {
                conn.send(b"OK PRESENT\n");
                continue;
            }
            let text = |word: &[u8]| String::from_utf8_lossy(word).into_owned();
            let size: usize = text(words[2]).parse().expect("a size");
            let crc = u32::from_str_radix(&text(words[3]), 16).expect("a CRC");
            conn.send(b"READY\n");
            let chunked = text(words[1]).to_uppercase().starts_with("/CHIMERA/TAPES/");
            let chunk = if chunked { PUT_CHUNK } else { size };
            let mut mine = Vec::new();
            let mut bad = false;
            while mine.len() < size && !bad {
                let end = (mine.len() + chunk).min(size);
                let start = mine.len();
                while mine.len() < end {
                    let Some(data) = conn.line() else { return };
                    assert!(
                        data.len() <= 64 && data.len() % 4 == 0,
                        "a data line: {data:?}"
                    );
                    mine.extend(base64_decode(&data).expect("base64"));
                }
                if !chunked {
                    break;
                }
                let Some(ended) = conn.line() else { return };
                let mut got = got.lock().expect("the lock");
                got.ends.push(ended.clone());
                if Some(got.ends.len()) == script.bad_chunk
                    || ended != format!("end {:08x}", crc32(&mine[start..end])).as_bytes()
                {
                    conn.send(b"ERR put: chunk\n");
                    bad = true;
                } else {
                    conn.send(format!("ACK {end}\n").as_bytes());
                }
            }
            got.lock().expect("the lock").data.extend_from_slice(&mine);
            if script.silent || bad {
                continue;
            }
            let fine = crc32(&mine) == crc && mine.len() == size;
            let default: &[u8] = if fine {
                b"OK\n"
            } else {
                b"ERR put: CRC mismatch\n"
            };
            conn.send(script.after.as_deref().unwrap_or(default));
        }
    });
    (server, received)
}

/// `bus/usb/devices/<n>/idVendor` and `idProduct` under a temp folder,
/// lowercase hex as the kernel writes them; `replace` changes them later.
pub struct FakeSysfs {
    pub dir: TestDir,
}

impl FakeSysfs {
    pub fn new(name: &str, ids: &[UsbId]) -> Self {
        let sysfs = Self {
            dir: TestDir::new(name),
        };
        write_ids(&sysfs.root(), ids);
        sysfs
    }

    pub fn root(&self) -> String {
        self.dir.path().to_string_lossy().into_owned()
    }

    /// The devices leave and `ids` arrive, `after` from now.
    pub fn replace(&self, ids: &[UsbId], after: Duration) {
        replace_ids(&self.root(), ids, after);
    }
}

/// The sysfs at `root`: its devices leave and `ids` arrive, `after` from now.
pub fn replace_ids(root: &str, ids: &[UsbId], after: Duration) {
    let (root, ids) = (root.to_owned(), ids.to_vec());
    std::thread::spawn(move || {
        std::thread::sleep(after);
        write_ids(&root, &ids);
    });
}

fn write_ids(root: &str, ids: &[UsbId]) {
    let devices = std::path::Path::new(root).join("bus/usb/devices");
    // Empty it in place: a poll between remove and create would see no sysfs.
    for entry in std::fs::read_dir(&devices).into_iter().flatten().flatten() {
        drop(std::fs::remove_dir_all(entry.path()));
    }
    std::fs::create_dir_all(&devices).expect("the devices folder");
    for (idx, id) in ids.iter().enumerate() {
        let device = devices.join(format!("1-{}", idx + 1));
        std::fs::create_dir_all(&device).expect("a device");
        let (vendor, product) = id.parts();
        std::fs::write(device.join("idVendor"), format!("{vendor:04x}\n")).expect("idVendor");
        std::fs::write(device.join("idProduct"), format!("{product:04x}\n")).expect("idProduct");
    }
}

pub const CONSOLE: &[UsbId] = &[CONSOLE_ID];

/// The tool's run: exit, stdout, stderr.
#[derive(Debug)]
pub struct Ran {
    pub exit: Exit,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
}

impl Ran {
    pub fn err_text(&self) -> String {
        String::from_utf8_lossy(&self.err).into_owned()
    }
}

/// `chimera-tools usb <args>` against `target`, with `env` beside
/// CHIMERA_USB.
pub fn run_tool(args: &[&str], target: &str, env: &[(&str, &str)]) -> Ran {
    let mut all = Env::default().with("CHIMERA_USB", target);
    for (key, value) in env {
        all = all.with(key, value);
    }
    let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let exit = run(
        &args,
        &all,
        &mut Io {
            out: &mut out,
            err: &mut err,
        },
    );
    Ran { exit, out, err }
}
