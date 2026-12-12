// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The simulator's console over WebSocket, for the browser editor: one text
//! message per console line, both ways. A browser can't open the console's
//! TCP socket. One browser at a time: a new one replaces the old, as the
//! desktop console does with its clients.

use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tungstenite::handshake::server::{Callback, ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::{Message, WebSocket};

const LISTEN: &str = "127.0.0.1:7342";
const CONSOLE: &str = "127.0.0.1:7341";
/// How long a browser has to finish its upgrade request.
const HANDSHAKE: Duration = Duration::from_secs(5);
/// How long the socket's reader waits before looking at the console's lines.
const POLL: Duration = Duration::from_millis(10);
/// The editor on GitHub Pages.
const PAGES: &str = "https://joegiralt.github.io";
/// The hosts a local editor is served from (`just site-serve`, the editor's
/// e2e), on any port.
const LOCAL_HOSTS: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

pub fn run(args: &[String]) -> Result<(), String> {
    let flag = |name: &str, default: &str| match args.iter().position(|a| a == name) {
        Some(i) => args
            .get(i + 1)
            .cloned()
            .ok_or(format!("{name} needs a value")),
        None => Ok(default.to_owned()),
    };
    let (listen, console) = (flag("--listen", LISTEN)?, flag("--console", CONSOLE)?);
    let listener = bind(&listen)?;
    eprintln!("ed-bridge: ws://{listen} <-> {console}");
    serve(listener, &console);
    Ok(())
}

/// The bridge's socket on `listen`, a loopback address only.
pub fn bind(listen: &str) -> Result<TcpListener, String> {
    let at = chimera_core::console::loopback(listen).map_err(|e| format!("{listen}: {e}"))?;
    TcpListener::bind(at).map_err(|e| format!("{listen}: {e}"))
}

/// Whether a WebSocket upgrade's `Origin` is the editor's: another site's
/// page is refused, as a browser always sends its origin. No Origin passes:
/// that is not a browser, and any local program can reach the console's
/// own socket anyway. Any page served from this host passes too (another
/// local dev server's): the bridge is a dev tool on loopback, and the
/// editor's local ports aren't fixed.
pub fn editor_origin(origin: Option<&str>) -> bool {
    let Some(origin) = origin else {
        return true;
    };
    if origin == PAGES {
        return true;
    }
    let Some(host_port) = origin.strip_prefix("http://") else {
        return false;
    };
    LOCAL_HOSTS.iter().any(|host| {
        host_port.strip_prefix(host).is_some_and(|rest| {
            rest.is_empty()
                || rest.strip_prefix(':').is_some_and(|port| {
                    !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())
                })
        })
    })
}

/// Accept browsers on `listener`, each bridged to `console`; never returns.
pub fn serve(listener: TcpListener, console: &str) {
    let current: Arc<Mutex<Option<TcpStream>>> = Arc::default();
    for stream in listener.incoming().flatten() {
        let current = Arc::clone(&current);
        let console = console.to_owned();
        std::thread::spawn(move || {
            if let Err(e) = session(&stream, &console, &current) {
                eprintln!("ed-bridge: {e}");
            }
            // `current` keeps a clone open: close the socket whatever ended the session.
            let _ = stream.shutdown(Shutdown::Both);
        });
    }
}

fn refuse(status: StatusCode, why: &str) -> ErrorResponse {
    let mut response = ErrorResponse::new(Some(why.to_owned()));
    *response.status_mut() = status;
    response
}

/// A browser's upgrade: refused unless from the editor's origin, then the
/// console dialled. Only then: the console takes one client, so any other
/// page's upgrade would cut the editor off.
struct Upgrade<'a> {
    console: &'a str,
    browser: &'a TcpStream,
    current: &'a Mutex<Option<TcpStream>>,
    dialled: &'a mut Option<TcpStream>,
}

impl Callback for Upgrade<'_> {
    fn on_request(self, request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        let origin = match request.headers().get("origin").map(|value| value.to_str()) {
            Some(Ok(origin)) => Some(origin),
            Some(Err(_)) => return Err(refuse(StatusCode::FORBIDDEN, "origin not readable")),
            None => None,
        };
        if !editor_origin(origin) {
            return Err(refuse(StatusCode::FORBIDDEN, "not the editor's origin"));
        }
        // The new browser replaces the old, here before its 101 is sent: a
        // browser that finished its upgrade later always replaces one that
        // finished earlier. Dial and replace under one lock, so the console's
        // client and the bridge's browser are always the same session.
        let mut current = self.current.lock().unwrap();
        let to_console = TcpStream::connect(self.console).map_err(|err| {
            refuse(
                StatusCode::SERVICE_UNAVAILABLE,
                &format!("{}: {err}", self.console),
            )
        })?;
        let browser = self
            .browser
            .try_clone()
            .map_err(|err| refuse(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()))?;
        if let Some(old) = current.replace(browser) {
            let _ = old.shutdown(Shutdown::Both);
        }
        *self.dialled = Some(to_console);
        Ok(response)
    }
}

fn session(
    stream: &TcpStream,
    console: &str,
    current: &Mutex<Option<TcpStream>>,
) -> Result<(), String> {
    // The handshake blocks (a slow client gets a while); only then poll.
    stream
        .set_read_timeout(Some(HANDSHAKE))
        .map_err(|e| e.to_string())?;
    let mut dialled = None;
    let upgrade = Upgrade {
        console,
        browser: stream,
        current,
        dialled: &mut dialled,
    };
    let mine = stream.try_clone().map_err(|e| e.to_string())?;
    let ws = tungstenite::accept_hdr(mine, upgrade).map_err(|e| e.to_string())?;
    let to_console = dialled.expect("an accepted upgrade dialled the console");
    let from_console = to_console.try_clone().map_err(|e| e.to_string())?;
    let (lines, rx) = mpsc::channel::<String>();
    // The console's lines; the thread ends when the console or the session does.
    std::thread::spawn(move || {
        for line in BufReader::new(from_console).lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                return;
            }
        }
    });
    let result = bridge(ws, &to_console, &rx);
    let _ = to_console.shutdown(Shutdown::Both);
    result
}

fn bridge(
    mut ws: WebSocket<TcpStream>,
    mut console: &TcpStream,
    rx: &mpsc::Receiver<String>,
) -> Result<(), String> {
    ws.get_ref()
        .set_read_timeout(Some(POLL))
        .map_err(|e| e.to_string())?;
    loop {
        match ws.read() {
            Ok(Message::Text(t)) => {
                let line = t.as_str().trim_end_matches(['\r', '\n']);
                // One message, one command: an embedded newline is dropped.
                if line.contains(['\r', '\n']) {
                    continue;
                }
                let line = format!("{line}\n");
                console
                    .write_all(line.as_bytes())
                    .map_err(|e| e.to_string())?;
            }
            Ok(Message::Close(_)) => return Ok(()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return Ok(()),
        }
        loop {
            match rx.try_recv() {
                Ok(line) => ws.send(Message::text(line)).map_err(|e| e.to_string())?,
                Err(TryRecvError::Empty) => break,
                // The console is gone: close the socket.
                Err(TryRecvError::Disconnected) => {
                    let _ = ws.close(None);
                    let _ = ws.flush();
                    return Ok(());
                }
            }
        }
    }
}
