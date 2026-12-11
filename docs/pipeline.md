# The catalogue pipeline

`kalareach-catalogue` turns the packages in this repository into a signed catalogue generation. It
does three things in order, and stops at the first one that fails.

```bash
cargo run -p kalareach-catalogue -- validate
cargo run -p kalareach-catalogue -- root --signing-dir <dir>
cargo run -p kalareach-catalogue -- build --signing-dir <dir> --out <dir>
cargo run -p kalareach-catalogue -- build --signing-dir <dir> --out <dir> --package <publisher/name>
cargo run -p kalareach-catalogue -- key-identifiers --signing-dir <dir>
cargo run -p kalareach-catalogue -- verify <generation>
cargo run -p kalareach-catalogue -- development-root --out <dir>
cargo run -p kalareach-catalogue -- rotate-root --development --epoch <n> --roots-dir <dir>
cargo run -p kalareach-catalogue -- check-generation <new> --previous <old>
cargo run -p kalareach-catalogue -- bench --entries 10000
```

## Validation

Every publisher record is read, every package under `plugins/` is validated with `kr-plugin-sdk`,
and every package fixture is evaluated against that package's own control predicates.

The validator is the host's. That is the point of depending on the SDK by revision rather than
reimplementing the checks here: a package this repository accepts is a package the pinned host
accepts, as long as the host is built from the pinned revision; a host built from another revision
validates with its own, and the two can drift.

Validation reports every defect it finds rather than stopping at the first, because somebody fixing
a package wants the whole list.

It then reads the build list and the qualification records under `fixtures/agents` and decides which
executable builds each release names, as the next section describes.

## The index

The index is the complete signed metadata snapshot a host synchronises: compact descriptions,
declarative match rules, capability declarations and immutable payload hashes and sizes. Offline
search covers all of it, so everything a host needs to search, match and decide is in the index, and
everything it would only need after deciding stays behind a content hash.

The build is deterministic. Entries are ordered by publisher, plugin name and version, object keys
are sorted, and the rendering carries no insignificant whitespace. Pass `--produced-at` to fix the
one field that would otherwise come from the clock, and the same packages produce the same bytes.
Without that, a signature over an index would only prove which run produced it.

The rendering is compact because the index is measured against a byte budget. A repository's default
budgets are 64 MiB of metadata and 100,000 entries, and a host holds the whole index so that search
works offline. `bench` measures where those two limits bind for the packages you actually have:

```text
entries              10000
index size           17800095 bytes (17.0 MiB)
bytes per entry      1780
index fits 64 MiB    37701 entries
```

The last line counts the index and nothing else. The TUF metadata over it grows with the target
count too, so the real figure is lower. Every synthetic entry comes from one template, so the size
per entry is that package's metadata: a catalogue of longer descriptions and more match rules costs
more per entry.

### Qualified builds

Each entry names the executable builds of the application its release is qualified against: the
application, the distribution it came from, the upstream version, the operating system and
architecture, and the SHA-256 of the executable. A host takes an executable's version from these and
nowhere else, and holds it to the ranges the release declares for its native bridge recipe and its
connector table, so naming a build opens those version checks for it. An entry that names no build
has no `builds` member at all, which is how every index was written before an entry could name one.

The builds come from `fixtures/agents`, not from the packages. The build list, `builds.json`, pins
each build, and one qualification record per release, build and platform states the outcome of
every part of the specification's eight qualification cases (`fixtures/agents/README.md`). A pinned
build is named in its release's entry only when all of these hold:

- its pinned file is what a process runs, a `native` or `child` launch. A script runs as its
  interpreter and a wheel is an archive, so neither names an executable a host runs;
- its record is in good form and is for this release and this build: the release's version,
  manifest digest and attachment paths, and, as the build every part ran against, the first of the
  record's `run.applications`, installed, with the build's application, version and SHA-256. A part
  whose entry says `"route": "stand_in"` ran against the core repository's own package and not
  against the build. The pipeline counts such a pass for parts 5a and 5b only; a passed part
  elsewhere on that route keeps the build out, and the build's statement names the parts that
  passed on the stand-in agent. This holds while the core has no arm of part 5a against a real
  agent. The newer build an upgrade part moved to is listed after it and qualifies nothing;
- the record's run is whole: no failure outside its identifiers, no problem and no failed step;
- no part failed, and every part of the eight cases passed. A part that did not run is not a pass,
  whatever kept it from running;
- its release declares a capability, since a result is written for each one. A release that declares
  none names no build in an ordinary generation, whatever its record shows.

One package is named on weaker evidence than the list above asks for. OpenCode
(`kalareach/opencode`) can be named on what its terminal route shows: its parts 5b, 6b and 8b run
against a gateway, no shipped launch gives OpenCode one, and the pipeline counts them as not
applicable where a record shows them not run. Every other part of the eight cases still has to
pass, and a failed part still keeps the build out. This does not give KalaReach a view of what
OpenCode does inside its terminal: it sees no request state, no turn and no approval there, and the
specification's "through the gateway" for OpenCode is not met by it. The exemption covers no other
package, `kalareach/opencode-attach` included, and it ends for a release that declares a command
integration or a native bridge.

`validate` prints each build it names and each pinned build it leaves out, with every condition that
build does not meet. Input that cannot be read for what it shows stops the pipeline instead: a record
in bad form (a record has the top-level members its form names and no others, so a `capabilities`
or a `grant` member added there is refused), a record run on another platform than its file name
says, a platform the list does not know, a build pinned twice or for a package this repository
does not publish with a connector table, and one executable named as two versions.

An entry that names a build also carries the qualification results that state it: for each build,
in the order the entry lists the builds, one result for each capability the release declares, in
the order of the capability identifiers. The host release record in the core repository refuses a
listed build whose plugin entry carries no result. A result is written for one build from the one
record that qualified it, and has these fields:

- `capability_id` is `plugin.<capability>/1`, with the capability's name as the manifest declares it,
  such as `plugin.approval.respond/1`;
- `capability_version` is the release's version;
- `subject` is the build's application and version, such as `claude-code 2.1.278`;
- `state` is `version_qualified` and `source` is `signed_record`. The result says that the version
  was qualified. It does not say that a host has been checked, and it grants nothing;
- `profile_digest` is the SHA-256 of the record file's bytes as read from the checkout, which
  `git show <commit>:<path> | sha256sum` prints only when those bytes equal the committed blob. A
  change to the file, a change of whitespace included, gives a new digest;
- `statement` names the platform of the build and says what the record shows. For a build whose
  every part of section 12's cases passed it reads
  `every case of the version qualification passed on macos-aarch64`. For OpenCode, whose gateway
  parts may be carried as not applicable, it names each part that did not run and says that every
  other case part passed, as in `5b, 6b not run (no gateway); every other case part passed on
  macos-aarch64`. For a record whose parts 5a and 5b passed on the stand-in route it names them, as
  in `parts 5a and 5b passed on the stand-in agent; every other case part passed on
  macos-aarch64`. A
  record that shows both gateway parts not run and parts on that route leaves the build out, since
  one statement cannot name both. A statement speaks of the parts of section 12's cases only: a record that
  qualifies a build can carry a typed-path part, 14.03a or 14.03b, as not run, and no statement says
  whether those parts ran. A statement is at most 93 characters, short enough for a host's reason
  that quotes it to stay within its 200 character bound: with the longest capability name and the
  longest platform name the longest reason is 196.

An entry that names no build carries no result, and still has `"qualification":[]`. A candidate
generation names builds without requiring a record that qualifies them, so none of its entries
carries a result either. A release that declares no capability has nothing a result could state,
so the loader leaves a build of it out and says why, and `validate` prints that reason; a
candidate generation, which carries no result, still names it. Independently, `build` and `verify`
refuse any other generation whose entry names a build and declares no capability.

What a reader of a generation can verify: the signature over the index, which covers the results;
that every entry's results agree with its builds, which `build` checks before it signs and `verify`
checks again; that each `profile_digest` equals the SHA-256 of the bytes of
`fixtures/agents/<publisher>/<plugin>/<build version>/<platform>.json` as read from a checkout of the
commit the generation was built from (`git show <commit>:<path> | sha256sum` prints the same digest
only when those bytes equal the committed blob); and, by running `validate` at that commit, that the
build qualifies. A generation does not record that commit. For the
generation the core repository bundles, its `bundled-plugins.lock` names it (`source.commit`); for
another, a reader rebuilds the generation at a commit and compares. A result does not show that
the run was honest, and the digest binds the result to the bytes of the record, not to the truth of
them.

The builds are signed with the index and kept apart from the package's bytes, so a generation adds or
withdraws a build without a new package. A build is added when its record newly qualifies, and
withdrawn when its pin is removed or a newly measured record no longer qualifies; the package's
digest, and every copy a host installed, stay as they are. A withdrawn build's record stays too, and
still has to meet every check the repository makes of it.

Before anything is signed, `build` holds every entry's builds to the SDK's own rule: no more than
`MAX_QUALIFIED_BUILDS` (256) in one entry, each on a platform the release lists, and one version for
each executable. A generation that breaks it is refused, naming the entry, in the SDK's words, and
`verify` refuses a generation that carries one, as a host does.

After the builds, `build` holds each entry's results to its builds, and `verify` does the same:
results only with builds, and builds only with results. An entry that names builds declares a
capability and carries exactly one result for each capability of each build, in the order above,
with the identifier, version, subject, state and source the pipeline writes and a statement of one
of the eight forms the pipeline writes, naming the platform that the index gives the build. The
index does not say which package may state which form, so a gateway form passes for any package.
An entry that names no build carries no result, and a generation signed as a candidate carries none
at all. A generation that breaks it is refused, naming the entry, and the result where one result
is at fault. The digest is checked for its form, since the index does not hold the record.

## The generation

A generation is one immutable directory:

```text
<generation>/
  root.json          the trust root a host ships or adopts out of band
  metadata/          root, timestamp, snapshot and targets metadata
  targets/           index.json and every package payload
```

Targets are named by their whole path, so one repository can hold several versions of the same
package and a host can pin one of them:

```text
index.json
packages/kalareach/example-declarative/0.1.0/plugin.json
packages/kalareach/example-declarative/0.1.0/presentation.json
```

Each role's metadata version is the generation number. A client refuses metadata whose version is
lower than the one it already trusts, so a generation replayed after a later one is rejected rather
than accepted as an update. A generation number also names one index: a host that has accepted a
number refuses different bytes under it, so a rebuild after any change to a package takes the next
number.

A generation is written once. `build` checks the generation number, the destination and the keys
before it writes or removes anything, assembles the generation in a directory it creates beside the
destination, verifies it there, and moves it into place only then. `--replace` writes over a
destination that already holds a generation, and only one: a directory that holds anything besides
a root, its metadata and its targets is refused rather than deleted, so pointing a build at a
signing directory or a checkout is a mistake that stops rather than one that costs you the
directory. The generation a replacement displaces is moved beside the destination under a dotted name and left
there. The build prints where it went. The pipeline removes nothing it did not write, because a
directory it checked before a build is not necessarily the same directory afterwards.

`build` signs every package of the repository unless it is given a selection. `--package
<publisher>/<name>`, once for each package, narrows the generation to the packages it names: the
index, the targets and the qualified builds then hold those packages and no others, and the index
lists only their publishers. A name that is not a package of this repository stops the build before
anything is signed or written.

`--expires-at <time>` sets when the targets, snapshot and timestamp metadata expire, as an RFC 3339
time. `--expires-in-days <n>` sets a count of days instead, 30 when neither is given; the two cannot
be given together. A time in the past is refused, here and in `root` and `rotate-root`, and so is a
count of days below 1.

`--intended-root <file>` names a copy of the root the build is meant to be signed under. The build
signs only when the signing directory's own root is that root, byte for byte; a root that differs
in its version, its keys, its date, its thresholds or its signatures is another root, and nothing is
signed. Make the copy again after every `root` or `rotate-root`, since each signing of a root writes
new bytes.

Before signing, every staged byte is hashed again and compared with what validation saw. Staging
reopens the package files, and a file edited in between would otherwise be signed without ever
having been checked.

`verify` runs the `tough` client over a generation, with the same expiry enforcement a host uses,
and reads every target through it, one at a time. Each one's digest and length are checked as it
streams, and then against what the index declares, so a payload that was replaced with another
package's, truncated or removed is caught rather than left for a host to find. Metadata whose
signature no longer covers it fails before any target is read.

`snapshots/README.md` describes the committed development generation and what it is for.

## The development lineage and the chain of roots

A host that adopts a root follows signed rotations from it, so a generation ships every root from
version 1 to the highest as `metadata/N.root.json`, and `root.json` is the highest. A rotation is a
root of the next version, signed under a threshold of the root before it and a threshold of its own.

The committed development generation is signed with keys that anybody can derive. Each role's key is
an Ed25519 key whose seed is the SHA-256 of `kalareach-plugins development key ` followed by the
role's name; a later epoch adds ` rotation <n>` after the name. Nothing is written to disk, and no
private-key block appears in the tree. The keys show that the pipeline works and say nothing about
who produced a package: a host trusts a release only for the production root key identifiers its own
build commits.

`development-root` writes the version-1 root. `build --development` signs a generation with the
derived keys and ships the roots it is given. `rotate-root` writes the root that follows another,
signed under both sets of keys. Fix `--produced-at` and `--expires-at`, and a rebuild of the same
packages writes the same bytes: every signed role is written with its members in name order and its
signatures in key identifier order, and the snapshot and the timestamp pin those bytes.

`check-generation <new> --previous <old>` accepts a generation only when its number is higher and
its roots continue the previous generation's. They continue when the highest root is the same, or
when every earlier root is unchanged and each later one carries a threshold of the root before it
and a threshold of its own. The one exception is the break from the root the development generation
had before its first Ed25519 root, pinned by its SHA-256, to the version-1 root the phrase derives.
While the keys are public this is a consistency check and not a trust boundary.

## Keys

There are four roles, each with its own key: root, targets, snapshot and timestamp. Separating them
is the design. A compromised timestamp key lets an attacker hold a client on an old generation; it
does not let them publish a package. A compromised targets key lets them sign package metadata, which a client
accepts only when the snapshot and the timestamp also name it, so on its own it publishes nothing; it does
not let them change which keys are trusted.

Each role's key is its own. A trust root that named one key for two roles would grant whoever holds
it both, and the pipeline refuses to build one. A build checks every root a generation ships, the
ones before the last included, because a host can adopt any of them, and before it writes anything.
The roles are compared by key identifier and by the public key itself: an Ed25519 key spelled as its
32 raw bytes under one role and wrapped in its `SubjectPublicKeyInfo` under another is one key, and
so is an elliptic-curve key as a compressed and as an uncompressed point. The library that checks a
signature reads some spellings that cannot be compared by their bytes (an Ed25519 key with bytes
after its wrapper, an elliptic-curve key as a hybrid point or as a whole `SubjectPublicKeyInfo`, an
RSA key as a whole `SubjectPublicKeyInfo`), and a root that names one is refused, since a key the
comparison cannot place is a key it cannot say is not shared. The spellings it accepts include the
ones the pipeline writes: an Ed25519 key as its 32 raw bytes or in a wrapper of exactly 44 bytes, an
elliptic-curve key as a point of 65 bytes opening `04` or of 33 bytes opening `02` or `03`, and an
RSA key as one `RSAPublicKey`. The comparison finds the spellings of one key and, for an
elliptic-curve key, its negation; it does not find an Ed25519 key and its negation or a small-order
shift of it, or two RSA keys of one modulus with different exponents, which need arithmetic that
the pipeline does not do.

For an ordinary root, which is any root that is not a tester root, the release owner rotates all
four keys. A rotation publishes a new root, signed by the root it replaces, and a client carries its
verification forward from the root it last ended on. If the root's key is lost, no new root can be
signed over it, and a host trusts a new root only when its owner adopts it out of band. If it is
leaked, its holder can sign a successor root that hosts follow at their next sync, so the owner
rotates at once and a host that may have followed another root re-anchors out of band; the
procedure is written at the key ceremony. What a tester root's keys do under a loss or a leak is in
[The tester root](#the-tester-root).

Keys never live in this repository. Before each `build` (development or not), each `root`, each
`key-identifiers --signing-dir` and each `rotate-root` without `--development`, the pipeline walks
the working tree and refuses to run if it finds a private key inside it; `development-root` and `rotate-root --development` sign with
development keys that anybody can derive, and do not scan. Inside a checkout, which it recognises by finding a `.git` at
the tree or above it, it asks Git which files could reach a commit, which is every tracked file
wherever it sits plus every untracked file Git would add, and scans exactly those. That leaves out
build output, where the scan would otherwise find its own header constants compiled into a binary,
and whatever Git ignores and does not track, which a commit carries only if somebody forces it in.
This repository ignores `*.pem`, `*.key` and `signing/`, so a key file of such a name elsewhere in
the checkout is not scanned (the signing directory itself is checked, below).
Outside a checkout it walks the tree instead, skipping the directories that hold build output.

Each file is read to its end, and the PEM header is looked for anywhere in a line: a key renamed to
`notes.txt` is found, and so is one pasted into the middle of a long file or inside a configuration
value. The signing directory itself is checked too, and one inside the repository is refused.

That check is not a formality. A key that reaches a commit has to be rotated, and rotation means
publishing a new root, waiting for every client to pick it up, and explaining why.

Generate a development set:

```bash
scripts/generate-development-keys.sh
```

It writes four RSA keys, mode 600, into `${XDG_DATA_HOME:-$HOME/.local/share}/kalareach-plugins/signing`,
or into a directory you name, and refuses to write inside this repository. Then name the directory
and write a trust root over the keys:

```bash
export KALAREACH_SIGNING_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/kalareach-plugins/signing"
cargo run -p kalareach-catalogue -- root --signing-dir "$KALAREACH_SIGNING_DIR"
```

The root is valid for 3650 days unless `--expires-in-days <n>` or `--expires-at <time>` says
otherwise. The two cannot be given together, and a time in the past is refused.

Production keys are generated in the signing environment, on the machine that will hold them, and
never leave it. The pipeline reads each key from a file in its signing directory; the source abstraction it reads
through is where a key store that is not a file would plug in, and none is implemented. A build reads
all four keys from one signing directory and refuses a directory with a key file missing, the root key's
included, so the root key is on the machine that builds a generation. Separating the roles limits what the
leak of one key file does; it does not protect against a compromised build machine.

## The tester root

This section says what the pipeline does for a tester root. What a host does under one (the root a
tester build trusts, how it reads the bundled generation, what its own rules do after a loss) is the
design's, and the host's own part builds it; each sentence below that describes a host is marked as
the design's.

In the design, a tester build of KalaReach trusts one signing root, and that root signs the Codex
and Claude Code packages and no others. The pipeline stops a mistake at the signing step. A host's
own rules against a stolen key are the design's too.

The pipeline learns that a signing directory holds a tester root from two things that must agree,
and no option says so. The keys carry their kind in their own files: a tester key is a private key
under a label of its own, `KALAREACH TESTER PRIVATE KEY` in place of `PRIVATE KEY`, which the key
script writes with its `--tester` switch. The signing library reads a private key only under the
ordinary label, so a checkout from before this label cannot read a tester key file. And
`tester-roots.txt` at the repository root, the one list and the public record, names the key
identifiers of the tester roots. No folder holds a copy of it.

A signing directory is of the tester form where all four key files carry the tester label, and of
the plain form where none does; any mix, in one folder or across the two folders of a rotation, is
refused. `root`, `build` and `rotate-root` all decide with the one rule that follows, so tester keys
never read as an ordinary root in a checkout that has this code, with or without an argument. A list
is read only from a regular file, so a link, a folder or a named pipe at its path refuses, and the
repository's list must lie inside the repository by real paths.

A list holds printable ASCII, tabs and line feeds, and a carriage return only directly before a
line feed. A line is blank, or a comment (the first character that is not white space is `#`), or
exactly one identifier of 64 lowercase hexadecimal digits with nothing else on the line. Any other
byte refuses the whole run and names its line and column, and any other line refuses it and names
the line, so a list that cannot be read never reads as a list of fewer roots. A list that names an
identifier of a development key of the 64 development epochs (0 to 63), which anybody can derive,
refuses every command that reads it, and the derivation of a key refuses any other epoch. The list
holds public identifiers and never a key.

The rule has four outcomes. Keys of the tester form, whose key identifiers the list names all, make
a tester root. Keys of the plain form, whose key identifiers the list names none, make an ordinary
root. Every other state is refused before anything is signed or written, in words that say which of
the two disagrees: tester keys that this checkout's list does not name in full, plain keys that the
list names in part or in full, or key files of two forms. An empty list lets no tester key sign, and
a repository without its list refuses, because it could not tell. `root`, `build` and `rotate-root`
print the kind (`kind: a tester root` or `kind: an ordinary root`) and the absolute path of the
list they read, before they sign. They take `--require-tester-root`, an argument that can only
refuse: the command stops, before it signs or writes, unless the keys make a tester root. It never
makes a root a tester root, because the keys and the list decide. No argument names the kind of an
ordinary command, so the commands of the ordinary pipeline and of CI stay as they are.

Under a tester root:

- `build` signs a selection of packages, and each one is `kalareach/codex` or
  `kalareach/claude-code`. Any other package, or no selection, is refused before anything is signed
  or written, in words that name the package and the rule. The two names are one constant,
  `TESTER_PACKAGES` in `pipeline/src/tester.rs`.
- `root`, `rotate-root` and `build` need `--expires-at`, since a tester root has no default length,
  and a date more than 24 months ahead is refused as a slip of the year. Each prints the date it
  wrote (`root` and `rotate-root` in `wrote <file> (expires <date>)`). A generation's date has to be the root's own date, so the root and the targets, snapshot
  and timestamp roles expire together.
- `build` needs `--intended-root`. The first generation has no earlier generation that could show
  its root is the right one, so the caller names the root it means to sign under, and the pipeline
  compares the whole file.
- `rotate-root` decides as `build` does: by the form of the key files of both folders, and by the
  keys, the next keys and every root of the folders against the list. It refuses key files of two
  forms and any next key that the list does not name, and it writes into the roots folder alone.

A generation of the same two packages under a root that is not a tester root is built like any
other. The limit never widens what another root may sign, and a selection never makes a root a
tester root.

`key-identifiers --signing-dir <dir>` prints, for each key file, its role, its public key
identifier, its form (`tester form` or `plain form`) and whether the list names it (`listed` or
`not listed`), the version and expiry date of the directory's `root.json` where it has one, and the
kind. It decides the kind with the rule above, over the key files and every root the folder ships.
It refuses a state that the rule refuses, with one difference: tester keys that the list names not
at all print `kind: tester keys that the list does not name: they sign nothing` and succeed, since
the first enrolment must read the identifiers before the list can name them. `key-identifiers
--root <file>` prints each role's identifier and whether the list names it, then how many of the
root's identifiers the list names, and says that a root file cannot show the form of the key files.
It writes no file and prints nothing of a private key. A root file, a list or a key file that does
not read is refused, and the message gives its path and its place and quotes nothing that it held.

### The tester root's signing

You are the person who runs the signing. The steps run in this order, on one machine. Each command
is written whole. `<keys>` is the signing folder, `<generation>` is a new folder for one generation,
`<copy>` is a copy of the root that is kept outside the signing folder and outside every tree,
`<date>` is twelve months after the day of the first signing, as an RFC 3339 time such as
`2027-12-08T00:00:00Z`, and `<hash>` is the commit hash that step 3 records.

The expiry date is chosen by the project owner, usually a year after the first signing.

1. Make the four keys with the tester switch, in one new folder outside every working tree:
   `bash scripts/generate-development-keys.sh --tester <keys>`. The key goes from OpenSSL to its
   file through a pipe that changes the label on the way, so no key is on the disk under the
   ordinary label, not even for an instant. Do not make tester keys without the switch. The script
   prints no root command, and nothing signs with these keys before the commit of step 3. Four
   files in one folder on one machine make one custody.

   The four keys of the tester catalogue are only to be used by the release owner, the only person
   who should sign with them. The keys should live in a single folder on the release owner’s
   computer, outside of any working tree. No tester key goes into a hosted runner, a CI secret or
   anyone else’s machine.

   These key files have no passphrase; they are secured by their folder’s mode, owner, and the
   encryption of the disk they live on. Ensure the folder lives on an encrypted disk and is not
   backed up or synchronised to any service other than that mentioned below.

   The owner of the project makes the only
   backup, one encrypted copy of the folder, and keeps it in a password manager. Make it after
   step 6 and before any build that trusts this root reaches a tester: until then this folder is
   the only copy, and a loss means a new signing from step 1. It holds the labels, so a restored
   backup is of the tester form too.

   This backup should be made again after every renewal, as new files are created each time. To
   ensure the backup is valid after each backup, extract the backup into a new empty folder, diff
   the SHA-256 of each file against those in the original folder, then remove the extracted
   folder.

2. Read the identifiers:
   `cargo run --locked -p kalareach-catalogue -- key-identifiers --signing-dir <keys>`. It signs
   nothing and prints four lines, each with `tester form` and `not listed`, then `kind: tester keys
   that the list does not name: they sign nothing`. Where you do not see all of that, delete the
   folder, and start again from step 1.
3. Add the four identifiers to `tester-roots.txt`, one on a line of its own, and commit the file.
   Record the commit's hash with `git rev-parse HEAD`: it is `<hash>`. An empty list lets no tester
   key sign, so nothing could sign before this commit. Run the command of step 2 again: each line
   says `listed`, and the kind is `kind: a tester root`. Where a line reads otherwise, stop.
4. Steps 4 to 6 and every renewal run in the checkout that holds the commit of step 3, and each
   command that signs carries `--require-tester-root`. Before each of these steps, `git status
   --short -- tester-roots.txt` prints nothing and `git log -1 --format=%H -- tester-roots.txt`
   prints `<hash>`. At a refusal, stop: never change a key file, the list or an argument to get a
   signature. A key file without its label is a plain key: it signs as an ordinary root wherever
   the list does not name it, and only `--require-tester-root` refuses that. So change no key file,
   and carry the argument on every command. Write the root with its date:
   `cargo run --locked -p kalareach-catalogue -- root --signing-dir <keys> --expires-at <date> --require-tester-root`.
   It prints `kind: a tester root`, the list it read and the date. In a checkout whose list does
   not name the keys it refuses and writes nothing, and a checkout from before this part cannot
   read the key files at all. Copy `<keys>/root.json` to `<copy>`. That copy is the intended root.
   Check it with `cargo run --locked -p kalareach-catalogue -- key-identifiers --root <copy>`:
   version 1, the date, and each identifier `listed`.
5. Sign the first generation, held to the intended root and with the same date:
   `cargo run --locked -p kalareach-catalogue -- build --signing-dir <keys> --intended-root <copy> --expires-at <date> --package kalareach/codex --package kalareach/claude-code --out <generation> --generation 1 --require-tester-root`.
   Then run `cargo run --locked -p kalareach-catalogue -- verify <generation>`.
6. You commit the generation's public files under `snapshots/tester/` at the ceremony; the
   pipeline writes no generation into the repository. Copy no key. The core repository's
   `scripts/sync-bundled-plugins.sh` reads `snapshots/development` of a pinned plugins commit and
   has no argument for another folder, so copying the tester generation into the core repository
   is a step of the host's cut that does not exist yet. The signing folder stays where it is, and
   the pipeline refuses to run if a private key is inside this repository.

The date is the one expiry of the root and of the targets, snapshot and timestamp roles. In the
design, a host reads the bundled generation with its expiry waived and syncs nothing under a tester
root, so a date that has passed strands no installed tester; the host's own part builds this.

The date is maintained by the release owner. The renewal process should begin 60 days before the
expiry date, and should be shipped with the next tester cut.

A renewal is a rotation of the root to its next version over the same keys, with a later date, and
a generation in a new folder. `root` is not run again: it always writes version 1, and a second
version 1 over the same keys breaks the chain. Each root stays under its own version, so a renewal
is the same for every n. Run these in the checkout of step 4, with `<later date>` not past 24
months from today, and with `<n>` the version of the root you hold now (1 before the first renewal,
2 before the second, and so on; `key-identifiers --root <keys>/root.json` prints it). `<new copy>`
is a new copy of the root, kept where `<copy>` is kept and never under the name of `<copy>` or of
an earlier copy. `<new generation>` is a new folder, `<previous generation>` is the folder of the
generation that you signed last, and `<next number>` is that generation's number plus one:

1. Keep the root you hold as its numbered file, once. Where `<keys>/<n>.root.json` is not there,
   copy `<keys>/root.json` to it. Where it is there, `cmp <keys>/root.json <keys>/<n>.root.json`
   prints nothing; where `cmp` prints a difference, stop. Never copy over a numbered file: after
   the first renewal `rotate-root` has already written `<keys>/2.root.json`, and the second
   renewal keeps it as it is.
2. Rotate over the same keys:
   `cargo run --locked -p kalareach-catalogue -- rotate-root --signing-dir <keys> --next-signing-dir <keys> --roots-dir <keys> --expires-at <later date> --require-tester-root`.
   It writes `<keys>/<n+1>.root.json` and `<keys>/root.json`, signed under the keys that signed
   version `<n>`.
3. Copy `<keys>/root.json` to `<new copy>`. That copy is the intended root now.
4. Sign the next generation into a new folder:
   `cargo run --locked -p kalareach-catalogue -- build --signing-dir <keys> --intended-root <new copy> --expires-at <later date> --package kalareach/codex --package kalareach/claude-code --out <new generation> --generation <next number> --require-tester-root`.
5. Run `cargo run --locked -p kalareach-catalogue -- verify <new generation>` and
   `cargo run --locked -p kalareach-catalogue -- check-generation <new generation> --previous <previous generation>`.
   A host that holds the first root follows the chain to the newest one, so the check holds at
   every renewal.

A key is declared lost or copied by the release owner. After this point, no further signing should
take place with the old keys.

After a loss or a copy of any key file, replace the root and do not repair it. Make new keys in a
new folder (step 1), add their identifiers to `tester-roots.txt` and commit it (step 3), and sign a new
cut (steps 4 to 6). The old identifiers stay in the file, so a signing under the old keys still
meets the limit. In the design, the hosts' own rule then disables what the old root enrolled; the
host's own part builds this.

## Building against a local core checkout

The root `Cargo.toml` names `kr-plugin-sdk` by Git URL and exact revision, which `pipeline/Cargo.toml` reads. That pin is the
package contract this catalogue is built against.

`scripts/with-local-core.sh` rewrites the fetch URL for the duration of one command, so Cargo reads
a checkout on this machine instead of the network:

```bash
KALAREACH_CORE=/path/to/kalareach scripts/with-local-core.sh cargo test
```

The revision is unchanged, so Cargo resolves the same commit object either way, and `Cargo.toml` and
`Cargo.lock` keep the canonical URL. The rewrite lives in that one command's environment: it changes
no Git configuration, and it applies to every Git subprocess the command starts.

## Continuous integration

`.github/workflows/plugins-ci.yml` runs on a push to `main`, on a pull request and on a manual run.
It has three jobs.

`catalogue` first proves that `.gitignore` ignores the local workspace names. It then formats,
lints, checks that the reasons of the three advisory entries in `.cargo/audit.toml` still hold (that
no package of the lock turns on the `raw_value` feature of `serde_json`, and that the revision,
sources, members' manifests and member source files that the map key reason was read at are
unchanged and hold no map type with a `bool` key of a form that the scan reads), generates a development key set outside the checkout,
writes a trust root over it, runs the tests, validates every package, builds and verifies a
generation, verifies the committed development generation, and measures a ten thousand entry
catalogue. The keys it makes are its own and last as long as the run; production signing happens in
the signing environment and not here.

`records` checks out the whole history. It fails when a commit being sent, or a file a published
package carries, holds a local-only record, a credential or a build-agent instruction file,
including one added in a commit and deleted in a later commit of the same push. It also fails when
the catalogue's dependency on the core repository is anything but one Git revision that a package
release was packed from, with no path dependency.

Where `tester-roots.txt` names a key, `catalogue` requires `snapshots/tester/root.json`. Where
`snapshots/tester` stands, `catalogue` verifies it with its expiry waived and requires the list to
name every key identifier of its root, and `records` scans its packages.

`advisories` checks every crate in `Cargo.lock` against the RustSec advisory database as it stands
when the job runs. `.cargo/audit.toml` says what fails the check. A finding fails this job without
hiding the result of another.

An advisory is let through in `.cargo/audit.toml` only with a reason, and `plugins-ci` runs a check
that fails when what the reason rests on changes. Three advisories against `serde_json` 1.0.151 are
let through this way. RUSTSEC-2026-0649 and RUSTSEC-2026-0650 name code that is built only with the
`raw_value` feature, and `scripts/check-raw-value-feature.py` fails when any package of the lock
turns that feature on.

RUSTSEC-2026-0659 makes `serde_json` build an error message that is not valid UTF-8. That needs all
of these: text read through `StrRead` (`from_str`, `Deserializer::from_str`, or a stream made from
either), a map key that the map key reader reads as a `bool`, and a key whose first character is
outside ASCII and is not written as an escape. The reason for the entry is a read of the sources on
11 December 2026: no type that a package of the lock reads from text has a map key that reads a
`bool`, and the one untrusted text that reaches `StrRead`, a package manifest, is read into such
types. That is a read and not a proof. `scripts/check-bool-map-keys.py` fails when one of the things
that were compared with that read differs: the core repository's revision (every package from the
core repository is at one revision, in the one spelling of its address that the script reads); the
versions and sources of `serde_json` and of each package that depends on it, one entry for each
copy; the `Cargo.toml` of each workspace member; and each Rust file of a member, outside the folders
`tests`, `benches`, `examples` and `target` at the member's root, that holds the word `serde_json`,
by the SHA-256 of its bytes. Any change of such a file asks for a new reading of that file: that is
the point. Those four folders are left out because no build of the package ships their code. A
member's `Cargo.toml` is bound because a dependency that is renamed there lets source files reach
the crate under another word. A patch of the crate or of a dependent, in the root manifest or in
Cargo's configuration, changes a source and fails the check; a replacement of a source in the
configuration keeps a package's identity and is among what the binding does not see. The check then
scans the packages that depend on `serde_json`, and the members, and fails when one declares a map
or set type with a `bool` or `Option<bool>` key. A failure says what differs. Where every
`serde_json` of the lock is 1.0.157 or later, the three entries, both check scripts, both steps in
`plugins-ci.yml` and the text in this document that describes them go out together. Where the lock
holds 1.0.156, only the RUSTSEC-2026-0659 entry, its script, its step and its text go out, and the
other check stays. Otherwise the reachability is read again and the constants at the head of the
script are set in the same commit as the change:

1. List the packages that depend on `serde_json` (`cargo metadata --locked --all-features
   --format-version 1`).
2. In each, find every place that reads JSON text through `StrRead`, and keep the ones whose text
   comes from outside: a package manifest, a catalogue index, signed metadata.
3. Follow the type that each text goes into to its maps, and check that no key reads a `bool`, in the
   forms listed below as well.
4. Set the SHA-256 of each member's `Cargo.toml` and of each Rust file of a member, outside the
   folders `tests`, `benches`, `examples` and `target` at its root, that names `serde_json`, as the
   script does.

The binding does not see:

- a member file that reaches a read of JSON text without the crate's name in it: through a helper of
  a bound file, or through a function of another package that reads text into a caller's type;
- a change of a package's content under an unchanged version and source, as a replacement of a
  source in Cargo's configuration makes.

The scan reads declared key types: `bool` or `Option<bool>` (also behind `std::option::Option`,
`::std::option::Option` and `core::option::Option`) as the first type argument of a type whose name
ends in `Map` or `Set`, with white space or line breaks between the parts of the declaration. It
reads sets although serde reads the standard sets from a list and not from an object. It does not
see:

- a wrapper of a `bool` as the key: `Box<bool>`, `Reverse<bool>`, `Wrapping<bool>`,
  `Option<Option<bool>>`;
- a key type that reads a `bool` in its own way: a newtype of a `bool`, an alias of one,
  `#[serde(from = "bool")]`, `try_from = "bool"`, `transparent`, a hand-written `deserialize_bool`;
- a hand-written visitor that reads keys with `next_key::<bool>()` or `next_entry::<bool, _>()`,
  which names no map type;
- a type parameter that code fills in with a `bool`, in the same crate or in another;
- an inferred `_` key;
- a map under a name that does not end in `Map` or `Set`, and a map that a macro builds;
- a declaration with a comment or an attribute between its parts, and a path to the primitive
  `bool`, with or without a leading `::`;
- a map type that a package without a direct dependency on `serde_json` declares for one that has it;
- code that Cargo compiles and the scan does not read: a build script's output taken in with
  `include!`, a `#[path]` or `include!` file outside the package's folder, a file inside the
  package's folder that is not `.rs`, a folder behind a symbolic link, and the folders that the scan
  leaves out (`tests`, `benches`, `examples` and `target` at the root of a package), which a build
  target can name;
- whether text that reaches `from_str` reaches a declaration that was found.

The daily `advisories` run applies the entry and does not run this check: a commit lands on `main`
only after `plugins-ci` passed on that same tree, and under that rule the daily run needs no scan of
its own.

An advisory published against a lock that nothing changes would show only at the next push to
`main`, pull request or manual run. So `.github/workflows/advisories.yml` runs the same check,
through the same `.github/actions/rustsec-audit` action, every day at 04:47 UTC on `main` and on a
manual run. It reads the repository with the automatic read-only token, needs no other secret,
reaches no deployment and opens no issue or comment; a finding fails the run, and the failed run is
the report. GitHub can delay a scheduled run at the start of an hour, which is why the time is off
the hour, and under high load it can drop one. It also switches a schedule off in a public
repository after 60 days with no repository activity.

## What the checks hold

Each property of a signed catalogue has a check that fails when the property is removed.

| Property | Check |
| --- | --- |
| Every entry pins its publisher, its source and its package: the publisher has a record here and in the index, the source is a repository and a 40-character revision, and the digest and the source are those of the package's own `plugin.json` | `kr_req_04_13_every_entry_pins_its_publisher_source_and_package_digest` |
| Every entry carries the compatibility data a host admits from: bounded SDK and WIT ranges the pinned versions fall in, the platforms it runs on, and builds only on those platforms | `kr_req_18_06_every_entry_carries_the_compatibility_data_a_host_admits_from` |
| A generation altered after it was signed does not verify: an index, a package file or a revocation | `release.rs`, and `kr_req_25_21_a_revocation_altered_after_signing_fails_verification` |
| A qualification record has only the top-level members its form names, so a `capabilities` or `grant` member added at the top level is refused; what an index carries for a build is what the SDK's types allow, which core's index parse holds | `kr_req_11_18_a_record_with_an_added_capabilities_or_grant_member_is_refused` |
| Every connector package has a qualification record for the build its table is pinned to, in good form and matching its package | `every_connector_package_has_a_qualification_record_for_its_pinned_build`, which this repository's continuous integration runs with the rest of the tests |
| An entry carries one qualification result for each declared capability of each build it names, with the digest of the record's bytes and a statement of what the record shows, and no result without a build, nor a build without results, nor a result in a candidate generation; `build` and `verify` refuse the rest | `an_entry_carries_one_result_for_each_declared_capability_of_a_build_it_names`, `the_statement_names_the_gateway_parts_that_did_not_run_and_no_others`, `results_with_no_build_are_refused`, `a_build_with_no_result_is_refused` and `a_candidate_generation_that_carries_results_is_refused` |
| Under a tester root a generation holds `kalareach/codex` and `kalareach/claude-code` and no other package, and a refused generation leaves nothing written | `a_tester_root_signs_the_two_packages_and_refuses_every_other` |
| A root is a tester root through the label of its key files and its key identifiers in the list, and the two packages under another root are built as any generation is | `a_root_is_a_tester_root_by_its_key_identifiers_alone`, `a_key_file_shows_its_form_by_its_label` and `the_signing_library_reads_no_key_under_the_tester_label` |
| Tester keys that the list does not name, plain keys that the list names and key files of two forms sign nothing | `tester_keys_that_the_list_does_not_name_sign_nothing`, `plain_keys_that_the_list_names_sign_nothing` and `key_files_of_two_forms_sign_nothing` |
| A root other than the intended one signs nothing, and a tester root signs only with an intended root named | `a_root_other_than_the_intended_one_signs_nothing` |
| One date stands in a tester root and in its targets, snapshot and timestamp roles, and a tester root has no default length | `the_one_date_stands_in_the_root_and_in_every_role` |
| A selection holds exactly the selected packages in the index and the targets, and a package the repository does not hold is refused before anything is written | `a_selection_holds_exactly_the_selected_packages` |
| `key-identifiers` prints no private key and writes no file | `naming_key_identifiers_prints_no_private_key_and_writes_nothing` |

That check shows that each connector package has a record that reads and matches its package. It
does not decide that a build qualifies: a record can name a part as not run, and the index names a
build only when every part passed (see Qualified builds). An executable no signed build names has
no version, and a host keeps its terminal as the route for it and offers no typed action; that half
is the host's, and its own tests hold it.

The tests also hold what this repository has reviewed and signs to lists in
`pipeline/tests/packages.rs`, and a package that is not on the list for its kind fails until a
reviewer writes it there:

- `BUNDLED_CONNECTORS` and `BUNDLED_AGENTS` (the agents they serve): a package that carries a
  connector table and is not on them fails
  `a_connector_names_one_protocol_and_identifies_its_application_exactly` and
  `every_bundled_adapter_is_present_and_declares_no_surface_of_its_own`. A third test, `every_bundled_adapter_declares_what_it_observes_and_controls_and_answers_only_a_native_request`,
  counts six bundled agents, so a connector for a seventh application also needs that count changed.
- `REVIEWED_INTEGRATIONS`: every command integration, word for word (the command, the flags, the
  variables, the server for the terminal with its arguments and launching words, the package's
  grant statement and the list the host renders from the declaration). A package that declares one
  also has to state exactly the SDK range reviewed with it: `>=0.1.3, <0.2.0`, and
  `>=0.1.7, <0.2.0` for the one that declares a server for the terminal.
- `REVIEWED_GRANTS`: the installation grant of every native bridge, word for word.
- `PROFILE_PAIRS`: every pair of profiles of one bundled agent, declared, and both profiles of a pair
  published by one publisher.
- Connector protocol names: no two packages may claim one named protocol, so a vendor's connector
  for an application a listed package already reads fails the test whatever list it is added to.
- A package without a connector table requests only capabilities inside the default ceiling and
  declares no mutation. A listed connector's actions are `presentation`, `upstream_cancel`,
  `upstream_method` (a method its own table routes) or `decision_destination` (an answer through
  the table's own decision destination or decision response, every method of which the table
  routes), never a `component` action, and none writes into the terminal.

The lists and rules record what this repository has reviewed and signs; they give a listed package
no power that a vendor's package lacks, and they restrict what this repository signs beyond the host
contract: an installation grant cannot overcome a failing test, so a package that breaks one is not
published from here.
