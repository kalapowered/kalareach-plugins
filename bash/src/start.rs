// SPDX-License-Identifier: Apache-2.0

//! bash reads `.bashrc` in a window, and a login shell reads another file instead.

use kr_plugin::api::Os;
use kr_plugin::api::call::{Answer, StartFile};
use kr_shell::start::{self, Here};

/// A login shell reads only the first of these that is there, so a new one must not hide another.
const LOGIN: [&str; 3] = [".bash_profile", ".bash_login", ".profile"];

pub fn files(shell: &str, os: Os, here: Here) -> Answer {
    // A restricted one may not load a file of another folder.
    if shell == "rbash" {
        return start::none();
    }
    let here = if os == Os::Windows { here.in_git_bash() } else { here };
    let login = || LOGIN.map(|name| here.home(name)).to_vec();
    let bashrc = start::file(vec![here.home(".bashrc")], here.loads("start.bash"));
    let files = match os {
        // Git Bash opens login shells. Most people's file for those loads `.bashrc`, as the one does that
        // Git itself makes. So `.bashrc` is what an open window reads again, and stands last.
        Os::Windows => {
            let login = StartFile {
                made: Some("[ -f ~/.bashrc ] && . ~/.bashrc".to_owned()),
                unless: vec![".bashrc".to_owned()],
                ..start::file(login(), here.loads("start.bash"))
            };
            vec![login, bashrc]
        }
        // Terminal windows on a Mac start login shells too. Plain sh reads `.profile` as well, so they
        // load what suits both, which comes with the plugin of sh and leads back to `start.bash`.
        Os::Mac => vec![bashrc, start::file(login(), here.loads("start.sh"))],
        // The lines of an installation from before 31 December 2026, which has no note of where they
        // are. Goes when nobody has one of those any more.
        _ => vec![StartFile { before: login(), ..bashrc }],
    };
    Answer::StartFiles { files, signs: vec![here.home(".bashrc"), here.home(".bash_profile")] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(root: &str, home: Option<&str>) -> Vec<StartFile> {
        let folders = [("home", r"C:\Users\jo"), ("root", root)];
        let folders = folders.map(|(name, folder)| (name.to_owned(), folder.to_owned())).into();
        let env = home.map(|home| ("HOME".to_owned(), home.to_owned())).into_iter().collect();
        match files("bash", Os::Windows, Here::new(folders, env).unwrap()) {
            Answer::StartFiles { files, .. } => files,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn git_bash_has_a_file_for_windows_and_one_for_logins() {
        let files = asked(r"C:\Users\jo\.kalareach", None);
        assert_eq!(files[1].paths, ["C:/Users/jo/.bashrc"]);
        let line = r#"[ -r "$HOME/.kalareach/shell/start.bash" ] && . "$HOME/.kalareach/shell/start.bash""#;
        assert_eq!((&*files[0].line, &*files[1].line), (line, line));
        assert_eq!(files[0].paths[0], "C:/Users/jo/.bash_profile");
        assert_eq!(files[0].unless, [".bashrc"]);
    }

    #[test]
    fn git_bash_has_its_files_where_home_says() {
        let files = asked(r"C:\Users\jo\.kalareach", Some(r"D:\jo"));
        assert_eq!(files[1].paths, ["D:/jo/.bashrc"]);
        assert!(files[1].line.ends_with(". 'C:/Users/jo/.kalareach/shell/start.bash'"));
    }
}
