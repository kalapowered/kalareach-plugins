// SPDX-License-Identifier: Apache-2.0

//! The real OpenCode, with its server behind a door that makes it go wrong on demand. For
//! `serve --stdio` this starts the real server, says an address of its own, and hands every request
//! on. For anything else it is the real program.
//!
//! An answer has the name of its request, without "api" and the ids: `POST
//! /api/session/ses_1/permission/per_2/reply` is `session/permission/reply`. What the server says
//! by itself is `event/<type>`, such as `event/permission.asked`. See [`crate::faults`].

use super::http::{Message, field, head, piece, without};
use crate::faults::{Fault, Faults, unfit};
use crate::out::{Out, halves};
use std::io::{BufRead, BufReader, Read, Result, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;

pub fn main(words: &[String]) -> ExitCode {
    let mut real = Command::new(real());
    real.args(words);
    if words.first().is_none_or(|word| word != "serve") {
        #[cfg(unix)]
        panic!("{}", std::os::unix::process::CommandExt::exec(&mut real));
        #[cfg(windows)]
        return code(real.status().expect("the real OpenCode"));
    }
    let faults = Arc::new(Faults::from_env());
    let mut server =
        real.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("the real OpenCode");
    // It ends with its input, so it gets no other end of this one.
    let mut to = server.stdin.take().expect("its input");
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut to);
    });
    let mut says = BufReader::new(server.stdout.take().expect("its output"));
    let mut line = String::new();
    says.read_line(&mut line).expect("its address");
    if let Ok(said) = serde_json::from_str::<serde_json::Value>(&line)
        && let Some(address) = said["url"].as_str().and_then(|url| url.strip_prefix("http://"))
    {
        let address: SocketAddr = address.parse().expect("its address");
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
        line = line.replace(&address.to_string(), &door.local_addr().unwrap().to_string());
        let faults = faults.clone();
        std::thread::spawn(move || {
            for stream in door.incoming().flatten() {
                let faults = faults.clone();
                // Either side may go in the middle.
                std::thread::spawn(move || drop(hand_on(stream, address, &faults)));
            }
        });
    }
    let error = "{\"error\":\"not today\"}\n";
    Out::new(std::io::stdout(), faults).send("url", &line, |_| line.clone(), error);
    let _ = std::io::copy(&mut says, &mut std::io::stdout());
    code(server.wait().expect("a child of this process"))
}

fn code(status: std::process::ExitStatus) -> ExitCode {
    ExitCode::from(status.code().and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}

/// `KR_TEST_OPENCODE`, or the first `opencode` on the PATH that isn't this one.
fn real() -> PathBuf {
    if let Some(path) = std::env::var_os("KR_TEST_OPENCODE") {
        return path.into();
    }
    let this = std::env::current_exe().and_then(std::fs::canonicalize).expect("this program");
    let name = this.file_name().expect("its name").to_owned();
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|folder| folder.join(&name))
        .find(|path| path.canonicalize().is_ok_and(|path| path != this))
        .expect("the real OpenCode on the PATH, or in KR_TEST_OPENCODE")
}

/// "/api/session/ses_1/prompt?x=y" is "session/prompt".
fn name(path: &str) -> String {
    let path = path.split('?').next().unwrap_or_default();
    let is_id = |part: &str| part.contains('_') || part.contains(|one: char| one.is_ascii_digit());
    let parts: Vec<&str> =
        path.split('/').filter(|part| !part.is_empty() && *part != "api" && !is_id(part)).collect();
    parts.join("/")
}

fn hand_on(mut client: TcpStream, server: SocketAddr, faults: &Arc<Faults>) -> Result<()> {
    let mut from = BufReader::new(client.try_clone()?);
    let Some(request) = Message::read(&mut from)? else { return Ok(()) };
    let name = name(request.target().1);
    let fault = faults.take(&name);
    if matches!(fault, Some(Fault::Cut)) {
        return Ok(());
    }
    let mut to = TcpStream::connect(server)?;
    if field(&request.head, "upgrade").is_some() {
        write!(to, "{}\r\n", request.head)?;
        return both_ways(client, from, to);
    }
    // Compressed, an event has no end that this could find.
    let head_only = without(&request.head, &["connection", "accept-encoding"]);
    write!(to, "{head_only}connection: close\r\n\r\n")?;
    to.write_all(&request.body)?;
    let mut back = BufReader::new(to);
    let Some(answered) = head(&mut back)? else { return Ok(()) };
    let chunked = field(&answered, "transfer-encoding").is_some();
    let begins = without(&answered, &["connection", "transfer-encoding", "content-length"]);
    let begins = format!("{begins}connection: close\r\n\r\n");
    if field(&answered, "content-type").is_some_and(|kind| kind.starts_with("text/event-stream")) {
        client.write_all(begins.as_bytes())?;
        return events(client, &mut back, chunked, faults);
    }
    let mut body = Vec::new();
    if chunked {
        loop {
            let piece = piece(&mut back)?;
            if piece.is_empty() {
                break;
            }
            body.extend(piece);
        }
    } else {
        back.read_to_end(&mut body)?;
    }
    answer(client, from, &begins, &body, (&name, fault))
}

fn answer(
    mut to: TcpStream,
    mut from: BufReader<TcpStream>,
    begins: &str,
    body: &[u8],
    (name, fault): (&str, Option<Fault>),
) -> Result<()> {
    match fault {
        None => {}
        // The connection stays open until whoever asked gives up.
        Some(Fault::Silent) => return from.read_to_end(&mut Vec::new()).map(drop),
        Some(Fault::Late(wait)) => std::thread::sleep(wait),
        Some(Fault::Error) => {
            let head = "HTTP/1.1 500 Internal Server Error\r\nconnection: close\r\n\r\n";
            return to.write_all(head.as_bytes());
        }
        Some(Fault::Big(megabytes)) => {
            to.write_all(begins.as_bytes())?;
            // JSON may have as much space around it as it likes.
            to.write_all(&vec![b' '; megabytes << 20])?;
            return to.write_all(body);
        }
        Some(Fault::Half(wait)) => {
            to.write_all(begins.as_bytes())?;
            to.write_all(&body[..body.len() / 2])?;
            std::thread::sleep(wait);
            return to.write_all(&body[body.len() / 2..]);
        }
        Some(Fault::Break) => {
            to.write_all(begins.as_bytes())?;
            to.write_all(&body[..body.len() / 2])?;
            std::process::exit(1);
        }
        Some(Fault::Die) => std::process::exit(1),
        // A cut one never got here.
        Some(Fault::Cut) => {}
        Some(fault @ Fault::Twice) => unfit(name, fault),
    }
    to.write_all(begins.as_bytes())?;
    to.write_all(body)
}

/// Hands on what the server says by itself, one event after another.
fn events(
    mut client: TcpStream,
    from: &mut BufReader<TcpStream>,
    chunked: bool,
    faults: &Arc<Faults>,
) -> Result<()> {
    let mut gone = client.try_clone()?;
    let server = from.get_ref().try_clone()?;
    std::thread::spawn(move || {
        let _ = gone.read(&mut [0]);
        let _ = server.shutdown(Shutdown::Both);
    });
    let out = Out::new(client.try_clone()?, faults.clone());
    let mut waiting = Vec::new();
    loop {
        let piece = if chunked {
            piece(from)?
        } else {
            let some = from.fill_buf()?.to_vec();
            from.consume(some.len());
            some
        };
        if piece.is_empty() {
            return Ok(());
        }
        waiting.extend(piece);
        while let Some(at) = waiting.windows(2).position(|two| two == b"\n\n") {
            let event: Vec<u8> = waiting.drain(..at + 2).collect();
            let event = String::from_utf8_lossy(&event).into_owned();
            let said = event.lines().find_map(|line| line.strip_prefix("data:"));
            let said: serde_json::Value =
                serde_json::from_str(said.unwrap_or_default()).unwrap_or_default();
            let name = format!("event/{}", said["type"].as_str().unwrap_or_default());
            let grown =
                |more: usize| event.replacen("data:", &format!("data:{}", " ".repeat(more)), 1);
            let fault = faults.take(&name);
            if matches!(fault, Some(Fault::Cut)) {
                client.write_all(halves(&event).0.as_bytes())?;
                return client.shutdown(Shutdown::Both);
            }
            out.carry_out(&name, fault, &event, grown, "data: {\"type\":\"server.error\"}\n\n");
        }
    }
}

/// A terminal inside OpenCode, which is nothing that goes wrong here.
fn both_ways(
    mut client: TcpStream,
    mut from: BufReader<TcpStream>,
    server: TcpStream,
) -> Result<()> {
    let (mut back, mut to) = (server.try_clone()?, server);
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut back, &mut client);
        let _ = client.shutdown(Shutdown::Both);
    });
    let _ = std::io::copy(&mut from, &mut to);
    to.shutdown(Shutdown::Both)
}
