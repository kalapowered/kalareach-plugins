// SPDX-License-Identifier: Apache-2.0

use kr_plugin::api::Os;
use kr_plugin::api::call::{Answer, Call};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What each PowerShell on this computer says to a script. Nothing of it may be an error.
fn said(script: &str) -> Vec<String> {
    said_in(Path::new("."), script)
}

fn said_in(folder: &Path, script: &str) -> Vec<String> {
    let mut all = Vec::new();
    for shell in ["pwsh", "powershell"] {
        let options = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command"];
        let Ok(ran) = Command::new(shell).args(options).arg(script).current_dir(folder).output()
        else {
            continue;
        };
        let errors = String::from_utf8_lossy(&ran.stderr);
        assert!(errors.is_empty(), "{shell} says {errors} to {script}");
        all.push(String::from_utf8_lossy(&ran.stdout).trim().replace("\r\n", "\n"));
    }
    // Not every computer has one. Where the tests count it has to be there.
    assert!(!all.is_empty() || std::env::var_os("CI").is_none(), "no PowerShell on this computer");
    all
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("kr-{name}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// The line for the profile of a person whose `~/.kalareach` is somewhere else.
fn line(root: &str) -> String {
    let folders =
        [("home", r"C:\Users\jo"), ("documents", r"C:\Users\jo\Documents"), ("root", root)];
    let folders = folders.map(|(name, folder)| (name.to_owned(), folder.to_owned())).into();
    let (shell, env) = ("pwsh".to_owned(), Default::default());
    let call = Call::StartFiles { shell, os: Os::Windows, folders, env };
    match (kr_powershell::plugin().call)(call) {
        Answer::StartFiles { mut files, .. } => files.remove(0).line,
        other => panic!("{other:?}"),
    }
}

/// One of our scripts, with something in place of its placeholders.
fn filled(script: &str, into: &Path) -> PathBuf {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("scripts/{script}.ps1"));
    let text = fs::read_to_string(file).unwrap();
    let text = text.replace("{root}", "'a'").replace("{kr}", "'a'").replace("{bin}", "'a'");
    let filled = into.join(format!("{script}.ps1"));
    fs::write(&filled, text.replace("{hides}", "'a' 'B=c'")).unwrap();
    filled
}

/// The placeholders are words, so a script with others in their place reads alike.
#[test]
fn powershell_can_read_our_scripts() {
    for script in ["join", "marks", "start", "window"] {
        let filled = filled(script, &folder("reads"));
        let read = format!(
            "$e = $null; $null = [Management.Automation.Language.Parser]::ParseFile('{}', [ref]$null, \
             [ref]$e); $e",
            filled.display()
        );
        assert!(said(&read).iter().all(String::is_empty), "{script}: {:?}", said(&read));
    }
    fs::remove_dir_all(folder("reads")).unwrap();
}

#[test]
fn a_session_starts_in_a_folder_with_brackets() {
    let folder = folder("starts [1]");
    let marks = filled("marks", &folder);
    let script = format!(". '{}'; $PWD.ProviderPath", marks.display());
    for said in said_in(&folder, &script) {
        // Windows may give one folder a short name and a long one.
        assert_eq!(fs::canonicalize(&said).ok(), fs::canonicalize(&folder).ok(), "{said}");
    }
    fs::remove_dir_all(&folder).unwrap();
}

const FORBIDDEN: &str = "$ExecutionContext.SessionState.LanguageMode = 'ConstrainedLanguage'";

#[test]
fn the_line_is_quiet_without_our_script() {
    let line = line(r"C:\it's not here");
    for before in ["''", FORBIDDEN] {
        assert!(said(&format!("{before}; {line}; 'end'")).iter().all(|said| said == "end"));
    }
}

/// It would be an error in every window of somebody whose company forbids
/// that.
#[test]
#[cfg(windows)]
fn the_line_loads_our_script_unless_that_is_forbidden() {
    let root = folder("it's a start");
    fs::create_dir_all(root.join("shell")).unwrap();
    fs::write(root.join(r"shell\start.ps1"), "'loaded'").unwrap();
    let line = line(root.to_str().unwrap());
    assert!(said(&format!("{line}; 'end'")).iter().all(|said| said == "loaded\nend"));
    assert!(said(&format!("{FORBIDDEN}; {line}; 'end'")).iter().all(|said| said == "end"));
    fs::remove_dir_all(&root).unwrap();
}

/// zoxide and others put their own command under the name `cd`.
#[test]
fn it_goes_to_a_folder_past_the_persons_own_cd() {
    let folder = folder("goes [1]");
    let go = Call::GoTo { shell: "pwsh".to_owned(), folder: folder.to_str().unwrap().to_owned() };
    let Answer::Text { text } = (kr_powershell::plugin().call)(go) else { panic!("no line") };
    let mine =
        "function mine { throw 'mine' }; Set-Alias cd mine -Option AllScope -Scope Global -Force";
    for said in said(&format!("{mine}; {text}; $PWD.ProviderPath")) {
        // Windows may give one folder a short name and a long one.
        assert_eq!(fs::canonicalize(&said).ok(), fs::canonicalize(&folder).ok(), "{said}");
    }
    fs::remove_dir_all(&folder).unwrap();
}
