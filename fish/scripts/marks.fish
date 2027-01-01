# SPDX-License-Identifier: Apache-2.0
# Inside a session: marks where prompts and commands start and end (OSC 133) and which folder the
# shell is in (OSC 7), so that the phone can follow. Nothing that you see changes.

if not set -q __kr_marks
    set -g __kr_marks 1
    set -g __kr_wraps 0
    # A shell started inside this one finds it set, and hands nothing over as the session's own.
    string match -q -- "$KR_SESSION:*" "$KR_SHELL"; or set -gx KR_SHELL $KR_SESSION:$fish_pid

    # Each program that some variables are hidden from, with these behind it as `NAME=value`.
    set -g __kr_hides {hides}

    # A coding agent doesn't get the settings of what would ask on the phone what KalaReach asks
    # already. Where kr stands in front of such a program it sees to that itself; this is for one that
    # is started by its full path. Only for this command, and only with variables of this shell's own,
    # which leave what the person has saved for all shells as it was.
    function __kr_quiet
        set -l found
        for one in $__kr_hides
            if not string match -q -- '*=*' $one
                set -l name (string escape --style=regex -- $one)
                set found
                string match -qr -- '(^|[\s;&|(/])'$name'($|[\s;&|)"\'])' "$argv[1]"
                and set found 1
            else if test -n "$found"
                # While KalaReach is off, they stay.
                test -e {root}/off; and return 0
                set -l pair (string split -m1 = -- $one)
                if not contains -- $pair[1] $__kr_hidden
                    set -ga __kr_hidden $pair[1]
                    set -qg $pair[1]; and set -ga __kr_kept $pair[1]=$$pair[1]
                end
                set -gx $pair[1] "$pair[2]"
            end
        end
    end

    function __kr_restore
        set -q __kr_hidden; or return 0
        for name in $__kr_hidden
            set -eg $name
        end
        set -e __kr_hidden
        for entry in $__kr_kept
            set -l pair (string split -m1 = -- $entry)
            set -gx $pair[1] $pair[2]
        end
        set -e __kr_kept
    end

    function __kr_command --on-event fish_preexec
        set -e __kr_told
        __kr_quiet "$argv[1]"
        printf '\e]133;C;cmdline_url=%s;aid=%s\a' (string escape --style=url -- "$argv[1]") "$KR_SESSION"
    end

    function __kr_command_over --on-event fish_postexec
        __kr_over $status
    end

    function __kr_over
        printf '\e]133;D;%s;aid=%s\a' $argv[1] "$KR_SESSION"
        set -e __kr_put_back
        __kr_restore
    end

    # What kr stands in front of comes first, so that it is connected however it is started.
    function __kr_path
        set -l shims {root}/shims
        test -d $shims; and test "$PATH[1]" != $shims
        and set -gx PATH $shims (string match -v -- $shims $PATH)
    end

    # The abbreviations and aliases. Aliases are functions that fish doesn't come with, and
    # printing those all at once is quick, while `alias` alone takes long.
    function __kr_aliases
        abbr --show
        if not builtin -q path
            alias
            return
        end
        set -l names (functions -n | string split ', ')
        # Printing a function that is still in its file reads the file, which holds up the
        # prompt. Of those, only what `alias --save` wrote is wanted.
        set -l skip (status list-files functions 2>/dev/null | string match -r '[^/]+(?=\.fish$)')
        set -l files $fish_function_path/*.fish
        if test -n "$files"
            set -l other (command grep -L -e "--description 'alias " $files 2>/dev/null)
            test -n "$other"; and set -a skip (string replace -r '\.fish$' '' (path basename $other))
        end
        if test -n "$skip"
            set skip (string escape --style=regex -- $skip)
            set names (string match -v -r -- '^(?:'(string join '|' -- $skip)')$' $names)
        end
        test -n "$names"; and functions -- $names
    end

    # Puts ours in the place of the person's prompt, also of one that a command has just put there. Each
    # gets a name of its own, for the sake of copies of ours: the activate.fish of a Python venv makes
    # one, and the prompt that it puts there calls that.
    function __kr_wrap
        # Before fish 3.5, `read` in a command sends the event of a prompt.
        set -q __kr_put_back; and return 0
        functions -q fish_prompt; or return 0
        functions fish_prompt | string match -q '*__kr_draw *'; and return 0
        set -g __kr_wraps (math $__kr_wraps + 1)
        set -l theirs __kr_their_prompt_$__kr_wraps
        set -g $theirs (functions --details fish_prompt | string match '/*/fish_prompt.fish')
        # fish 4 says of a copy that it is from the file with the function that made it, and `funced` would
        # open and save that one. What is read from a pipe is from none.
        echo functions -c fish_prompt $theirs | source
        eval "function fish_prompt; __kr_draw $theirs \$argv; end"
    end

    # Draws the person's prompt and the mark after it, which has to come from inside fish_prompt.
    function __kr_draw
        # First, as the prompt may show $status and $pipestatus.
        set -l text ($argv | string collect --no-trim-newlines)
        # A copy of ours, as a part of another prompt.
        if set -q __kr_put_back; or test (count (status stack-trace | string match '*__kr_draw*')) -gt 1
            printf %s $text
            return
        end
        # fish leaves out the last line end of a prompt, which is no longer the last before a mark.
        set -l lines (printf %s $text)
        printf %s $lines[1]
        set -q lines[2]; and printf '\n%s' $lines[2..-1]
        # Ctrl+C in the moment after a command ends the events that tell of its end and of this prompt.
        if not set -q __kr_told
            __kr_over 130
            __kr_prompt
        end
        printf '\e]133;B;aid=%s;aside=1;wipe=1\a' "$KR_SESSION"
    end

    # At the first prompt, when everything in the person's start files has run.
    function __kr_prompt --on-event fish_prompt
        __kr_path
        __kr_wrap
        if not set -q __kr_begun
            set -g __kr_begun 1
            # What saves, shows, edits or loads the prompt again finds the person's own: ours would be an
            # error in every shell without this script. Only for such a command, as a Ctrl+C after any
            # other one needs ours in its place. This function is made here, at a prompt, so that it is
            # from no file either: then a copy is from the file of the person's prompt. Not in fish 4.10.
            function __kr_unwrap --on-event fish_preexec
                set -e __kr_put_back
                string match -qr '(^|[;&|(\n])\s*tide(\s|$)|(^|\W)(fish_config|fish_prompt)(\W|$)' -- "$argv[1]"
                or return 0
                set -l theirs (functions fish_prompt | string replace -rf '^\s*__kr_draw (\S+).*' '$1')
                test -n "$theirs"; or return 0
                set -g __kr_put_back 1
                functions -e fish_prompt
                functions -c $theirs fish_prompt
                if functions --details fish_prompt | string match -q '*/marks.fish'
                    functions -e fish_prompt
                    echo functions -c $theirs fish_prompt | source
                end
                # These two go by the file that the prompt is from, which older copies don't tell.
                string match -qr '(^|\W)(tide|funced)(\W|$)' -- "$argv[1]"
                and test -r "$$theirs"; and source $$theirs
            end
            # Where installed programs are found from: this shell's PATH, without our own folder.
            set -l file {root}/path
            set -l found (string join : (string match -v -- {root}/shims $PATH))
            set -l old
            set -l inner
            test "$KR_SHELL" = "$KR_SESSION:$fish_pid"; or set inner inner
            test -r $file; and read old <$file
            test -n "$inner" -o "$old" = "$found"; or printf '%s\n' $found >$file 2>/dev/null
            # For buttons on the phone, with how often the history uses each.
            set -l data $XDG_DATA_HOME
            test -n "$data"; or set data ~/.local/share
            set -l name fish
            set -q fish_history; and set name $fish_history
            __kr_aliases 2>/dev/null | {kr} aliases fish $data/fish/$name"_history" $inner >/dev/null 2>&1 &
            disown 2>/dev/null
        end
        # Between commands only, so that what runs can't move the folder that the phone sees.
        if test "$PWD" != "$__kr_pwd"
            set -g __kr_pwd $PWD
            printf '\e]7;file://%s%s\a' "$hostname" (string escape --style=url -- "$PWD")
        end
        printf '\e]133;A;aid=%s\a' "$KR_SESSION"
        set -g __kr_told 1
        set -g __kr_stood ''
        set -g __kr_stood_at 0
        if set -q __kr_saved
            __kr_was_aside
            __kr_back
        end
    end

    # The line that was put aside belongs to this prompt now.
    function __kr_was_aside
        set -g __kr_stood $__kr_saved
        set -g __kr_stood_at $__kr_cursor
        set -e __kr_saved
    end

    # Leaves the prompt empty, and cuts this line so that it can be pasted later: in an event, fish 3
    # throws away what `commandline -r` puts there, but it does what its own keys do. The space behind
    # the line makes it another one, and only that closes a list or a search that is open.
    function __kr_away
        set argv[-1] "$argv[-1] "
        commandline -r -- $argv
        if test "$argv" = ' '
            commandline -f backward-delete-char
        else
            commandline -f beginning-of-buffer begin-selection end-of-buffer kill-selection end-selection
        end
    end

    # The line that was cut last stands there again, with the cursor in its place.
    function __kr_back
        commandline -f yank backward-delete-char
        # Between its lines there is one letter more.
        set -l lengths (string length -- $__kr_stood)
        set -l behind (math (string join + -- $lengths) + (count $lengths) - 1 - $__kr_stood_at)
        test $behind = 0; or commandline -f (string repeat -N -n $behind backward-char\n)
    end

    # Puts the half-typed line aside until the next prompt, for a command that comes from the phone.
    # That one is typed letter by letter, so vi keys must not be left where letters are commands. kr
    # types it only once this has said that nothing else stands there.
    function __kr_aside
        # Its lines one by one, as fish drops the last of the new lines at the end of a text.
        set -l line (commandline)
        set -l at (commandline -C)
        # What stood there before a Stop may not be back yet.
        if set -q __kr_wiping; and test -n "$__kr_stood"
            set line $__kr_stood
            set at $__kr_stood_at
        end
        if test -n "$line"
            set -g __kr_saved $line
            set -g __kr_cursor $at
        end
        __kr_away $line
        # Only vi keys type in a mode of that name.
        bind -M insert '' >/dev/null 2>&1; and set fish_bind_mode insert
        # fish drops what it prints when a signal comes at that moment. The one after a Stop would hit
        # the marks of the line that kr types now, so it comes first and says this.
        if test "$__kr_wiping" = W
            set __kr_wiping S
            return
        end
        set -e __kr_wiping
        printf '\e]133;S;aid=%s\a' "$KR_SESSION"
    end

    # Throws away what was typed at this prompt, after a Stop from a phone: fish may have read the start
    # of a line that the Stop took back. What had made way for that line comes back.
    function __kr_wipe
        set -q __kr_saved; and __kr_was_aside
        __kr_away $__kr_stood
        bind -M insert '' >/dev/null 2>&1; and set fish_bind_mode insert
        # A Ctrl+C that came while fish was busy waits in it until the next signal. It would then drop
        # what the person types by then, so that signal comes now. This one does nothing else. One is
        # enough for all of these keys that came while fish was busy.
        if set -q __kr_wiping
            set __kr_wiping W
            return
        end
        set -g __kr_wiping W
        command sh -c '(sleep 0.02; kill -URG $1) >/dev/null 2>&1 &' sh $fish_pid
    end

    # That Ctrl+C can't take the line any more, and kr hears that the prompt is clean: `W`, or `S` where
    # a line of its own comes next.
    function __kr_wiped --on-signal URG
        set -q __kr_wiping; or return 0
        set -l says $__kr_wiping
        set -e __kr_wiping
        test "$says" = S; or test -z "$__kr_stood"; or __kr_back
        printf '\e]133;%s;aid=%s\a' $says "$KR_SESSION"
    end

    for mode in default insert visual replace replace_one operator
        bind -M $mode \e\[57999u __kr_aside
        bind -M $mode \e\[57990u __kr_wipe
    end
end
