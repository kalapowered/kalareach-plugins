// SPDX-License-Identifier: Apache-2.0

//! Only Windows has it.
#![cfg(windows)]

use kr_plugin::testing::check_quoting;

/// A folder that somebody else named is only gone to: nothing in its name runs.
#[test]
fn a_nasty_name_is_only_a_name() {
    assert!(check_quoting(&kr_cmd::plugin(), "cmd"));
}
