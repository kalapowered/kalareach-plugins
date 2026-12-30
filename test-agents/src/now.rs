// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since 1970.
pub fn ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
}

/// A new id in the form of a UUID 7: the time comes first, so that later ones sort later.
pub fn id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (time, next) = (ms(), NEXT.fetch_add(1, Ordering::Relaxed));
    let process = std::process::id();
    format!(
        "{:08x}-{:04x}-7{:03x}-8{:03x}-{process:012x}",
        time >> 16,
        time & 0xffff,
        next >> 12 & 0xfff,
        next & 0xfff
    )
}
