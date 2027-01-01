# SPDX-License-Identifier: Apache-2.0
# Asks kr for a session and moves this terminal into it, unless kr says that it is one to be left
# alone, or KR_OFF is set.

# A shell that was given back carries the mark that it was asked. Terminals that are started from
# it must not.
[[ -n ${__kr_asked-} ]] && export -n __kr_asked
# Git Bash with no TERM can't draw. kr can't tell: most windows of Windows have none.
if [[ -n ${TERM-} && -z ${KR_OFF+x}${__kr_asked-} ]]; then
  __kr_asked=1
  __kr_join() {
    # Windows of programs that kr leaves alone, by the rules that it has too: nothing starts there,
    # and nothing waits.
    local rule is case=
    shopt -q nocasematch || case=1
    shopt -s nocasematch
    for rule in {inside}; do
      is=${rule%%=*}
      is=${!is-}
      [[ $rule == *=* ]] && rule=${rule#*=} || rule='?*'
      # The rule may end in a `*`.
      [[ $is == $rule ]] && break
      rule=
    done
    [[ -z $case ]] || shopt -u nocasematch
    [[ -z $rule ]] || return
    # The same where nothing can be drawn, and on Linux's own console: many start their desktop from
    # its login, which only works there. Over ssh from such a console the terminal is another one.
    [[ $TERM == dumb || $TERM == linux && $(tty) == /dev/tty[0-9]* ]] && return
    local kr={kr} session= login= int shell=$BASH
    # Git Bash: kr is a program of Windows, which goes by the file's whole name. (It calls itself
    # msys, and newer ones cygwin.)
    [[ $OSTYPE == msys || $OSTYPE == cygwin ]] && shell=${BASH%.exe}.exe
    shopt -q login_shell && login=--login
    int=$(trap -p INT)
    # The shell keeps the time: a program that hangs can't.
    trap '' INT
    {
      # Some two seconds for the answer. Just after the computer has started everything is slow,
      # and then it gets up to ten, with a word about it. A line that stops half way counts as no
      # answer.
      if ! read -t 1 -r session; then
        local head=$session up= other= age= rest=1 waiting=
        if [[ -r /proc/uptime ]]; then
          read -r up other </proc/uptime
          up=${up%.*}
        else
          # A Mac: the Dock starts when somebody logs in, which after a restart can be long after
          # the computer did. An age of "02:41" is less than three minutes.
          age=$(/bin/ps -o etime= -p "$(/usr/bin/pgrep -x -U "$UID" Dock)" 2>/dev/null)
          [[ ${age// /} == 0[0-2]:[0-5][0-9] ]] && up=0
        fi
        if [[ -n $up && $up != *[!0-9]* ]] && ((up < 180)); then
          rest=9 waiting=1
          printf 'Starting KalaReach ...'
        fi
        read -t $rest -r session && session=$head$session || session=
        [[ -n $waiting ]] && printf '\r\033[K'
      fi
      # Git Bash writes folders in variables anew for a program of Windows: `/c/a` as `C:/a`. kr hands
      # them to a bash, whose start files add to them, and of `/c/a:C:/a` no program makes anything. So
      # kr gets them as they are. What the person has in this one comes behind, for the module of bash.
    } < <(
      [[ $OSTYPE != msys && $OSTYPE != cygwin ]] || export MSYS2_ENV_CONV_EXCL="*;KR_;${MSYS2_ENV_CONV_EXCL-}"
      KR_BEFORE=${OLDPWD-} "$kr" new --shell "$shell" $login 2>/dev/null
    )
    eval "${int:-trap - INT}"
    [[ $session == - ]] && return
    # On a Mac kr writes the running program's name over the shell's, and the spaces make room.
    local room=
    [[ $OSTYPE == darwin* ]] && printf -v room '%48s' ''
    # "@" and a name: kr opened this terminal for a phone. It shows that session and goes with it.
    if [[ $session == @* ]]; then
      builtin cd -- ~ && unset OLDPWD
      KR_WINDOW=${session#@} KR_LOGIN=$login exec -a "${login:+-}bash$room" "$kr"
    fi
    if [[ ${#session} != 6 || $session == *[!23456789abcdefghjkmnpqrstuvwxyz]* ]]; then
      # Not a name: kr said why, or said nothing at all.
      printf '%s\n' "${session:-KalaReach did not start. This is a normal terminal.}"
      return
    fi
    if [[ $OSTYPE == msys || $OSTYPE == cygwin ]]; then
      # Windows has no way to put kr in the shell's place: it runs as a child, and gives the
      # window back with 199.
      "$kr" window "$session" --back "$shell"
      local code=$?
      [[ $code == 199 ]] && return
      exit $code
    fi
    # The terminal is kr's from here: closing it asks no questions, and a session that can't be
    # shown gives it back with a new shell. A terminal names a window after its program and the
    # program's arguments, so kr gets the shell's name and none: the rest is in the environment.
    KR_WINDOW=$session KR_BACK=$BASH KR_LOGIN=$login exec -a "${login:+-}bash$room" "$kr"
  }
  __kr_join
  unset -f __kr_join
fi
