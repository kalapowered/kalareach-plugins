#!/usr/bin/env bash
#
# Runs the outgoing-records check over the commits being sent and over the package folders that the
# repository publishes.
#
#   scripts/check-outgoing-packages.sh [check-outgoing-records.py arguments]
#
# The package folders are those of every plugin and those of the development snapshot, which is
# always committed, and those of the tester snapshot where it stands. The tester snapshot is
# committed once, with its list of key identifiers, and a package folder pattern that matches no
# directory is a finding of the check: a tester snapshot without a package folder fails, and a tree
# without a tester snapshot is not asked for one. The arguments are passed on after the folders.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

folders=(
  --package-dir 'plugins/*/*'
  --package-dir 'snapshots/development/targets/packages/*/*/*'
)
if [ -e snapshots/tester ]; then
  folders+=(--package-dir 'snapshots/tester/targets/packages/*/*/*')
fi

exec python3 -I scripts/check-outgoing-records.py check "${folders[@]}" "$@"
