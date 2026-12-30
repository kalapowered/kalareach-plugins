// SPDX-License-Identifier: Apache-2.0

//! The streams of a test: files that grow, and what a program says.

use crate::api::{Piece, Reply};
use std::collections::BTreeMap;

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
    /// Waits for something: the number of the request, how much it takes, whole lines only.
    pub next: Option<(u64, u32, bool)>,
}

impl Stream {
    pub fn said(bytes: Vec<u8>, over: Option<Option<i32>>) -> Stream {
        Stream { from: From::Said { bytes, taken: 0 }, over, next: None }
    }

    /// The answer to whoever waits, if there is something for them.
    pub fn answer(&mut self, files: &BTreeMap<String, Vec<u8>>) -> Option<(u64, Reply, Vec<u8>)> {
        let (id, most, lines) = self.next?;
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
        let mut end = rest.len().min(most as usize);
        // Half a line waits for its rest, unless none comes.
        if lines && !(self.over.is_some() && end == rest.len()) {
            end = rest[..end].iter().rposition(|byte| *byte == b'\n').map_or(0, |last| last + 1);
        }
        let ends = self.over.is_some() && end == rest.len();
        if end == 0 && !ends && !again {
            return None;
        }
        let part = rest[..end].to_vec();
        match &mut self.from {
            From::Said { taken, .. } => *taken += end,
            From::File { at, .. } => *at += end as u64,
        }
        self.next = None;
        let exit = self.over.flatten().filter(|_| ends);
        Some((id, Reply::Piece(Piece { at, starts: Vec::new(), again, over: ends, exit }), part))
    }
}
