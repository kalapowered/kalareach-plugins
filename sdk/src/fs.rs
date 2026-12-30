// SPDX-License-Identifier: Apache-2.0

//! Files, as far as the manifest of the plugin names them: those of its program, of the session's
//! folder, of what phones sent, and its own. Never one on another computer.

use crate::api::{Error, FileInfo, Piece, Reply, Want};
use crate::host::{self, Failed};
use crate::instance::HERE;
use crate::path;
use crate::stream::Stream;
use std::time::Duration;

/// How much is asked for at once.
const PART: u32 = 1 << 20;

/// All of a file, if it isn't larger than `most`.
pub async fn read(path: &str, most: u64) -> Result<Vec<u8>, Failed> {
    let mut all = Vec::new();
    loop {
        let from = all.len() as u64;
        let (size, part) = read_part(path, from, PART).await?;
        if size > most {
            return Err(Failed::new(Error::TooLarge, "that file is too large"));
        }
        let end = part.is_empty() || from + part.len() as u64 >= size;
        all.extend(part);
        if end {
            return Ok(all);
        }
    }
}

/// The same as text. What isn't text becomes "�".
pub async fn read_to_string(path: &str, most: u64) -> Result<String, Failed> {
    let bytes = read(path, most).await?;
    Ok(String::from_utf8(bytes)
        .unwrap_or_else(|bytes| String::from_utf8_lossy(bytes.as_bytes()).into_owned()))
}

/// Some bytes from a place on, and how large the whole file is.
pub async fn read_part(path: &str, from: u64, most: u32) -> Result<(u64, Vec<u8>), Failed> {
    match host::ask(Want::Read { path: path.to_owned(), from, most }, &[]).await? {
        (Reply::Bytes { size }, bytes) => Ok((size, bytes)),
        _ => Err(Failed::odd()),
    }
}

/// None if there is no such file or folder.
pub async fn look(path: &str) -> Result<Option<FileInfo>, Failed> {
    match host::ask(Want::Look { path: path.to_owned() }, &[]).await? {
        (Reply::File { file }, _) => Ok(file),
        _ => Err(Failed::odd()),
    }
}

/// Whether there is a file or a folder that can be seen.
pub async fn exists(path: &str) -> bool {
    matches!(look(path).await, Ok(Some(_)))
}

/// What is in a folder.
pub async fn list(path: &str) -> Result<Vec<FileInfo>, Failed> {
    match host::ask(Want::List { path: path.to_owned() }, &[]).await? {
        (Reply::Files { files }, _) => Ok(files),
        _ => Err(Failed::odd()),
    }
}

/// The path of a file in the plugin's own folder, to read it. Empty: the folder.
pub fn own(name: &str) -> String {
    let own = HERE.with(|here| here.host().own.clone());
    if name.is_empty() { own } else { path::here().join(&own, name) }
}

/// Writes a file into the plugin's own folder, whole or not at all. It stays on this computer, for
/// all instances of the plugin.
pub async fn write(name: &str, bytes: &[u8]) -> Result<(), Failed> {
    host::done(Want::Write { name: name.to_owned() }, bytes).await
}

/// Takes a file out of the plugin's own folder.
pub async fn remove(name: &str) -> Result<(), Failed> {
    host::done(Want::Remove { name: name.to_owned() }, &[]).await
}

/// Where the line begins that is so many lines before this place.
pub async fn line_before(path: &str, at: u64, lines: u32) -> Result<u64, Failed> {
    match host::ask(Want::LineBefore { path: path.to_owned(), at, lines }, &[]).await? {
        (Reply::Place { at }, _) => Ok(at),
        _ => Err(Failed::odd()),
    }
}

/// A file that others write to, from a place on. It needn't be there yet.
#[derive(Debug)]
pub struct Follow {
    path: String,
    from: u64,
    every: u32,
    cut: Option<u32>,
}

impl Follow {
    pub fn new(path: impl Into<String>) -> Follow {
        Follow { path: path.into(), from: 0, every: 250, cut: None }
    }

    pub fn from(mut self, from: u64) -> Follow {
        self.from = from;
        self
    }

    /// How often `kr` looks whether it has grown.
    pub fn every(mut self, every: Duration) -> Follow {
        self.every = every.as_millis().try_into().unwrap_or(u32::MAX);
        self
    }

    /// Strings in lines of JSON that are longer than this come cut.
    pub fn cut(mut self, longest: u32) -> Follow {
        self.cut = Some(longest);
        self
    }

    pub async fn open(self) -> Result<Lines, Failed> {
        let Follow { path, from, every, cut } = self;
        Ok(Lines(Stream::open(Want::Follow { path, from, every, cut }, &[]).await?))
    }
}

/// Whole lines of a file that grows.
#[derive(Debug)]
pub struct Lines(Stream);

impl Lines {
    /// The next ones, as soon as there are some. Safe to give up.
    pub async fn next(&mut self) -> Result<Option<Batch>, Failed> {
        Ok(self.0.lines().await?.map(Batch::from))
    }

    /// The next of those that are there at this moment. None: that was all. Read a long file so, one
    /// batch after the other: an instance has little memory.
    pub async fn more(&mut self) -> Result<Option<Batch>, Failed> {
        let batch = self.0.lines_now().await?.map(Batch::from);
        Ok(batch.filter(|batch| !batch.is_empty() || batch.again))
    }

    /// All that are there at this moment, in as many batches as they came. Empty: there are none.
    pub async fn now(&mut self) -> Result<Vec<Batch>, Failed> {
        let mut all = Vec::new();
        while let Some(batch) = self.more().await? {
            all.push(batch);
        }
        Ok(all)
    }
}

/// Lines that came together.
#[derive(Clone, Debug, Default)]
pub struct Batch {
    /// The file is another one now, or shorter, and this is from its start.
    pub again: bool,
    at: u64,
    starts: Vec<u64>,
    bytes: Vec<u8>,
}

impl From<(Piece, Vec<u8>)> for Batch {
    fn from((piece, bytes): (Piece, Vec<u8>)) -> Batch {
        Batch { again: piece.again, at: piece.at, starts: piece.starts, bytes }
    }
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Each line without its end, with the place in the file where it begins.
    pub fn lines(&self) -> impl Iterator<Item = (u64, &[u8])> {
        let mut at = self.at;
        let ends = self.bytes.split_inclusive(|byte| *byte == b'\n').enumerate();
        ends.map(move |(number, line)| {
            let begins = self.starts.get(number).copied().unwrap_or(at);
            at = begins + line.len() as u64;
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            (begins, line.strip_suffix(b"\r").unwrap_or(line))
        })
    }
}
