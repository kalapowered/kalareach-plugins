// SPDX-License-Identifier: Apache-2.0

use std::process::ExitCode;

fn main() -> ExitCode {
    kr_test_agents::claude::main(&std::env::args().skip(1).collect::<Vec<_>>())
}
