# Plugins

Each [KalaReach](https://github.com/kalapowered/kalareach) plugin tells it about a program: how it is called, how to run it, its buttons, how to show its conversation and answer its questions. `kr`, the program on your machine, knows about agents, shells and editors only what their plugins say. This repository contains all our plugins. They are shipped with `kr`, and `kr` checks for updates to them every six hours or so, so that new buttons don't have to wait for a new version.

There are two types of plugin, and most programs just need the first.

A [file](#a-file-for-your-program) tells KalaReach what a program is called, how to run it, and what keys its buttons press. You can write one in ten minutes and start using it right away.

A [plugin with code](#a-plugin-with-code) tracks the running program, showing what it says as a conversation, asking its questions on your phone and telling you when it is done. It is written in Rust, and runs in a sandbox. When you are using a released `kr`, only those that we have signed will run, so you test yours with a `kr` that you built yourself, and then send it in.

## A file for your program

Here is a complete plugin, which adds a button for the help in GitUI:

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

Put it in `~/.kalareach/plugins` (on Windows `%USERPROFILE%\.kalareach\plugins`) as `gitui.toml`, and within a minute you will see the button on your phone, including in sessions that are already open. The plugin's id is the name of the file, in small letters, digits and hyphens. This will check your files and tell you the line that is wrong:

```sh
kr plugins check ~/.kalareach/plugins
```

A file with a mistake in it is not used, and `kr plugins` will tell you why. One that is correct will replace ours for the commands that it names. So if you want to change one of [ours](../programs), start with a copy of it, and test it before sending it in. Plugins with code cannot be replaced like this. For those, a file with the name of the plugin, such as `claude.toml`, can change only the name, the picture and the Start button.

Although nothing in a file runs by itself, its buttons will type into your terminal. So if you get a file from somebody else, read it before using it.

### What a file says

At the top:

| Line | What it says | If left out |
|---|---|---|
| `version` | The version of this format, `2`. Files that say `1` still work | needed |
| `name` | The name on your phone | needed |
| `icon` | The [picture](#pictures) on its Start button | `start` |
| `order` | Where that button stands, lower first | `100` |

`[program]` tells `kr` how to recognise the program, and what it does with the terminal:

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

Some more lines are for programs that run other programs, like `sudo`, `npx`, `ssh` and `tmux`. They are described with the [type of the manifest](../api/src/manifest.rs), and our files for those four use them.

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
| `stop_while` | A list of words. Your phone shows Stop only while the line with the cursor has one of them | Stop is always there |

Each `[[button]]` needs an `id`, a `name` and `keys`. It can have a `hint` (what the button is in the terminal, such as `^O`), an `icon`, and `ask` or `pick` as above. Your phone remembers a pinned button by its id, so never change one that is in use.

Files in this repository can say more, such as what hooks an agent has. One in your own folder can't, and `kr` leaves it out if it tries. Any program on your computer could write a file there, an agent too, so nothing in it does anything without a tap from you.

### Arguments

`leaves`, `shows` and `waits` take a list of rules, and one that fits is enough. For `shows` and `waits`, `true` and `false` work too. This is from the file for SQLite, where `sqlite3 my.db` waits for you, and `sqlite3 my.db 'select 1'` prints an answer and ends:

```toml
leaves = [{ words_over = 1 }, { has = ['-version', '-help'] }]
```

All that a rule names has to be so:

- `has`: one of these is among the arguments. `-f*` fits everything that begins with `-f`.
- `also`: and one of these.
- `no`: and none of these.
- `first`: the first argument is one of these. If `takes_value` names the options that have a value, the first word behind them counts too, as in `codex -m gpt login`.
- `words`: there are no more words than this. Options don't count, and neither do their values if `takes_value` names them.
- `words_over`: there are more words than this.
- `shell_after`: the arguments end with a shell, as in `docker exec -it web sh`.

### Keys

Text in angle brackets is a named key, and all other text is typed as it stands. Write `<<` and `{{` for a real `<` and `{`. `{value}` is what you entered or chose. It is always typed as text and can't press a key.

The named keys are `<enter>`, `<esc>`, `<tab>`, `<space>`, `<backspace>`, `<up>`, `<down>`, `<left>`, `<right>`, `<home>`, `<end>`, `<pageup>`, `<pagedown>`, `<insert>`, `<delete>`, `<f1>` to `<f12>`, and combinations such as `<ctrl+o>`, `<alt+f>` and `<shift+tab>`.

`<pause>` waits a moment before the rest. tmux, for one, takes keys that arrive all at once for pasted text, so two of its commands in one button need it: `<ctrl+b>o<pause><ctrl+b>z`.

### Pictures

`icon` is one of these names: `boost` (a bolt), `clear`, `command` (a terminal), `compact`, `context`, `copy`, `edit` (a pencil), `effort`, `exit`, `file`, `folder`, `help`, `model`, `new`, `paste`, `permissions` (a shield), `plan`, `resume`, `review`, `run`, `save`, `search`, `start`, `stop`, `undo`, `usage` and `web` (a globe). Where an app has no picture for a name, it shows its plain one or none. A button with `exit` ends the program, so it keeps its place however often it is used.

## A plugin with code

A file can press keys, but it doesn't see what comes of them. A plugin with code does. It is one WebAssembly module, the same file for macOS, Linux and Windows. When its program starts, `kr` starts an instance of it, and that instance hears

- What the UI of its program looks like, line by line
- What has been added to a file it is watching
- Messages from the program's hooks, if it has any
- Your input from your phone: text, a button, Stop, a reply
- That its program has ended.

It replies with output to your phone (messages, buttons, questions, "working" and "finished") and input to type.

### What it may do

It has no access to anything except what is listed as `[allow]` in its manifest, and `kr` blocks all else:

| Line | What it may do |
|---|---|
| `types` | Input for its program |
| `config` | Read access to its program's folders (each under the variable that can move it) |
| `read` | Only these in those folders (in case there are credentials there) |
| `above` | Files with these names in the working folder for its program, or any parent folder |
| `run` | Running its program again with one of these lines of arguments |
| `http` | Access to the server that its program runs on this machine |
| `memory` | This many megabytes, should it require more than most |

It always has read access to the working folder for its program, the session folder and the files you have uploaded from your phone, and has its own folder to write in.

It cannot

- access the internet or any other server
- access any other files, or anything on another machine
- run any other programs
- see any passwords you enter.

`kr` inspects all input from plugins. They must report what the keys are for (your taps, messages, replies and Stops) and which lines of the screen they have seen. If you have pressed Stop since, or the lines have changed, nothing will be sent. Similarly, a hook that waits for a yes or no only gets one after you have given it.

Plugins which are allowed to send input for their programs can always answer "yes" to their questions and sandboxing can't prevent this. So we review their code before signing them.

Plugins which crash or consume excessive memory or time are restarted. When this doesn't help, `kr` stops trying and the program's normal UI is shown on your phone. Neither the program nor the session is aware of this.

### A whole one

Here is a simple program `parrot` which repeats what you tell it. You can put it in a folder on your `PATH`, and use `chmod +x parrot` to make it executable.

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

There is also a plugin for it which displays the log as a conversation, shows when the parrot has responded, and has a button to say hello. You can also find everything in `sdk/examples/parrot`.

Plugins with code are kept in their own folders in this repository. Fork and clone it, create a folder `parrot` and add `"parrot"` to the `members` in the top-level `Cargo.toml`. Three files are required. The contents of `parrot/Cargo.toml` is the same for all plugins except for the name and dependencies:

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

The manifest is `parrot/parrot.toml`. In addition to the contents for plugins without code, it specifies the `interface` the plugin was written for, `events` so that it can watch the screen, and its requirements as `[allow]`. The interface specifies everything that can be communicated between `kr` and a plugin, and its version is currently 1. `kr` accepts plugins written for earlier versions, for as long as this is possible.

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

The plugin, with a test, is in `parrot/src/lib.rs`:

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

This is plain single-threaded async Rust. The module has no clock, files, network or processes; `std::time`, `std::fs`, `std::path`, `std::net`, `std::process` and `std::thread` all still compile but will not work when used. Instead, use what `kr_plugin` offers. `./check.sh` looks for each.

Before writing one, consider:

- Items must have ids that come from the program, not from a counter, and must never be used for a different item in a session. `kr` may restart your plugin at any time, reading the log from the start, while your phone keeps any items, buttons and "finished" that have been seen. So use "finished" only on new items, for which you can check with `cx.has`.
- `Did::Plain` hands something back to `kr`, which will take the action it would for a program without code: while it will type text, it will not add it to the conversation. It will not even type it for an agent, since that could permit something by pressing Enter; the agent's plugin does that itself.
- For each wish, there should be a single reply; use `Did::No` only when you know nothing happened, and `Did::Unsure` when it cannot be known.

### What it can show

With `cx.put` an item can be added to the conversation, or updated by using the same id. The `What` types are:

| Kind | What it is |
|---|---|
| `Said`, `Wrote`, `Thought` | Your own and the program's text and an agent's pre-answer thoughts |
| `Ran` | An action the program took, as a row that can be expanded to show output |
| `Edited`, `File` | An edit, showing lines, or a file to view |
| `Plan`, `Todo` | A plan, or a set of steps showing progress |
| `Asked` | A question, with the answer when you have one |
| `Note` | A line from the program or plugin |

A `Ran` has a `title` like "Read notes.txt" and says how it went. Set `icon` to the same [images](#pictures) used for buttons: `command` for running a command, `edit` for editing, `file` for reading a file, and `search` or `web` for finding something. Without one, the row will show the app's plain icon. If the output is text to read and not something a program printed, set `words`: the phone then shows it as Markdown, from its start.

`cx.notify` adds the program's words to the conversation and sends them to your phone as a notification, for news that needs no answer. For words that are already in the conversation, `cx.notify_only` sends just the notification.

`cx.ask` can ask you something on your phone. `Question` can offer options or a text box, while `Permission` offers Allow and Deny. Since this is what you are agreeing to, `detail` should give exactly what the program will do, and `detail_is` says how to read it:

| `detail_is` | What `detail` holds |
|---|---|
| `Command` | A command line, as it will run |
| `Paths` | Full paths, one per line, with `old -> new` when moving, and optional text after a blank line |
| `Text` | A plan or description of what agreeing will do, in prose |
| `Other` | Anything else |

Then your phone can display a command as a command and a plan as a text, and `kr` can write "Edit a.rs and 1 more" where only a single line fits.

A program may bring up a dialog box that only its screen tells you about, such as a menu. If you wish to pass this on to the phone you can use `cx.card`. Here `rows` is the set of screen rows it applies to, `text` is a single-line prompt, and `keys` are the valid keys for a response. On the phone, the rows will be shown with buttons for each key, and `kr` can only press a key if the relevant rows are unchanged. When the dialog box is dismissed, you should call `cx.card(None)`.

Certain information, such as agent usage, is displayed for the user to view. To send this information to the phone, use the card's `page` to specify the name of the information; the phone will display it from the top, and include a button to dismiss it. Displaying a page does not ring the phone, or alter the session state. The functions in `kr_plugin::page` can be used to produce such a card based on the current screen rows.

### Test it

```sh
cargo test -p kr-parrot
```

`Kr` behaves like `kr` for testing. The test draws the program's screen, writes its files and plays the person with the phone. Time is free, so ten minutes waiting passes immediately, and the test fails when the plugin does something that is never allowed, like typing without giving a reason. It will also respect your manifest, so files outside it will not be readable here.

Once this works, you can see it on your phone. While a `kr` from a release will only run modules we have signed, one that you build without `--release` will also run those in its `plugins` directory:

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

`KR_HOME` isolates this instance of `kr` from the one that you use normally. After you scan the code, your phone shows this computer a second time. Open a session on that one, type `parrot`, and send a message. Your words and its answers are messages, and Say hello appears as one of the buttons.

If you don't see your plugin, look at the output of `target/debug/kr plugins`, which says why. Anything logged with `kr_plugin::info!` can be found in `~/kr-try/kr.log`. Whenever you edit and rebuild the plugin, copy the module again and restart `target/debug/kr` with `target/debug/kr stop` and `target/debug/kr start`.

### What else a plugin can do

For an overview of the available API, run `cargo doc -p kr-plugin --open`. For inspiration, have a look at the following examples:

- `sdk/examples/todo` prompts the user on their phone as the terminal program does, displays the program's activity in rows with an icon, and includes a button that offers the current contents of a list.
- `sdk/examples/small` demonstrates a plugin for a hook-based program. It queues user messages when the program is busy, has a key of its own for Stop, and allows approving a command from the phone.
- `claude` tracks an agent using its hooks and its transcript, and `opencode` connects to an agent's own server.
- `codex` runs in place of an agent that is a server and a UI, launching both itself.
- `nano` extracts its information from the UI.
- `fish` describes a shell: its quoting, its aliases, and the scripts that mark its prompt. Since these scripts are run in all new windows, support for new shells is only added when releasing a new version of `kr`.

## Send it in

Submit a pull request to this repository, adding your file to `programs/`. To verify it, run:

```sh
kr plugins check programs
```

A plugin with code consists of a directory and an entry in `members` and `[dependencies]` in `Cargo.toml`, and in `src/code.rs`. Running the first command reports any missing entry and manifest error, and updates `Cargo.lock`, which should be included in the change. The second command runs all our checks:

```sh
cargo test -p kr-plugins
./check.sh
```

The first time, you will be asked to sign the [contributor agreement](../CLA.md) in a comment.

We will review and test your submission against the actual program. After merging, the module is built from your source on GitHub and by us, and both builds must match byte for byte. We then sign the plugin with the same key that is used to sign `kr`, and all instances of `kr` automatically download it. Nobody else can sign plugins, and a released version of `kr` will not run any other code.

## Licence

Everything in this repository, including the type and SDK code, as well as your contributions, is [Apache-2.0](../LICENSE) licensed. All dependencies must be permissively licensed. If you are developing a plugin for internal use, you are free to choose any license, as `kr` is GPL with a [plugin exception](https://github.com/kalapowered/kalareach/blob/main/PLUGIN-EXCEPTION).
