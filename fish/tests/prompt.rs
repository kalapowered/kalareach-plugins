// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// At a prompt fish sends these two events itself, and draws the prompt in between.
const FISH: &str = "
    function at_prompt; emit fish_prompt; fish_prompt; echo; end
    function types; emit fish_preexec $argv[1]; eval $argv[1]; emit fish_postexec $argv[1]; at_prompt; end
";

struct Ran {
    home: PathBuf,
    /// Without what the marks say of this session.
    said: String,
}

/// Our marks in a fish with a folder of its own, and then these lines. None: no fish on this computer.
fn run(name: &str, lines: &str) -> Option<Ran> {
    let home = std::env::temp_dir().join(format!("kr-fish-{name}-{}", std::process::id()));
    fs::create_dir_all(home.join(".config/fish/functions")).expect("a folder of our own");
    let marks = include_str!("../scripts/marks.fish")
        .replace("{hides}", "")
        .replace("{root}", home.to_str().expect("text"))
        .replace("{kr}", "true");
    let ran = Command::new("fish")
        .args(["--no-config", "-c", &format!("{marks}{FISH}{lines}")])
        .env_clear()
        .envs(std::env::var_os("PATH").map(|path| ("PATH", path)))
        .envs([("HOME", home.as_os_str()), ("KR_SESSION", "s".as_ref())])
        .current_dir(&home)
        .output();
    let Ok(ran) = ran else {
        fs::remove_dir_all(&home).expect("the folder is there");
        // Not every computer has it. Where the tests count it has to be there.
        assert!(std::env::var_os("CI").is_none(), "no fish on this computer");
        return None;
    };
    assert_eq!(String::from_utf8_lossy(&ran.stderr), "");
    let said = String::from_utf8_lossy(&ran.stdout).replace(";aid=s", "");
    Some(Ran { home, said: said.replace(";aside=1;wipe=1", "") })
}

impl Ran {
    /// How often this stands right before the mark that ends a prompt.
    fn prompts(&self, text: &str) -> usize {
        self.said.matches(&format!("\x1b]133;A\x07{text}\x1b]133;B\x07\n")).count()
    }

    fn file(&self, name: &str) -> String {
        fs::read_to_string(self.home.join(name)).unwrap_or_default()
    }
}

impl Drop for Ran {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

/// The mark behind a prompt puts no line between the prompt and the command, and the prompt hears what
/// fish tells it.
#[test]
fn a_prompt_looks_as_it_does_without_us() {
    let lines = r#"
        function fish_prompt; echo "$status $pipestatus>"; end
        at_prompt
        types 'function fish_prompt; echo; echo above; echo below; echo; end'
        types 'function fish_prompt; echo "last$argv"; end'
        types 'function fish_prompt; end'
        types 'function fish_prompt; echo "$status $pipestatus $argv>"; end'
        false | true
        fish_prompt
        false
        fish_prompt --final-rendering
    "#;
    let Some(ran) = run("looks", lines) else { return };
    for text in ["0 0>", "\nabove\nbelow\n", "last", ""] {
        assert!(ran.prompts(text) > 0, "{text:?}: {:?}", ran.said);
    }
    let end = "\x1b]133;B\x07";
    let two = format!("\n0 1 0 >{end}1 1 --final-rendering>{end}");
    assert!(ran.said.ends_with(&two), "{:?}", ran.said);
}

/// What saves, shows or edits the prompt finds the person's own one, and never ours, which is an error
/// in every window without `kr`.
#[test]
fn a_prompt_that_is_saved_is_the_persons_own() {
    let lines = r"
        function fish_prompt; echo mine; end
        at_prompt
        types 'funcsave fish_prompt >/dev/null'
        cp .config/fish/functions/fish_prompt.fish first
        alias save funcsave
        types 'function fish_prompt; echo other; end'
        types 'save fish_prompt >/dev/null'
        types 'functions fish_prompt >shown'
        # Before fish 3.5, `read` sends this event, and `fish_config prompt save` asks with it.
        types 'emit fish_prompt; functions fish_prompt >asked'
        function fish_config; functions fish_prompt >saved; end
        types 'true; and fish_config prompt save'
        types true
        # The last step of `tide configure`.
        function tide; sed -i.old s/other/third/ (functions --details fish_prompt); source (functions --details fish_prompt); end
        types 'source ~/.config/fish/functions/fish_prompt.fish'
        types 'tide reload'
        types true
    ";
    let Some(ran) = run("saved", lines) else { return };
    let files = [
        ("first", "echo mine"),
        (".config/fish/functions/fish_prompt.fish", "echo third"),
        ("shown", "echo other"),
        ("asked", "echo other"),
        ("saved", "echo other"),
    ];
    for (file, own) in files {
        let text = ran.file(file);
        assert!(text.contains(own) && !text.contains("__kr"), "{file}: {text}");
    }
    assert_eq!(
        ["mine", "other", "third"].map(|text| ran.prompts(text)),
        [2, 7, 2],
        "{:?}",
        ran.said
    );
}

/// The `activate.fish` of a Python venv keeps a copy of the prompt, which is ours, and puts a prompt
/// there that calls it.
#[test]
fn a_prompt_can_call_the_one_before() {
    let activate = "functions -c fish_prompt before
        function fish_prompt; set -l was $status; echo -n '(venv) '; echo \"exit $was\" | source; before; end
        function deactivate; functions -e fish_prompt; functions -c before fish_prompt; functions -e before; end";
    let lines = format!(
        "
        echo '{}' >activate
        function fish_prompt; echo \"mine $status\"; end
        at_prompt
        types 'source activate'
        types true
        false
        fish_prompt
        types deactivate
        types true
        false
        fish_prompt
    ",
        activate.replace('\'', "\\'")
    );
    let Some(ran) = run("venv", &lines) else { return };
    assert_eq!(["mine 0", "(venv) mine 0"].map(|text| ran.prompts(text)), [3, 2], "{:?}", ran.said);
    for failed in ["\n(venv) mine 1\x1b]133;B\x07", "\nmine 1\x1b]133;B\x07"] {
        assert_eq!(ran.said.matches(failed).count(), 1, "{failed:?}: {:?}", ran.said);
    }
}

/// Ctrl+C in the moment after a command ends the two events behind it.
#[test]
fn a_prompt_without_its_events_has_all_its_marks() {
    for command in ["true", "find . -type f", "git commit -m 'of this type'"] {
        let lines = format!(
            "
            function fish_prompt; echo mine; end
            at_prompt
            emit fish_preexec \"{command}\"
            fish_prompt
        "
        );
        let Some(ran) = run("marks", &lines) else { return };
        let marks = "mine\x1b]133;D;130\x07\x1b]133;A\x07\x1b]133;B\x07";
        assert!(ran.said.ends_with(marks), "{command}: {:?}", ran.said);
    }
}
