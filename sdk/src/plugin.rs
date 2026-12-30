// SPDX-License-Identifier: Apache-2.0

//! A plugin as a whole: how it starts, what happens to it, and the questions that it answers.

use crate::api::{self, Role, Start, call};
use crate::cx::Cx;
use crate::instance::{self, Events};
use crate::{Done, host, spawn};
use std::future::Future;

/// What an instance begins with.
pub struct Started {
    pub cx: Cx,
    pub events: Events,
    /// Which computer this is, which process it follows, what `kr` can do.
    pub start: Start,
    /// What the last instance for this process gave [`Cx::save`]. Empty: nothing.
    pub saved: Vec<u8>,
    /// What the instance before the program was started again left for this one, see
    /// [`Cx::at_prompt`].
    pub parcel: Option<Parcel>,
}

/// A wish that goes on in another process of the program.
#[derive(Debug)]
pub struct Parcel {
    pub text: String,
    /// The number of the wish, as in [`crate::Event::Person`].
    pub id: u64,
    pub done: Done,
}

/// The two ways into a plugin. [`crate::plugin!`] makes it.
#[derive(Clone, Copy)]
pub struct Plugin {
    /// What `kr` reads before any code runs.
    pub manifest: &'static str,
    pub start: fn(Started),
    pub call: fn(call::Call) -> call::Answer,
}

impl Plugin {
    /// The first message.
    pub fn start(&self, message: &[u8]) {
        #[cfg(target_family = "wasm")]
        crate::module::say_panics();
        let (start, saved) = api::unpack::<Start>(message).expect("kr starts it with a start");
        let events = instance::begin(&start);
        let cx = Cx::new(match &start.role {
            Role::Program(program) => &program.session,
            Role::StandIn(stand_in) => stand_in.session.as_deref().unwrap_or_default(),
        });
        let left = match &start.role {
            Role::Program(program) => program.parcel.clone(),
            Role::StandIn(_) => None,
        };
        let parcel = left.map(|api::Parcel { text, person: id }| {
            let done = Done::to(id, false);
            Parcel { text, id, done }
        });
        let saved = saved.to_vec();
        (self.start)(Started { cx, events, start, saved, parcel });
        host::go_on();
    }

    /// Every later one.
    pub fn handle(&self, message: &[u8]) {
        host::deliver(message);
    }

    /// A question that is answered at once.
    pub fn call(&self, message: &[u8]) -> Vec<u8> {
        #[cfg(target_family = "wasm")]
        crate::module::say_panics();
        let answer = match api::unpack::<call::Call>(message) {
            Some((call, _)) => (self.call)(call),
            None => call::Answer::Unknown,
        };
        api::pack(&answer, &[]).expect("an answer is always JSON")
    }
}

/// Begins the plugin's first task.
pub fn begin<F>(task: F)
where
    F: Future<Output = ()> + 'static,
{
    spawn(task);
}

/// For a plugin that `kr` has nothing to ask.
pub fn no_calls(_: call::Call) -> call::Answer {
    call::Answer::Unknown
}

/// Makes a module of a crate, and `plugin()`, which is the same linked in.
///
/// ```ignore
/// kr_plugin::plugin!(
///     manifest: "../zsh.toml",
///     files: ["scripts/start.zsh"],
///     start: start,
///     call: call,
/// );
///
/// async fn start(started: Started) { … }
/// fn call(call: Call) -> Answer { … }
/// ```
///
/// All but the manifest can be left out: a shell has no instance, and most programs have no files.
/// Without `start` the module has no `kr_start` and no `kr_handle`, and less than half the size.
/// `files` are those that the manifest names in `from`, by the same names, below the crate's folder.
/// The manifest itself is found from the file that says this.
#[macro_export]
macro_rules! plugin {
    (
        manifest: $manifest:expr
        $(, files: [$($file:literal),* $(,)?])?
        $(, start: $start:path)?
        $(, call: $call:path)?
        $(,)?
    ) => {
        /// This plugin, linked in.
        pub fn plugin() -> $crate::Plugin {
            $crate::Plugin {
                manifest: MANIFEST,
                start: $crate::plugin!(@start $($start)?),
                call: $crate::plugin!(@call $($call)?),
            }
        }

        /// What `kr` reads before any code runs.
        pub const MANIFEST: &str = include_str!($manifest);

        /// The files that the manifest names, each with its name.
        pub const FILES: &[(&str, &str)] = &[
            $($(($file, include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/", $file)))),*)?
        ];

        #[cfg(target_family = "wasm")]
        mod exports {
            #[used]
            #[unsafe(link_section = "kalareach")]
            static MANIFEST: [u8; super::MANIFEST.len()] = *super::MANIFEST.as_bytes().as_array().unwrap();

            #[used]
            #[unsafe(link_section = "kalareach.files")]
            static FILES: [u8; $crate::files::packed(super::FILES)] = $crate::files::pack(super::FILES);

            #[unsafe(no_mangle)]
            extern "C" fn kr_alloc(length: usize) -> *mut u8 {
                $crate::module::alloc(length)
            }

            $crate::plugin!(@exports $($start)?);

            #[unsafe(no_mangle)]
            unsafe extern "C" fn kr_call(at: *mut u8, length: usize) -> u64 {
                // SAFETY: `kr` hands back what `kr_alloc` gave it, full.
                let message = unsafe { $crate::module::message(at, length) };
                $crate::module::give(super::plugin().call(&message))
            }
        }
    };
    // A module that only answers questions carries nothing of what an instance needs.
    (@exports) => {};
    (@exports $start:path) => {
        #[unsafe(no_mangle)]
        unsafe extern "C" fn kr_start(at: *mut u8, length: usize) {
            // SAFETY: `kr` hands back what `kr_alloc` gave it, full.
            super::plugin().start(&unsafe { $crate::module::message(at, length) });
        }

        #[unsafe(no_mangle)]
        unsafe extern "C" fn kr_handle(at: *mut u8, length: usize) {
            // SAFETY: as above.
            super::plugin().handle(&unsafe { $crate::module::message(at, length) });
        }
    };
    (@start) => { |_| $crate::begin(async {}) };
    (@start $start:path) => { |started| $crate::begin($start(started)) };
    (@call) => { $crate::no_calls };
    (@call $call:path) => { $call };
}
