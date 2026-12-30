// SPDX-License-Identifier: Apache-2.0

//! The streams of a test: files that grow, and what a program says.

use super::cut;
use crate::api::{Piece, Reply};
use std::collections::BTreeMap;

/// `kr` may always give less than was asked for, so a test does: a plugin that takes the first piece
/// for all of it finds out here.
pub const MOST: u32 = 4096;

/// Where the bytes of a stream come from.
pub enum From {
    /// This file, from this place on.
    File { path: String, at: u64 },
    /// What the test says, and what of it is taken.
    Said { bytes: Vec<u8>, taken: usize },
}

pub struct Stream {
    pub from: From,
    /// Nothing more comes, and the code of a program that has ended.
    pub over: Option<Option<i32>>,
    /// Longer strings in lines of JSON come cut.
    pub cut: Option<u32>,
    /// Whoever waits for something.
    pub next: Option<Next>,
}

#[derive(Clone, Copy)]
pub struct Next {
    /// The number of the request.
    pub id: u64,
    pub most: u32,
    pub lines: bool,
    pub now: bool,
}

impl Stream {
    pub fn said(bytes: Vec<u8>, over: Option<Option<i32>>) -> Stream {
        Stream { from: From::Said { bytes, taken: 0 }, over, cut: None, next: None }
    }

    /// The answer to whoever waits, if there is something for them.
    pub fn answer(&mut self, files: &BTreeMap<String, Vec<u8>>) -> Option<(u64, Reply, Vec<u8>)> {
        let Next { id, most, lines, now } = self.next?;
        let mut again = false;
        let (at, rest) = match &mut self.from {
            From::Said { bytes, taken } => (*taken as u64, &bytes[*taken..]),
            From::File { path, at } => {
                let file = files.get(path).map(Vec::as_slice).unwrap_or_default();
                if (file.len() as u64) < *at {
                    (*at, again) = (0, true);
                }
                (*at, &file[*at as usize..])
            }
        };
        let most = most.min(MOST) as usize;
        let mut end = rest.len().min(most);
        // Half a line waits for its rest, unless none comes. One that is longer than `most` comes
        // alone.
        if lines && !(self.over.is_some() && end == rest.len()) {
            let first = || rest.iter().position(|byte| *byte == b'\n');
            let last = rest[..end].iter().rposition(|byte| *byte == b'\n');
            end = last.or_else(first).map_or(0, |last| last + 1);
        }
        let ends = self.over.is_some() && end == rest.len();
        if end == 0 && !ends && !again && !now {
            return None;
        }
        let mut starts = Vec::new();
        let mut part = rest[..end].to_vec();
        if lines && self.cut.is_some() {
            let mut place = at;
            let all = part.split_inclusive(|byte| *byte == b'\n').map(|line| {
                starts.push(place);
                place += line.len() as u64;
                cut::strings(line, self.cut)
            });
            part = all.collect::<Vec<_>>().concat();
        }
        match &mut self.from {
            From::Said { taken, .. } => *taken += end,
            From::File { at, .. } => *at += end as u64,
        }
        self.next = None;
        let exit = self.over.flatten().filter(|_| ends);
        Some((id, Reply::Piece(Piece { at, starts, again, over: ends, exit }), part))
    }
}
