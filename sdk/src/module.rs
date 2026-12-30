// SPDX-License-Identifier: Apache-2.0

//! What `kr` calls in a module, and what it is called with. [`crate::plugin!`] makes the exports.

/// Room for a message. It is ours again with the call that gives it back.
pub fn alloc(length: usize) -> *mut u8 {
    let mut room = Vec::<u8>::with_capacity(length);
    let at = room.as_mut_ptr();
    std::mem::forget(room);
    at
}

/// The message that `kr` wrote there.
///
/// # Safety
/// `at` is from [`alloc`] with the same length, `kr` has written all of it, and it is given back
/// only once.
pub unsafe fn message(at: *mut u8, length: usize) -> Vec<u8> {
    // SAFETY: as above. The capacity is the length that it was made with.
    unsafe { Vec::from_raw_parts(at, length, length) }
}

/// An answer that `kr` reads after the call: its place in the upper half, its length in the lower.
pub fn give(answer: Vec<u8>) -> u64 {
    // A copy of the module answers one question, and then all of its memory goes.
    let answer = Box::leak(answer.into_boxed_slice());
    (answer.as_ptr() as usize as u64) << 32 | answer.len() as u64
}

#[cfg(target_family = "wasm")]
pub(crate) fn send(message: &[u8]) {
    #[link(wasm_import_module = "kr")]
    unsafe extern "C" {
        #[link_name = "send"]
        fn kr_send(at: *const u8, length: usize);
    }
    // SAFETY: the bytes are ours, and `kr` only reads them, before it returns.
    unsafe { kr_send(message.as_ptr(), message.len()) };
}

/// Says in the log where a panic was. Without this a module would end without a word.
#[cfg(target_family = "wasm")]
pub(crate) fn say_panics() {
    std::panic::set_hook(Box::new(|panic| crate::error!("{panic}")));
}
