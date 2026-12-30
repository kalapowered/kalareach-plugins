// SPDX-License-Identifier: Apache-2.0

//! Commands that an agent runs. They really run, because a test looks at what they did.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

pub struct Running {
    child: Mutex<Child>,
}

impl Running {
    /// Ends it and all that it started.
    pub fn stop(&self) {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        if cfg!(unix) {
            let group = format!("-{}", child.id());
            let _ = Command::new("kill").args(["-TERM", "--", &group]).status();
        } else {
            let _ = child.kill();
        }
    }
}

fn shell(command: &str) -> Command {
    if cfg!(windows) {
        let mut shell = Command::new("powershell.exe");
        shell.args(["-NoProfile", "-Command", command]);
        return shell;
    }
    let mut shell = Command::new("sh");
    shell.args(["-c", command]);
    // A group of its own, so that all of it can be ended.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut shell, 0);
    shell
}

/// Starts it. `piece` gets the output as it comes, and `over` all of it with the exit code.
pub fn start(
    command: &str,
    folder: &Path,
    mut piece: impl FnMut(&[u8]) + Send + 'static,
    over: impl FnOnce(&Arc<Running>, &str, i32) + Send + 'static,
) -> Arc<Running> {
    let (mut reader, writer) = std::io::pipe().expect("a pipe");
    let mut shell = shell(command);
    shell
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(writer.try_clone().expect("a second end of the pipe"))
        .stderr(writer);
    let child = shell.spawn().unwrap_or_else(|why| panic!("{command}: {why}"));
    // Otherwise this holds the pipe open too, and it never ends.
    drop(shell);
    let running = Arc::new(Running { child: Mutex::new(child) });
    let started = running.clone();
    std::thread::spawn(move || {
        let mut output = Vec::new();
        let mut buffer = vec![0; 64 << 10];
        while let Ok(length @ 1..) = reader.read(&mut buffer) {
            output.extend_from_slice(&buffer[..length]);
            piece(&buffer[..length]);
        }
        let code = loop {
            let ended = running.child.lock().unwrap_or_else(PoisonError::into_inner).try_wait();
            if let Some(status) = ended.expect("a child of this process") {
                break status.code().unwrap_or(143);
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        over(&running, &String::from_utf8_lossy(&output), code);
    });
    started
}
