// SPDX-License-Identifier: Apache-2.0

//! What goes on: a file that grows, a program's output, an answer without an end, the line to a
//! stand-in. Nothing comes that nobody asked for. Each can be read in its own pieces
//! ([`Stream::piece`], [`Stream::line`]) or as `AsyncRead`.

use crate::api::{On, Piece, Reply, Want};
use crate::host::{self, Asked, Failed};
use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// How much is asked for at once.
const MOST: u32 = 64 * 1024;

/// A piece with its bytes, or None at the end.
type Pieces = Result<Option<(Piece, Vec<u8>)>, Failed>;

#[derive(Debug)]
pub struct Stream {
    id: u64,
    /// Asked for, and not here yet. It stays when whoever waits for it gives up, so nothing is lost.
    next: Option<Asked>,
    /// Whether whole lines were asked for with that.
    lines: bool,
    /// Came, and not taken yet, from `taken` on. The piece says where it stood.
    here: Vec<u8>,
    piece: Piece,
    taken: usize,
    /// It may end inside a line, as nobody asked for whole ones.
    part: bool,
    over: bool,
    exit: Option<i32>,
    /// On its way to the other side.
    told: Option<Asked>,
}

impl Stream {
    pub(crate) async fn open(want: Want, tail: &[u8]) -> Result<Stream, Failed> {
        Ok(Stream::with_status(want, tail).await?.1)
    }

    pub(crate) async fn with_status(want: Want, tail: &[u8]) -> Result<(u16, Stream), Failed> {
        let (Reply::Stream { stream, status }, _) = host::ask(want, tail).await? else {
            return Err(Failed::odd());
        };
        let stream = Stream {
            id: stream,
            next: None,
            lines: false,
            here: Vec::new(),
            piece: Piece::default(),
            taken: 0,
            part: false,
            over: false,
            exit: None,
            told: None,
        };
        Ok((status, stream))
    }

    /// What comes next, as `kr` gives it. None once nothing more comes. Safe to give up: the next
    /// call gets what this one would have.
    pub async fn piece(&mut self) -> Pieces {
        poll_fn(|cx| self.poll_piece(cx, false, false)).await
    }

    /// The same with whole lines only.
    pub async fn lines(&mut self) -> Pieces {
        poll_fn(|cx| self.poll_piece(cx, true, false)).await
    }

    /// The whole lines that are there at this moment, or the first of them if they are many. Empty
    /// when there are none.
    pub async fn lines_now(&mut self) -> Pieces {
        if let Some(left) = self.left(true) {
            return Ok(Some(left));
        }
        if self.next.is_some() {
            let here = poll_fn(|cx| Poll::Ready(self.poll_piece(cx, true, true))).await;
            if let Poll::Ready(piece) = here {
                return piece;
            }
            // One that waits is given up, and has taken nothing.
            self.next = None;
        }
        if !self.over {
            self.ask(true, true);
        }
        poll_fn(|cx| self.poll_piece(cx, true, true)).await
    }

    fn ask(&mut self, lines: bool, now: bool) {
        let next = Want::Next { of: self.id, most: MOST, lines, now };
        (self.next, self.lines) = (Some(host::ask(next, &[])), lines);
    }

    /// The next line without its end. None once nothing more comes.
    pub async fn line(&mut self) -> Result<Option<Vec<u8>>, Failed> {
        while !self.has(true) {
            match poll_fn(|cx| self.poll_next(cx, true, false)).await? {
                Some((piece, bytes)) => self.keep(piece, bytes),
                // It ends inside a line.
                None if self.has(true) => {}
                None => return Ok(None),
            }
        }
        let rest = &self.here[self.taken..];
        let end = rest.iter().position(|byte| *byte == b'\n');
        let line = &rest[..end.unwrap_or(rest.len())];
        self.taken += end.map_or(rest.len(), |end| end + 1);
        Ok(Some(line.strip_suffix(b"\r").unwrap_or(line).to_vec()))
    }

    /// Sends something to the other side. Done when that side has taken it.
    pub async fn send(&mut self, bytes: &[u8]) -> Result<(), Failed> {
        self.send_on(On::Nobody, bytes).await
    }

    /// The same for something that is done for a person: a wish, a message, an answer. Once that is
    /// over it fails with [`crate::api::Error::NotSent`].
    pub async fn send_on(&mut self, on: On, bytes: &[u8]) -> Result<(), Failed> {
        poll_fn(|cx| self.poll_told(cx)).await?;
        self.told = Some(host::ask(Want::Tell { to: self.id, on }, bytes));
        poll_fn(|cx| self.poll_told(cx)).await
    }

    /// The code of a program that has ended.
    pub fn exit(&self) -> Option<i32> {
        self.exit
    }

    /// Whether something is here to be taken, with `lines` at least one that is whole.
    fn has(&self, lines: bool) -> bool {
        let rest = &self.here[self.taken..];
        let part = lines && self.part && !self.over;
        if part { rest.contains(&b'\n') } else { !rest.is_empty() }
    }

    /// Puts what came behind what is here still: the beginning of a line, if there is something.
    fn keep(&mut self, piece: Piece, bytes: Vec<u8>) {
        if self.taken == self.here.len() {
            (self.piece, self.here, self.taken) = (piece, bytes, 0);
        } else {
            self.here.extend(bytes);
            (self.piece.over, self.piece.exit) = (piece.over, piece.exit);
        }
        self.part = !self.lines;
    }

    /// What another way of reading has left of the last piece, with `lines` up to the end of a line.
    fn left(&mut self, lines: bool) -> Option<(Piece, Vec<u8>)> {
        if !self.has(lines) {
            return None;
        }
        let mut bytes = self.here.split_off(self.taken);
        let gone = std::mem::take(&mut self.here);
        self.taken = 0;
        let mut piece = std::mem::take(&mut self.piece);
        if lines
            && self.part
            && !self.over
            && let Some(end) = bytes.iter().rposition(|byte| *byte == b'\n')
        {
            self.here = bytes.split_off(end + 1);
            self.piece.at = piece.at + (gone.len() + bytes.len()) as u64;
        }
        if !gone.is_empty() {
            let lines = gone.iter().filter(|byte| **byte == b'\n').count();
            piece.starts.drain(..lines.min(piece.starts.len()));
            piece.at = piece.starts.first().copied().unwrap_or(piece.at + gone.len() as u64);
            piece.again = false;
        }
        Some((piece, bytes))
    }

    /// `now`: a piece without anything in it is an answer too.
    fn poll_piece(&mut self, cx: &mut Context<'_>, lines: bool, now: bool) -> Poll<Pieces> {
        loop {
            if let Some(left) = self.left(lines) {
                return Poll::Ready(Ok(Some(left)));
            }
            let part = self.taken < self.here.len();
            let next = ready!(self.poll_next(cx, lines, now));
            match next {
                // The rest of a line that another way of reading has taken apart.
                Ok(Some((piece, bytes))) if (part || lines && !self.lines) && !bytes.is_empty() => {
                    self.keep(piece, bytes);
                }
                // It ends inside a line.
                Ok(None) if self.has(lines) => {}
                next => return Poll::Ready(next),
            }
        }
    }

    /// What comes after what is here.
    fn poll_next(&mut self, cx: &mut Context<'_>, lines: bool, now: bool) -> Poll<Pieces> {
        loop {
            if self.next.is_none() {
                if self.over {
                    return Poll::Ready(Ok(None));
                }
                self.ask(lines, false);
            }
            let Some(next) = &mut self.next else { continue };
            let answer = ready!(Pin::new(next).poll(cx));
            self.next = None;
            let (piece, bytes) = match answer {
                Ok((Reply::Piece(piece), bytes)) => (piece, bytes),
                Ok(_) => return Poll::Ready(Err(Failed::odd())),
                Err(failed) => {
                    self.over = true;
                    return Poll::Ready(Err(failed));
                }
            };
            self.over = piece.over;
            self.exit = piece.exit;
            if piece.again {
                // What is left was in the file before this one.
                (self.here, self.taken) = (Vec::new(), 0);
            }
            if !bytes.is_empty() || piece.again || now && !piece.over {
                return Poll::Ready(Ok(Some((piece, bytes))));
            }
        }
    }

    fn poll_told(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Failed>> {
        let Some(told) = &mut self.told else { return Poll::Ready(Ok(())) };
        let answer = ready!(Pin::new(told).poll(cx));
        self.told = None;
        Poll::Ready(answer.map(|_| ()))
    }
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        while !this.has(false) {
            match ready!(this.poll_next(cx, false, false)) {
                Ok(Some((piece, bytes))) => this.keep(piece, bytes),
                Ok(None) => return Poll::Ready(Ok(())),
                Err(failed) => return Poll::Ready(Err(failed.into())),
            }
        }
        let rest = &this.here[this.taken..];
        let part = &rest[..rest.len().min(buffer.remaining())];
        buffer.put_slice(part);
        this.taken += part.len();
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        ready!(this.poll_told(cx))?;
        let part = &bytes[..bytes.len().min(MOST as usize)];
        this.told = Some(host::ask(Want::Tell { to: this.id, on: On::Nobody }, part));
        Poll::Ready(Ok(part.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().poll_told(cx).map_err(io::Error::from)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(cx)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // What was asked for goes first.
        self.next = None;
        // What was told is on its way and isn't given up with us: only nobody hears how it went.
        if let Some(told) = self.told.take() {
            told.let_be();
        }
        host::tell(Want::Close { of: self.id }, &[]);
    }
}
