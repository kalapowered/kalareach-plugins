// SPDX-License-Identifier: Apache-2.0

//! As much of HTTP as two programs on one computer need. Each answer ends its connection.

use std::io::{BufRead, BufReader, Read, Result};
use std::net::TcpStream;

/// A request, or an answer to one.
pub struct Message {
    /// All lines up to the empty one, without it.
    pub head: String,
    pub body: Vec<u8>,
}

impl Message {
    /// None: nothing more comes.
    pub fn read(from: &mut BufReader<TcpStream>) -> Result<Option<Message>> {
        let Some(head) = head(from)? else { return Ok(None) };
        let length = field(&head, "content-length").and_then(|length| length.parse().ok());
        let mut body = vec![0; length.unwrap_or(0)];
        from.read_exact(&mut body)?;
        Ok(Some(Message { head, body }))
    }

    /// "POST" and "/api/session".
    pub fn target(&self) -> (&str, &str) {
        let mut words = self.head.split_whitespace();
        (words.next().unwrap_or_default(), words.next().unwrap_or_default())
    }
}

pub fn head(from: &mut BufReader<TcpStream>) -> Result<Option<String>> {
    let mut head = String::new();
    loop {
        let before = head.len();
        if from.read_line(&mut head)? == 0 {
            return Ok(None);
        }
        if head[before..].trim_end().is_empty() {
            head.truncate(before);
            return Ok(Some(head));
        }
    }
}

pub fn field<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let mut fields = head.lines().filter_map(|line| line.split_once(':'));
    fields.find(|(field, _)| field.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim())
}

/// The head without these fields.
pub fn without(head: &str, names: &[&str]) -> String {
    let stays = |line: &&str| {
        let name = line.split(':').next().unwrap_or_default();
        !names.iter().any(|gone| gone.eq_ignore_ascii_case(name))
    };
    head.lines().filter(stays).map(|line| format!("{line}\r\n")).collect()
}

/// The next piece of a body whose length nobody said before. Empty: it is over.
pub fn piece(from: &mut BufReader<TcpStream>) -> Result<Vec<u8>> {
    let mut length = String::new();
    from.read_line(&mut length)?;
    let length = usize::from_str_radix(length.trim(), 16).unwrap_or(0);
    let mut piece = vec![0; length + 2];
    from.read_exact(&mut piece)?;
    piece.truncate(length);
    Ok(piece)
}
