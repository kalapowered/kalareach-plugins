# SPDX-License-Identifier: Apache-2.0
# Written by kr, which replaces this file: changes here are lost.
# Sourced from conf.d/kalareach.fish. It does nothing when kr is gone.

# Not for a root shell that kept this person's home (sudo -E, and sudo on a Mac), which reads these
# too.
if test -x {kr}; and test -O {root}
    contains -- {bin} $PATH
    or set -gx PATH {bin} $PATH
    if status is-interactive; and isatty stdin; and isatty stdout
        # A shell that was given a command or a script runs that, in the terminal it was opened in.
        # fish says so nowhere but in its own arguments. The script is the first word behind its
        # program, whose path may have spaces, that is neither an option nor what one takes. What it
        # was told to run first (-C) has words of its own, so nothing behind that is looked at.
        set -l args (command ps -o args= -p $fish_pid 2>/dev/null)
        set -l program '(?>(?:(?!\s-).)*?fish(?=\s|$)|\S++)'
        set -l takes '(?:-[hPilNnv]*[dDfop]|--(?:debug|features|profile)[a-z-]*+)\s++\S++'
        set -l other '(?!-[a-zA-Z]*C|--init-command)-\S++'
        if not string match -qr -- '\s(-[a-zA-Z]*c|--command)' $args
            and not string match -qr -- "^$program(?>\s++(?>$takes|$other))*+\s++[^-\s]" "$args"
            if set -q KR_SESSION[1]; and test "$KR_TTY" = (command tty)
                source {root}/shell/marks.fish
            else if not string match -qr -- '\s(-[a-zA-Z]*C|--init-command)' $args
                # What it was told to run first would be lost in a new session.
                source {root}/shell/join.fish
            end
        end
    end
end
