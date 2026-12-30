// SPDX-License-Identifier: Apache-2.0

//! An OpenCode that we can't follow: which version it is, and what brings one that we can. npm
//! still installs version 1 under its old name, so many have it.

use kr_plugin::api::Run;
use kr_plugin::process;

/// What a person is to be told, where this is an OpenCode of another version than 2. `real` is
/// where the program is: what a package manager puts in PATH is often a link to it.
pub async fn other(real: &str, folder: &str) -> Option<String> {
    let run = Run {
        args: vec!["--version".to_owned()],
        folder: folder.to_owned(),
        within: 10_000,
        ..Run::default()
    };
    let said = process::output(run, &[]).await.ok()?;
    let version = version(std::str::from_utf8(&said.bytes).ok()?)?.to_owned();
    if version.starts_with("2.") {
        return None;
    }
    Some(words(&version, &real.replace('\\', "/")))
}

/// The number in what `--version` prints: "1.19.6", or "opencode v2.7.0".
fn version(said: &str) -> Option<&str> {
    let mut words = said.split_whitespace().map(|word| word.trim_start_matches('v'));
    words.find(|word| word.starts_with(|c: char| c.is_ascii_digit()) && word.contains('.'))
}

/// `path`: where the program is, which says how it was installed.
fn words(version: &str, path: &str) -> String {
    let start = format!(
        "KalaReach needs OpenCode 2. This is {version}, so its questions stay in the terminal."
    );
    // As opencode.ai says for each, and the old one first out of the way: both are `opencode`.
    // One a line: to cmd.exe a ";" is no end of a command, and npm would remove what follows it.
    let command = if path.contains("/.bun/") {
        "bun remove -g opencode-ai\nbun install -g --trust @opencode/cli"
    } else if path.contains("pnpm") {
        "pnpm remove -g opencode-ai\npnpm add -g --allow-build=@opencode/cli @opencode/cli"
    } else if path.contains("/Cellar/opencode/") {
        "brew uninstall opencode\nbrew install anomalyco/tap/opencode-v2"
    } else if path.contains("/lib/node_modules/opencode-ai/") || path.ends_with("/npm/opencode.cmd")
    {
        "npm uninstall -g opencode-ai\nnpm install -g @opencode/cli"
    } else if path.contains("/.opencode/bin/") {
        "curl -fsSL https://opencode.ai/v2/install | bash"
    } else {
        return format!("{start} opencode.ai/docs says how to get version 2.");
    };
    format!(
        "{start} To get version 2, run these on the computer, then start OpenCode again:\n{command}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_to_get_the_version_that_we_show() {
        assert_eq!(version("1.19.6\n"), Some("1.19.6"));
        assert_eq!(version("opencode v2.7.0\n"), Some("2.7.0"));
        assert_eq!(version("Usage: opencode"), None);
        for (path, starts) in [
            ("/usr/lib/node_modules/opencode-ai/bin/opencode.exe", "npm uninstall"),
            ("C:/Users/a/AppData/Roaming/npm/opencode.cmd", "npm uninstall"),
            ("/home/a/.bun/install/global/node_modules/opencode-ai/bin/opencode", "bun remove"),
            ("/home/a/.local/share/pnpm/opencode", "pnpm remove"),
            ("/opt/homebrew/Cellar/opencode/1.19.6/bin/opencode", "brew uninstall"),
            ("/home/a/.opencode/bin/opencode", "curl -fsSL https://opencode.ai/v2/install"),
        ] {
            let said = words("1.19.6", path);
            assert!(
                said.lines().nth(1).is_some_and(|command| command.starts_with(starts)),
                "{said}"
            );
        }
        assert!(!words("1.19.6", "/npm/opencode.cmd").contains(';'));
        assert!(words("1.0.0", "/usr/local/bin/opencode").ends_with("to get version 2."));
    }
}
