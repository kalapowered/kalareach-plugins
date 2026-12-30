// SPDX-License-Identifier: Apache-2.0

//! The profile that a PowerShell in a console loads. Editors' own load another one.

use crate::quote;
use kr_plugin::api::Os;
use kr_plugin::api::call::{Answer, StartFile};
use std::collections::BTreeMap;

pub fn files(shell: &str, os: Os, folders: &BTreeMap<String, String>) -> Answer {
    if os != Os::Windows {
        return Answer::StartFiles { files: Vec::new(), signs: Vec::new() };
    }
    let folder = |name: &str| folders.get(name).map(|folder| folder.trim_end_matches('\\'));
    let (Some(home), Some(documents), Some(root)) =
        (folder("home"), folder("documents"), folder("root"))
    else {
        return Answer::Unknown;
    };
    let own = if shell == "powershell" { "WindowsPowerShell" } else { "PowerShell" };
    let file = StartFile {
        paths: vec![format!(r"{documents}\{own}\Microsoft.PowerShell_profile.ps1")],
        line: line(home, root),
        after: ["\u{feff}", "using "].map(str::to_owned).to_vec(),
        comment: Some(("<#".to_owned(), "#>".to_owned())),
        ends: Some("\r\n".to_owned()),
        ..StartFile::default()
    };
    Answer::StartFiles { files: vec![file], signs: Vec::new() }
}

/// The one line that loads the rest. It does nothing and says nothing when `kr` is gone, and in the
/// constrained language that some companies set, where our scripts can't run. Every PowerShell
/// that a script starts runs it too, so it uses no cmdlet: the first loads a module.
fn line(home: &str, root: &str) -> String {
    // Written with a variable, so that a profile that follows somebody to another computer works.
    // Not `$HOME`: in Windows PowerShell that is the drive that a company gives its people, where
    // there is one, and our folder isn't there.
    let file = if root == format!(r"{home}\.kalareach") {
        r#""$env:USERPROFILE\.kalareach\shell\start.ps1""#.to_owned()
    } else {
        quote(&format!(r"{root}\shell\start.ps1"))
    };
    format!(
        "if ($ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage' -and \
         [IO.File]::Exists({file})) {{ . {file} }}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(shell: &str, root: &str) -> StartFile {
        let folders = [("home", r"C:\Users\jo"), ("documents", r"D:\Papers"), ("root", root)];
        let folders = folders.map(|(name, folder)| (name.to_owned(), folder.to_owned())).into();
        match files(shell, Os::Windows, &folders) {
            Answer::StartFiles { mut files, .. } => files.remove(0),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn each_of_the_two_has_a_profile_where_the_documents_are() {
        let root = r"C:\Users\jo\.kalareach";
        let five = r"D:\Papers\WindowsPowerShell\Microsoft.PowerShell_profile.ps1";
        assert_eq!(asked("powershell", root).paths, [five]);
        let seven = r"D:\Papers\PowerShell\Microsoft.PowerShell_profile.ps1";
        assert_eq!(asked("pwsh", root).paths, [seven]);
    }

    #[test]
    fn the_line_moves_with_the_person_and_quotes_another_folder() {
        assert!(asked("pwsh", r"C:\Users\jo\.kalareach").line.ends_with(
            r#"::Exists("$env:USERPROFILE\.kalareach\shell\start.ps1")) { . "$env:USERPROFILE\.kalareach\shell\start.ps1" }"#
        ));
        assert!(asked("pwsh", r"D:\it's").line.ends_with(r"{ . 'D:\it''s\shell\start.ps1' }"));
    }
}
