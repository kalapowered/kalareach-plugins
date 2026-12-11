#!/usr/bin/env bash
#
# Generates a set of development signing keys for the catalogue pipeline.
#
#   scripts/generate-development-keys.sh
#   scripts/generate-development-keys.sh /path/outside/the/repository
#   scripts/generate-development-keys.sh --tester /path/outside/the/repository
#
# Four keys, one per TUF role. Separate keys per role are the point of the design: a compromised
# timestamp key lets an attacker hold a client on an old generation, and nothing more.
#
# With --tester the keys are tester keys: each file is a private key under a label of its own,
# which the pipeline reads as a tester key. The signing library reads a private key only under the
# ordinary label, so a checkout from before this label cannot read these files. The key goes from
# OpenSSL to its file through a pipe that changes the label on the way, so no key is ever on the
# disk under the ordinary label, not even for an instant, and the script fails where any part of
# the pipe fails. The script then checks the label of every file.
#
# The keys are written outside this repository and the script refuses to write inside it. A key
# that reaches a commit has to be rotated, so the safest place for one is somewhere a commit cannot
# reach. The pipeline runs the same check before it signs anything.
#
# The plain form makes development keys. The tester form makes the tester catalogue's keys.
# Production keys are generated in the signing environment, on the machine that will hold them, and
# never leave it.

set -euo pipefail

repository_root="$(cd "$(dirname "$0")/.." && pwd -P)"
default_dir="${XDG_DATA_HOME:-$HOME/.local/share}/kalareach-plugins/signing"

tester=0
if [ "${1:-}" = "--tester" ]; then
    tester=1
    shift
fi
if [ "$#" -gt 1 ]; then
    echo "usage: generate-development-keys.sh [--tester] [DIR]" >&2
    exit 2
fi
target="${1:-$default_dir}"
case "$target" in
    -*)
        echo "usage: generate-development-keys.sh [--tester] [DIR]" >&2
        exit 2
        ;;
esac

# The label is put together here, as the pipeline puts it together, so that this file does not look
# like a private key to the pipeline's scan of the working tree.
dashes="-----"
tester_label="KALAREACH TESTER PRIVATE KEY"
plain_label="PRIVATE KEY"
tester_begin="${dashes}BEGIN ${tester_label}${dashes}"
tester_end="${dashes}END ${tester_label}${dashes}"
plain_begin="${dashes}BEGIN ${plain_label}${dashes}"
plain_end="${dashes}END ${plain_label}${dashes}"

if ! command -v openssl >/dev/null 2>&1; then
    echo "openssl is required to generate keys" >&2
    exit 1
fi

mkdir -p "$target"
# -P resolves every symlink, so a directory that points inside the repository is caught by the
# containment check below rather than by the logical path it was typed as.
target="$(cd "$target" && pwd -P)"

case "$target/" in
    "$repository_root"/*)
        echo "$target is inside $repository_root; signing keys live outside the repository" >&2
        exit 1
        ;;
esac

chmod 700 "$target"

# Each role gets its own key. Creation is exclusive, so a dangling symlink left in place of a key
# file cannot make OpenSSL write through it to somewhere else. The mask makes every file private
# from its first byte.
umask 077
set -C
for role in root targets snapshot timestamp; do
    key="$target/$role.pem"
    if [ -e "$key" ] || [ -L "$key" ]; then
        echo "$key exists; remove it first to replace the $role key" >&2
        exit 1
    fi
    if ! : > "$key"; then
        echo "$key could not be created" >&2
        exit 1
    fi
    chmod 600 "$key"
    if [ "$tester" = 1 ]; then
        # OpenSSL writes the key to the pipe, awk holds it whole and checks that it is one block
        # under the ordinary label, and only the same block under the tester label is written to
        # the file. A failure anywhere in the pipe leaves the file empty.
        if ! openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:3072 2>/dev/null \
            | awk -v plain_begin="$plain_begin" -v plain_end="$plain_end" \
                -v begin="$tester_begin" -v end="$tester_end" '
                { lines[NR] = $0 }
                END {
                    if (NR < 3 || lines[1] != plain_begin || lines[NR] != plain_end) exit 1
                    for (i = 2; i < NR; i++) if (index(lines[i], "-----") > 0) exit 1
                    print begin
                    for (i = 2; i < NR; i++) print lines[i]
                    print end
                }' >| "$key"; then
            : >| "$key"
            echo "$key could not be written in the tester form" >&2
            exit 1
        fi
    else
        openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:3072 -out "$key" 2>/dev/null
    fi
    chmod 600 "$key"
    echo "wrote $key"
done
set +C

if [ "$tester" = 1 ]; then
    for role in root targets snapshot timestamp; do
        key="$target/$role.pem"
        if [ ! -s "$key" ] \
            || [ "$(head -n 1 "$key")" != "$tester_begin" ] \
            || [ "$(tail -n 1 "$key")" != "$tester_end" ] \
            || grep -q -F -e "$plain_begin" "$key"; then
            echo "$key is not in the tester form" >&2
            exit 1
        fi
    done
    cat <<EOF

Four tester keys are in $target. Each file carries the tester label.

Nothing signs with them yet. Read their identifiers:

    cargo run --locked -p kalareach-catalogue -- key-identifiers --signing-dir "$target"

Then follow "The tester root's signing" in docs/pipeline.md.
EOF
    exit 0
fi

cat <<EOF

Four development keys are in $target.

Write the trust root over them:

    cargo run -p kalareach-catalogue -- root --signing-dir "$target"

Then build a generation:

    cargo run -p kalareach-catalogue -- build --signing-dir "$target" --out /tmp/kalareach-catalogue-build
EOF
