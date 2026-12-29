# KalaReach plugins

[KalaReach](https://github.com/kalapowered/kalareach) lets you use your computer's terminals from your phone. It learns about a program (its name, how to run it and what buttons to use with it) from a plugin. A plugin is a short file in this repository. These files are included with KalaReach, and between versions it fetches a signed list of them so that new buttons can be released without a new version.

## Your first button in ten minutes

You will need KalaReach installed on your computer and paired with your phone. These instructions use `bc`, a calculator included with macOS and most Linux systems.

1. Create an empty file `~/.kalareach/plugins/bc.toml`. (On Windows, the directory is `%USERPROFILE%\.kalareach\plugins`.)

2. Enter the following text and save the file.

   ```toml
   version = 1
   name = "bc"
   commands = ["bc"]
   start = "{command} -l"
   quit = "quit<enter>"

   [[button]]
   id = "pi"
   name = "Pi"
   keys = "4*a(1)<enter>"
   ```

3. Run the check with KalaReach. It should tell you `1 plugin file, all fine.`

   ```sh
   kr plugins check ~/.kalareach/plugins
   ```

4. Open a terminal for this computer on your phone. Within a minute, you should see a button for Start bc. Press it.

5. Press the button for Pi. You should see `bc` respond with `3.14159265358979323844`.

This is a complete plugin. The `version` key specifies the format version. The `name` key specifies the human-readable name, and the `commands` key specifies the command names it can be run as. The `start` key specifies what to type to start it, and the `quit` key specifies how to quit it. Each button is specified with an `id`, a `name` and the `keys` that it presses. Once in use, an `id` should not be changed.

To write your own plugin, duplicate this file, renaming it for your program, and edit it. Whenever you save the file, the buttons will update within a minute, with no restarts required. If there is a problem with a line, the check will tell you about it, and KalaReach will ignore your file.

For the programs it names, your file will take precedence over ours, letting you test plugin changes before submitting them. (The exception is Claude Code, Codex, OpenCode and nano, whose buttons KalaReach provides itself.)

Plugins are textual and do not execute code, but they can type in your terminal, so check any plugins you get from other people.

## Send it in

To contribute a plugin, fork this repository, add your file and submit a pull request. The check will be run on it here, and you can also run it yourself with `kr plugins check .`. You will be asked to sign the [contributor agreement](CLA.md) the first time.

For details of all the lines and key names, see [How to write one](https://github.com/kalapowered/kalareach/blob/main/docs/plugins.md).

## Licence

These files are licensed under [Apache 2.0](LICENSE).
