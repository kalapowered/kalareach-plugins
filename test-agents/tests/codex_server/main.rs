// SPDX-License-Identifier: Apache-2.0

mod faults;
// The real one was recorded on Linux. On Windows it runs PowerShell, and its folders look different.
#[cfg(unix)]
mod replay;
mod server;
