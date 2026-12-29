# KalaReach plugins

[KalaReach](https://github.com/kalapowered/kalareach) displays your computer terminals on your phone. It uses a plugin to learn about each program: the program's name, how to run it, and buttons to control it from a phone.

Each `.toml` file represents a program and can be used as an example, with [`vim.toml`](vim.toml) being a good starting point. The `kr` program is built with these files and fetches a signed list of them between releases. [How to write one](https://github.com/kalapowered/kalareach/blob/main/docs/plugins.md) explains every line.

## What a file says

A file describes the format version (1), the display name, and the commands the program runs under. It can indicate that the program is a coding agent. It can define what should be entered when Start is pressed, if the name is not sufficient, and how to exit the program. In the case of an editor, it can specify that Enter should not be sent after inputting text.

Each button is defined with a stable id, a display name, and the keystrokes that will be entered. Buttons can require a value to be entered, which will be substituted into `{value}`. Keystrokes are represented as they might be spoken: `<esc>`, `<enter>`, `<ctrl+r>`, `<f3>`.

## Add a program

If you would like to add a program, please copy the file for the most similar program, name the copy after your program, and submit a pull request. You will be asked to sign the [contributor agreement](CLA.md) if this is your first contribution.

## Licence

These files are licensed under [Apache 2.0](LICENSE).
