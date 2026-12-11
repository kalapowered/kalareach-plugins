#!/usr/bin/env python3
"""Holds the committed tester snapshot to the list of the key identifiers of the tester roots.

    python3 -I scripts/check-tester-snapshot.py stands
    python3 -I scripts/check-tester-snapshot.py verify
    python3 -I scripts/check-tester-snapshot.py identifiers

`tester-roots.txt` lists the key identifiers of the tester roots, and `snapshots/tester` is the
generation signed under one. Until that generation is committed the list names no key and no
snapshot stands, and each check passes on that state. Each check holds one rule:

    stands       where the list names a key, `snapshots/tester/root.json` stands, so a list is never
                 committed without the snapshot of the root its keys sign
    verify       where `snapshots/tester` stands, the catalogue program verifies it with the
                 generation's expiry waived, because a tester generation expires with its root and a
                 committed copy has to keep verifying after that date
    identifiers  where `snapshots/tester` stands, the catalogue program's reading of
                 `snapshots/tester/root.json` says `listed` for every key identifier it names, so
                 the list covers the whole root

A check prints the files it read and a count, and never the value of a key identifier: any
identifier in the catalogue program's own words is hidden before it is printed. It runs from the
repository root whatever the folder it is called from, and its exit status is 1 on a refusal.
"""

import argparse
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LIST = "tester-roots.txt"
SNAPSHOT = "snapshots/tester"
SNAPSHOT_ROOT = SNAPSHOT + "/root.json"
CATALOGUE = ["cargo", "run", "--locked", "--quiet", "-p", "kalareach-catalogue", "--"]

IDENTIFIER = re.compile(r"[0-9a-f]{64}")
# What `key-identifiers --root` prints: one line for each key identifier of each role, and then how
# many of the root's identifiers the list names.
ROLE_LINE = re.compile(r"(\S+) [0-9a-f]{64} (listed|not listed)")
COUNT_LINE = re.compile(r"the list names (\d+) of the (\d+) key identifiers of this root")
TAIL_LINES = 8


def say(text):
    print(f"check-tester-snapshot: {text}")


def refuse(text):
    say(text)
    return 1


def hidden(text):
    """The text with every key identifier in it replaced."""
    return IDENTIFIER.sub("<identifier>", text)


def named_keys():
    """How many lines of the list name a key, or None where the list cannot be read.

    A line that is blank or whose first character after white space is `#` names none, as the
    catalogue program reads the list.
    """
    try:
        with open(os.path.join(ROOT, LIST), "rb") as handle:
            text = handle.read().decode("ascii", errors="replace")
    except OSError:
        return None
    lines = [line.strip() for line in text.split("\n")]
    return sum(1 for line in lines if line and not line.startswith("#"))


def snapshot_stands():
    return os.path.isdir(os.path.join(ROOT, SNAPSHOT))


def catalogue(*arguments):
    """The finished catalogue program, run in the repository root, or None where it cannot start."""
    try:
        return subprocess.run(
            CATALOGUE + list(arguments),
            cwd=ROOT,
            capture_output=True,
            text=True,
            errors="replace",
            check=False,
        )
    except OSError:
        return None


def program_failed(done, what):
    """Says that the catalogue program did not do `what`, with the end of what it wrote."""
    if done is None:
        return refuse(f"the catalogue program could not be started, so {what} was not read")
    status = refuse(f"the catalogue program refused {what} (exit {done.returncode})")
    for line in done.stderr.strip().splitlines()[-TAIL_LINES:]:
        print(f"  {hidden(line)}")
    return status


def check_stands():
    keys = named_keys()
    if keys is None:
        return refuse(f"{LIST} cannot be read, and the tester snapshot is held to it")
    if keys == 0:
        say(f"{LIST} names no key, so no tester snapshot is needed")
        return 0
    if not os.path.isfile(os.path.join(ROOT, SNAPSHOT_ROOT)):
        return refuse(
            f"{LIST} names {keys} key(s) but {SNAPSHOT_ROOT} does not stand: "
            "a list that names a tester key is committed with the snapshot that those keys sign"
        )
    say(f"{LIST} names {keys} key(s) and {SNAPSHOT_ROOT} stands")
    return 0


def check_verify():
    if not snapshot_stands():
        say(f"{SNAPSHOT} does not stand, so there is nothing to verify")
        return 0
    done = catalogue("verify", "--ignore-expiry", SNAPSHOT)
    if done is None or done.returncode != 0:
        return program_failed(done, f"{SNAPSHOT} with its expiry waived")
    answer = done.stdout.strip().splitlines()
    say(f"{SNAPSHOT} verifies with its expiry waived")
    if answer:
        print(f"  {hidden(answer[0])}")
    return 0


def check_identifiers():
    if not snapshot_stands():
        say(f"{SNAPSHOT} does not stand, so there is no root to read")
        return 0
    done = catalogue("key-identifiers", "--root", SNAPSHOT_ROOT)
    if done is None or done.returncode != 0:
        return program_failed(done, f"{SNAPSHOT_ROOT} for its key identifiers")
    # The root form of the command cannot print the kind of the root, a tester root or an ordinary
    # one: the kind is decided from the form of the key files, which are label-carrying private
    # files kept outside every checkout, so a root file does not hold it. What a root file does
    # show is the part of the decision that the list makes, and that is what is held here: every
    # key identifier of the root is one the list names, which the command says line by line and in
    # its count. The kind itself is read where the keys are, when the root is signed.
    lines = done.stdout.splitlines()
    roles = [match.group(2) for match in map(ROLE_LINE.fullmatch, lines) if match]
    counts = [match.groups() for match in map(COUNT_LINE.fullmatch, lines) if match]
    if not roles or len(counts) != 1:
        return refuse(
            f"the answer for {SNAPSHOT_ROOT} has {len(roles)} role line(s) and {len(counts)} count "
            "line(s), where it has to have at least one role line and one count line"
        )
    named, total = (int(count) for count in counts[0])
    unlisted = roles.count("not listed")
    if unlisted or named != total or total < 1:
        return refuse(
            f"{LIST} does not list every key identifier of {SNAPSHOT_ROOT}: {unlisted} of "
            f"{len(roles)} role line(s) say `not listed`, and the list names {named} of the "
            f"{total} identifiers"
        )
    say(f"{SNAPSHOT_ROOT}: {len(roles)} role line(s), each listed")
    say(f"{LIST} names {named} of the {total} key identifiers of {SNAPSHOT_ROOT}")
    return 0


CHECKS = {"stands": check_stands, "verify": check_verify, "identifiers": check_identifiers}


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("check", choices=list(CHECKS))
    return CHECKS[parser.parse_args(argv).check]()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
