// SPDX-License-Identifier: Apache-2.0

//! The program itself: whether it lives, and once more with other arguments, for what only it knows.

use crate::api::{Process, Reply, Run, Want};
use crate::host::{self, Failed};
use crate::stream::Stream;

/// The process with this number. None once it has ended.
pub async fn look(pid: u32) -> Result<Option<Process>, Failed> {
    match host::ask(Want::Process { pid }, &[]).await? {
        (Reply::Process { process }, _) => Ok(process),
        _ => Err(Failed::odd()),
    }
}

/// What a program printed until it ended.
#[derive(Clone, Debug)]
pub struct Output {
    pub bytes: Vec<u8>,
    /// None: it was ended.
    pub exit: Option<i32>,
}

impl Output {
    pub fn good(&self) -> bool {
        self.exit == Some(0)
    }
}

/// Runs its own program once more to its end. The manifest lists the first words that it may have.
pub async fn output(run: Run, input: &[u8]) -> Result<Output, Failed> {
    let mut stream = start(run, input).await?;
    let mut bytes = Vec::new();
    while let Some((_, part)) = stream.piece().await? {
        bytes.extend(part);
    }
    Ok(Output { bytes, exit: stream.exit() })
}

/// The same for one whose output is wanted while it runs. It ends when this is dropped.
pub async fn start(run: Run, input: &[u8]) -> Result<Stream, Failed> {
    Stream::open(Want::Run(run), input).await
}

/// The line to the stand-in of the process that this instance follows. Its end means that the
/// stand-in, or the way to it, is gone.
pub async fn join() -> Result<Stream, Failed> {
    Stream::open(Want::Join, &[]).await
}
