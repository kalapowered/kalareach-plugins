# SPDX-License-Identifier: Apache-2.0
# Written by kr, which replaces this file: changes here are lost.
# Sourced at the top of .bashrc (and of the login file). It does nothing when kr is gone.

# Not for a root shell that kept this person's home (sudo -E, and sudo on a Mac), which reads these
# too. (Git Bash says nothing useful about who owns a folder.)
if [ -x {kr} ] && [[ -O {root} || $OSTYPE == msys || $OSTYPE == cygwin ]]; then
  # Sets the variable $1 to the folder $2 as PATH has it. Git Bash has `C:\Users\a` as `/c/Users/a`
  # there, because PATH is split at colons.
  __kr_in_path() {
    local folder=$2 drive=
    if [[ $folder == [A-Za-z]:* ]]; then
      folder=${folder//\\//} drive=${folder%%:*}
      folder=/${drive,,}${folder#?:}
    fi
    printf -v "$1" %s "$folder"
  }
  __kr_in_path __kr_bin {bin}
  case ":$PATH:" in
    *:"$__kr_bin":*) ;;
    *) PATH=$__kr_bin:$PATH ;;
  esac
  # A shell that was given a command or a script runs that, in the terminal it was opened in.
  # bash 3.2 reads its start files before it takes up a script, so there only its arguments tell.
  __kr_script() {
    ((BASH_VERSINFO[0] < 4)) && [[ $- != *s* ]] || return 1
    local line words word skip=
    line=$(/bin/ps -ww -o args= -p $$ 2>/dev/null)
    read -r -a words <<<"${line#"$0"}"
    ((${#words[@]})) || return 1
    for word in "${words[@]}"; do
      if [[ -n $skip ]]; then
        skip=
        continue
      fi
      case $word in
        --rcfile | --init-file | [-+]*[oO]) skip=1 ;;
        [-+]*) ;;
        *) return 0 ;;
      esac
    done
    return 1
  }
  if [[ $- == *i* && -t 0 && -t 1 && -z ${BASH_EXECUTION_STRING-} && (! -f $0 || $0 -ef $BASH) ]] &&
    ! __kr_script; then
    if [[ $OSTYPE == msys || $OSTYPE == cygwin ]]; then
      # Git Bash. kr says whether this console is a session already: a variable alone doesn't,
      # because a window that was opened from a session inherits it.
      if [[ -n ${KR_SESSION-} ]] && timeout 2 {kr} new --inside 2>/dev/null; then
        . {root}/shell/marks.bash
      else
        . {root}/shell/join.bash
      fi
    elif [[ -n ${KR_SESSION-} && ${KR_TTY-} == "$(tty)" ]]; then
      . {root}/shell/marks.bash
    else
      . {root}/shell/join.bash
    fi
  fi
  unset -f __kr_script __kr_in_path
  unset __kr_bin
fi
