// SPDX-License-Identifier: Apache-2.0

//! The one answer of a plugin that can run something on somebody's computer is how a shell's word is
//! quoted: a folder that somebody else named, a file from a web page. So it is tried with the real
//! shell, a real folder, and names that run something as soon as one sign is read wrongly.

#[cfg(unix)]
use crate::api::Os;
use crate::api::call::{Answer, Call};
use crate::api::{pack, unpack};
use crate::native;
use crate::plugin::Plugin;
use crate::text;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

/// Quotes in every way that a shell has, a backslash, and what would run if a quote were closed or
/// left out. A file name on Windows has no `"` and no backslash.
#[cfg(unix)]
const NAME: &str = "it's \"q\" \\';touch p1;' '; touch p2 ;' $(touch p3) ; touch p4 `touch p5` & touch p6 | $HOME ~ * {a,b} !! %d [1] \u{a3}";
#[cfg(windows)]
const NAME: &str = "it's '; md p1 ;' $(md p2) ; md p3 ; `p4` & md p5 & %PATH% ^ ! [1]";

/// How a shell reads its words.
#[derive(Clone, Copy, PartialEq)]
enum Reads {
    /// Also fish, as far as this goes.
    Posix,
    PowerShell,
    Cmd,
}

struct Shell<'a> {
    plugin: &'a Plugin,
    name: &'a str,
    reads: Reads,
    /// Not the person's own, for what a line says about it.
    home: Option<PathBuf>,
}

/// Has the plugin quote names that would do harm, and the real shell read them. Panics if the shell
/// goes, runs or reads anything else than what was meant. False: this computer doesn't have that
/// shell, so nothing was tried.
pub fn check_quoting(plugin: &Plugin, shell: &str) -> bool {
    let reads = match shell {
        "pwsh" | "powershell" => Reads::PowerShell,
        "cmd" => Reads::Cmd,
        "sh" | "bash" | "zsh" | "fish" | "dash" | "ash" | "ksh" => Reads::Posix,
        other => panic!("nobody has said here how {other} is started for a test"),
    };
    let shell = Shell { plugin, name: shell, reads, home: None };
    if shell.reads(&std::env::temp_dir(), "exit 0").is_none() {
        return false;
    }
    let name = match reads {
        // It takes a backslash for a slash everywhere, so there is no folder to go to.
        Reads::PowerShell => &NAME.replace('\\', ""),
        _ => NAME,
    };
    let base = Folder::new(shell.name);
    let inside = base.0.join(name);
    fs::create_dir_all(&inside).expect("a folder of this name");
    let full = inside.to_str().expect("its path is text");

    let goes = shell.ask(Call::GoTo { shell: shell.name.to_owned(), folder: full.to_owned() });
    let goes = goes.expect("a line that goes to a folder");
    let said = shell.says(&base.0, &format!("{goes}{}", reads.where_am_i()));
    let there = fs::canonicalize(said.trim_end_matches(['\r', '\n']));
    // Windows may give one folder a short name and a long one.
    let is = there.is_ok_and(|there| Some(there) == fs::canonicalize(&inside).ok());
    assert!(is, "{} read {goes} as {said:?}", shell.name);
    base.holds_only(&inside);

    if reads == Reads::PowerShell && cfg!(unix) {
        // It can't go there, and must run nothing all the same.
        let folder = base.0.join(NAME).to_str().expect("text").to_owned();
        if let Some(line) = shell.ask(Call::GoTo { shell: shell.name.to_owned(), folder }) {
            shell.says(&base.0, &line);
            base.holds_only(&inside);
        }
    }
    if reads != Reads::Cmd {
        for word in [name, "", "-n", "a b", "#", "~", "=ls", "@a", "\\"] {
            let quoted = Call::Quote { shell: shell.name.to_owned(), word: word.to_owned() };
            let quoted = shell.ask(quoted).expect("a word");
            let said = shell.says(&base.0, &reads.print(&quoted));
            assert_eq!(said, word, "{} read {quoted} as something else", shell.name);
        }
        // A line end would run the line in two parts, so it has to be written some other way.
        let word = "a\n\tb \u{85}c";
        let quoted = shell.ask(Call::Quote { shell: shell.name.to_owned(), word: word.to_owned() });
        if let Some(quoted) = quoted {
            let said = shell.says(&base.0, &reads.print(&quoted));
            assert_eq!(said, word, "{} read {quoted} as something else", shell.name);
        } else {
            let can = matches!(shell.name, "bash" | "zsh" | "fish");
            assert!(!can, "{} has a way to write a line end", shell.name);
        }
        base.holds_only(&inside);
    }
    #[cfg(unix)]
    shell.runs_what_is_meant(&base, name);
    true
}

/// Has the real shell run the lines that the plugin has for its start files, also with our folder
/// under a name that would do harm. Each has to load a script `start.…` of ours, and to do nothing
/// and say nothing once that is gone. False: this computer doesn't have that shell.
#[cfg(unix)]
pub fn check_start(plugin: &Plugin, shell: &str) -> bool {
    let base = Folder::new(&format!("start-{shell}"));
    let home = base.0.join("home");
    fs::create_dir(&home).expect("a folder in ours");
    let shell = Shell { plugin, name: shell, reads: Reads::Posix, home: Some(home.clone()) };
    if shell.reads(&base.0, "exit 0").is_none() {
        return false;
    }
    for root in [home.join(".kalareach"), base.0.join(NAME)] {
        let scripts = root.join("shell");
        for os in [Os::Mac, Os::Linux] {
            fs::create_dir_all(&scripts).expect("a folder of this name");
            for kind in ["zsh", "bash", "fish", "sh"] {
                let file = scripts.join(format!("start.{kind}"));
                fs::write(file, "printf loaded\n").expect("a script");
            }
            let text = |path: &Path| path.to_str().expect("text").to_owned();
            let folders = [("home", text(&home)), ("root", text(&root))];
            let folders = folders.map(|(name, folder)| (name.to_owned(), folder)).into();
            let env = Default::default();
            let call = Call::StartFiles { shell: shell.name.to_owned(), os, folders, env };
            let answer = native::call(plugin, &pack(&call, &[]).expect("a question is JSON"));
            let Answer::StartFiles { files, .. } = unpack(&answer).expect("an answer").0 else {
                panic!("no start files for {} on {os:?}", shell.name);
            };
            assert!(!files.is_empty(), "no start files for {} on {os:?}", shell.name);
            let loads = |there: bool| {
                for line in files.iter().map(|file| &file.line) {
                    assert!(!line.contains(['\r', '\n']), "{line:?} is more than a line");
                    let ran = shell.reads(&base.0, line).expect("it ran a moment ago");
                    let said = [ran.stdout, ran.stderr].concat();
                    let said = String::from_utf8_lossy(&said);
                    assert_eq!(said, if there { "loaded" } else { "" }, "{line}");
                }
            };
            loads(true);
            fs::remove_dir_all(&root).expect("the folder is there");
            loads(false);
        }
    }
    let all = fs::read_dir(&base.0).expect("the folder is there");
    let names: Vec<_> = all.map(|entry| entry.expect("its name").path()).collect();
    assert_eq!(names, [home], "something ran");
    true
}

impl Shell<'_> {
    fn ask(&self, call: Call) -> Option<String> {
        let answer = native::call(self.plugin, &pack(&call, &[]).expect("a question is JSON"));
        let text = match unpack(&answer).expect("an answer").0 {
            Answer::Text { text } => text,
            Answer::Unknown => return None,
            other => panic!("{other:?} is no answer to {call:?}"),
        };
        // The bash of a Mac takes other bytes for keys at its prompt, where no locale is set.
        assert!(self.name != "bash" || text.is_ascii(), "bash can't read {text} at its prompt");
        // `kr` types none with a key in it.
        Some(text).filter(|text| !text.contains(char::is_control))
    }

    /// Runs a script. None: this shell isn't here.
    fn reads(&self, folder: &Path, script: &str) -> Option<Output> {
        // The `bash` of Windows starts Linux. Git has the other one.
        let git = std::env::var_os("ProgramFiles").filter(|_| cfg!(windows) && self.name == "bash");
        let program = git.map(|at| Path::new(&at).join(r"Git\bin\bash.exe"));
        let mut command = Command::new(program.unwrap_or_else(|| self.name.into()));
        match (self.reads, self.name) {
            // Git Bash halves the backslashes in its arguments, which no line at a prompt goes through.
            (Reads::Posix, "bash") if cfg!(windows) => {
                command.env("KR_SCRIPT", script);
                command.args(["--norc", "--noprofile", "-c", "eval \"$KR_SCRIPT\""])
            }
            (Reads::Posix, "bash") => command.args(["--norc", "--noprofile", "-c", script]),
            (Reads::Posix, "zsh") => command.args(["-f", "-c", script]),
            (Reads::Posix, "fish") => command.args(["--no-config", "-c", script]),
            (Reads::Posix, _) => command.args(["-c", script]),
            (Reads::PowerShell, _) => {
                let script: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
                command.args(["-NoProfile", "-NonInteractive", "-EncodedCommand"]);
                command.arg(text::base64(&script))
            }
            #[cfg(windows)]
            (Reads::Cmd, _) => {
                use std::os::windows::process::CommandExt;
                // `/s` takes the outer quotes off and reads the rest as it stands.
                command.raw_arg(format!("/d /s /c \"{script}\""))
            }
            #[cfg(not(windows))]
            (Reads::Cmd, _) => return None,
        };
        if let Some(home) = &self.home {
            command.env("HOME", home);
        }
        command.current_dir(folder).output().ok()
    }

    fn says(&self, folder: &Path, script: &str) -> String {
        let ran = self.reads(folder, script).expect("it ran a moment ago");
        String::from_utf8_lossy(&ran.stdout).into_owned()
    }

    /// A program of this name runs, and nothing else does.
    #[cfg(unix)]
    fn runs_what_is_meant(&self, base: &Folder, name: &str) {
        use std::os::unix::fs::PermissionsExt;
        let folder = base.0.join(name);
        let program = folder.join(name);
        fs::write(&program, "#!/bin/sh\nprintf ran").expect("a program of this name");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("it may run");
        let path = program.to_str().expect("text").to_owned();
        let line = self.ask(Call::ToRun { shell: self.name.to_owned(), program: path });
        let line = line.expect("a line that runs a program");
        assert_eq!(self.says(&base.0, &line), "ran", "{} read {line} differently", self.name);
        fs::remove_file(&program).expect("the program is there");
        base.holds_only(&folder);
    }
}

impl Reads {
    /// What comes behind a line and says where the shell is then.
    fn where_am_i(self) -> &'static str {
        match self {
            // Git Bash has names of its own for the drives.
            Reads::Posix if cfg!(windows) => "\npwd -W",
            Reads::Posix => "\nprintf %s \"$PWD\"",
            Reads::PowerShell => "\n[Console]::Write($PWD.ProviderPath)",
            Reads::Cmd => " && cd",
        }
    }

    fn print(self, word: &str) -> String {
        match self {
            Reads::PowerShell => format!("[Console]::Write({word})"),
            _ => format!("printf %s {word}"),
        }
    }
}

/// Is gone with this.
struct Folder(PathBuf);

impl Folder {
    fn new(shell: &str) -> Folder {
        // The tests of a file run side by side in one process.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("kr-quoting-{shell}-{}-{count}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).expect("a folder for a test");
        // On Windows that gives a path which begins with `\\?\`, and cmd can't go to one.
        #[cfg(unix)]
        let folder = folder.canonicalize().expect("it is there");
        Folder(folder)
    }

    fn holds_only(&self, inside: &Path) {
        let names = |folder: &Path| -> Vec<_> {
            let all = fs::read_dir(folder).expect("the folder is there");
            all.map(|entry| entry.expect("its name").path()).collect()
        };
        assert_eq!(names(&self.0), [inside], "something ran");
        assert!(names(inside).is_empty(), "something ran in the folder");
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
