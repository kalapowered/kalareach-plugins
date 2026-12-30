// SPDX-License-Identifier: Apache-2.0

//! What a shell reads when it starts, and our one line in it.

use crate::posix;
use kr_plugin_api::call::{Answer, StartFile};
use std::collections::BTreeMap;

/// Where things are on this computer, as `kr` says it with its question.
pub struct Here {
    home: String,
    root: String,
    env: BTreeMap<String, String>,
}

impl Here {
    pub fn new(
        mut folders: BTreeMap<String, String>,
        env: BTreeMap<String, String>,
    ) -> Option<Here> {
        Some(Here { home: folders.remove("home")?, root: folders.remove("root")?, env })
    }

    /// For Git Bash, whose home folder is what `HOME` says, and which writes paths with slashes.
    pub fn in_git_bash(mut self) -> Here {
        let home = self.env.remove("HOME").unwrap_or(self.home);
        let slashes = |path: String| path.replace('\\', "/");
        Here { home: slashes(home), root: slashes(self.root), env: self.env }
    }

    /// A file of the person's.
    pub fn home(&self, name: &str) -> String {
        format!("{}/{name}", self.home.trim_end_matches('/'))
    }

    /// The folder that a variable of the person's names.
    pub fn named_by(&self, variable: &str) -> Option<&str> {
        self.env.get(variable).map(String::as_str).filter(|folder| folder.starts_with('/'))
    }

    /// One of our scripts, as a word that sh, zsh, bash and fish read alike.
    pub fn script(&self, name: &str) -> String {
        // Written with `$HOME`, so that dotfiles that move between machines keep working.
        if self.root == self.home(".kalareach") {
            return format!("\"$HOME/.kalareach/shell/{name}\"");
        }
        posix::quote(&format!("{}/shell/{name}", self.root))
    }

    /// The line that loads the rest. It does nothing and says nothing when `kr` is gone.
    pub fn loads(&self, name: &str) -> String {
        let script = self.script(name);
        format!("[ -r {script} ] && . {script}")
    }
}

/// The first of these files that is there gets this line.
pub fn file(paths: Vec<String>, line: String) -> StartFile {
    StartFile { paths, line, made: None, unless: vec![], after: vec![], ends: None }
}

/// Of a shell that has no lines of ours here.
pub fn none() -> Answer {
    Answer::StartFiles { files: vec![], signs: vec![] }
}
