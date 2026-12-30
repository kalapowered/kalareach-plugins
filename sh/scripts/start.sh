# SPDX-License-Identifier: Apache-2.0
# Written by kr, which replaces this file: changes here are lost.
# Sourced from ~/.profile, which plain sh and sometimes bash read. It does nothing when kr is gone.

if [ -n "${BASH_VERSION-}" ] && ! shopt -qo posix; then
  . {root}/shell/start.bash
elif [ -x {kr} ] && [ -O {root} ]; then
  # Plain sh gets the command, but no session of its own.
  case ":$PATH:" in
    *:{bin}:*) ;;
    *) PATH={bin}:$PATH ;;
  esac
fi
