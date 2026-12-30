// SPDX-License-Identifier: Apache-2.0

use kr_plugin::testing::check_quoting;

/// A folder or a program that somebody else named is only gone to or run: nothing in its name runs.
#[test]
fn a_nasty_name_is_only_a_name() {
    let here = check_quoting(&kr_powershell::plugin(), "pwsh");
    // Not every computer has it. Where the tests count it has to be there.
    assert!(here || std::env::var_os("CI").is_none(), "no pwsh on this computer");
}
