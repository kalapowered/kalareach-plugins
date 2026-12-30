# Plugins

What [KalaReach](https://github.com/kalapowered/kalareach) knows about a program is in that program's plugin: its names, how to start it, its buttons, how to read its conversation and how to answer its questions. The program on your computer, `kr`, knows no agent, shell or editor by name. All of our plugins are in this repository. They come with `kr`, and every six hours or so it looks for newer ones, so a new button doesn't have to wait for a new version.

There are two kinds of plugin, and most programs only need the first.

A [file](#a-file-for-your-program) describes a program: what it is called, how it is started and which keys its buttons press. You can write one in ten minutes and use it at once.

A [plugin with code](#a-plugin-with-code) follows the program while it runs. It can show what the program says as a conversation, put its questions on your phone and tell you when it has finished. It is written in Rust and runs in a sandbox. A released `kr` runs only the ones that we have signed, so you try yours in a `kr` that you built yourself, and then send it in.

## A file for your program

This is a whole plugin. It gives GitUI a button for its help:

```toml
version = 2
name = 'GitUI'

[program]
commands = ['gitui']

[screen]
quit = 'q'

[[button]]
id = 'help'
name = 'Help'
hint = 'h'
keys = 'h'
icon = 'help'
```

Save it as `gitui.toml` in the folder `~/.kalareach/plugins` (on Windows `%USERPROFILE%\.kalareach\plugins`), and your phone has the button within a minute, in sessions that are open already too. The name of the file is the plugin's id, in small letters, digits and hyphens. This checks your files and names the line that is wrong:

```sh
kr plugins check ~/.kalareach/plugins
```

A file with a mistake in it isn't used, and `kr plugins` says why. One that is right takes the place of ours for the commands that it names. So if you want to change one of [ours](../programs), begin with a copy of it, and try it before you send it in. The plugins with code can't be replaced in this way. For those, a file with the name of the plugin, such as `claude.toml`, changes only the name, the picture and the Start button.

Nothing in a file runs by itself, but its buttons type into your terminal. So read a file that you got from somebody else before you use it.

### What a file says

At the top:

| Line | What it says | If left out |
|---|---|---|
| `version` | The version of this format, `2`. Files that say `1` still work | needed |
| `name` | The name on your phone | needed |
| `icon` | The [picture](#pictures) on its Start button | `start` |
| `order` | Where that button stands, lower first | `100` |

`[program]` is how `kr` recognises the program, and what it does with the terminal:

| Line | What it says | If left out |
|---|---|---|
| `commands` | The names that it runs under, without `.exe` | needed |
| `agent` | It is a coding agent: listed first, and given files by their path | `false` |
| `stays` | `false` for a program that only runs commands, such as `docker` | `true` |
| `leaves` | With these arguments it prints something and ends | never |
| `shows` | With these arguments it reads what you type, so your phone shows its screen | as `stays` |
| `waits` | With these arguments it is there for you alone and never "working" | as `shows` |
| `takes_value` | Options that take the next word as their value, such as `-p` | none |
| `whole_words` | Its options are whole words behind one dash, such as `-version` | `false` |
| `packages` | Folders of npm or an installer that hold only this program, by their whole names, such as `@maker/program` | none |
| `folders` | Folders in your home folder where it can be installed outside `PATH`, such as `.local/tool/bin` | none |

`kr` goes by the process that runs. For a program written in Python, Node.js or another such language that is the name of its script, with or without the ending. A shell script is only `sh` to it, so it can't have a plugin.

There are a few more lines for programs that start others, such as `sudo`, `npx`, `ssh` and `tmux`. They are described with the [type of the manifest](../api/src/manifest.rs), and our files for those four use them.

`[start]` is its Start button:

| Line | What it says | If left out |
|---|---|---|
| `line` | What it types. `{command}` is the program | `{command}` |
| `ask`, `pick` | It asks for a line first, or offers choices, which go where `{value}` is | neither |
| `offer` | `false`: it has no Start button | `true` |

`[screen]` is what happens while the program is on the screen:

| Line | What it says | If left out |
|---|---|---|
| `text` | `true`: your words are typed without Enter, as for an editor | `false` |
| `cursor` | `false`: a tap doesn't move the cursor | `true` |
| `edits` | `true`: a tap on another line moves the cursor there | `false` |
| `quit` | The keys that leave the program | `<ctrl+d>` |
| `stop` | The key that stops what it does, by its name alone, such as `esc`. `''`: your phone shows no Stop | `ctrl+c` |

Each `[[button]]` needs an `id`, a `name` and `keys`. It can have a `hint` (what the button is in the terminal, such as `^O`), an `icon`, and `ask` or `pick` as above. Your phone remembers a pinned button by its id, so never change one that is in use.

The files in this repository can say more, such as which hooks an agent has. One in your own folder can't, and `kr` leaves it out if it tries. Any program on your computer could write a file there, an agent too, so nothing in it does anything without a tap from you.

### Arguments

`leaves`, `shows` and `waits` take a list of rules, and one that fits is enough. For `shows` and `waits`, `true` and `false` work too. This is from the file for SQLite, where `sqlite3 my.db` waits for you, and `sqlite3 my.db 'select 1'` prints an answer and ends:

```toml
leaves = [{ words_over = 1 }, { has = ['-version', '-help'] }]
```

All that a rule names has to be so:

- `has`: one of these is among the arguments. `-f*` fits everything that begins with `-f`.
- `also`: and one of these.
- `no`: and none of these.
- `first`: the first argument is one of these.
- `words`: there are no more words than this. Options don't count, and neither do their values if `takes_value` names them.
- `words_over`: there are more words than this.
- `shell_after`: the arguments end with a shell, as in `docker exec -it web sh`.

### Keys

Text in angle brackets is a named key, and all other text is typed as it stands. Write `<<` and `{{` for a real `<` and `{`. `{value}` is what you entered or chose. It is always typed as text and can't press a key.

The named keys are `<enter>`, `<esc>`, `<tab>`, `<space>`, `<backspace>`, `<up>`, `<down>`, `<left>`, `<right>`, `<home>`, `<end>`, `<pageup>`, `<pagedown>`, `<insert>`, `<delete>`, `<f1>` to `<f12>`, and combinations such as `<ctrl+o>`, `<alt+f>` and `<shift+tab>`.

`<pause>` waits a moment before the rest. tmux, for one, takes keys that arrive all at once for pasted text, so two of its commands in one button need it: `<ctrl+b>o<pause><ctrl+b>z`.

### Pictures

`icon` is one of these names: `clear`, `command` (a terminal), `compact`, `copy`, `edit` (a pencil), `exit`, `file`, `folder`, `help`, `model`, `new`, `paste`, `plan`, `resume`, `review`, `run`, `save`, `search`, `start`, `stop`, `undo` and `web` (a globe). Where an app has no picture for a name, it shows its plain one or none. A button with `exit` ends the program, so it keeps its place however often it is used.

## A plugin with code

A file can press keys, but it doesn't see what comes of them. A plugin with code does. It is one WebAssembly module, the same file for macOS, Linux and Windows. When its program starts, `kr` starts an instance of it, and that instance hears

- how the screen of its program looks, row by row
- which lines are new in a file that it follows
- what the program's hooks say, if it has some
- what you want from your phone: words, a button, Stop, the answer to a question
- that the program has ended.

It answers with what your phone shows (messages, buttons, questions, "working" and "finished") and with what is to be typed.

### What it may do

By itself it reaches nothing. What it needs is in its manifest under `[allow]`, and `kr` refuses all else:

| Line | What it may do |
|---|---|
| `types` | Type for its own program |
| `config` | Read the folders of its program, each under the variable that can move it |
| `read` | Only these in those folders, because a login may lie beside them |
| `above` | Read what has these names in the session's folder and in every folder above it |
| `run` | Start its own program once more, with one of these lines of arguments |
| `http` | Talk to the server that its own program runs on this computer |
| `memory` | Use this many megabytes, 256 at most. Without it, 64 |

It can always read the session's folder and the files that you sent from your phone, and it has a folder of its own to write in.

No line lets it

- reach the internet, or a server of any other program
- read a file anywhere else, or on another computer
- start any other program
- see a password that you type.

`kr` looks closely at everything that a plugin types. Each time it has to say what the keys are for (a tap, a message, an answer or a Stop of yours) and which rows of the screen it went by. If you have pressed Stop since, or those rows read differently by then, nothing is typed.

No sandbox can stop a plugin that may type for its program from typing "yes" to one of that program's questions. That is why we read the code of each one before we sign it.

A plugin that fails, or takes too much memory or time, is started again. If that keeps happening, `kr` gives it up and your phone shows the program's plain screen. The program and the session don't notice.

### A whole one

`parrot` is a small program that says what you say. Save it in a folder that is on your `PATH`, and make it executable with `chmod +x parrot`.

```python
#!/usr/bin/env python3
# Says what you say. It keeps a log of both in ~/.parrot, or in the folder that PARROT_HOME names, and
# begins a new one each time that it is started.
import os, time

folder = os.environ.get("PARROT_HOME") or os.path.expanduser("~/.parrot")
os.makedirs(folder, exist_ok=True)
log = open(f"{folder}/{os.getpid()}.log", "w", buffering=1)
while True:
    try:
        said = input("> ")
    except EOFError:
        break
    print("you:", said, file=log)
    time.sleep(3)
    print("parrot:", said + "!", file=log)
    print(said + "!")
```

Its plugin shows the log as a conversation, tells you when the parrot has answered, and has one button, which says hello. All of it is in `sdk/examples/parrot` too.

Each plugin with code has a folder of its own in this repository. So fork and clone it, make a folder `parrot` there, and add `"parrot"` to the `members` in the `Cargo.toml` at the top. The folder needs three files. `parrot/Cargo.toml` is the same for every plugin but for the name and what else it uses:

```toml
[package]
name = "kr-parrot"
version.workspace = true
edition.workspace = true
license.workspace = true

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
kr-plugin.workspace = true
```

`parrot/parrot.toml` is the manifest. It says the same things as a file without code, and three more: the `interface` that the plugin was written for, `events`, which lets it see the screen, and under `[allow]` what it needs.

```toml
version = 2
interface = 1
name = 'Parrot'

[program]
commands = ['parrot']

[screen]
events = true

[allow]
types = true
config = { PARROT_HOME = '~/.parrot' }
```

`parrot/src/lib.rs` is the plugin and its test:

```rust
//! The plugin for `parrot`: its log is the conversation, and one button says hello.

use kr_plugin::api::talk::{Said, SessionState, What, Why};
use kr_plugin::api::{Did, On, Shown, Type, Typed, Wish};
use kr_plugin::fs::{Batch, Follow};
use kr_plugin::{Cx, Event, Started, buttons::button, no, now, path, select};

kr_plugin::plugin!(manifest: "../parrot.toml", start: start);

/// Runs once for each parrot, from when it is started until it ends.
async fn start(started: Started) {
    let Started { cx, mut events, start, .. } = started;
    cx.shows(Shown::Messages);
    cx.commands(vec![button("hello", "Say hello", "", "")]);
    // Where the parrot keeps its logs, also if PARROT_HOME has moved them.
    let Some(folder) = start.host.config.get("PARROT_HOME") else { return };
    let log = path::here().join(folder, &format!("{}.log", cx.process().pid));
    let Ok(mut log) = Follow::new(log).open().await else { return };
    loop {
        select! {
            Ok(Some(new)) = log.next() => read(&cx, &new),
            event = events.next() => match event {
                // A tap on a button. There is only one.
                Some(Event::Person { id, wish: Wish::Run { .. }, done, .. }) => {
                    done.send(hello(&cx, id).await);
                }
                // Words and all else: `kr` types them, as it does for any program.
                Some(Event::Person { done, .. }) => done.send(Did::Plain),
                Some(Event::Ended) | None => return,
                Some(_) => {}
            },
        }
    }
}

/// Puts new lines of the log into the conversation. The id of a line is which parrot wrote it, and
/// where: a plugin that was started again reads all of them again, and the ones from before are no
/// news. The number of a process can come again, so the time of its start belongs to it.
fn read(cx: &Cx, new: &Batch) {
    let process = cx.process();
    for (place, line) in new.lines() {
        let id = format!("{}-{}-{place}", process.pid, process.started);
        if cx.has(&id) {
            continue;
        }
        let line = String::from_utf8_lossy(line);
        if let Some(text) = line.strip_prefix("you: ") {
            cx.put(id, What::Said(Said { text: text.to_owned(), files: Vec::new() }));
            cx.state(SessionState::Working { since: now() });
        } else if let Some(text) = line.strip_prefix("parrot: ") {
            cx.put(id, What::Wrote { text: text.to_owned(), writing: false });
            // The phone rings for this, if nobody is looking.
            cx.state(SessionState::Finished { at: now(), failed: false });
        }
    }
}

/// Types "hello" at an empty prompt, and nowhere else.
async fn hello(cx: &Cx, person: u64) -> Did {
    let screen = cx.screen();
    let (prompt, _) = screen.cursor();
    if screen.row(prompt) != ">" {
        return no(Why::NotNow, "The parrot is still busy.");
    }
    // What it is for, and what the screen has to show in the moment in which it is typed.
    let (on, only) = (On::Person { person }, screen.only([prompt]));
    match cx.type_if(b"hello\r", Type { on, only, ..Type::default() }).await {
        Typed::Read => Did::Done,
        Typed::No { .. } => no(Why::NotNow, "The parrot is still busy."),
        _ => Did::Unsure { text: "Look in Terminal: that may have arrived.".to_owned() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kr_plugin::testing::{Kr, program};
    use kr_plugin::time::Duration;

    /// A session with a parrot in it, which waits at its prompt.
    fn parrot() -> Kr {
        let kr = Kr::new(plugin(), program("parrot"));
        let mut kr = kr.config("PARROT_HOME", "/home/me/.parrot").start();
        kr.draw(">");
        kr
    }

    #[test]
    fn the_log_is_the_conversation() {
        let mut kr = parrot();
        let log = format!("/home/me/.parrot/{}.log", program("parrot").process.pid);
        kr.append(&log, "you: good morning\n");
        assert!(matches!(kr.shows.state, Some(SessionState::Working { .. })));
        kr.append(&log, "parrot: good morning!\n");
        assert!(matches!(&kr.items[1].1, What::Wrote { text, .. } if text == "good morning!"));
        let finished = kr.shows.state;
        assert!(matches!(finished, Some(SessionState::Finished { .. })));
        // Another one takes over, which says nothing twice.
        kr.pass(Duration::from_secs(60));
        kr.restart();
        assert_eq!((kr.items.len(), kr.shows.state), (2, finished));
    }

    #[test]
    fn the_button_types_only_at_the_prompt() {
        let mut kr = parrot();
        let tap = kr.run("hello", None);
        assert!(matches!(kr.did(tap), Some(Did::Done)));
        kr.draw("> hello");
        let tap = kr.run("hello", None);
        assert!(matches!(kr.did(tap), Some(Did::No { .. })));
        assert_eq!(kr.all_typed(), "hello\r");
    }
}
```

It is ordinary async Rust with one thread. A module has no clock, no files, no network and no processes of its own. `std::time`, `std::fs`, `std::path`, `std::net`, `std::process` and `std::thread` still compile, and then fail when the module runs. Use what `kr_plugin` has in their place. `./check.sh` finds each of them.

Three things to know before you write your own:

- An item needs an id that comes from the program, never from a counter, and that no other item in the session gets later. `kr` can start a plugin again at any time, and then it reads the log from the beginning. Your phone still has the messages, the buttons and "finished" from before. So say "finished" only for an item that is new, which `cx.has` tells you.
- `Did::Plain` hands something back to `kr`, which then does what it does for a program without code. It types words, but it doesn't put them into the conversation. It doesn't even type them for an agent, because Enter could allow something there, so an agent's plugin types them itself.
- Every wish gets one answer. Say `Did::No` only if surely nothing happened, and `Did::Unsure` if nobody can tell.

### What it can show

`cx.put` puts an item into the conversation, and with the same id it changes that item. These are the kinds of `What`:

| Kind | What it is |
|---|---|
| `Said`, `Wrote`, `Thought` | Your words, the program's, and what an agent thinks before it answers |
| `Ran` | Something that the program did, in one row that opens if there is output |
| `Edited`, `File` | A change to a file with its lines, or a file to open |
| `Plan`, `Todo` | A plan, or a list of steps with what is done |
| `Asked` | A question, and later its answer |
| `Note` | A line from the program or its plugin |

A `Ran` has a `title`, such as "Read notes.txt", and says how it went. Its `icon` is one of the [pictures](#pictures) that buttons have: `command` for a command line, `edit` for a change, `file` for reading one, and `search` or `web` for looking something up. If you leave it empty, the row has the app's plain picture.

`cx.ask` puts a question on your phone. A `Question` has choices, or a field for your words. A `Permission` has Allow and Deny. Its `detail` is exactly what the program wants to do, because that is what you say yes to, and `detail_is` says how to read it:

| `detail_is` | What `detail` holds |
|---|---|
| `Command` | A command line, as it will run |
| `Paths` | Full paths, one on each line, and `old -> new` for a move. Words can follow after an empty line |
| `Text` | Sentences: a plan, or all that a yes lets through |
| `Other` | Anything else |

Your phone then shows a command as a command and a plan as a text, and where there is room for only one line, `kr` can say "Edit a.rs and 1 more".

### Test it

```sh
cargo test -p kr-parrot
```

`Kr` is a `kr` for tests. The test draws the program's screen, writes its files and is the person with the phone. Time costs nothing in it: ten minutes of waiting are over at once. If the plugin does something that the real `kr` refuses, such as typing without saying what for, the test fails and says why. It doesn't look at the manifest, so whether that allows enough shows only in a real `kr`.

Then try it on your phone. The released `kr` runs only modules that we have signed. One that you build yourself, without `--release`, also runs those in its folder `plugins`:

```sh
cargo build --release --target wasm32-unknown-unknown -p kr-parrot
mkdir -p ~/kr-try/plugins
cp target/wasm32-unknown-unknown/release/kr_parrot.wasm ~/kr-try/plugins/parrot.wasm

git clone https://github.com/kalapowered/kalareach ../kalareach
cd ../kalareach
cargo build -p kr
export KR_HOME=~/kr-try
target/debug/kr pair
```

`KR_HOME` gives this `kr` a home of its own, so the one that you use every day isn't touched. Scan the code, and your phone shows this computer a second time. Start a session on it, type `parrot` there and say something. Your words and its answers are messages, and Say hello is among the buttons.

If your plugin isn't there, `target/debug/kr plugins` says why. The lines that it writes with `kr_plugin::info!` are in `~/kr-try/kr.log`. After a change, build and copy the module again, and then restart this `kr` with `target/debug/kr stop` and `target/debug/kr start`.

### What else a plugin can do

`cargo doc -p kr-plugin --open` lists every call. These are good places to see them used:

- `sdk/examples/todo` asks on your phone what its program asks in the terminal, shows what the program did in rows with a picture, and has a button that offers what is on a list at that moment.
- `sdk/examples/small` is for a program with hooks. It keeps your words while the program is busy, has a key of its own for Stop, and lets you allow a command from your phone.
- `claude` follows an agent by its hooks and its transcript, and `opencode` talks to an agent's own server.
- `codex` runs in the place of an agent that is a server and a screen, and starts both.
- `nano` reads all that it knows from the screen.
- `fish` is a shell: how it quotes, what its aliases mean, and the scripts that mark its prompt. These scripts run in every new window, so a new shell comes only with the next version of `kr`.

## Send it in

Make a pull request to this repository. A file goes to `programs/`, and this checks it:

```sh
kr plugins check programs
```

A plugin with code is its folder and a line in three lists: `members` and `[dependencies]` in `Cargo.toml`, and `src/code.rs`. The first of these commands finds a list that you forgot and a mistake in the manifest, and brings `Cargo.lock` up to date, which belongs to the change. The second runs all our checks:

```sh
cargo test -p kr-plugins
./check.sh
```

The first time, you are asked to sign the [contributor agreement](../CLA.md) with a comment.

We read it and try it with the real program. Once it is merged, GitHub builds the module from your source and so do we, and the two have to be the same to the byte. Then we sign it with the key that also signs `kr`, and every `kr` fetches it by itself. Nobody else can sign one, and a released `kr` runs code from nowhere else.

## Licence

Everything here is under [Apache-2.0](../LICENSE), the types and the kit too, and so is what you send in. The crates that it uses need a permissive licence. A plugin that you keep to yourself can have any licence you like: `kr` is under the GPL, with an [exception for plugins](https://github.com/kalapowered/kalareach/blob/main/PLUGIN-EXCEPTION).
