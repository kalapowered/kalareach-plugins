// SPDX-License-Identifier: Apache-2.0

//! For a plugin that runs in the terminal in the place of its program.

use crate::api::Want;
pub use crate::api::stand_in::{Act, Frames, Happened, Side, StandIn};
use crate::host::{self, Failed};

/// Does it, and says whether that worked. The number is that of the request: a server or a screen that
/// it starts has it as `of` in what comes from there, [`Happened::Message`] and [`Happened::Ended`].
pub async fn act(act: Act, tail: &[u8]) -> Result<u64, Failed> {
    let asked = host::ask(Want::StandIn(act), tail);
    let id = asked.id();
    asked.await.map(|_| id)
}

/// The same where nobody waits for it.
pub fn tell(act: Act, tail: &[u8]) {
    host::tell(Want::StandIn(act), tail);
}
