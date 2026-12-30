# KalaReach plugins

[KalaReach](https://github.com/kalapowered/kalareach) lets you use your computer's terminals from your phone. What it knows about a program is in a plugin, and all of ours are here: for agents such as Claude Code and Codex, for shells, and for editors, pagers and other programs. They come with KalaReach. Between versions it fetches a signed list of newer ones, so a new button doesn't have to wait for a new version. Type `kr plugins` to see which of them your computer uses.

Most plugins are a short text file. A few have code as well, which follows its program while it runs.

## Your first button in ten minutes

You need KalaReach on your computer and on your phone. This uses `bc`, a calculator that macOS and most Linux systems have.

1. Make an empty file `~/.kalareach/plugins/bc.toml`. (On Windows the folder is `%USERPROFILE%\.kalareach\plugins`.)

2. Put this in it and save it.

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

3. Have it checked. It should say `1 plugin file, all fine.`

   ```sh
   kr plugins check ~/.kalareach/plugins
   ```

4. Open a terminal of this computer on your phone. Within a minute it has a button Start bc. Press it.

5. Press Pi. `bc` answers `3.14159265358979323844`.

That is a whole plugin. `name` is what your phone calls the program, `commands` are the names that it runs under, `line` is what the Start button types, and `quit` is how to leave the program. Each button has an `id`, a `name` and the `keys` that it presses. Once people use it, never change an `id`.

For your own program, copy the file, name it after the program and change the lines. KalaReach takes it up within a minute each time that you save it. If there is a mistake in it, the check names the line, and KalaReach leaves the file out until it is right.

Your file wins over ours for the programs that it names, so you can try a change before you send it in. A program whose plugin has code keeps its buttons.

A file runs nothing by itself, but its buttons type into your terminal. So read one that you got from somebody else before you use it.

[How to write a plugin](docs/plugins.md) has every line and key, and a whole plugin with code.

## What is where

- `programs/` has the files for programs that need no code.
- Each plugin with code has a folder: `claude`, `codex`, `opencode` and `nano`, and `zsh`, `bash`, `fish`, `powershell`, `sh` and `cmd` for the shells.
- `api/` has the types: all that KalaReach and a plugin can say to each other.
- `sdk/` is the kit that plugins are written with, with three examples and a KalaReach for tests.
- `all/` lists all plugins. KalaReach takes them from there.
- `check.sh` runs every check of the code, and `build.sh <folder>` builds the modules.

On 64-bit Linux, `build.sh` gives the same bytes as our release, so you can check that a module which KalaReach fetched was built from this source.

## Send it in

Fork this repository, add your plugin and make a pull request. You can run its checks yourself first: `kr plugins check programs` for the files and `./check.sh` for code. The first time, you are asked to sign the [contributor agreement](CLA.md).

## Licence

[Apache 2.0](LICENSE), for everything here.
