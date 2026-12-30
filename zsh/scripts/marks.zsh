# SPDX-License-Identifier: Apache-2.0
# Inside a session: marks where prompts and commands start and end (OSC 133) and which folder the
# shell is in (OSC 7), so that the phone can follow. Nothing that you see changes.

(( ${+__kr_marks} )) && return 0
typeset -g __kr_marks=1 __kr_ran=0 __kr_pwd= __kr_esc_was= __kr_going= __kr_put= __kr_spelt=
typeset -g __kr_told= __kr_wiping= __kr_stood= __kr_stood_at=0
# A shell started inside this one finds it set, and hands nothing over as the session's own.
[[ ${KR_SHELL-} == $KR_SESSION:* ]] || export KR_SHELL=$KR_SESSION:$$
typeset -gA __kr_kept
# Each program that some variables are hidden from, with these behind it as `NAME=value`.
typeset -ga __kr_hides=({hides})

# The bytes of $1 as they go into a URL, in REPLY.
__kr_encode() {
  emulate -L zsh
  setopt extendedglob no_multibyte
  local text=${1[1,4000]} MATCH MBEGIN MEND
  REPLY=${text//(#m)[^a-zA-Z0-9._~\/-]/%${(l:2::0:)$(( [##16] #MATCH ))}}
}

# Marks in what zsh draws by itself, outside every hook. Where a command's output ends: this comes
# before the hooks that tell the status, and shows when the output didn't end with a new line. And
# where zsh asks whether a word was misspelled, which it does before it tells of a command.
__kr_drawn() {
  [[ -o promptpercent ]] || return 0
  [[ ${PROMPT_EOL_MARK-} == *'133;E'* ]] ||
    typeset -g PROMPT_EOL_MARK=$'%{\e]133;E;aid='$KR_SESSION$'\a%}'${PROMPT_EOL_MARK-'%B%S%#%s%b'}
  [[ -z ${SPROMPT-} || $SPROMPT == *'133;C'* || ${(t)SPROMPT} == *readonly* ]] ||
    SPROMPT=$'%{\e]133;C;aid='$KR_SESSION$'\a%}'$SPROMPT
}

# A coding agent doesn't get the settings of what would ask on the phone what KalaReach asks already.
# Where kr stands in front of such a program it sees to that itself; this is for one that is started
# by its full path. Only for this command: at the next prompt the shell has what it had.
__kr_quiet() {
  # Under our own options.
  emulate -L zsh
  local one name found= before='[[:space:];&|(/]' after='[[:space:];&|)"'\'']'
  for one in $__kr_hides; do
    if [[ $one != *=* ]]; then
      found=
      [[ " $1 " != *${~before}$one${~after}* ]] || found=1
    elif [[ -n $found ]]; then
      # While KalaReach is off, they stay.
      [[ ! -e {root}/off ]] || return 0
      name=${one%%=*}
      (( ${+__kr_kept[$name]} )) || __kr_kept[$name]=${(P)name}
      __kr_set $name "${one#*=}"
    fi
  done
}

# With nothing for a value it is gone.
__kr_set() {
  if [[ -n $2 ]]; then
    export "$1=$2"
  else
    unset $1
  fi
}

__kr_restore() {
  emulate -L zsh
  local name value
  for name value in "${(@kv)__kr_kept}"; do
    __kr_set $name "$value"
  done
  __kr_kept=()
}

__kr_precmd() {
  local -i code=$?
  __kr_restore
  __kr_spells
  if (( __kr_ran )); then
    print -n "\e]133;D;$code;aid=$KR_SESSION\a"
    __kr_ran=0
  fi
  if [[ $PWD != $__kr_pwd ]]; then
    __kr_pwd=$PWD
    local REPLY
    __kr_encode $PWD
    print -n "\e]7;file://$HOST$REPLY\a"
  fi
  __kr_path
  __kr_drawn
  print -n "\e]133;A;aid=$KR_SESSION\a"
  __kr_told=1
}

__kr_preexec() {
  local REPLY
  __kr_told=
  __kr_spells
  __kr_quiet "$3"
  __kr_encode "${1:-$3}"
  print -n "\e]133;C;cmdline_url=$REPLY;aid=$KR_SESSION\a"
  __kr_ran=1
}

__kr_line_ready() {
  # Ctrl+C while the prompt is made ends the hooks before it, and with them ours.
  if [[ -z $__kr_told && $CONTEXT == start ]]; then
    __kr_return 130
    __kr_precmd >$TTY
  fi
  # zsh has drawn by now what stands there already, such as a line that was put aside.
  local typed=$PREBUFFER$BUFFER
  # What was put aside is back. Where more is to be read already, such as the second line of what a
  # phone sent, that would be added to it, and so would the rest of a loop that a phone sends line by
  # line: so it comes back at the prompt after this one. What `vared` edits is another one.
  if [[ -n $__kr_put && -n $BUFFER && $CONTEXT != vared ]]; then
    if (( PENDING )) || [[ $CONTEXT != start ]]; then
      zle .push-line -n 1
    else
      typeset -g __kr_put=
    fi
  fi
  typeset -g __kr_stood=$BUFFER __kr_stood_at=$CURSOR
  print -n "\e]133;B;aid=$KR_SESSION;aside=1;wipe=1${typed:+;typed=1}\a" >$TTY
  if [[ -n $__kr_wiping ]]; then
    typeset -g __kr_wiping=
    __kr_wiped
  fi
  if [[ -n $__kr_going ]]; then
    typeset -g __kr_going=
    # Not where something else put a line there, as `print -z` does. kr asks once more.
    [[ -n $BUFFER ]] || __kr_gone
  fi
}

# What kr stands in front of comes first, so that it is connected however it is started.
__kr_path() {
  # Whatever the options are, a folder with a space in its name stays one folder.
  emulate -L zsh
  local shims={root}/shims
  [[ $path[1] == "$shims" || ! -d $shims ]] || path=("$shims" ${path:#"$shims"})
}

# Puts the half-typed line aside until the next prompt, for a command that comes from the phone. That
# one is typed letter by letter, so vi keys must not be left where letters are commands. kr types it
# only once this has said that nothing else stands there.
__kr_aside() {
  zle -K main
  typeset -g __kr_going=1
  if [[ -n $PREBUFFER$BUFFER ]]; then
    # zsh crashes on this with lines selected, and a number typed before it would count.
    REGION_ACTIVE=0
    # Where a line goes on, this ends here, and the line is aside at the prompt that zsh draws then.
    zle .push-input -n 1 || { __kr_going=; return 1 }
    typeset -g __kr_put=1
  fi
  __kr_gone
}

# Throws away what was typed at this prompt, after a Stop from a phone: zsh may have read the start of
# a line that the Stop took back.
__kr_wipe() {
  zle -K main
  if [[ -n $PREBUFFER ]]; then
    # A line that goes on is dropped as a whole, and this is said at the prompt that comes then.
    typeset -g __kr_wiping=1
    zle .send-break
    return
  fi
  REGION_ACTIVE=0
  BUFFER=$__kr_stood CURSOR=$__kr_stood_at
  __kr_wiped
}

__kr_wiped() { print -n "\e]133;W;aid=$KR_SESSION\a" >$TTY }

# zsh asks nothing about the spelling of the phone's line: the next one would be the answer.
__kr_gone() {
  typeset -g __kr_going=
  if [[ -z $__kr_spelt && ( -o correct || -o correct_all ) ]]; then
    typeset -g __kr_spelt=${+CORRECT_IGNORE}${+CORRECT_IGNORE_FILE} __kr_words=${CORRECT_IGNORE-} __kr_files=${CORRECT_IGNORE_FILE-}
    typeset -g CORRECT_IGNORE='*' CORRECT_IGNORE_FILE='*'
  fi
  print -n "\e]133;S;aid=$KR_SESSION\a" >$TTY
}

# Before what was typed runs, which may set these itself.
__kr_spells() {
  [[ -n $__kr_spelt ]] || return 0
  typeset -g CORRECT_IGNORE=$__kr_words CORRECT_IGNORE_FILE=$__kr_files
  # Which of the two there were.
  [[ $__kr_spelt == 1* ]] || unset CORRECT_IGNORE
  [[ $__kr_spelt == *1 ]] || unset CORRECT_IGNORE_FILE
  typeset -g __kr_spelt=
}

# With the usual keys, a lone Esc waits for the key after it. When that is the phone's, its first byte
# and the Esc are read as one key, which is this one. The rest is still to be read.
__kr_esc_esc() {
  local key rest= ours='[57999u'
  while (( PENDING )) && [[ $rest != "$ours" && $ours == "$rest"* ]]; do
    read -k key
    rest+=$key
  done
  if [[ $rest == "$ours" ]]; then
    __kr_aside
  else
    [[ -z $rest ]] || zle -U "$rest"
    zle $__kr_esc_was
  fi
}

__kr_return() { return $1 }

# At the first prompt, when everything in the person's start files has run.
__kr_first_prompt() {
  local code=$?
  add-zsh-hook -d precmd __kr_first_prompt
  add-zsh-hook precmd __kr_precmd
  add-zsh-hook preexec __kr_preexec
  # zsh loads this by itself only once a key is bound, which add-zle-hook-widget doesn't do.
  zmodload zsh/zle
  autoload -Uz add-zle-hook-widget && add-zle-hook-widget line-init __kr_line_ready
  zle -N __kr_aside
  zle -N __kr_wipe
  zle -N __kr_esc_esc
  local map
  for map in emacs viins vicmd; do
    bindkey -M $map '\e[57999u' __kr_aside
    bindkey -M $map '\e[57990u' __kr_wipe
    # The end of a paste stands before that key, and would ring where there is none.
    bindkey -M $map -s '\e[201~' ''
  done
  # Behind a vi command that waits for a movement: that is cancelled first. zsh 5.0 has no such keys.
  bindkey -M viopp -s '\e[57999u' '\e\e[57999u' 2>/dev/null
  # And behind one that waits for a letter, which takes the Esc.
  bindkey -M vicmd -s '[57999u' '\e[57999u'
  typeset -g __kr_esc_was="${$(bindkey -M emacs '\e\e')##* }"
  [[ $__kr_esc_was != undefined-key ]] || typeset -g __kr_esc_was=beep
  # One that types a text has no name to go on with, and stays.
  [[ $__kr_esc_was == *'"' ]] || bindkey -M emacs '\e\e' __kr_esc_esc
  # Where installed programs are found from: this shell's PATH, without our own folder.
  local file={root}/path found= old= inner=
  [[ $KR_SHELL == $KR_SESSION:$$ ]] || inner=inner
  found=${(j.:.)path[@]:#{root}/shims}
  [[ -r $file ]] && old=$(<$file)
  [[ -n $inner || $old == $found ]] || print -r -- $found >|$file 2>/dev/null
  # The aliases, and how often the history uses each, for buttons on the phone.
  ( print -rN -- "${(@kv)aliases}" |
        {kr} aliases zsh "${SHELL_SESSION_HISTFILE_SHARED-${HISTFILE-}}" $inner ) &>/dev/null &!
  # The status back for the mark. Not `(exit $code)`: zsh runs exit hooks in a subshell, and
  # Terminal's one saves the shell's state.
  __kr_return $code
  __kr_precmd
}

autoload -Uz add-zsh-hook
add-zsh-hook precmd __kr_first_prompt
