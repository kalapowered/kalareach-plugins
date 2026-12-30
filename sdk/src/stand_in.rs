// SPDX-License-Identifier: Apache-2.0

//! For a plugin that runs in the terminal in the place of its program.

use crate::api::Want;
pub use crate::api::stand_in::{Act, Frames, Happened, Side, StandIn};
use crate::host::{self, Failed};

/// Does it, and says whether that worked.
pub async fn act(act: Act, tail: &[u8]) -> Result<(), Failed> {
    host::done(Want::StandIn(act), tail).await
}

/// The same where nobody waits for it.
pub fn tell(act: Act, tail: &[u8]) {
    host::tell(Want::StandIn(act), tail);
}
