// SPDX-License-Identifier: Apache-2.0

//! Lines for whoever looks why something went wrong. They go into the log of `kr`, a few each
//! minute. Never what a person wrote or what a program says.

/// How much a line matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Error = 0,
    Warn = 1,
    Info = 2,
}

pub fn write(level: Level, line: &str) {
    #[cfg(target_family = "wasm")]
    {
        #[link(wasm_import_module = "kr")]
        unsafe extern "C" {
            fn log(level: u32, at: *const u8, length: usize);
        }
        // SAFETY: the bytes are ours, and `kr` only reads them, before it returns.
        unsafe { log(level as u32, line.as_ptr(), line.len()) };
    }
    #[cfg(not(target_family = "wasm"))]
    LINES.with_borrow_mut(|lines| match lines {
        Some(lines) => lines.push((level, line.to_owned())),
        None => eprintln!("{level:?}: {line}"),
    });
}

#[cfg(not(target_family = "wasm"))]
thread_local! {
    /// What a plugin that is linked in has to say, for whoever runs it. In a test there is nobody.
    pub(crate) static LINES: std::cell::RefCell<Option<Vec<(Level, String)>>> =
        const { std::cell::RefCell::new(None) };
}

#[macro_export]
macro_rules! error {
    ($($words:tt)*) => { $crate::log::write($crate::log::Level::Error, &format!($($words)*)) };
}

#[macro_export]
macro_rules! warning {
    ($($words:tt)*) => { $crate::log::write($crate::log::Level::Warn, &format!($($words)*)) };
}

#[macro_export]
macro_rules! info {
    ($($words:tt)*) => { $crate::log::write($crate::log::Level::Info, &format!($($words)*)) };
}
