// SPDX-License-Identifier: Apache-2.0

//! Channels and locks between the tasks of one plugin.

pub use tokio::sync::{
    Mutex, MutexGuard, Notify, OwnedMutexGuard, OwnedSemaphorePermit, RwLock, Semaphore, broadcast,
    mpsc, oneshot, watch,
};
