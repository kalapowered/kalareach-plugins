# SPDX-License-Identifier: Apache-2.0
# Inside a session: marks where prompts and commands start and end (OSC 133) and which folder the
# shell is in (OSC 7), so that the phone can follow. Nothing that you see changes. It has to work
# with the bash 3.2 of macOS too.

[[ -n ${__kr_marks-} ]] && return 0
# A shell started inside this one finds it set, and hands nothing over as the session's own.
[[ ${KR_SHELL-} == "$KR_SESSION":* ]] || export KR_SHELL=$KR_SESSION:$$
__kr_marks=1 __kr_installed= __kr_ran=0 __kr_waiting= __kr_saved= __kr_point=0 __kr_pwd=
__kr_number= __kr_line= __kr_history= __kr_stood= __kr_stood_at=0
__kr_c=('' '' ';more=1')
__kr_shims={root}/shims
# Git Bash has `C:\a` as `/c/a` in PATH, because that is split at colons.
if [[ $__kr_shims == [A-Za-z]:* ]]; then
  __kr_shims=${__kr_shims//\\//}
  __kr_shims=/${__kr_shims,}
  __kr_shims=${__kr_shims/:/}
fi
# What join.bash put in front, if `kr` left it there. Empty where the person has none.
[[ ${MSYS2_ENV_CONV_EXCL-} != '*;KR_;'* ]] || MSYS2_ENV_CONV_EXCL=${MSYS2_ENV_CONV_EXCL#'*;KR_;'}
[[ -n ${MSYS2_ENV_CONV_EXCL-none} ]] || unset MSYS2_ENV_CONV_EXCL
__kr_new= __kr_booted= __kr_hooked= __kr_fixed= __kr_more=0 __kr_later= __kr_drawn=0 __kr_at=0
__kr_kept=()
# Each program that some variables are hidden from, with these behind it as `NAME=value`.
__kr_hides=({hides})
((BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4))) && __kr_new=1

# The bytes of $1 as they go into a URL, in REPLY. When it returns, bash warns on the error output if
# the computer doesn't have the person's LC_ALL, so that goes nowhere.
__kr_encode() {
  local LC_ALL=C text=${1:0:4000} i char code
  REPLY=
  for ((i = 0; i < ${#text}; i++)); do
    char=${text:i:1}
    case $char in
      [a-zA-Z0-9._~/-]) REPLY+=$char ;;
      *)
        printf -v code %d "'$char"
        printf -v char '%%%02X' $((code & 255))
        REPLY+=$char
        ;;
    esac
  done
}

# The last line of the history and its number, in __kr_line and __kr_number.
__kr_read_history() {
  local entry
  entry=$(HISTTIMEFORMAT= builtin history 1)
  entry=${entry#"${entry%%[![:space:]]*}"}
  __kr_number=${entry%%[!0-9]*}
  entry=${entry#"$__kr_number"}
  # A star or a space, one more space, and the command as it was typed. Its own spaces in front
  # stay: they say that it isn't to be shown.
  __kr_line=${entry:2}
}

# The mark for a command that starts.
__kr_output() {
  local REPLY again=
  __kr_read_history
  if [[ $__kr_number == "$__kr_history" ]]; then
    # The history didn't take it: it is the last one again (ignoredups), or one that is hidden
    # (ignorespace, HISTIGNORE). Where it may be either, kr sees on the screen which it is.
    case ${HISTCONTROL-}/${HISTIGNORE:+some} in
      *ignoreboth* | *dups*ignorespace* | *ignorespace*dups* | *dups*/some) again='again=1;' ;;
      *dups*) ;;
      *) __kr_line= ;;
    esac
  fi
  if [[ -n $__kr_line ]]; then
    __kr_encode "$__kr_line" 2>/dev/null
    printf '\033]133;C;cmdline_url=%s;%said=%s\007' "$REPLY" "$again" "$KR_SESSION"
  else
    printf '\033]133;C;aid=%s\007' "$KR_SESSION"
  fi
}

# Whether the line has one of those names in it, in a single test, because this runs before every
# command of a loop.
__kr_names() {
  local one name test=
  for one in "${__kr_hides[@]-}"; do
    [[ -n $one && $one != *=* ]] || continue
    printf -v name %q "$one"
    test+="${test:+ || }\$1 == *$name*"
  done
  eval "__kr_named() { [[ ${test:--n ''} ]]; }"
}
__kr_names
unset -f __kr_names

# A coding agent doesn't get the settings of what would ask on the phone what KalaReach asks already.
# Where kr stands in front of such a program it sees to that itself; this is for one that is started
# by its full path. Only for this command: at the next prompt the shell has what it had.
__kr_quiet() {
  # Patterns, not =~: what that matched it leaves in BASH_REMATCH, which is the person's.
  local one name found= before='[[:space:];&|(/]' after='[[:space:];&|)"'\'']'
  for one in "${__kr_hides[@]-}"; do
    if [[ $one != *=* ]]; then
      found=
      [[ -z $one || " $1 " != *$before"$one"$after* ]] || found=1
    elif [[ -n $found ]]; then
      # While KalaReach is off, they stay.
      [[ ! -e {root}/off ]] || return 0
      name=${one%%=*}
      # Saved once: a line that names an agent twice comes through here twice.
      __kr_keeps "$name" || __kr_kept+=("$name=${!name-}")
      __kr_set "$one"
    fi
  done
}

__kr_keeps() {
  local one
  for one in "${__kr_kept[@]-}"; do
    [[ $one != "$1="* ]] || return 0
  done
  return 1
}

# Of `NAME=value`. With nothing for a value it is gone.
__kr_set() {
  if [[ -n ${1#*=} ]]; then
    export "$1"
  else
    unset "${1%%=*}"
  fi
}

__kr_restore() {
  ((${#__kr_kept[@]})) || return 0
  local one
  for one in "${__kr_kept[@]}"; do
    __kr_set "$one"
  done
  __kr_kept=()
}

# bash 3.2 has no PS0, so the DEBUG trap tells when a command starts. bash-preexec takes that trap
# over, so with it this is one of its functions instead.
__kr_started() {
  # In bash 3.2 it takes a function of ours that a key runs for a command, and tells of no other one
  # before the next prompt.
  if [[ $BASH_COMMAND == __kr_* ]]; then
    __bp_preexec_interactive_mode=on
    return 0
  fi
  __kr_waiting= __kr_ran=1 __kr_drawn=0
  __kr_output
}

# First in PROMPT_COMMAND, where $? is still the command's.
__kr_first() {
  local code=${1:-$?}
  __kr_waiting=
  __kr_restore
  if ((__kr_ran)); then
    printf '\033]133;D;%s;aid=%s\007' "$code" "$KR_SESSION"
    __kr_ran=0
  fi
  return "$code"
}

# Last in PROMPT_COMMAND, right before the prompt.
__kr_last() {
  # Ctrl+C ends what runs in PROMPT_COMMAND, and bash goes on behind it.
  ((!__kr_ran)) || __kr_first 130 || :
  if [[ $PWD != "$__kr_pwd" ]]; then
    __kr_pwd=$PWD
    local REPLY folder=$PWD
    # Git Bash: kr is a program of Windows and knows folders as Windows writes them.
    [[ $OSTYPE != msys && $OSTYPE != cygwin ]] || folder=/$(builtin pwd -W)
    __kr_encode "$folder" 2>/dev/null
    printf '\033]7;file://%s%s\007' "${HOSTNAME-}" "$REPLY"
  fi
  __kr_path
  # Before the mark: Ctrl+C can end this function at any point.
  __kr_waiting=1
  printf '\033]133;A;aid=%s\007' "$KR_SESSION"
  # Once a key has run a function, bash 3.2 shows PS1 also where a line goes on. So there the mark says
  # whether PS1 has been shown before since this, and the history has got a line since then, which it
  # doesn't get from a `!word` that it can't find. A shell in this one may have been handed PS1, but
  # not __kr_marks.
  local more=
  [[ -n $__kr_new ]] || more='${__kr_c[(__kr_more=__kr_drawn++*(__kr_fixed<1)?HISTCMD>__kr_at:(__kr_at=HISTCMD)*0)*2]}'
  case ${PS1-} in
    *'133;B'*) ;;
    *) PS1="${PS1-}"'\[\033]133;B;aid='"$KR_SESSION"';aside=1;wipe=1;ps1=${__kr_marks-}'"$more"'\007\]' ;;
  esac
  # And what bash shows where a line goes on, which says so to kr and to __kr_empty.
  [[ -n $__kr_new || -z $__kr_stood ]] || __kr_clears
  __kr_stood= __kr_stood_at=0 __kr_more=0 __kr_later= __kr_drawn=0
  case ${PS2-} in
    *'133;P'*) ;;
    *) PS2='\[\033]133;P;k=s${__kr_c[__kr_more=1]};aid='"$KR_SESSION"'\007\]'"${PS2-}" ;;
  esac
  __kr_read_history
  __kr_history=$__kr_number
  # The terminal answers this with a key that brings back the line that was put aside.
  if [[ -n $__kr_saved ]]; then
    if [[ -z $__kr_new ]]; then
      __kr_saved=
      bind -m emacs '"\e[0n": "\e[57992u\e[57994u\e[57993u\e[57996u\C-x\C-]"'
      # A Stop can come before that answer. It brings the line back first, or it would lose it.
      bind -m emacs '"\e[57990u": "\e[0n\e[57990u"'
    fi
    printf '\033[5n'
  fi
}

# What kr stands in front of comes first, so that it is connected however it is started.
__kr_path() {
  local rest=":$PATH:"
  [[ -d $__kr_shims && $PATH != "$__kr_shims":* ]] || return 0
  rest=${rest//:"$__kr_shims":/:}
  rest=${rest#:}
  PATH=$__kr_shims:${rest%:}
}

# Puts the half-typed line aside until the next prompt, for a command that comes from the phone. kr
# types that only once this has said that nothing else stands there.
__kr_aside() {
  if ((!__kr_more)) && [[ -n $READLINE_LINE ]]; then
    __kr_saved=$READLINE_LINE __kr_point=$READLINE_POINT
    READLINE_LINE= READLINE_POINT=0
  elif [[ -n $__kr_saved ]]; then
    # The terminal's answer may still be on its way, and would put that line in front of the phone's.
    __kr_later=1
  fi
  __kr_empty
}

# Not where a line goes on: its start can't be put aside.
__kr_empty() {
  ((!__kr_more)) || return 0
  printf '\033]133;S;aid=%s\007' "$KR_SESSION"
}

__kr_back() {
  [[ -n $__kr_saved && -z $__kr_later ]] || return 0
  # What was typed since, while the phone's command ran, goes on behind it. An older bash counts
  # bytes here and a newer one letters, and both stop at the end.
  [[ -z $READLINE_LINE ]] || __kr_point=$((4 * (${#__kr_saved} + ${#READLINE_LINE})))
  __kr_stood=$__kr_saved __kr_stood_at=$__kr_point
  READLINE_LINE=$__kr_saved$READLINE_LINE READLINE_POINT=$__kr_point __kr_saved=
}

# Throws away what was typed at this prompt, after a Stop from a phone: bash may have read the start of
# a line that the Stop took back. Where a line goes on its start would stay, and kr presses Ctrl+C.
__kr_wipe() {
  ((!__kr_more)) || return 0
  READLINE_LINE=$__kr_stood READLINE_POINT=$__kr_stood_at
  __kr_wiped
}

__kr_wiped() {
  ((!__kr_more)) || return 0
  printf '\033]133;W;aid=%s\007' "$KR_SESSION"
}

__kr_flag() {
  __kr_saved=1
  __kr_empty
}

# In bash 3.2 the line that was put aside is back.
__kr_unbind() {
  bind '"\e[0n": redraw-current-line'
  __kr_stood=1
  __kr_clears '\e[57994u\e[57989u\e[57993u'
}

# What clears the line in bash 3.2. $1 brings back the one that was put aside, the last but one that
# was killed.
__kr_clears() {
  bind -m emacs '"\e[57990u": "\e[57996u#\e[57995u'"${1-}"'\C-x\C-w"'
}

__kr_bind() {
  local map
  # The end of a paste stands before the key after a Stop, and would ring where there is none.
  for map in emacs vi-insert vi-command; do
    bind -m "$map" '"\e[201~": ""'
  done
  if [[ -n $__kr_new ]]; then
    for map in emacs vi-insert vi-command; do
      bind -m "$map" -x '"\e[57998u": __kr_aside'
      bind -m "$map" -x '"\e[57991u": __kr_wipe'
      bind -m "$map" -x '"\e[0n": __kr_back'
      # Through a key of its own, as bash finds no function for one that ended a history search.
      bind -m "$map" '"\e[57999u": "\e[57998u"'
      bind -m "$map" '"\e[57990u": "\e[57991u"'
    done
    # What comes behind it is typed letter by letter, so vi keys must not be left where letters are
    # commands. And with the usual keys, a lone Esc still waits for the key after it.
    bind -m emacs '"\e\e[57999u": "\e[57998u"'
    bind -m vi-command '"\e[57999u": "\e[57997u\e[57998u"'
    bind -m vi-command '"\e[57990u": "\e[57997u\e[57991u"'
    bind -m vi-command '"\e[57997u": vi-insertion-mode'
    # Behind a vi command that waits for a movement, which takes the Esc.
    bind -m vi-command '"[57999u": "\e[57997u\e[57998u"'
  else
    # bash 3.2 can't change the line from a function: it goes through the kill ring, with a letter
    # behind it so that an empty line kills something too. In vi mode the line is only cleared:
    # Ctrl-Y brings it back. The keys in between are ours, as the person's may do something else.
    # With vi keys they must not begin with Esc, which counts as pressed alone there.
    bind -m emacs '"\e[57996u": end-of-line'
    bind -m emacs '"\e[57995u": kill-whole-line'
    bind -m emacs '"\e[57994u": yank'
    bind -m emacs '"\e[57989u": yank-pop'
    bind -m emacs '"\e[57993u": backward-delete-char'
    bind -m emacs '"\e[57992u": beginning-of-line'
    bind -m vi-insert '"\C-x\C-_": kill-whole-line'
    bind -m vi-command '"\C-x\C-_": kill-whole-line'
    bind -m vi-command '"\C-x\C-o": vi-insertion-mode'
    # It runs functions only for keys of two characters, and the same one in every map.
    bind -m emacs -x '"\C-x\C-^": __kr_flag'
    bind -m vi-insert -x '"\C-x\C-b": __kr_empty'
    bind -x '"\C-x\C-]": __kr_unbind'
    bind -m emacs '"\e[57999u": "\e[57996u#\e[57995u\C-x\C-^"'
    bind -m vi-insert '"\e[57999u": "\C-x\C-_\C-x\C-b"'
    bind -m vi-command '"\e[57999u": "\C-x\C-_\C-x\C-o\C-x\C-b"'
    # The same behind a lone Esc, which still waits for the key after it.
    bind -m emacs '"\e\e[57999u": "\e[57996u#\e[57995u\C-x\C-^"'
    bind -m vi-command '"\e\e[57999u": "\C-x\C-_\C-x\C-o\C-x\C-b"'
    bind -m vi-command '"[57999u": "\C-x\C-_\C-x\C-o\C-x\C-b"'
    # The same way it is only cleared.
    bind -m emacs -x '"\C-x\C-w": __kr_wiped'
    bind -m vi-insert -x '"\C-x\C-w": __kr_wiped'
    __kr_clears
    bind -m vi-insert '"\e[57990u": "\C-x\C-_\C-x\C-w"'
    bind -m vi-command '"\e[57990u": "\C-x\C-_\C-x\C-o\C-x\C-w"'
  fi
} 2>/dev/null

# Whether PROMPT_COMMAND is a list of commands. Before bash 5.1 only the first of a list runs.
__kr_lists() {
  ((BASH_VERSINFO[0] > 5 || (BASH_VERSINFO[0] == 5 && BASH_VERSINFO[1] >= 1))) &&
    [[ $(declare -p PROMPT_COMMAND 2>/dev/null) == 'declare -a'* ]]
}

# Puts ours around what PROMPT_COMMAND holds. __kr_boot stays where it is, among the person's own,
# and does nothing after the first time.
__kr_wrap() {
  local each=$(declare -p PROMPT_COMMAND 2>/dev/null)
  # One that nobody may change stays as it is.
  each=${each#declare -}
  if [[ ${each%% *} == *r* ]]; then
    __kr_fixed=1
    return 1
  fi
  if __kr_lists; then
    local -a all=(__kr_first)
    for each in "${PROMPT_COMMAND[@]}"; do
      [[ $each == __kr_first || $each == __kr_last ]] || all+=("$each")
    done
    PROMPT_COMMAND=("${all[@]}" __kr_last)
  else
    each=${PROMPT_COMMAND-}
    each=${each//__kr_first$'\n'/}
    each=${each//$'\n'__kr_last/}
    PROMPT_COMMAND=$'__kr_first\n'"${each:-:}"$'\n__kr_last'
  fi
}

# Whether $1 is one of the commands in $2. bash writes a command with spaces of its own. Our names
# don't count: `last` is a command too.
__kr_within() {
  local all=$2 ours
  for ours in first boot last; do
    all=${all//__kr_$ours/}
  done
  [[ ${all//[[:space:]]/} == *"${1//[[:space:]]/}"* ]]
}

# Before a command, $1: a start file that was read again may have set PROMPT_COMMAND anew, without
# ours. $2 is the status of the command before. $3: the function or file that it is in.
__kr_rewrap() {
  # Not while such a file is still being read.
  [[ -z $3 ]] || return 0
  local theirs="${PROMPT_COMMAND[*]-}"
  __kr_wrap || return 0
  # What runs now is the first of what it was set to, so the command before has just ended.
  if __kr_within "$1" "$theirs"; then
    __kr_first "$2"
    __kr_last
  fi
}

# The DEBUG trap once all is set up, where bash has PS0.
__kr_each() {
  local code=$?
  # Looked at here, as this runs before every command of a loop.
  [[ -n $__kr_fixed || ${PROMPT_COMMAND-} == __kr_first* &&
    (${PROMPT_COMMAND-} == *__kr_last || "${PROMPT_COMMAND[*]-}" == *__kr_last) ]] ||
    __kr_rewrap "$1" "$code" "$3"
  ! __kr_named "$1" || __kr_quiet "$1"
}

# Sets up everything once the person's start files have run.
__kr_install() {
  [[ -n $__kr_installed ]] && return
  __kr_installed=1
  __kr_wrap || :
  if [[ -n $__kr_new ]]; then
    PS0='${__kr_c[__kr_ran=1]}$(__kr_output)'"${PS0-}"
  elif [[ -n ${bash_preexec_imported-}${__bp_imported-} ]]; then
    __kr_hooked=1
    preexec_functions+=(__kr_started)
  fi
  if [[ -n ${bash_preexec_imported-}${__bp_imported-} ]]; then
    preexec_functions+=(__kr_quiet)
  fi
  __kr_bind
  __kr_path
  # Where installed programs are found from: this shell's PATH, without our own folder.
  local file={root}/path found=${PATH#"$__kr_shims":} old= inner=
  [[ ${KR_SHELL-} == "$KR_SESSION:$$" ]] || inner=inner
  [[ -r $file ]] && IFS= read -r old <"$file"
  # Git Bash's PATH is written in a way of its own, which Windows can't read.
  [[ -n $inner || $old == "$found" || $OSTYPE == msys || $OSTYPE == cygwin ]] || { printf '%s\n' "$found" >|"$file"; } 2>/dev/null
  # The aliases, and how often the history uses each, for buttons on the phone. A job of its own,
  # which is never in front of the terminal, and disowned, so that bash says nothing about it.
  {
    builtin alias -p | {kr} aliases bash "${HISTFILE-}" $inner >/dev/null 2>&1 &
    disown
  } 2>/dev/null
}

# Sets up at the first prompt and draws its marks. Later prompts have the others for that.
__kr_boot() {
  local code=$?
  if [[ -z $__kr_booted ]]; then
    __kr_booted=1
    __kr_install
    __kr_last
  fi
  return $code
}

# The DEBUG trap: it finds the first command outside every start file, and on bash 3.2, which has
# no PS0, the start of each command. $2: the function that the command is in.
__kr_debug() {
  local code=$? inside=$2
  # The rest of a start file counts here too, this script's as well: what is set there would come
  # in front of ours. Later the count can be wrong. Once a Ctrl+C has ended a function, bash 3.2
  # goes on counting it, and naming its file.
  [[ -n $__kr_installed || ${#FUNCNAME[@]} == 1 ]] || inside=${FUNCNAME[*]:1}
  # starship calls this from a function of its own.
  [[ -z $inside || -z $__kr_new && $inside == starship_preexec_all ]] || return 0
  if [[ -z $__kr_installed ]]; then
    local replaced=
    [[ "${PROMPT_COMMAND[*]-}" == *__kr_boot* ]] || replaced=1
    __kr_install
    if [[ -n $__kr_new && -n $__kr_prior ]]; then
      eval "$__kr_prior"
    elif [[ -n $__kr_new ]]; then
      trap '__kr_each "$BASH_COMMAND" "$_" "${FUNCNAME-${BASH_SOURCE-}}"; : "$_"' DEBUG
    fi
    # A start file that set PROMPT_COMMAND anew took __kr_boot out of it, and what runs now is the
    # first of what it set: the last moment for the marks of the first prompt.
    if [[ -n $replaced ]] && __kr_within "$BASH_COMMAND" "${PROMPT_COMMAND[*]-}"; then
      __kr_booted=1
      __kr_last
    fi
  fi
  if [[ -z $__kr_new ]]; then
    [[ -n $__kr_fixed || ${PROMPT_COMMAND-} == __kr_first*__kr_last ]] ||
      __kr_rewrap "$BASH_COMMAND" "$code" "$2"
    if [[ -z $__kr_hooked && -n $__kr_waiting && $BASH_COMMAND != __kr_* ]] &&
      ! __kr_within "$BASH_COMMAND" "${PROMPT_COMMAND-}"; then
      __kr_started
    fi
    [[ -n $__kr_hooked ]] || ! __kr_named "$BASH_COMMAND" || __kr_quiet "$BASH_COMMAND"
    eval "${__kr_prior_command-}"
  fi
}

__kr_prior=$(trap -p DEBUG)
__kr_prior_command=
if [[ -n $__kr_prior ]]; then
  eval "__kr_words=($__kr_prior)"
  __kr_prior_command=${__kr_words[2]-}
  unset __kr_words
fi
trap '__kr_debug "$_" "${FUNCNAME-}"; : "$_"' DEBUG
if __kr_lists; then
  PROMPT_COMMAND+=(__kr_boot)
else
  PROMPT_COMMAND=${PROMPT_COMMAND:+$PROMPT_COMMAND$'\n'}__kr_boot
fi
