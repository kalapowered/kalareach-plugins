#!/usr/bin/env python3
"""Ties the RUSTSEC-2026-0659 entry to the state its reason was read at, and scans for bool-keyed maps.

    python3 scripts/check-bool-map-keys.py check
    python3 scripts/check-bool-map-keys.py self-test

.cargo/audit.toml lets RUSTSEC-2026-0659 through the advisories check. serde_json 1.0.151 builds an
error message that is not valid UTF-8 only when all three of these hold: the text is read through
serde_json's `StrRead` (`from_str`, `Deserializer::from_str`, or a stream made from either), a map
key is read as a bool by the map key reader, and the key's first character is outside ASCII and is
not written as an escape. On 9 December 2026 the sources were read, and no type that a package of the
lock reads from text has a map key that reads a bool; the one untrusted text that reaches `StrRead`, a
package manifest, is read into such types. That is a read of a state, and this script does not prove
that no key reads a bool.

`check` ties the entry to that state, and then scans. It fails when any of these differs from the
constants below, which carry the date of the read:
  - the core repository's revision: every package of the lock that comes from the core repository
    is at CORE_REVISION, and at no other revision;
  - the packages: the versions of serde_json, and the (name, version) list of the packages that
    depend on it;
  - the repository's own places that read JSON text: for each file of the workspace's member
    packages that the scan reads, the count of `serde_json::from_str`, `Deserializer::from_str`,
    `StrRead`, `StreamDeserializer`, and of a bare `from_str(` or `from_str::<` in a file that names
    serde_json. A definition (`fn from_str`) and a `from_str` in a file that does not name
    serde_json are not counted.
Each failure says what differs and then what to do: where the lock holds serde_json 1.0.156 or later,
take the entry, both check scripts and their steps out; otherwise read the reachability again by
the steps in docs/pipeline.md, and set the constants in the same commit as the change.

The scan then reads the Rust sources of every package in the lock that depends on serde_json (the
repository's own, the registry's and the core repository's) and fails when one declares a map or set
type whose key is `bool` or `Option<bool>`. Cargo resolves the lock for every platform at once, so a
package that only one target uses is read too. The script cannot hide a change of the state that was
read, nor a declaration of a form that the scan reads.

What the scan sees: a type whose name ends in `Map` or `Set` (HashMap, BTreeMap, IndexMap, BTreeSet,
...), with a `::` before the `<` or without, and `bool` or `Option<bool>` (also `std::option::Option`,
`::std::option::Option`, `core::option::Option`) as its first type argument. That covers a type alias
of such a map, because the alias holds the declaration. A declaration split over lines is read when
only white space stands between its parts: the self-test holds a break after `<`, a break before `,`
and a break inside `Option<...>`. A set is read although serde reads the standard sets from a list
and not from an object: a package can read its own set from an object.

What the scan does not see:
  - a wrapper of a bool as the key: `Box<bool>`, `Reverse<bool>`, `Wrapping<bool>`,
    `Option<Option<bool>>`;
  - a key type that reads a bool in its own way: a newtype of a bool, an alias of one
    (`type Flag = bool`), `#[serde(from = "bool")]`, `try_from = "bool"`, `transparent`, a hand-written
    `deserialize_bool`;
  - a hand-written visitor that reads keys with `next_key::<bool>()` or `next_entry::<bool, _>()`,
    which names no map type;
  - a type parameter that code fills in with a bool (`Map<K, V>` used as `Map<bool, V>`), in the
    same crate or in another;
  - an inferred `_` key;
  - a map under a name that does not end in `Map` or `Set`, and a map that a macro builds;
  - a declaration with a comment or an attribute between its parts, and `::std::primitive::bool`;
  - a map type that a package without a direct dependency on serde_json declares for one that has it;
  - code that Cargo compiles and the scan does not read: a build script's output taken in with
    `include!`, a `#[path]` or `include!` file outside the package's folder, a folder behind a
    symbolic link, and the folders that the scan leaves out (`tests`, `benches`, `examples` and
    `target` at the root of a package; a build target can name a file in them);
  - whether text that reaches `from_str` reaches a declaration that was found: it reads declarations.
A mention in a comment or a string is read like a declaration, so it is a finding too.

The packages come from `cargo metadata --locked`, which needs Cargo, the lock and the downloaded
sources (it downloads what is missing) and changes nothing. Output that cannot be read, a package
folder that cannot be read and a package folder with no Rust file are a failure and never a pass.
The check, its step in plugins-ci and the entry go out together, in the commit that moves the core
pin to a package release that carries serde_json 1.0.157 or later.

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

# The state that the reason of the entry was read at, on this date.
READ_ON = "9 December 2026"
# The core repository's git address, and the one revision that every package from it is at.
CORE_SOURCE = "git+https://github.com/kalapowered/kalareach.git"
CORE_REVISION = "28abb2a9c397011428ca7d6c3f71a2c30d5ecb77"
# The versions of serde_json, and the (name, version) of the packages that depend on it.
SERDE_JSON_VERSIONS = ["1.0.151"]
DEPENDENTS = [
    ("kalareach-catalogue", "0.1.0"),
    ("kr-plugin-sdk", "0.1.0"),
    ("kr-protocol", "0.1.0"),
    ("olpc-cjson", "0.1.4"),
    ("schemars", "1.2.2"),
    ("tough", "0.24.0"),
]
# The places in the files of the workspace's member packages that read JSON text, by (package, file):
# a rendered index that the benchmark parses back, which is the pipeline's own output.
TEXT_READS = {("kalareach-catalogue", "src/bench.rs"): 1}

# Folders at the root of a package that no build of the package reads by default.
SKIPPED_FOLDERS = {"target", "tests", "benches", "examples"}

# The key: bool, or Option<bool> with white space anywhere and an optional std or core path.
KEY = r"(?:bool|(?:(?:::\s*)?(?:std|core)\s*::\s*option\s*::\s*)?Option\s*<\s*bool\s*>)"
# A type whose name ends in Map or Set, an optional `::` for a turbofish, and the key as its first
# type argument. White space includes line breaks.
BOOL_KEYED = re.compile(r"\b\w*(?:Map|Set)\s*(?:::\s*)?<\s*" + KEY + r"\s*[,>]")

# The places that read JSON text. A qualified read counts in any file; a bare `from_str(` or
# `from_str::<` counts only in a file that names serde_json, and a definition does not count.
QUALIFIED_READ = re.compile(r"\b(?:serde_json|Deserializer)\s*::\s*from_str\b")
BARE_READ = re.compile(r"(?<![\w:])(?<!fn )from_str\s*(?:\(|::\s*<)")
STREAM_READ = re.compile(r"\b(?:StrRead|StreamDeserializer)\b")

INSTRUCTION = (
    f"Where the lock now holds {CRATE} 1.0.156 or later, take the entry, both check scripts and their "
    "steps out. Otherwise read the reachability again by the steps in docs/pipeline.md, and set the "
    "constants at the head of scripts/check-bool-map-keys.py in the same commit as the change."
)


def find_bool_keys(text):
    """The (line, declaration) of each map or set type in Rust source text that has a bool key."""
    return [
        (text.count("\n", 0, found.start()) + 1, re.sub(r"\s+", "", found.group(0)))
        for found in BOOL_KEYED.finditer(text)
    ]


def count_text_reads(text):
    """How many places in Rust source text read JSON text."""
    count = len(QUALIFIED_READ.findall(text)) + len(STREAM_READ.findall(text))
    if CRATE in text:
        count += len(BARE_READ.findall(text))
    return count


def core_revision(package):
    """The revision of a package that comes from the core repository, or None for any other package."""
    source = package.get("source") or ""
    if not source.startswith(CORE_SOURCE) or source[len(CORE_SOURCE) :][:1] not in ("", "?", "#"):
        return None
    return source.partition("#")[2] or source


def read_state(text):
    """What the check reads of `cargo metadata` output: the core revisions, the versions of
    serde_json, the packages that depend on it and the workspace's member packages, the last two as
    (name, version, folder). Returns None when the output is not metadata with a resolved graph.
    """
    try:
        metadata = json.loads(text)
        packages = {package["id"]: package for package in metadata["packages"]}
        crates = {package_id for package_id, package in packages.items() if package["name"] == CRATE}

        def described(package_id):
            package = packages[package_id]
            return package["name"], package["version"], os.path.dirname(package["manifest_path"])

        revisions = {core_revision(package) for package in packages.values()} - {None}
        return {
            "revisions": sorted(revisions),
            "versions": sorted(packages[package_id]["version"] for package_id in crates),
            "dependents": sorted(
                described(node["id"])
                for node in metadata["resolve"]["nodes"]
                if crates.intersection(node["dependencies"])
            ),
            "members": sorted(described(package_id) for package_id in metadata["workspace_members"]),
        }
    except (ValueError, KeyError, TypeError):
        return None


def differences(state):
    """The sentences that name how the lock differs from the state that the reason was read at."""
    found = []
    revisions = state["revisions"]
    if not revisions:
        found.append(
            f"No package of the lock comes from the core repository, and the reason was read at "
            f"{CORE_REVISION}."
        )
    elif revisions != [CORE_REVISION]:
        if len(revisions) == 1:
            found.append(
                f"The core repository's packages are at revision {revisions[0]}, and the reason was "
                f"read at {CORE_REVISION}."
            )
        else:
            found.append(
                f"The core repository's packages are at {len(revisions)} revisions "
                f"({', '.join(revisions)}), and the reason was read at {CORE_REVISION} alone."
            )
    if state["versions"] != SERDE_JSON_VERSIONS:
        found.append(
            f"{CRATE} is at {', '.join(state['versions']) or 'no version'} in the lock, and the "
            f"reason was read at {', '.join(SERDE_JSON_VERSIONS)}."
        )
    now = {(name, version) for name, version, _ in state["dependents"]}
    read = set(DEPENDENTS)
    if now != read:
        parts = []
        if now - read:
            parts.append("now also: " + ", ".join(f"{name} {version}" for name, version in sorted(now - read)))
        if read - now:
            parts.append("no longer: " + ", ".join(f"{name} {version}" for name, version in sorted(read - now)))
        found.append(
            f"The packages that depend on {CRATE} are not those that were read ({'; '.join(parts)})."
        )
    return found


def raise_error(error):
    raise error


def scan_folder(folder):
    """What a package's folder holds that the check reads.

    Returns (files, findings, reads): the number of Rust files; each place that declares a bool key
    as (path under the folder, line, declaration); and the count of places that read JSON text by
    path, for the files that have one. Raises OSError when the folder or a file cannot be read.
    """
    files = 0
    findings = []
    reads = {}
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
            if count_text_reads(text):
                reads[relative] = count_text_reads(text)
    return files, findings, reads


def evaluate(state):
    """The status and the report lines for the state that `read_state` returned."""
    lines = [f"{CRATE} dependents"]
    if state is None:
        lines += [
            "",
            f"The packages that depend on {CRATE} could not be read:",
            "  - the output of `cargo metadata` is not a resolved dependency graph, so it is not known "
            "which packages to read",
        ]
        return 1, lines
    scanned = {}

    def scan(folder):
        if folder not in scanned:
            try:
                scanned[folder] = scan_folder(folder)
            except OSError as error:
                scanned[folder] = error
        return scanned[folder]

    unread = []
    found = []
    for name, version, folder in state["dependents"]:
        result = scan(folder)
        if isinstance(result, OSError):
            lines.append(f"  {name} {version}: not read")
            unread.append(f"{name} {version}: its sources could not be read ({result})")
            continue
        files, declared, _ = result
        lines.append(f"  {name} {version}: Rust files read: {files}")
        if files == 0:
            unread.append(f"{name} {version}: its folder holds no Rust file, so nothing was read")
        found += [f"{name} {version}, {path} line {line}: {text}" for path, line, text in declared]
    if not state["dependents"]:
        lines.append(f"  no package depends on {CRATE}")
    reads = {}
    unread_members = set()
    for name, version, folder in state["members"]:
        result = scan(folder)
        if isinstance(result, OSError):
            problem = f"{name} {version}: its sources could not be read ({result})"
            if problem not in unread:
                unread.append(problem)
            unread_members.add(name)
            continue
        reads.update({(name, path): count for path, count in result[2].items()})
    lines += [
        f"  {name} {path}: places that read JSON text: {count}" for (name, path), count in sorted(reads.items())
    ]
    changes = differences(state)
    moved = [
        f"{name} {path}: {reads.get((name, path), 0)} now, {TEXT_READS.get((name, path), 0)} then"
        for name, path in sorted(set(reads) | set(TEXT_READS))
        if name not in unread_members and reads.get((name, path), 0) != TEXT_READS.get((name, path), 0)
    ]
    if moved:
        changes.append(
            "The places that read JSON text in the repository's own files are not those that were "
            f"read ({'; '.join(moved)})."
        )
    if changes:
        lines += [
            "",
            f"The state that the reason of the {ADVISORY} entry in .cargo/audit.toml was read at "
            f"({READ_ON}) has changed:",
        ]
        lines += [f"  - {change}" for change in changes]
        lines += ["", INSTRUCTION]
    if unread:
        lines += ["", "These packages could not be read, so it is not known whether they have a bool key:"]
        lines += [f"  - {problem}" for problem in unread]
    if found:
        lines += ["", f"The reason of the {ADVISORY} entry in .cargo/audit.toml no longer holds:"]
        lines += [
            f"  - {finding} is a map or set type with a bool key. Text that {CRATE} reads with from_str "
            "or Deserializer::from_str into such a type can make it build an error message that is "
            f"not valid UTF-8. Take the key type out, or move to {CRATE} 1.0.156 or later and take "
            "the entry out."
            for finding in found
        ]
    if changes or unread or found:
        return 1, lines
    lines += [
        "",
        f"The lock, the core revision and the places that read JSON text equal the state that the "
        f"{ADVISORY} entry was read at on {READ_ON}, and no map or set type with a bool or "
        "Option<bool> key was found in the forms that the scan reads.",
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
    status, lines = evaluate(read_state(result.stdout))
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
        "Option<bool> with the core path",
        "type A = BTreeMap<core::option::Option<bool>, u8>;\n",
        [(1, "BTreeMap<core::option::Option<bool>,")],
    ),
    (
        "Option<bool> with a leading ::",
        "type A = BTreeMap<::std::option::Option<bool>, u8>;\n",
        [(1, "BTreeMap<::std::option::Option<bool>,")],
    ),
    (
        "Option<bool> with spaces inside",
        "type A = BTreeMap< Option < bool > , u8>;\n",
        [(1, "BTreeMap<Option<bool>,")],
    ),
    (
        "Option<bool> with a line break inside",
        "type A = BTreeMap<Option<\n    bool\n>, u8>;\n",
        [(1, "BTreeMap<Option<bool>,")],
    ),
    (
        "a set of bool",
        "type A = BTreeSet<bool>;\n",
        [(1, "BTreeSet<bool>")],
    ),
    (
        "a set of Option<bool>",
        "type A = BTreeSet<Option<bool>>;\n",
        [(1, "BTreeSet<Option<bool>>")],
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

# The made-up packages of the package cases. A package is a dict: its name and version, its files by
# path under its folder (None for no folder), whether it depends on serde_json, its source and
# whether it is a member of the workspace.
CORE_DEPENDENTS = ("kr-plugin-sdk", "kr-protocol")
OWN_MEMBER = "kalareach-catalogue"
QUIET = "pub fn read() {}\n"
READ_LINE = "    let parsed: Value = serde_json::from_str(text).unwrap();\n"
OTHER_REVISION = "1" * 40
BOOL_MAP = "type A = HashMap<bool, u8>;\n"


def package(name, version, files, depends=True, source=None, member=False):
    return {
        "name": name,
        "version": version,
        "files": files,
        "depends": depends,
        "source": source,
        "member": member,
    }


def core_source(revision):
    return f"{CORE_SOURCE}?rev={revision}#{revision}"


def read_state_packages():
    """Made-up packages that are exactly the state that the reason was read at."""
    packages = [package(CRATE, SERDE_JSON_VERSIONS[0], None, depends=False)]
    for name, version in DEPENDENTS:
        files = {"src/lib.rs": QUIET}
        if name == OWN_MEMBER:
            files.update({path: READ_LINE * count for (_, path), count in TEXT_READS.items()})
        source = core_source(CORE_REVISION) if name in CORE_DEPENDENTS else None
        packages.append(package(name, version, files, source=source, member=name == OWN_MEMBER))
    packages.append(
        package("kr-cbor", "0.1.0", {"src/lib.rs": QUIET}, depends=False, source=core_source(CORE_REVISION))
    )
    return packages


def changed(packages, name, **fields):
    return [dict(each, **fields) if each["name"] == name else each for each in packages]


def with_files(packages, name, added=None, removed=()):
    result = []
    for each in packages:
        if each["name"] == name:
            files = {path: text for path, text in (each["files"] or {}).items() if path not in removed}
            files.update(added or {})
            each = dict(each, files=files)
        result.append(each)
    return result


def made_up_metadata(root, packages):
    """`cargo metadata` output for made-up packages, with each package's files written under `root`."""
    crates = [f"{each['name']} {each['version']}" for each in packages if each["name"] == CRATE]
    entries = []
    nodes = []
    members = []
    for each in packages:
        folder = os.path.join(root, each["name"])
        for relative, text in (each["files"] or {}).items():
            path = os.path.join(folder, relative)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8") as handle:
                handle.write(text)
        package_id = f"{each['name']} {each['version']}"
        entries.append(
            {
                "id": package_id,
                "name": each["name"],
                "version": each["version"],
                "source": each["source"],
                "manifest_path": os.path.join(folder, "Cargo.toml"),
            }
        )
        nodes.append({"id": package_id, "dependencies": crates if each["depends"] else []})
        if each["member"]:
            members.append(package_id)
    return json.dumps(
        {"packages": entries, "resolve": {"nodes": nodes}, "workspace_members": members}
    )


# The places that read JSON text, one made-up own file for each form that the check counts. Each
# holds exactly one place, so the state that was read must still pass.
READ_FORMS = [
    ("serde_json::from_str", "let a: u8 = serde_json::from_str(text).unwrap();\n"),
    ("a bare from_str in a file that names serde_json", "use serde_json::Value;\nlet a: Value = from_str(text).unwrap();\n"),
    ("Deserializer::from_str", "let d = serde_json::Deserializer::from_str(text);\n"),
    ("StrRead", "let r = StrRead::new(text);\n"),
    ("StreamDeserializer", "fn f(s: StreamDeserializer<'static, R, u8>) {}\n"),
]

# Each package case: its name, a function from the made-up state that was read to the made-up
# packages of the case, the status the check must answer, a phrase the report must hold and a
# phrase it must not hold.
HELD = "equal the state"
CHANGED = "has changed"
PACKAGE_CASES = [
    (
        "the state that was read passes",
        lambda packages: packages,
        0,
        HELD,
        CHANGED,
    ),
    (
        "a core package at another revision is refused and the revision is named",
        lambda packages: [
            dict(each, source=core_source(OTHER_REVISION)) if each["source"] else each for each in packages
        ],
        1,
        f"are at revision {OTHER_REVISION}",
        HELD,
    ),
    (
        "two core revisions are refused",
        lambda packages: changed(packages, "kr-protocol", source=core_source(OTHER_REVISION)),
        1,
        "are at 2 revisions",
        HELD,
    ),
    (
        "a new package that depends on serde_json is refused and named",
        lambda packages: packages + [package("added", "1.0.0", {"src/lib.rs": QUIET})],
        1,
        "now also: added 1.0.0",
        HELD,
    ),
    (
        "a dependent at a moved version is refused, both versions named",
        lambda packages: changed(packages, "kr-protocol", version="0.1.1"),
        1,
        "no longer: kr-protocol 0.1.0",
        HELD,
    ),
    (
        "serde_json at 1.0.157 is refused",
        lambda packages: changed(packages, CRATE, version="1.0.157"),
        1,
        f"{CRATE} is at 1.0.157",
        HELD,
    ),
    (
        "serde_json with no package that depends on it is refused",
        lambda packages: [dict(each, depends=False) for each in packages],
        1,
        "no longer: kalareach-catalogue 0.1.0",
        HELD,
    ),
    (
        "a new place that reads JSON text in an own file is refused",
        lambda packages: with_files(packages, OWN_MEMBER, added={"src/extra.rs": READ_LINE}),
        1,
        "kalareach-catalogue src/extra.rs: 1 now, 0 then",
        HELD,
    ),
    (
        "a moved count is refused",
        lambda packages: with_files(packages, OWN_MEMBER, added={"src/bench.rs": READ_LINE * 2}),
        1,
        "kalareach-catalogue src/bench.rs: 2 now, 1 then",
        HELD,
    ),
    (
        "a count that fell is refused",
        lambda packages: with_files(packages, OWN_MEMBER, added={"src/bench.rs": QUIET}),
        1,
        "kalareach-catalogue src/bench.rs: 0 now, 1 then",
        HELD,
    ),
    (
        "a file that left is refused",
        lambda packages: with_files(packages, OWN_MEMBER, removed=("src/bench.rs",)),
        1,
        "kalareach-catalogue src/bench.rs: 0 now, 1 then",
        HELD,
    ),
    *[
        (
            f"{form} counts as one place that reads JSON text",
            lambda packages, text=text: with_files(packages, OWN_MEMBER, added={"src/bench.rs": text}),
            0,
            HELD,
            CHANGED,
        )
        for form, text in READ_FORMS
    ],
    (
        "a from_str in a file that does not name serde_json is not counted",
        lambda packages: with_files(
            packages,
            OWN_MEMBER,
            added={"src/other.rs": "pub fn parse(text: &str) { let _ = from_str(text); }\n"},
        ),
        0,
        HELD,
        CHANGED,
    ),
    (
        "a definition of from_str is not counted",
        lambda packages: with_files(
            packages,
            OWN_MEMBER,
            added={"src/other.rs": "use serde_json::Value;\nimpl A {\n    fn from_str(text: &str) {}\n}\n"},
        ),
        0,
        HELD,
        CHANGED,
    ),
    (
        "a bool key in a package that depends on serde_json is refused and located",
        lambda packages: with_files(
            packages,
            "kr-protocol",
            added={"src/map.rs": "pub struct A {\n    pub flags: BTreeMap<bool, u8>,\n}\n"},
        ),
        1,
        "kr-protocol 0.1.0, src/map.rs line 2: BTreeMap<bool,",
        HELD,
    ),
    (
        "a bool key in a package that does not depend on serde_json is not read",
        lambda packages: packages + [package("other", "2.0.0", {"src/lib.rs": BOOL_MAP}, depends=False)],
        0,
        HELD,
        "other 2.0.0",
    ),
    (
        "tests, benches, examples and target at the root of a package are not read",
        lambda packages: with_files(
            with_files(
                packages,
                "kr-protocol",
                added={f"{folder}/flags.rs": BOOL_MAP for folder in ("tests", "benches", "examples", "target")},
            ),
            OWN_MEMBER,
            added={"tests/read.rs": READ_LINE * 2},
        ),
        0,
        HELD,
        CHANGED,
    ),
    (
        "a folder named tests inside src is read",
        lambda packages: with_files(
            packages, "kr-protocol", added={"src/tests/mod.rs": "type A = HashSet<bool>;\n"}
        ),
        1,
        "kr-protocol 0.1.0, src/tests/mod.rs line 1: HashSet<bool>",
        HELD,
    ),
    (
        "a package folder that does not exist is a failure and not a pass",
        lambda packages: changed(packages, "kr-protocol", files=None),
        1,
        "its sources could not be read",
        HELD,
    ),
    (
        "a package folder with no Rust file is a failure and not a pass",
        lambda packages: changed(packages, "kr-protocol", files={"README.md": "no source here\n"}),
        1,
        "its folder holds no Rust file",
        HELD,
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
        HELD,
    ),
    (
        "metadata with no resolved graph is a failure and not a pass",
        json.dumps({"packages": [], "resolve": None, "workspace_members": []}),
        1,
        "could not be read",
        HELD,
    ),
]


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
    for name, build, status, holds, absent in PACKAGE_CASES:
        with tempfile.TemporaryDirectory() as root:
            answered, lines = evaluate(read_state(made_up_metadata(root, build(read_state_packages()))))
        yield (name, *judge(answered, lines, status, holds, absent))
    for name, text, status, holds, absent in METADATA_CASES:
        answered, lines = evaluate(read_state(text))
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
    commands.add_parser("check", help="fail when the read state changed or a bool-keyed map is declared")
    commands.add_parser("self-test", help="prove each answer on made-up Rust source and metadata")
    arguments = parser.parse_args(argv)
    if arguments.command == "self-test":
        return self_test()
    return run_check()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
