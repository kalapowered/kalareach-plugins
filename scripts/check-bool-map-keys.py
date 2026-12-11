#!/usr/bin/env python3
"""Ties the RUSTSEC-2026-0659 entry to the state its reason was read at, and scans for bool-keyed maps.

    python3 scripts/check-bool-map-keys.py check
    python3 scripts/check-bool-map-keys.py self-test

.cargo/audit.toml lets RUSTSEC-2026-0659 through the advisories check. serde_json 1.0.151 builds an
error message that is not valid UTF-8 only when all three of these hold: the text is read through
serde_json's `StrRead` (`from_str`, `Deserializer::from_str`, or a stream made from either), a map
key is read as a bool by the map key reader, and the key's first character is outside ASCII and is
not written as an escape. On 11 December 2026 the sources were read, and no type that a package of
the lock reads from text has a map key that reads a bool; the one untrusted text that reaches
`StrRead`, a package manifest, is read into such types. That is a read of a state and not a proof
that no key reads a bool.

`check` compares the lock and the repository with that read, and then scans. It fails when any of
these differs from the constants below, which carry the date of the read:
  - the core repository's revision: every package whose source is the core repository's address, in
    the one spelling that this script reads, is at CORE_REVISION (the resolved part after `#`), and
    there is at least one; a package that names the core repository in any other spelling fails (the
    core pin's other rules stand in scripts/check-core-pin.py);
  - the sources: the (name, version, source) of each serde_json and of each package that depends on
    it, with one entry for each copy, from `cargo metadata --locked --all-features`;
  - the members: the SHA-256 of the bytes of each workspace member's Cargo.toml, and of each Rust
    file of a member, outside the folders tests, benches, examples and target at the member's root,
    that holds the word serde_json anywhere.
Any change of such a file asks for a new reading of that file: that is the point. Those four folders
are left out because no build of the package ships their code. A member's Cargo.toml is bound
because a dependency that is renamed there lets source files reach the crate under another word. A
patch of the crate or of a dependent, in the root manifest or in Cargo's configuration, changes a
source and fails the check; a replacement of a source in the configuration keeps a package's
identity and is among what the binding does not see.
A failure says what differs and then what to do, the same words each time (INSTRUCTION).

The scan then reads the Rust sources of every package in the lock that depends on serde_json, and of
every workspace member, and fails when one declares a map or set type whose key is `bool` or
`Option<bool>`. Cargo resolves the lock for every platform at once and `--all-features` turns on
every feature of the members, so a package that only one target or feature uses is read too.

What the scan sees: a type whose name ends in `Map` or `Set` (HashMap, BTreeMap, IndexMap, BTreeSet,
...), with a `::` before the `<` or without, and `bool` or `Option<bool>` (also `std::option::Option`,
`::std::option::Option`, `core::option::Option`) as its first type argument. That covers a type alias
of such a map, because the alias holds the declaration. A declaration split over lines is read when
only white space stands between its parts: the self-test holds a break after `<`, a break before `,`
and a break inside `Option<...>`. A set is read although serde reads the standard sets from a list
and not from an object: a package can read its own set from an object.

What the binding does not see:
  - a member file that reaches a read of JSON text without the crate's name in it: through a helper
    of a bound file, or through a function of another package that reads text into a caller's type;
  - a change of a package's content under an unchanged version and source, as a replacement of a
    source in Cargo's configuration makes.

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
  - a declaration with a comment or an attribute between its parts, and a path to the primitive
    `bool`, with or without a leading `::`;
  - a map type that a package without a direct dependency on serde_json declares for one that has it;
  - code that Cargo compiles and the scan does not read: a build script's output taken in with
    `include!`, a `#[path]` or `include!` file outside the package's folder, a file inside the
    package's folder that is not `.rs`, a folder behind a symbolic link, and the folders that the
    scan leaves out (`tests`, `benches`, `examples` and `target` at the root of a package; a build
    target can name a file in them);
  - whether text that reaches `from_str` reaches a declaration that was found: it reads declarations.
A mention in a comment or a string is read like a declaration, so it is a finding too.

The packages come from `cargo metadata`, which needs Cargo, the lock and the downloaded sources (it
downloads what is missing) and changes nothing. Output that cannot be read, a package folder that
cannot be read and a package folder with no Rust file are a failure and never a pass. The check,
its step in plugins-ci and the entry go out together: see INSTRUCTION for when.

`self-test` runs the cases on made-up Rust source and made-up `cargo metadata` output, against a
state of its own and not against the constants below: each case lists its input and what the check
must answer, so the file can be read without a run. One case reads the constants and holds only
their form.
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile

CRATE = "serde_json"
ADVISORY = "RUSTSEC-2026-0659"

# ---------------------------------------------------------------------------------------------
# The state that the reason of the entry was read at, on this date.
READ_ON = "11 December 2026"

# The core repository's address in the one spelling that this script reads as its own, and the
# part of any spelling that names it.
CORE_SOURCE = "git+https://github.com/kalapowered/kalareach.git"
CORE_NAME = "kalapowered/kalareach"
CORE_REVISION = "28abb2a9c397011428ca7d6c3f71a2c30d5ecb77"
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
# The word for a package that has no source in the metadata: a package of the workspace.
NO_SOURCE = "path"
CORE_PINNED = f"{CORE_SOURCE}?rev={CORE_REVISION}#{CORE_REVISION}"

BOUND = {
    "core_revision": CORE_REVISION,
    # The (name, version, source) of each serde_json, and of each package that depends on it.
    "serde_json": [(CRATE, "1.0.151", REGISTRY)],
    "dependents": [
        ("kalareach-catalogue", "0.1.0", NO_SOURCE),
        ("kr-plugin-sdk", "0.1.0", CORE_PINNED),
        ("kr-protocol", "0.1.0", CORE_PINNED),
        ("olpc-cjson", "0.1.4", REGISTRY),
        ("schemars", "1.2.2", REGISTRY),
        ("tough", "0.24.0", REGISTRY),
    ],
    # The SHA-256 of the bytes of each member file that names serde_json, by (package, file).
    "files": {
        ("kalareach-catalogue", "src/bench.rs"): "ab9089f11178c239a5466df2c12a959787000c6148d338a272fff032f5ab3004",
        ("kalareach-catalogue", "src/builds.rs"): "af49ad47c8a82ae0ffd9bf184f0643a8063a6c2e8d3a9fa6af6fa5d59b917a23",
        ("kalareach-catalogue", "src/canonical.rs"): "919aadd6edf95cecfa0f173903029e9e362f6ecc7e1acb9b76920575cd3cbb08",
        ("kalareach-catalogue", "src/lib.rs"): "fcaf3de5f928f9cfe1a2baa7c3d84b616c3a62a583f0872a2179274eb3027ff1",
        ("kalareach-catalogue", "src/lineage.rs"): "d32151d126632ad82cdafe82277ae663c11e84260b0ef68c04f6b06cf89946ad",
        ("kalareach-catalogue", "src/records.rs"): "737d2624f57ac9e3207da48885f54e4eb61b95dbd620a41ddcc1ee766ce387cf",
        ("kalareach-catalogue", "src/tester.rs"): "21e9f00332c2285b7428cfd3b57a5c3eafef8145129d5d72864aaad2df323787",
        ("kalareach-catalogue", "src/tuf.rs"): "f01efad7d2848773256fb6f15576d819da442441fdec38f6be31c3113f21cbc7",
    },
    # The SHA-256 of the bytes of each member's Cargo.toml.
    "manifests": {
        "kalareach-catalogue": "346968d7318ac8e5327b77cf6c9e8d83dd70d4e83134df6b9c26012fee045c20",
    },
}

# Folders at the root of a package that no build of the package reads by default.
SKIPPED_FOLDERS = {"target", "tests", "benches", "examples"}

# The metadata that the check reads: the locked lock, and every feature of the members.
METADATA_COMMAND = ["cargo", "metadata", "--locked", "--all-features", "--format-version", "1"]

# The key: bool, or Option<bool> with white space anywhere and an optional std or core path.
KEY = r"(?:bool|(?:(?:::\s*)?(?:std|core)\s*::\s*option\s*::\s*)?Option\s*<\s*bool\s*>)"
# A type whose name ends in Map or Set, an optional `::` for a turbofish, and the key as its first
# type argument. White space includes line breaks.
BOOL_KEYED = re.compile(r"\b\w*(?:Map|Set)\s*(?:::\s*)?<\s*" + KEY + r"\s*[,>]")

INSTRUCTION = (
    f"Where every {CRATE} of the lock is 1.0.157 or later, take the three advisory entries, both "
    "check scripts, both steps in plugins-ci.yml and the text in docs/pipeline.md out together; "
    f"where the lock holds {CRATE} 1.0.156, take out only the {ADVISORY} entry, this script, its "
    "step and its text, and keep the other check. Otherwise read the reachability again by the "
    "steps in docs/pipeline.md, and set the constants at the head of "
    "scripts/check-bool-map-keys.py in the same commit as the change."
)


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def find_bool_keys(text):
    """The (line, declaration) of each map or set type in Rust source text that has a bool key."""
    return [
        (text.count("\n", 0, found.start()) + 1, re.sub(r"\s+", "", found.group(0)))
        for found in BOOL_KEYED.finditer(text)
    ]


def core_kind(source):
    """None for a source that does not name the core repository, "exact" for the one spelling that
    this script reads, and "other" for any other spelling that names it."""
    if CORE_NAME not in (source or "").lower():
        return None
    exact = source.startswith(CORE_SOURCE) and source[len(CORE_SOURCE) :][:1] in ("", "?", "#")
    return "exact" if exact else "other"


def source_revision(source):
    """The resolved revision of a core source: the part after `#`."""
    return source.partition("#")[2] or "none"


def read_state(text):
    """What the check reads of `cargo metadata` output, or None when it is not metadata with a
    resolved graph. The core packages are (name, version, source); the other lists are entries of
    (name, version, source, folder, manifest), a package that has no source holding NO_SOURCE.
    """
    try:
        metadata = json.loads(text)
        packages = {package["id"]: package for package in metadata["packages"]}
        crates = [package_id for package_id, package in packages.items() if package["name"] == CRATE]

        def entry(package_id):
            package = packages[package_id]
            return (
                package["name"],
                package["version"],
                package.get("source") or NO_SOURCE,
                os.path.dirname(package["manifest_path"]),
                package["manifest_path"],
            )

        dependent_ids = [
            node["id"]
            for node in metadata["resolve"]["nodes"]
            if set(crates).intersection(node["dependencies"])
        ]
        core = [package for package in packages.values() if core_kind(package.get("source")) == "exact"]
        other_core = [package for package in packages.values() if core_kind(package.get("source")) == "other"]
        return {
            "core": sorted((package["name"], package["version"], package["source"]) for package in core),
            "other_core": sorted(
                (package["name"], package["version"], package["source"]) for package in other_core
            ),
            "serde_json": sorted(entry(package_id) for package_id in crates),
            "dependents": sorted(entry(package_id) for package_id in dependent_ids),
            "members": sorted(entry(package_id) for package_id in metadata["workspace_members"]),
        }
    except (ValueError, KeyError, TypeError):
        return None


def source_changes(read, now, what):
    """The sentence that names how the (name, version, source) entries of `now` differ from those
    of `read`, one entry for each copy, or None when they do not differ."""
    before = {}
    after = {}
    for entries, grouped in ((read, before), (now, after)):
        for name, version, source in entries:
            grouped.setdefault((name, version), []).append(source)
    parts = []
    for key in sorted(set(before) | set(after)):
        was = sorted(before.get(key, []))
        is_now = sorted(after.get(key, []))
        if was != is_now:
            parts.append(
                f"{key[0]} {key[1]}: read from {' and '.join(was) or 'nothing'}, "
                f"now from {' and '.join(is_now) or 'nothing'}"
            )
    if not parts:
        return None
    return f"The {what} are not those that were read ({'; '.join(parts)})."


def differences(state, bound):
    """The sentences that name how the lock differs from the state that the reason was read at."""
    found = []
    for name, version, source in state["other_core"]:
        found.append(
            f"{name} {version} comes from {source}, which names the core repository in a spelling "
            f"that this check does not read as its address ({CORE_SOURCE})."
        )
    revisions = sorted({source_revision(source) for _, _, source in state["core"]})
    if not state["core"]:
        found.append(
            "No package of the lock comes from the core repository at the address that this check "
            f"reads, and the reason was read at {bound['core_revision']}."
        )
    elif revisions != [bound["core_revision"]]:
        if len(revisions) == 1:
            found.append(
                f"The core repository's packages are at revision {revisions[0]}, and the reason was "
                f"read at {bound['core_revision']}."
            )
        else:
            found.append(
                f"The core repository's packages are at {len(revisions)} revisions "
                f"({', '.join(revisions)}), and the reason was read at {bound['core_revision']} alone."
            )
    found.append(
        source_changes(
            bound["serde_json"], [entry[:3] for entry in state["serde_json"]], f"{CRATE} packages"
        )
    )
    found.append(
        source_changes(
            bound["dependents"],
            [entry[:3] for entry in state["dependents"]],
            f"packages that depend on {CRATE}",
        )
    )
    return [sentence for sentence in found if sentence]


def raise_error(error):
    raise error


def scan_folder(folder):
    """What a package's folder holds that the check reads.

    Returns (files, findings, named): the number of Rust files; each place that declares a bool key
    as (path under the folder, line, declaration); and the SHA-256 of the bytes of each file that
    holds the word serde_json, by path. Raises OSError when the folder or a file cannot be read.
    """
    files = 0
    findings = []
    named = {}
    for here, folders, names in os.walk(folder, onerror=raise_error):
        if here == folder:
            folders[:] = [name for name in folders if name not in SKIPPED_FOLDERS]
        folders.sort()
        for name in sorted(names):
            if not name.endswith(".rs"):
                continue
            path = os.path.join(here, name)
            with open(path, "rb") as source:
                data = source.read()
            text = data.decode("utf-8", errors="replace")
            files += 1
            relative = os.path.relpath(path, folder).replace(os.sep, "/")
            findings += [(relative, line, declaration) for line, declaration in find_bool_keys(text)]
            if CRATE in text:
                named[relative] = sha256(data)
    return files, findings, named


def record(items, text):
    if text not in items:
        items.append(text)


def record_findings(found, name, version, declared):
    for path, line, text in declared:
        record(found, f"{name} {version}, {path} line {line}: {text}")


def evaluate(state, bound):
    """The status and the report lines for the state that `read_state` returned, judged against the
    state `bound` that the reason was read at."""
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

    changes = differences(state, bound)
    unread = []
    found = []
    for name, version, _, folder, _ in state["dependents"]:
        result = scan(folder)
        if isinstance(result, OSError):
            lines.append(f"  {name} {version}: not read")
            record(unread, f"{name} {version}: its sources could not be read ({result})")
            continue
        files, declared, _ = result
        lines.append(f"  {name} {version}: Rust files read: {files}")
        if files == 0:
            record(unread, f"{name} {version}: its folder holds no Rust file, so nothing was read")
        record_findings(found, name, version, declared)
    if not state["dependents"]:
        lines.append(f"  no package depends on {CRATE}")
    files_now = {}
    manifests_now = {}
    unread_members = set()
    for name, version, _, folder, manifest in state["members"]:
        result = scan(folder)
        if isinstance(result, OSError):
            record(unread, f"{name} {version}: its sources could not be read ({result})")
            unread_members.add(name)
            continue
        files, declared_here, named = result
        if not files:
            record(unread, f"{name} {version}: its folder holds no Rust file, so nothing was read")
        record_findings(found, name, version, declared_here)
        files_now.update({(name, path): digest for path, digest in named.items()})
        try:
            with open(manifest, "rb") as handle:
                manifests_now[name] = sha256(handle.read())
        except OSError as error:
            record(unread, f"{name} {version}: its manifest could not be read ({error})")
            unread_members.add(name)
        lines.append(
            f"  member {name}: Rust files outside tests, benches, examples and target that name {CRATE}: "
            f"{len(named)}"
        )
    for key in sorted(set(files_now) | set(bound["files"])):
        member, path = key
        if member in unread_members:
            continue
        now = files_now.get(key)
        then = bound["files"].get(key)
        if now == then:
            continue
        if then is None:
            changes.append(f"{member} {path} names {CRATE} and was not read.")
        elif now is None:
            changes.append(f"{member} {path} was read and is gone, or no longer names {CRATE}.")
        else:
            changes.append(f"{member} {path} has changed since it was read.")
    for member in sorted(set(manifests_now) | set(bound["manifests"])):
        if member in unread_members:
            continue
        now = manifests_now.get(member)
        then = bound["manifests"].get(member)
        if now == then:
            continue
        if then is None:
            changes.append(f"The manifest of the member {member} was not read.")
        elif now is None:
            changes.append(f"The manifest of the member {member} was read, and the member is gone.")
        else:
            changes.append(f"The manifest of the member {member} has changed since it was read.")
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
            "the entry, this script and its step out."
            for finding in found
        ]
    if changes or unread or found:
        return 1, lines
    lines += [
        "",
        f"The core revision, the versions and sources of {CRATE} and of the packages that depend on it, "
        "the members' manifests and the Rust files of each member, outside the folders tests, benches, "
        "examples and target at its root, that name the crate equal those that were read "
        f"on {READ_ON}, and no declaration of a form that the scan reads was found.",
    ]
    return 0, lines


def run_check():
    try:
        root = subprocess.run(
            ["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True
        ).stdout.strip()
        result = subprocess.run(METADATA_COMMAND, cwd=root, capture_output=True, text=True)
    except (OSError, subprocess.CalledProcessError) as error:
        print(f"{CRATE} dependents\n\nThe packages that depend on {CRATE} could not be read:\n  - {error}")
        return 1
    if result.returncode != 0:
        tail = result.stderr.strip().splitlines()[-1:] or ["no message"]
        print(
            f"{CRATE} dependents\n\nThe packages that depend on {CRATE} could not be read:\n"
            f"  - `cargo metadata` failed: {tail[0]}"
        )
        return 1
    status, lines = evaluate(read_state(result.stdout), BOUND)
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

# The made-up packages of the package cases, and the state that they stand for. A package is a
# dict: its name and version, its files by path under its folder (None for no folder), whether it
# depends on serde_json, its source (None for none) and whether it is a member of the workspace.
TEST_REVISION = "a" * 40
OTHER_REVISION = "b" * 40
MEMBER = "member-pkg"
HELPER = "helper-pkg"
QUIET = "pub fn read() {}\n"
READ_FILE = "use serde_json::Value;\n\npub fn read(bytes: &[u8]) -> Value {\n    serde_json::from_slice(bytes).unwrap()\n}\n"
MEMBER_MANIFEST = '[package]\nname = "member-pkg"\n\n[dependencies]\nserde_json = "1"\n'
HELPER_MANIFEST = '[package]\nname = "helper-pkg"\n'
BOOL_MAP = "type A = HashMap<bool, u8>;\n"
GIT_JSON = "git+https://example.invalid/json?rev=" + "c" * 40 + "#" + "c" * 40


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


def test_packages():
    """Made-up packages: the state that the cases stand on, whatever the constants at the head say."""
    core = core_source(TEST_REVISION)
    return [
        package(CRATE, "1.0.151", None, depends=False, source=REGISTRY),
        package("reg-one", "1.0.0", {"src/lib.rs": QUIET}, source=REGISTRY),
        package("reg-two", "2.0.0", {"src/lib.rs": QUIET}, source=REGISTRY),
        package("core-sdk", "0.3.0", {"src/lib.rs": QUIET}, source=core),
        package("core-protocol", "0.3.0", {"src/lib.rs": QUIET}, source=core),
        package("core-cbor", "0.3.0", {"src/lib.rs": QUIET}, depends=False, source=core),
        package(
            MEMBER,
            "0.1.0",
            {"Cargo.toml": MEMBER_MANIFEST, "src/lib.rs": "mod read;\n", "src/read.rs": READ_FILE},
            member=True,
        ),
        package(
            HELPER,
            "0.1.0",
            {"Cargo.toml": HELPER_MANIFEST, "src/lib.rs": QUIET},
            depends=False,
            member=True,
        ),
    ]


def test_bound(packages):
    """The constants that a person would set after reading the made-up packages."""
    files = {}
    manifests = {}
    for each in packages:
        if each["member"]:
            manifests[each["name"]] = sha256(each["files"]["Cargo.toml"].encode("utf-8"))
            for path, text in each["files"].items():
                if path.endswith(".rs") and CRATE in text:
                    files[(each["name"], path)] = sha256(text.encode("utf-8"))
    return {
        "core_revision": TEST_REVISION,
        "serde_json": sorted(
            (each["name"], each["version"], each["source"] or NO_SOURCE)
            for each in packages
            if each["name"] == CRATE
        ),
        "dependents": sorted(
            (each["name"], each["version"], each["source"] or NO_SOURCE)
            for each in packages
            if each["depends"]
        ),
        "files": files,
        "manifests": manifests,
    }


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
    ids = [f"{index} {each['name']} {each['version']}" for index, each in enumerate(packages)]
    crates = [package_id for package_id, each in zip(ids, packages) if each["name"] == CRATE]
    entries = []
    nodes = []
    members = []
    for package_id, each in zip(ids, packages):
        folder = os.path.join(root, each["name"])
        for relative, text in (each["files"] or {}).items():
            path = os.path.join(folder, relative)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8", newline="") as handle:
                handle.write(text)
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
    return json.dumps({"packages": entries, "resolve": {"nodes": nodes}, "workspace_members": members})


# Each package case: its name, a function from the made-up packages to the packages of the case, the
# status the check must answer, the phrases the report must hold (one, or a tuple) and a phrase it
# must not hold. A state that differs also holds a phrase of the instruction.
HELD = "equal those that were read"
CHANGED = "has changed"
INSTRUCTED = "read the reachability again"
PACKAGE_CASES = [
    (
        "the state as read passes",
        lambda packages: packages,
        0,
        HELD,
        CHANGED,
    ),
    (
        "the core repository in another spelling is refused",
        lambda packages: changed(
            packages,
            "core-sdk",
            source=f"git+https://github.com/KalaPowered/kalareach?rev={TEST_REVISION}#{TEST_REVISION}",
        ),
        1,
        ("in a spelling that this check does not read", INSTRUCTED),
        HELD,
    ),
    (
        "one core package alone at another revision is refused",
        lambda packages: changed(packages, "core-cbor", source=core_source(OTHER_REVISION)),
        1,
        ("are at 2 revisions", INSTRUCTED),
        HELD,
    ),
    (
        "no package from the core repository is refused",
        lambda packages: [each for each in packages if not (each["source"] or "").startswith(CORE_SOURCE)],
        1,
        ("No package of the lock comes from the core repository", INSTRUCTED),
        HELD,
    ),
    (
        "a core address with a suffix after .git is refused as another spelling",
        lambda packages: changed(
            changed(
                packages,
                "core-sdk",
                source=f"{CORE_SOURCE}/?rev={TEST_REVISION}#{TEST_REVISION}",
            ),
            "core-protocol",
            source=f"{CORE_SOURCE}x?rev={TEST_REVISION}#{TEST_REVISION}",
        ),
        1,
        ("in a spelling that this check does not read", INSTRUCTED),
        HELD,
    ),
    (
        "a member's folder that cannot be read is a failure and not a pass",
        lambda packages: changed(packages, HELPER, files=None),
        1,
        f"{HELPER} 0.1.0: its sources could not be read",
        HELD,
    ),
    (
        "a member's manifest that cannot be read is a failure and not a pass",
        lambda packages: with_files(packages, HELPER, removed=("Cargo.toml",)),
        1,
        f"{HELPER} 0.1.0: its manifest could not be read",
        HELD,
    ),
    (
        "the resolved revision, not the query revision, is the one read",
        lambda packages: [
            dict(each, source=f"{CORE_SOURCE}?rev={TEST_REVISION}#{OTHER_REVISION}")
            if (each["source"] or "").startswith(CORE_SOURCE)
            else each
            for each in packages
        ],
        1,
        (f"are at revision {OTHER_REVISION}", INSTRUCTED),
        HELD,
    ),
    (
        "serde_json from a git source is refused, both sources named",
        lambda packages: changed(packages, CRATE, source=GIT_JSON),
        1,
        (f"{CRATE} 1.0.151: read from {REGISTRY}, now from {GIT_JSON}", INSTRUCTED),
        HELD,
    ),
    (
        "serde_json at another version is refused, both versions named",
        lambda packages: changed(packages, CRATE, version="1.0.157"),
        1,
        (f"{CRATE} 1.0.151: read from {REGISTRY}, now from nothing", f"{CRATE} 1.0.157: read from nothing", INSTRUCTED),
        HELD,
    ),
    (
        "a dependent from another source is refused, both sources named",
        lambda packages: changed(packages, "reg-one", source=GIT_JSON),
        1,
        (f"reg-one 1.0.0: read from {REGISTRY}, now from {GIT_JSON}", INSTRUCTED),
        HELD,
    ),
    (
        "a second copy of a dependent is refused",
        lambda packages: packages + [dict(packages[1])],
        1,
        (f"reg-one 1.0.0: read from {REGISTRY}, now from {REGISTRY} and {REGISTRY}", INSTRUCTED),
        HELD,
    ),
    (
        "one copy less of a dependent is refused",
        lambda packages: [each for each in packages if each["name"] != "reg-two"],
        1,
        (f"reg-two 2.0.0: read from {REGISTRY}, now from nothing", INSTRUCTED),
        HELD,
    ),
    (
        "a dependent at a moved version is refused, both versions named",
        lambda packages: changed(packages, "reg-one", version="1.0.1"),
        1,
        ("reg-one 1.0.0: read from", "reg-one 1.0.1: read from nothing", INSTRUCTED),
        HELD,
    ),
    (
        "a new package that depends on serde_json is refused and named",
        lambda packages: packages + [package("added", "1.0.0", {"src/lib.rs": QUIET})],
        1,
        ("added 1.0.0: read from nothing", INSTRUCTED),
        HELD,
    ),
    (
        "serde_json with no package that depends on it is refused",
        lambda packages: [dict(each, depends=False) for each in packages],
        1,
        (f"reg-one 1.0.0: read from {REGISTRY}, now from nothing", INSTRUCTED),
        HELD,
    ),
    (
        "a bound file whose bytes changed, with the same number of reads, is refused",
        lambda packages: with_files(
            packages, MEMBER, added={"src/read.rs": READ_FILE.replace("-> Value", "-> Vec<Value>")}
        ),
        1,
        (f"{MEMBER} src/read.rs has changed since it was read", INSTRUCTED),
        HELD,
    ),
    (
        "a macro in a bound file is refused",
        lambda packages: with_files(
            packages,
            MEMBER,
            added={"src/read.rs": READ_FILE + "macro_rules! read { ($f:ident) => { serde_json::$f } }\n"},
        ),
        1,
        (f"{MEMBER} src/read.rs has changed since it was read", INSTRUCTED),
        HELD,
    ),
    (
        "a bound file that is gone is refused",
        lambda packages: with_files(packages, MEMBER, removed=("src/read.rs",)),
        1,
        (f"{MEMBER} src/read.rs was read and is gone", INSTRUCTED),
        HELD,
    ),
    (
        "a new member file that imports the read under another name inside braces is refused",
        lambda packages: with_files(
            packages,
            MEMBER,
            added={"src/parse.rs": "use serde_json::{from_str as parse};\npub fn p(t: &str) { parse::<Flags<bool>>(t); }\n"},
        ),
        1,
        (f"{MEMBER} src/parse.rs names {CRATE} and was not read", INSTRUCTED),
        HELD,
    ),
    (
        "a new member file that names the crate through another package's path is refused",
        lambda packages: with_files(
            packages,
            MEMBER,
            added={"src/through.rs": "use schemars::_private::serde_json as json;\n"},
        ),
        1,
        (f"{MEMBER} src/through.rs names {CRATE} and was not read", INSTRUCTED),
        HELD,
    ),
    (
        "a new member file that does not name the crate passes",
        lambda packages: with_files(packages, MEMBER, added={"src/plain.rs": QUIET}),
        0,
        HELD,
        CHANGED,
    ),
    (
        "a manifest that renames the crate is refused",
        lambda packages: with_files(
            packages,
            MEMBER,
            added={"Cargo.toml": MEMBER_MANIFEST + 'json = { package = "serde_json", version = "1" }\n'},
        ),
        1,
        (f"The manifest of the member {MEMBER} has changed since it was read", INSTRUCTED),
        HELD,
    ),
    (
        "a bool key in a member that does not depend on serde_json is refused and located",
        lambda packages: with_files(packages, HELPER, added={"src/flags.rs": BOOL_MAP}),
        1,
        (f"{HELPER} 0.1.0, src/flags.rs line 1: HashMap<bool,", "take the entry, this script and its step out"),
        HELD,
    ),
    (
        "a member with no Rust file is a failure and not a pass",
        lambda packages: with_files(packages, HELPER, added={"README.md": "no source here\n"}, removed=("src/lib.rs",)),
        1,
        f"{HELPER} 0.1.0: its folder holds no Rust file",
        HELD,
    ),
    (
        "a bool key in a package that depends on serde_json is refused and located",
        lambda packages: with_files(
            packages,
            "reg-one",
            added={"src/map.rs": "pub struct A {\n    pub flags: BTreeMap<bool, u8>,\n}\n"},
        ),
        1,
        ("reg-one 1.0.0, src/map.rs line 2: BTreeMap<bool,", "take the entry, this script and its step out"),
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
                "reg-one",
                added={f"{folder}/flags.rs": BOOL_MAP for folder in ("tests", "benches", "examples", "target")},
            ),
            MEMBER,
            added={"tests/read.rs": READ_FILE},
        ),
        0,
        HELD,
        CHANGED,
    ),
    (
        "a folder named tests inside src is read",
        lambda packages: with_files(
            packages, "reg-one", added={"src/tests/mod.rs": "type A = HashSet<bool>;\n"}
        ),
        1,
        ("reg-one 1.0.0, src/tests/mod.rs line 1: HashSet<bool>", "take the entry, this script and its step out"),
        HELD,
    ),
    (
        "a package folder that does not exist is a failure and not a pass",
        lambda packages: changed(packages, "reg-two", files=None),
        1,
        "its sources could not be read",
        HELD,
    ),
    (
        "a package folder with no Rust file is a failure and not a pass",
        lambda packages: changed(packages, "reg-two", files={"README.md": "no source here\n"}),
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


def live_constants_form():
    """Whether the constants at the head have the form that the check relies on: their form only."""
    problems = []
    if not re.fullmatch(r"[0-9a-f]{40}", CORE_REVISION):
        problems.append("CORE_REVISION is not 40 hexadecimal characters")
    if BOUND["core_revision"] != CORE_REVISION:
        problems.append("the bound core revision is not CORE_REVISION")
    for key in ("serde_json", "dependents"):
        if not BOUND[key]:
            problems.append(f"{key} holds no entry")
        for entry in BOUND[key]:
            if len(entry) != 3 or not all(isinstance(part, str) and part for part in entry):
                problems.append(f"{key} holds an entry that is not (name, version, source): {entry}")
    if not BOUND["files"] or not BOUND["manifests"]:
        problems.append("the tables of member files and manifests are empty")
    for digest in [*BOUND["files"].values(), *BOUND["manifests"].values()]:
        if not re.fullmatch(r"[0-9a-f]{64}", digest):
            problems.append(f"{digest} is not a SHA-256")
    return not problems, "      " + "; ".join(problems)


def judge(answered, lines, status, holds, absent):
    """Whether an answer is the wanted one, and the lines that show why not."""
    report = "\n".join(lines)
    phrases = (holds,) if isinstance(holds, str) else holds
    right = answered == status and all(phrase in report for phrase in phrases) and absent not in report
    return right, f"      status {answered}, wanted {status}; the report was:\n      " + report.replace(
        "\n", "\n      "
    )


def results():
    """The (name, right, details) of every case."""
    for name, text, wanted in DECLARATIONS:
        found = find_bool_keys(text)
        yield name, found == wanted, f"      found {found}, wanted {wanted}"
    for name, build, status, holds, absent in PACKAGE_CASES:
        base = test_packages()
        with tempfile.TemporaryDirectory() as root:
            answered, lines = evaluate(read_state(made_up_metadata(root, build(base))), test_bound(base))
        yield (name, *judge(answered, lines, status, holds, absent))
    for name, text, status, holds, absent in METADATA_CASES:
        answered, lines = evaluate(read_state(text), test_bound(test_packages()))
        yield (name, *judge(answered, lines, status, holds, absent))
    yield (
        "the constants at the head have the form that the check relies on",
        *live_constants_form(),
    )
    yield (
        "the metadata command asks for the locked lock and for all features",
        "--locked" in METADATA_COMMAND and "--all-features" in METADATA_COMMAND,
        f"      the command is {METADATA_COMMAND}",
    )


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
