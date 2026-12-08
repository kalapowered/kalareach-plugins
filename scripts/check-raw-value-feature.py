#!/usr/bin/env python3
"""Holds the reason of the two serde_json advisory entries true: no package of the lock turns on `raw_value`.

    python3 scripts/check-raw-value-feature.py check
    python3 scripts/check-raw-value-feature.py self-test

.cargo/audit.toml lets RUSTSEC-2026-0649 and RUSTSEC-2026-0650 through the advisories check because
the code both advisories name is compiled only with serde_json's `raw_value` feature, and no package
of the lock turns that feature on. An entry says nothing when a later change does turn it on, so
this reads the features that Cargo resolves for every serde_json release in the lock and fails,
with a plain sentence, when `raw_value` is one of them. Cargo resolves them for every platform at
once, so a feature that only one target turns on is seen too.

The features come from `cargo metadata --locked`, which needs Cargo and the lock and changes
neither. Output that cannot be read, and a lock that does not resolve, are a failure and never a
pass. The check, its step in plugins-ci and the two entries go out together, in the commit that
moves the core pin to a package release that carries serde_json 1.0.157 or later.

`self-test` runs the cases on a made-up `cargo metadata` output: each case lists its input and
what the check must answer, so the file can be read without a run.
"""

import argparse
import json
import subprocess
import sys

CRATE = "serde_json"
FEATURE = "raw_value"


def read_releases(text):
    """The resolved features of each serde_json release in `cargo metadata` output.

    Returns a list of (version, features) pairs, or None when the output is not metadata with a
    resolved dependency graph.
    """
    try:
        metadata = json.loads(text)
        packages = {package["id"]: package for package in metadata["packages"]}
        return [
            (packages[node["id"]]["version"], list(node["features"]))
            for node in metadata["resolve"]["nodes"]
            if packages[node["id"]]["name"] == CRATE
        ]
    except (ValueError, KeyError, TypeError):
        return None


def evaluate(text):
    """The status and the report lines for the output of `cargo metadata`."""
    releases = read_releases(text)
    lines = [f"{CRATE} features"]
    if releases is None:
        lines += [
            "",
            f"The features of {CRATE} could not be read:",
            "  - the output of `cargo metadata` is not a resolved dependency graph, so it is not known "
            f"whether {FEATURE} is on",
        ]
        return 1, lines
    lines += [f"  {CRATE} {version}: {', '.join(sorted(features))}" for version, features in releases]
    if not releases:
        lines.append(f"  {CRATE} is not in the lock")
    findings = [
        f"{CRATE} {version} is built with its {FEATURE} feature, which the advisory entries in "
        ".cargo/audit.toml say is off. Find what turns it on with `cargo tree --locked -e features "
        f"--target all -i {CRATE}` and turn it off, or move to a release of {CRATE} that the "
        "advisories do not name and take the entries out."
        for version, features in releases
        if FEATURE in features
    ]
    if not findings:
        lines += [
            "",
            f"No package of the lock turns on the {FEATURE} feature of {CRATE}, so the code that the "
            "advisory entries in .cargo/audit.toml name is not built.",
        ]
        return 0, lines
    lines += ["", "The reason of the advisory entries in .cargo/audit.toml no longer holds:"]
    lines += [f"  - {finding}" for finding in findings]
    return 1, lines


def run_check():
    try:
        root = subprocess.run(
            ["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True
        ).stdout.strip()
        result = subprocess.run(
            ["cargo", "metadata", "--locked", "--format-version", "1"],
            cwd=root,
            capture_output=True,
            text=True,
        )
    except (OSError, subprocess.CalledProcessError) as error:
        print(f"{CRATE} features\n\nThe features of {CRATE} could not be read:\n  - {error}")
        return 1
    if result.returncode != 0:
        tail = result.stderr.strip().splitlines()[-1:] or ["no message"]
        print(
            f"{CRATE} features\n\nThe features of {CRATE} could not be read:\n"
            f"  - `cargo metadata --locked` failed: {tail[0]}"
        )
        return 1
    status, lines = evaluate(result.stdout)
    print("\n".join(lines))
    return status


# ---------------------------------------------------------------------------------------------
# The self-test.


def metadata(*releases):
    """The part of `cargo metadata` output that the check reads, for (name, version, features) releases."""
    return json.dumps(
        {
            "packages": [
                {"id": f"{name} {version}", "name": name, "version": version}
                for name, version, _ in releases
            ],
            "resolve": {
                "nodes": [
                    {"id": f"{name} {version}", "features": features}
                    for name, version, features in releases
                ]
            },
        }
    )


# Each case: its name, the made-up `cargo metadata` output, the status the check must answer, a
# phrase the report must hold and a phrase it must not hold (None for no such phrase).
CASES = [
    (
        "the features this lock resolves (alloc, default, std) pass",
        metadata(("serde_json", "1.0.151", ["alloc", "default", "std"])),
        0,
        "No package of the lock turns on the raw_value feature of serde_json",
        "no longer holds",
    ),
    (
        "raw_value among the features is refused and the release is named",
        metadata(("serde_json", "1.0.151", ["alloc", "default", "raw_value", "std"])),
        1,
        "serde_json 1.0.151 is built with its raw_value feature",
        "No package of the lock",
    ),
    (
        "a lock without serde_json passes",
        metadata(("serde", "1.0.229", ["default", "derive"])),
        0,
        "serde_json is not in the lock",
        "no longer holds",
    ),
    (
        "with two releases, only the one that has the feature is named",
        metadata(
            ("serde_json", "1.0.150", ["alloc", "default", "raw_value", "std"]),
            ("serde_json", "1.0.151", ["alloc", "default", "std"]),
        ),
        1,
        "serde_json 1.0.150 is built with its raw_value feature",
        "serde_json 1.0.151 is built",
    ),
    (
        "a feature of that name on another package is not serde_json's",
        metadata(
            ("schemars", "1.2.2", ["default", "raw_value"]),
            ("serde_json", "1.0.151", ["alloc", "default", "std"]),
        ),
        0,
        "serde_json 1.0.151: alloc, default, std",
        "no longer holds",
    ),
    (
        "output that is not metadata is a failure and not a pass",
        "this is not JSON",
        1,
        "could not be read",
        "No package of the lock",
    ),
    (
        "metadata with no resolved graph is a failure and not a pass",
        json.dumps({"packages": [], "resolve": None}),
        1,
        "could not be read",
        "No package of the lock",
    ),
]


def self_test():
    failed = 0
    for name, text, status, holds, absent in CASES:
        answered, lines = evaluate(text)
        report = "\n".join(lines)
        right = answered == status and holds in report and (absent is None or absent not in report)
        print(("ok    " if right else "FAIL  ") + name)
        if not right:
            failed += 1
            print(f"      status {answered}, wanted {status}; the report was:")
            print("      " + report.replace("\n", "\n      "))
    print(f"{len(CASES) - failed} of {len(CASES)} cases hold")
    return 1 if failed else 0


# ---------------------------------------------------------------------------------------------


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check", help="fail when a package of the lock turns on raw_value")
    commands.add_parser("self-test", help="prove each answer on a made-up cargo metadata output")
    arguments = parser.parse_args(argv)
    if arguments.command == "self-test":
        return self_test()
    return run_check()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
