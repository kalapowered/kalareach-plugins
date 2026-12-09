#!/usr/bin/env python3
"""Holds the reason of the RUSTSEC-2026-0659 entry true: no package reading JSON has a bool-keyed map.

    python3 scripts/check-bool-map-keys.py check
    python3 scripts/check-bool-map-keys.py self-test

.cargo/audit.toml lets RUSTSEC-2026-0659 through the advisories check because serde_json 1.0.151
builds an error message that is not valid UTF-8 only when text read with `serde_json::from_str` is
deserialized into a map whose key type reads a bool, and no package that depends on serde_json
declares such a map. An entry says nothing when a later change adds one, so this reads the Rust
sources of every package in the lock that depends on serde_json (the repository's own, the
registry's and the core repository's) and fails, with a plain sentence, when one declares a map or
set type whose key is `bool` or `Option<bool>`. Cargo resolves the lock for every platform at once,
so a package that only one target uses is read too.

The packages come from `cargo metadata --locked`, which needs Cargo, the lock and the downloaded
sources (it downloads what is missing) and changes nothing. Output that cannot be read, a package
folder that cannot be read and a package folder with no Rust file are a failure and never a pass.
The check, its step in plugins-ci and the entry go out together, in the commit that moves the core
pin to a package release that carries serde_json 1.0.157 or later.

What it sees: a type whose name ends in `Map` or `Set` (HashMap, BTreeMap, IndexMap, BTreeSet, ...),
with a `::` before the `<` or without, and `bool` or `Option<bool>` (also `std::option::Option` and
`core::option::Option`) as its first type argument. That covers a type alias of such a map, because
the alias holds the declaration. A declaration split over lines is read when only white space
stands between its parts. The self-test holds one that breaks after `<` and one that breaks before
`,`. A set is read although serde reads the standard sets from a list and not from an object: a
package can read its own set from an object.

What it does not see:
  - a key that is a newtype of a bool (`struct Switch(bool)`) or an alias of one (`type Flag = bool`);
  - a key type that another crate fills in: `Map<K, V>` that a caller uses as `Map<bool, V>`;
  - a map under a name that does not end in `Map` or `Set`, and a map that a macro builds;
  - a declaration with a comment or an attribute between its parts, or `::std::primitive::bool`;
  - a map type that a package that does not depend on serde_json declares and one that does uses;
  - whether text read with `from_str` reaches a declaration it found: it reads declarations only.
A mention in a comment or a string is read like a declaration, so it is a finding too. The folders
`tests`, `benches`, `examples` and `target` at the root of a package are not read, because the
package ships none of their code.

`self-test` runs the cases on made-up Rust source and made-up `cargo metadata` output: each case
lists its input and what the check must answer, so the file can be read without a run.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile

CRATE = "serde_json"
ADVISORY = "RUSTSEC-2026-0659"

# Folders at the root of a package that no build of the package reads.
SKIPPED_FOLDERS = {"target", "tests", "benches", "examples"}

# The key: bool, or Option<bool> with white space anywhere and an optional std or core path.
KEY = r"(?:bool|(?:(?:std|core)\s*::\s*option\s*::\s*)?Option\s*<\s*bool\s*>)"
# A type whose name ends in Map or Set, an optional `::` for a turbofish, and the key as its first
# type argument. White space includes line breaks.
BOOL_KEYED = re.compile(r"\b\w*(?:Map|Set)\s*(?:::\s*)?<\s*" + KEY + r"\s*[,>]")


def find_bool_keys(text):
    """The (line, declaration) of each map or set type in Rust source text that has a bool key."""
    return [
        (text.count("\n", 0, found.start()) + 1, re.sub(r"\s+", "", found.group(0)))
        for found in BOOL_KEYED.finditer(text)
    ]


def read_dependents(text):
    """The (name, version, folder) of each package that depends on serde_json, in `cargo metadata` output.

    Returns None when the output is not metadata with a resolved dependency graph.
    """
    try:
        metadata = json.loads(text)
        packages = {package["id"]: package for package in metadata["packages"]}
        crates = {package_id for package_id, package in packages.items() if package["name"] == CRATE}
        return sorted(
            (
                packages[node["id"]]["name"],
                packages[node["id"]]["version"],
                os.path.dirname(packages[node["id"]]["manifest_path"]),
            )
            for node in metadata["resolve"]["nodes"]
            if crates.intersection(node["dependencies"])
        )
    except (ValueError, KeyError, TypeError):
        return None


def raise_error(error):
    raise error


def scan_folder(folder):
    """How many Rust files a package's folder holds, and where they declare a bool key.

    Returns (files, findings); a finding is (path under the folder, line, declaration). Raises OSError
    when the folder or a file in it cannot be read.
    """
    files = 0
    findings = []
    for here, folders, names in os.walk(folder, onerror=raise_error):
        if here == folder:
            folders[:] = [name for name in folders if name not in SKIPPED_FOLDERS]
        folders.sort()
        for name in sorted(names):
            if not name.endswith(".rs"):
                continue
            path = os.path.join(here, name)
            with open(path, encoding="utf-8", errors="replace") as source:
                text = source.read()
            files += 1
            relative = os.path.relpath(path, folder).replace(os.sep, "/")
            findings += [(relative, line, declaration) for line, declaration in find_bool_keys(text)]
    return files, findings


def evaluate(dependents):
    """The status and the report lines for the packages that depend on serde_json."""
    lines = [f"{CRATE} dependents"]
    if dependents is None:
        lines += [
            "",
            f"The packages that depend on {CRATE} could not be read:",
            "  - the output of `cargo metadata` is not a resolved dependency graph, so it is not known "
            "which packages to read",
        ]
        return 1, lines
    unread = []
    found = []
    for name, version, folder in dependents:
        try:
            files, declared = scan_folder(folder)
        except OSError as error:
            lines.append(f"  {name} {version}: not read")
            unread.append(f"{name} {version}: its sources could not be read ({error})")
            continue
        lines.append(f"  {name} {version}: Rust files read: {files}")
        if files == 0:
            unread.append(f"{name} {version}: its folder holds no Rust file, so nothing was read")
        found += [f"{name} {version}, {path} line {line}: {text}" for path, line, text in declared]
    if not dependents:
        lines.append(f"  no package depends on {CRATE}")
    if unread:
        lines += ["", "These packages could not be read, so it is not known whether they have a bool key:"]
        lines += [f"  - {problem}" for problem in unread]
    if found:
        lines += ["", f"The reason of the {ADVISORY} entry in .cargo/audit.toml no longer holds:"]
        lines += [
            f"  - {finding} is a map or set type with a bool key. Text that {CRATE} reads with "
            "from_str into such a type can make it build an error message that is not valid UTF-8. "
            f"Take the key type out, or move to {CRATE} 1.0.156 or later and take the entry out."
            for finding in found
        ]
    if unread or found:
        return 1, lines
    lines += [
        "",
        f"No package that depends on {CRATE} declares a map or set type with a bool or Option<bool> "
        f"key, so the fault that {ADVISORY} names has no type to act on.",
    ]
    return 0, lines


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
        print(f"{CRATE} dependents\n\nThe packages that depend on {CRATE} could not be read:\n  - {error}")
        return 1
    if result.returncode != 0:
        tail = result.stderr.strip().splitlines()[-1:] or ["no message"]
        print(
            f"{CRATE} dependents\n\nThe packages that depend on {CRATE} could not be read:\n"
            f"  - `cargo metadata --locked` failed: {tail[0]}"
        )
        return 1
    status, lines = evaluate(read_dependents(result.stdout))
    print("\n".join(lines))
    return status


# ---------------------------------------------------------------------------------------------
# The self-test.

# Each declaration case: its name, a made-up Rust source and the (line, declaration) pairs that
# must be found in it, with white space left out of the declaration.
DECLARATIONS = [
    (
        "a map keyed by bool",
        "struct A {\n    flags: HashMap<bool, String>,\n}\n",
        [(2, "HashMap<bool,")],
    ),
    (
        "a map keyed by Option<bool>",
        "type A = BTreeMap<Option<bool>, u8>;\n",
        [(1, "BTreeMap<Option<bool>,")],
    ),
    (
        "Option<bool> with its path",
        "type A = BTreeMap<std::option::Option<bool>, u8>;\n",
        [(1, "BTreeMap<std::option::Option<bool>,")],
    ),
    (
        "a set of bool",
        "type A = BTreeSet<bool>;\n",
        [(1, "BTreeSet<bool>")],
    ),
    (
        "a type alias of such a map, behind a path",
        "pub type Flags = std::collections::HashMap<bool, Vec<u8>>;\n",
        [(1, "HashMap<bool,")],
    ),
    (
        "a map in the type arguments of a call",
        "let found = flags.collect::<IndexMap<bool, u8>>();\n",
        [(1, "IndexMap<bool,")],
    ),
    (
        "a map with a turbofish",
        "let found = HashMap::<bool, u8>::new();\n",
        [(1, "HashMap::<bool,")],
    ),
    (
        "a declaration split over lines, after the bracket and after the key",
        "struct A {\n    flags: HashMap<\n        bool,\n        String,\n    >,\n}\n",
        [(2, "HashMap<bool,")],
    ),
    (
        "a declaration with a line break before the comma",
        "type A = BTreeMap<Option<bool>\n    , u8>;\n",
        [(1, "BTreeMap<Option<bool>,")],
    ),
    (
        "a map keyed by String passes",
        "type A = HashMap<String, bool>;\n",
        [],
    ),
    (
        "a map keyed by an integer with Option<bool> values passes",
        "type A = BTreeMap<u32, Option<bool>>;\n",
        [],
    ),
    (
        "a list and an option of bool pass",
        "struct A {\n    a: Vec<bool>,\n    b: Option<bool>,\n}\n",
        [],
    ),
]

# Each package case: its name, the made-up packages (name, version, whether it depends on
# serde_json, and its files by path under its folder, or None for no folder), the status the
# check must answer, a phrase the report must hold and a phrase it must not hold.
PACKAGE_CASES = [
    (
        "a package that depends on serde_json and has only String keys passes",
        [("reader", "1.0.0", True, {"src/lib.rs": "pub struct A { pub flags: HashMap<String, bool> }\n"})],
        0,
        "reader 1.0.0: Rust files read: 1",
        "no longer holds",
    ),
    (
        "a bool key in a package that depends on serde_json is refused and located",
        [
            (
                "reader",
                "1.0.0",
                True,
                {
                    "src/lib.rs": "mod map;\n",
                    "src/map.rs": "pub struct A {\n    pub flags: BTreeMap<bool, u8>,\n}\n",
                },
            )
        ],
        1,
        "reader 1.0.0, src/map.rs line 2: BTreeMap<bool,",
        "No package that depends",
    ),
    (
        "a bool key in a package that does not depend on serde_json is not read",
        [
            ("reader", "1.0.0", True, {"src/lib.rs": "pub fn read() {}\n"}),
            ("other", "2.0.0", False, {"src/lib.rs": "type A = HashMap<bool, u8>;\n"}),
        ],
        0,
        "reader 1.0.0: Rust files read: 1",
        "other 2.0.0",
    ),
    (
        "tests, benches, examples and target at the root of a package are not read",
        [
            (
                "reader",
                "1.0.0",
                True,
                {
                    "src/lib.rs": "pub fn read() {}\n",
                    "tests/flags.rs": "type A = HashMap<bool, u8>;\n",
                    "benches/flags.rs": "type A = HashMap<bool, u8>;\n",
                    "examples/flags.rs": "type A = HashMap<bool, u8>;\n",
                    "target/flags.rs": "type A = HashMap<bool, u8>;\n",
                },
            )
        ],
        0,
        "reader 1.0.0: Rust files read: 1",
        "no longer holds",
    ),
    (
        "a folder named tests inside src is read",
        [
            (
                "reader",
                "1.0.0",
                True,
                {"src/lib.rs": "mod tests;\n", "src/tests/mod.rs": "type A = HashSet<bool>;\n"},
            )
        ],
        1,
        "reader 1.0.0, src/tests/mod.rs line 1: HashSet<bool>",
        "No package that depends",
    ),
    (
        "a package folder that does not exist is a failure and not a pass",
        [("reader", "1.0.0", True, None)],
        1,
        "its sources could not be read",
        "No package that depends",
    ),
    (
        "a package folder with no Rust file is a failure and not a pass",
        [("reader", "1.0.0", True, {"README.md": "no source here\n"})],
        1,
        "its folder holds no Rust file",
        "No package that depends",
    ),
    (
        "a lock where no package depends on serde_json passes",
        [("other", "2.0.0", False, {"src/lib.rs": "pub fn read() {}\n"})],
        0,
        "no package depends on serde_json",
        "no longer holds",
    ),
]

# Each metadata case: its name, the output given to the check, the status the check must answer, a
# phrase the report must hold and a phrase it must not hold.
METADATA_CASES = [
    (
        "output that is not metadata is a failure and not a pass",
        "this is not JSON",
        1,
        "could not be read",
        "No package that depends",
    ),
    (
        "metadata with no resolved graph is a failure and not a pass",
        json.dumps({"packages": [], "resolve": None}),
        1,
        "could not be read",
        "No package that depends",
    ),
]


def made_up_metadata(root, packages):
    """`cargo metadata` output for made-up packages, with each package's files written under `root`."""
    crate = f"{CRATE} 1.0.151"
    entries = [
        {
            "id": crate,
            "name": CRATE,
            "version": "1.0.151",
            "manifest_path": os.path.join(root, CRATE, "Cargo.toml"),
        }
    ]
    nodes = [{"id": crate, "dependencies": []}]
    for name, version, depends, files in packages:
        folder = os.path.join(root, name)
        for relative, text in (files or {}).items():
            path = os.path.join(folder, relative)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8") as handle:
                handle.write(text)
        entries.append(
            {
                "id": f"{name} {version}",
                "name": name,
                "version": version,
                "manifest_path": os.path.join(folder, "Cargo.toml"),
            }
        )
        nodes.append({"id": f"{name} {version}", "dependencies": [crate] if depends else []})
    return json.dumps({"packages": entries, "resolve": {"nodes": nodes}})


def judge(answered, lines, status, holds, absent):
    """Whether an answer is the wanted one, and the lines that show why not."""
    report = "\n".join(lines)
    right = answered == status and holds in report and absent not in report
    return right, f"      status {answered}, wanted {status}; the report was:\n      " + report.replace(
        "\n", "\n      "
    )


def results():
    """The (name, right, details) of every case."""
    for name, text, wanted in DECLARATIONS:
        found = find_bool_keys(text)
        yield name, found == wanted, f"      found {found}, wanted {wanted}"
    for name, packages, status, holds, absent in PACKAGE_CASES:
        with tempfile.TemporaryDirectory() as root:
            answered, lines = evaluate(read_dependents(made_up_metadata(root, packages)))
        yield (name, *judge(answered, lines, status, holds, absent))
    for name, text, status, holds, absent in METADATA_CASES:
        answered, lines = evaluate(read_dependents(text))
        yield (name, *judge(answered, lines, status, holds, absent))


def self_test():
    failed = 0
    total = 0
    for name, right, details in results():
        total += 1
        print(("ok    " if right else "FAIL  ") + name)
        if not right:
            failed += 1
            print(details)
    print(f"{total - failed} of {total} cases hold")
    return 1 if failed else 0


# ---------------------------------------------------------------------------------------------


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check", help="fail when a package that reads JSON declares a bool-keyed map")
    commands.add_parser("self-test", help="prove each answer on made-up Rust source and metadata")
    arguments = parser.parse_args(argv)
    if arguments.command == "self-test":
        return self_test()
    return run_check()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
