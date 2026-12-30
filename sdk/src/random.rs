// SPDX-License-Identifier: Apache-2.0

//! Random bytes, from `kr`. In a test they are the same each time.

/// Fills all of it.
pub fn fill(bytes: &mut [u8]) {
    #[cfg(target_family = "wasm")]
    {
        #[link(wasm_import_module = "kr")]
        unsafe extern "C" {
            fn random(at: *mut u8, length: usize);
        }
        // `kr` gives no more than 64 KiB at once.
        for part in bytes.chunks_mut(1 << 16) {
            // SAFETY: the bytes are ours, and `kr` writes only as many, before it returns.
            unsafe { random(part.as_mut_ptr(), part.len()) };
        }
    }
    #[cfg(not(target_family = "wasm"))]
    for part in bytes.chunks_mut(8) {
        part.copy_from_slice(&native::next().to_le_bytes()[..part.len()]);
    }
}

/// So many random bytes as hex digits, for a name that is there only once.
pub fn hex(bytes: usize) -> String {
    let mut random = vec![0; bytes];
    fill(&mut random);
    random.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(not(target_family = "wasm"))]
mod native {
    use std::cell::Cell;
    use std::hash::{BuildHasher, RandomState};

    thread_local! {
        static COUNT: Cell<u64> = const { Cell::new(0) };
    }

    /// Good enough where no plugin that people run ever is.
    pub fn next() -> u64 {
        COUNT.set(COUNT.get() + 1);
        if !crate::clock::is_the_tests() {
            return RandomState::new().hash_one(COUNT.get());
        }
        // splitmix64
        let mut z = COUNT.get().wrapping_mul(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn begin() {
        COUNT.set(0);
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) use native::begin;
