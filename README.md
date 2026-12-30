# KalaReach plugins

[KalaReach](https://github.com/kalapowered/kalareach) enables you to work in your computer's terminals from your phone. Plugins tell KalaReach about programs, and all of ours are here: for agents like Claude Code and Codex, as well as for shells and editors, pagers and other programs. KalaReach includes these plugins. It downloads a signed list of newer plugins between releases, allowing us to add a button without a new release. You can see what plugins your computer is using with `kr plugins`.

A plugin is typically a small text file, but some also contain code that tracks the program it is for.

## Your first button in ten minutes

To try this, you need KalaReach installed on your computer and phone. We will create a plugin for `bc`, a calculator included with macOS and most Linux systems.

1. Create an empty file `~/.kalareach/plugins/bc.toml`. (The folder is `%USERPROFILE%\.kalareach\plugins` on Windows.)

2. Enter the following into the file and save it.

   ```toml
   version = 2
   name = "bc"

   [program]
   commands = ["bc"]

   [start]
   line = "{command} -l"

   [screen]
   quit = "quit<enter>"

   [[button]]
   id = "pi"
   name = "Pi"
   keys = "4*a(1)<enter>"
   ```

3. Check the file. You should see `1 plugin file, all fine.`

   ```sh
   kr plugins check ~/.kalareach/plugins
   ```

4. Open a terminal of your computer on your phone. Within a minute it will show a button Start bc. Tap the button.

5. Tap the Pi button. `bc` will respond with `3.14159265358979323844`.

The above is a complete plugin. `name` is the name of the program on your phone, `commands` are the commands it can be run as, `line` is what the Start button enters, and `quit` is used to exit the program. The buttons each have an `id`, a `name` and the `keys` they enter. Do not change an `id` once people are using it.

To make a plugin for your program, copy the file, give it the name of your program and edit the lines. Each time you save it, within a minute KalaReach will pick it up. The check will identify any line with a problem, and KalaReach will not use the file until it is correct.

Your file will take precedence over ours for the programs listed in it, allowing you to experiment before contributing it. A program with a plugin with code will retain its buttons.

While a file does not run anything, its buttons will enter text in your terminal. If you get a file from someone else, review it before using it.

See [How to write a plugin](docs/plugins.md) for a description of all the lines and keys and an example of a plugin with code.

## What is where

- The files for programs that do not require code are in `programs/`.
- Plugins with code are in a folder for each: `claude`, `codex`, `opencode` and `nano`, and the shells `zsh`, `bash`, `fish`, `powershell`, `sh` and `cmd`.
- The types for everything KalaReach and a plugin can communicate are in `api/`.
- The kit for writing plugins is in `sdk/`, along with three examples and a KalaReach for testing.
- Code shared by the plugins for several shells is in `shell/`, and programs that act as agents for testing are in `test-agents/`.
- All the plugins are listed in `src/`, from where KalaReach gets them.
- All the checks for the code are run by `check.sh`, and the modules are built by `build.sh <folder>`.

On 64-bit Linux, `build.sh` produces the same bytes as our release, allowing you to verify that a module KalaReach downloaded was built from this source code.

## Send it in

To contribute a plugin, fork this repository, add your plugin and create a pull request. Before you do, you can run the checks yourself: for files with `kr plugins check programs` and for code with `./check.sh`. You will be asked to sign the [contributor agreement](CLA.md) the first time.

## Licence

Everything here is under the [Apache 2.0](LICENSE) license.
