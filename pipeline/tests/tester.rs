//! The tester root: keys under the tester label that the repository's list names make a tester
//! root, which signs the Codex and Claude Code packages and no other, and whose root and generation
//! expire on one date. Keys of any other form or list state sign nothing as a tester root.
//!
//! Every case makes its own repository folder (the packages copied, a list of tester key
//! identifiers planted) and its own throwaway keys, with the repository's key script, in a
//! temporary folder, and runs the built command. No case reads a key from the tree, reaches a
//! network or touches a key that signs anything real.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use kalareach_catalogue::keys::TESTER_LABEL;
use kalareach_catalogue::{development, packages, repository_root, tester};

const PAST: &str = "2020-01-01T00:00:00Z";
const CODEX: &str = "kalareach/codex";
const CLAUDE_CODE: &str = "kalareach/claude-code";
const THIRD: &str = "kalareach/gemini-cli";

/// The label of an ordinary private key, joined here so that this file holds no key header.
const PLAIN_LABEL: &str = concat!("PRIVATE", " KEY");

/// How long a child process of a case may run. The pipeline answers in a second or two and the
/// key script in about a second a key; a child that runs this long is hung, and the case ends it.
const CHILD_LIMIT: Duration = Duration::from_secs(300);

/// How long the output of a child may stay open after the child has ended. A process that the child
/// started and that outlives it keeps the pipes open, and a read that waits for their end would wait
/// as long as that process lives.
const OUTPUT_GRACE: Duration = Duration::from_secs(30);

/// Runs `command` to its end and returns what it printed, or ends the child itself and fails the
/// case where it runs longer than [`CHILD_LIMIT`], or where its output stays open longer than
/// [`OUTPUT_GRACE`] after it ended. Only the child that this call started is ended.
fn bounded(command: &mut Command) -> Output {
    bounded_with(command, OUTPUT_GRACE)
}

/// [`bounded`] with the time that the output may stay open after the child ended.
fn bounded_with(command: &mut Command, grace: Duration) -> Output {
    use std::io::Read as _;
    use std::process::Stdio;
    use std::sync::mpsc::{self, RecvTimeoutError};

    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child starts");
    let out = child.stdout.take().expect("the child's output is piped");
    let err = child.stderr.take().expect("the child's errors are piped");
    // Each reader hands its bytes over through a channel, so that the case waits for them with a
    // deadline of its own and never joins a reader that a surviving process keeps reading.
    let (sender, receiver) = mpsc::channel::<(usize, Vec<u8>)>();
    for (index, mut pipe) in [
        Box::new(out) as Box<dyn std::io::Read + Send>,
        Box::new(err),
    ]
    .into_iter()
    .enumerate()
    {
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            pipe.read_to_end(&mut bytes)
                .expect("the child's pipe reads");
            // The receiver is gone where the case has already failed.
            let _ = sender.send((index, bytes));
        });
    }
    drop(sender);
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("the child is waited for") {
            break status;
        }
        if started.elapsed() > CHILD_LIMIT {
            child.kill().expect("the hung child ends");
            child.wait().expect("the hung child is waited for");
            panic!("a child process ran longer than {CHILD_LIMIT:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let ended = Instant::now();
    let (mut stdout, mut stderr) = (None, None);
    for _ in 0..2 {
        match receiver.recv_timeout(grace.saturating_sub(ended.elapsed())) {
            Ok((0, bytes)) => stdout = Some(bytes),
            Ok((_, bytes)) => stderr = Some(bytes),
            Err(RecvTimeoutError::Timeout) => panic!(
                "the output of a child process stayed open for {grace:?} after the child ended: \
                 a process that it started still holds it"
            ),
            Err(RecvTimeoutError::Disconnected) => {
                panic!("a reader of the child's output ended without its bytes")
            }
        }
    }
    Output {
        status,
        stdout: stdout.expect("the child's output"),
        stderr: stderr.expect("the child's errors"),
    }
}

/// Changes the label of the one key block in `path` from `from` to `to`.
fn relabel(path: &Path, from: &str, to: &str) {
    let key = std::fs::read_to_string(path).expect("the key reads");
    let swapped = key
        .replace(
            &format!("-----BEGIN {from}-----"),
            &format!("-----BEGIN {to}-----"),
        )
        .replace(
            &format!("-----END {from}-----"),
            &format!("-----END {to}-----"),
        );
    assert_ne!(key, swapped, "the label was not there");
    std::fs::write(path, swapped).expect("the key writes");
}

/// The start of the day `months` months from now, as an RFC 3339 time.
fn months_ahead(months: i64) -> String {
    Timestamp::now()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .checked_add(jiff::Span::new().months(months))
        .expect("a date months ahead")
        .start_of_day()
        .expect("the start of a day")
        .timestamp()
        .to_string()
}

/// A date a tester root may name: twelve months from now.
fn future() -> &'static str {
    static DATE: OnceLock<String> = OnceLock::new();
    DATE.get_or_init(|| months_ahead(12)).as_str()
}

/// Another such date, two months after [`future`].
fn later() -> &'static str {
    static DATE: OnceLock<String> = OnceLock::new();
    DATE.get_or_init(|| months_ahead(14)).as_str()
}

/// A third date, two months after [`later`], which a tester root takes as a second renewal's.
fn latest() -> &'static str {
    static DATE: OnceLock<String> = OnceLock::new();
    DATE.get_or_init(|| months_ahead(16)).as_str()
}

/// A date more than 24 months from now, which a tester root refuses.
fn far() -> &'static str {
    static DATE: OnceLock<String> = OnceLock::new();
    DATE.get_or_init(|| months_ahead(26)).as_str()
}

fn real_root() -> PathBuf {
    repository_root(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("the repository root is above us")
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a path that is text")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("the destination directory");
    for entry in std::fs::read_dir(from).expect("the source directory reads") {
        let entry = entry.expect("a readable entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("the file copies");
        }
    }
}

fn json(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(path).expect("the file reads")).expect("the file is JSON")
}

/// The key identifiers a root file names, read from its own key list.
fn identifiers_of(root: &Path) -> Vec<String> {
    json(root)["signed"]["keys"]
        .as_object()
        .expect("a key list")
        .keys()
        .cloned()
        .collect()
}

/// When a metadata file says it expires.
fn expiry(path: &Path) -> Timestamp {
    json(path)["signed"]["expires"]
        .as_str()
        .expect("an expiry")
        .parse()
        .expect("a time")
}

/// The names in a directory.
fn names_in(directory: &Path) -> BTreeSet<String> {
    std::fs::read_dir(directory)
        .expect("the directory reads")
        .map(|entry| {
            entry
                .expect("a readable entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

/// The path with every link resolved, which is how the command names a list it read.
fn real_path(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).expect("the path resolves")
}

/// One entry of a [`snapshot`]: what a refused command must leave as it was.
#[derive(PartialEq, Eq)]
enum Entry {
    /// A folder (an empty one too) with its mode.
    Folder(u32),
    /// A file with its mode and all its bytes.
    File(u32, Vec<u8>),
    /// A link with the place it points to; a link is never read through.
    Link(PathBuf),
    /// Something that is no file, folder or link, such as a named pipe: its mode alone, never read.
    Other(u32),
}

/// What a failed comparison prints of an entry: never the bytes of a file, so that a key does not
/// reach a log, but their count and a hash of them, which differ where the bytes do.
impl std::fmt::Debug for Entry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use std::hash::{DefaultHasher, Hash as _, Hasher as _};

        match self {
            Self::Folder(mode) => write!(formatter, "a folder of mode {mode:o}"),
            Self::File(mode, bytes) => {
                let mut hasher = DefaultHasher::new();
                bytes.hash(&mut hasher);
                write!(
                    formatter,
                    "a file of mode {mode:o} with {} bytes, hash {:x}",
                    bytes.len(),
                    hasher.finish()
                )
            }
            Self::Link(target) => write!(formatter, "a link to {}", target.display()),
            Self::Other(mode) => write!(formatter, "a special file of mode {mode:o}"),
        }
    }
}

/// The permission bits of an entry, or 0 where the system has none.
fn mode_of(metadata: &std::fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode() & 0o7777
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        0
    }
}

/// Every entry under a directory by its path below it: a folder with its mode (an empty one too), a
/// file with its mode and all its bytes, a link with its target.
fn snapshot(directory: &Path) -> std::collections::BTreeMap<String, Entry> {
    let mut entries = std::collections::BTreeMap::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).expect("the directory reads") {
            let path = entry.expect("a readable entry").path();
            let name = path
                .strip_prefix(directory)
                .expect("a path below the directory")
                .display()
                .to_string();
            let metadata = std::fs::symlink_metadata(&path).expect("an entry has metadata");
            let kind = metadata.file_type();
            if kind.is_symlink() {
                let target = std::fs::read_link(&path).expect("the link reads");
                entries.insert(name, Entry::Link(target));
            } else if kind.is_dir() {
                entries.insert(name, Entry::Folder(mode_of(&metadata)));
                pending.push(path);
            } else if kind.is_file() {
                let bytes = std::fs::read(&path).expect("the file reads");
                entries.insert(name, Entry::File(mode_of(&metadata), bytes));
            } else {
                entries.insert(name, Entry::Other(mode_of(&metadata)));
            }
        }
    }
    entries
}

/// The packages a generation ships, as `publisher/name`, from its targets.
fn packages_shipped(generation: &Path) -> BTreeSet<String> {
    let mut shipped = BTreeSet::new();
    let root = generation.join("targets/packages");
    for publisher in names_in(&root) {
        for name in names_in(&root.join(&publisher)) {
            shipped.insert(format!("{publisher}/{name}"));
        }
    }
    shipped
}

/// The packages an index lists.
fn packages_indexed(generation: &Path) -> BTreeSet<String> {
    json(&generation.join("targets/index.json"))["entries"]
        .as_array()
        .expect("an entry list")
        .iter()
        .map(|entry| {
            entry["plugin_id"]
                .as_str()
                .expect("a package identifier")
                .to_owned()
        })
        .collect()
}

/// A signing directory of throwaway keys, its root, and a copy of that root kept for naming it as
/// the intended one.
struct Signer {
    keys: PathBuf,
    intended: PathBuf,
    identifiers: Vec<String>,
}

/// A repository folder of a case's own beside its keys and its generations.
struct Workspace {
    _temporary: tempfile::TempDir,
    base: PathBuf,
    repository: PathBuf,
    /// The folder a child takes for its temporary files and its working directory.
    scratch: PathBuf,
}

impl Workspace {
    /// A copy of the packages, the publishers, the build list and the withdrawals, and a list of
    /// tester key identifiers that holds none.
    fn new() -> Self {
        let temporary = tempfile::tempdir().expect("a temporary directory");
        let base = temporary.path().to_path_buf();
        let repository = base.join("repository");
        for directory in ["plugins", "publishers", "fixtures", "revocations"] {
            copy_tree(&real_root().join(directory), &repository.join(directory));
        }
        std::fs::create_dir_all(base.join("generations")).expect("the generations directory");
        let scratch = base.join("scratch");
        std::fs::create_dir_all(&scratch).expect("the scratch directory");
        let workspace = Self {
            _temporary: temporary,
            base,
            repository,
            scratch,
        };
        workspace.plant(&[]);
        workspace
    }

    /// Writes the list of tester key identifiers into this case's repository.
    fn plant(&self, identifiers: &[String]) {
        let mut list = String::from("# key identifiers of a case's own tester root\n");
        for identifier in identifiers {
            list.push_str(identifier);
            list.push('\n');
        }
        self.plant_bytes(list.as_bytes());
    }

    /// Writes these bytes as the repository's list, whatever they are.
    fn plant_bytes(&self, bytes: &[u8]) {
        std::fs::write(self.repository.join("tester-roots.txt"), bytes).expect("the list writes");
    }

    fn generations(&self) -> PathBuf {
        self.base.join("generations")
    }

    fn generation(&self, name: &str) -> PathBuf {
        self.generations().join(name)
    }

    fn run(&self, arguments: &[&str]) -> Output {
        bounded(
            Command::new(env!("CARGO_BIN_EXE_kalareach-catalogue"))
                .env_remove("KALAREACH_SIGNING_DIR")
                .env_remove("GITHUB_ACTIONS")
                .env_remove("CI")
                .env("TMPDIR", &self.scratch)
                .env("TMP", &self.scratch)
                .env("TEMP", &self.scratch)
                .current_dir(&self.scratch)
                .arg("--repository")
                .arg(&self.repository)
                .args(arguments),
        )
    }

    /// Makes four throwaway keys with the repository's key script.
    fn keys(&self, name: &str) -> PathBuf {
        self.make_keys(name, &[])
    }

    /// Makes four throwaway tester keys with the key script's tester switch, and reads their
    /// identifiers with `key-identifiers`. Nothing lists or signs them yet.
    fn tester_keys(&self, name: &str) -> (PathBuf, Vec<String>) {
        let directory = self.make_keys(name, &["--tester"]);
        let output = self.run(&["key-identifiers", "--signing-dir", text(&directory)]);
        assert!(output.status.success(), "{}", stderr(&output));
        let identifiers: Vec<String> = stdout(&output)
            .lines()
            .filter_map(|line| line.split(' ').nth(1))
            .filter(|word| word.len() == 64)
            .map(str::to_owned)
            .collect();
        assert_eq!(identifiers.len(), 4, "{}", stdout(&output));
        (directory, identifiers)
    }

    fn make_keys(&self, name: &str, switch: &[&str]) -> PathBuf {
        let directory = self.base.join(name);
        let output = bounded(
            Command::new("bash")
                .arg(real_root().join("scripts/generate-development-keys.sh"))
                .args(switch)
                .arg(&directory)
                .env("TMPDIR", &self.scratch)
                .env("TMP", &self.scratch)
                .env("TEMP", &self.scratch)
                .current_dir(&self.scratch),
        );
        assert!(
            output.status.success(),
            "the key script: {}",
            stderr(&output)
        );
        // A tool that the script runs and that complains leaves a message here and still lets the
        // script end with success: the script's error output is empty at every use.
        assert!(
            output.stderr.is_empty(),
            "the key script printed on its error output: {}",
            stderr(&output)
        );
        directory
    }

    /// A roots folder of its own that holds `root` as its version 1 and as its `root.json`.
    fn roots_folder(&self, name: &str, root: &Path) -> PathBuf {
        let folder = self.base.join(name);
        std::fs::create_dir_all(&folder).expect("the roots folder");
        std::fs::copy(root, folder.join("1.root.json")).expect("the root copies");
        std::fs::copy(root, folder.join("root.json")).expect("the root copies");
        folder
    }

    /// A rotation from the keys in `current` to the keys in `next`, into the roots in `roots`.
    fn rotate(&self, current: &Path, next: &Path, roots: &Path, extra: &[&str]) -> Output {
        self.run(
            &[
                &[
                    "rotate-root",
                    "--signing-dir",
                    text(current),
                    "--next-signing-dir",
                    text(next),
                    "--roots-dir",
                    text(roots),
                ][..],
                extra,
            ]
            .concat(),
        )
    }

    fn write_root(&self, keys: &Path, extra: &[&str]) -> Output {
        self.run(&[&["root", "--signing-dir", text(keys)][..], extra].concat())
    }

    /// Throwaway plain keys and an ordinary root over them with the date `future()`. The list of
    /// tester key identifiers names none of them.
    fn signer(&self, name: &str) -> Signer {
        let keys = self.keys(name);
        let output = self.write_root(&keys, &["--expires-at", future()]);
        assert!(output.status.success(), "the root: {}", stderr(&output));
        self.copy_intended(keys, name)
    }

    /// A copy of the root in `keys` that names the root a build is meant to sign under.
    fn copy_intended(&self, keys: PathBuf, name: &str) -> Signer {
        let intended = self.base.join(format!("{name}-intended-root.json"));
        std::fs::copy(keys.join("root.json"), &intended).expect("the root copies");
        let identifiers = identifiers_of(&intended);
        Signer {
            keys,
            intended,
            identifiers,
        }
    }

    /// Tester keys that the list names, and a root over them with the date `future()`, written as
    /// the procedure writes it: the keys first, then their identifiers in the list, then the root.
    fn tester(&self) -> Signer {
        let (keys, identifiers) = self.tester_keys("tester-keys");
        self.plant(&identifiers);
        self.tester_root(keys, "tester-keys")
    }

    /// The root over tester keys that the list already names.
    fn tester_root(&self, keys: PathBuf, name: &str) -> Signer {
        let output = self.write_root(&keys, &["--expires-at", future(), "--require-tester-root"]);
        assert!(output.status.success(), "the root: {}", stderr(&output));
        self.copy_intended(keys, name)
    }

    fn build(&self, signer: &Signer, out: &Path, extra: &[&str]) -> Output {
        self.build_numbered(signer, out, "1", extra)
    }

    /// A build as generation `number`.
    fn build_numbered(&self, signer: &Signer, out: &Path, number: &str, extra: &[&str]) -> Output {
        self.run(
            &[
                &[
                    "build",
                    "--signing-dir",
                    text(&signer.keys),
                    "--out",
                    text(out),
                    "--generation",
                    number,
                    "--produced-at",
                    "1760000000000",
                ][..],
                extra,
            ]
            .concat(),
        )
    }

    /// A build of `selected` with the date `date`, held to the signer's own root.
    fn tester_build(&self, signer: &Signer, out: &Path, selected: &[&str], date: &str) -> Output {
        let mut extra = vec![
            "--expires-at",
            date,
            "--intended-root",
            text(&signer.intended),
        ];
        for package in selected {
            extra.extend(["--package", package]);
        }
        self.build(signer, out, &extra)
    }
}

/// A generation under a tester root holds the two packages and refuses every other before
/// anything is written.
#[test]
fn a_tester_root_signs_the_two_packages_and_refuses_every_other() {
    let workspace = Workspace::new();
    let tester = workspace.tester();

    let two = workspace.generation("two");
    let output = workspace.tester_build(&tester, &two, &[CODEX, CLAUDE_CODE], future());
    assert!(output.status.success(), "{}", stderr(&output));
    let verified = workspace.run(&["verify", text(&two)]);
    assert!(verified.status.success(), "{}", stderr(&verified));
    let signed = snapshot(&workspace.generations());

    let words = format!(
        "{THIRD} is not signed under a tester root: a tester root signs {CODEX} and {CLAUDE_CODE} only"
    );
    let three = workspace.generation("three");
    let output = workspace.tester_build(&tester, &three, &[CODEX, CLAUDE_CODE, THIRD], future());
    assert!(
        !output.status.success(),
        "a third package was signed under a tester root"
    );
    assert!(stderr(&output).contains(&words), "{}", stderr(&output));

    let only = workspace.generation("only");
    let output = workspace.tester_build(&tester, &only, &[THIRD], future());
    assert!(
        !output.status.success(),
        "a package other than the two was signed under a tester root"
    );
    assert!(stderr(&output).contains(&words), "{}", stderr(&output));

    assert_eq!(
        signed,
        snapshot(&workspace.generations()),
        "a refused generation left something behind"
    );
}

/// Plain keys that the list names, in part or in full, sign nothing: a key that the list names is a
/// tester key and carries the tester label. A holder who takes the label off by hand gets the same
/// refusal where the list names the keys.
#[test]
fn plain_keys_that_the_list_names_sign_nothing() {
    let workspace = Workspace::new();
    let signer = workspace.signer("plain-keys");
    let before = snapshot(&signer.keys);
    let rotated = workspace.roots_folder("plain-roots", &signer.intended);
    let next = workspace.keys("plain-next-keys");

    for (listed, words) in [
        (
            &signer.identifiers[..2],
            "these keys are of the plain form, and the list names 2 of the 4 key identifiers",
        ),
        (
            &signer.identifiers[..],
            "these keys are of the plain form, and the list names 4 of the 4 key identifiers",
        ),
    ] {
        workspace.plant(listed);
        let output = workspace.run(&["key-identifiers", "--signing-dir", text(&signer.keys)]);
        assert!(
            !output.status.success(),
            "plain keys that the list names were named as a kind: {}",
            stdout(&output)
        );
        assert!(stderr(&output).contains(words), "{}", stderr(&output));
        let output = workspace.write_root(&signer.keys, &["--expires-at", future()]);
        assert!(
            !output.status.success(),
            "a root was written over plain keys that the list names"
        );
        assert!(stderr(&output).contains(words), "{}", stderr(&output));
        let refused = workspace.generation("refused");
        let output = workspace.build(&signer, &refused, &["--package", CODEX]);
        assert!(
            !output.status.success(),
            "a generation was signed under plain keys that the list names"
        );
        assert!(stderr(&output).contains(words), "{}", stderr(&output));
        let output = workspace.rotate(&signer.keys, &next, &rotated, &["--expires-at", future()]);
        assert!(
            !output.status.success(),
            "plain keys that the list names were rotated"
        );
        assert!(
            stderr(&output).contains("these keys are of the plain form"),
            "{}",
            stderr(&output)
        );
        assert_eq!(
            before,
            snapshot(&signer.keys),
            "a refused command wrote into the signing folder"
        );
        assert!(
            snapshot(&workspace.generations()).is_empty(),
            "a refused generation left something behind"
        );
    }

    // Tester keys whose label a holder took off by hand are plain keys, which the list names.
    let (keys, identifiers) = workspace.tester_keys("relabelled-keys");
    workspace.plant(&identifiers);
    let signed = workspace.tester_root(keys, "relabelled-keys");
    for role in ["root", "targets", "snapshot", "timestamp"] {
        relabel(
            &signed.keys.join(format!("{role}.pem")),
            TESTER_LABEL,
            PLAIN_LABEL,
        );
    }
    let refused = workspace.generation("relabelled");
    let output = workspace.tester_build(&signed, &refused, &[CODEX, CLAUDE_CODE], future());
    assert!(
        !output.status.success(),
        "a generation was signed under tester keys whose label was taken off"
    );
    assert!(
        stderr(&output).contains(
            "these keys are of the plain form, and the list names 4 of the 4 key identifiers"
        ),
        "{}",
        stderr(&output)
    );
    assert!(
        snapshot(&workspace.generations()).is_empty(),
        "a refused generation left something behind"
    );
}

/// The keys decide, and nothing else: the two packages under another root need no date and no
/// intended root, another root signs what it signed before, and a tester root with no selection is
/// refused.
#[test]
fn a_root_is_a_tester_root_by_its_key_identifiers_alone() {
    let workspace = Workspace::new();
    let tester = workspace.tester();
    let other = workspace.signer("other-keys");

    let two = workspace.generation("two");
    let output = workspace.build(
        &other,
        &two,
        &["--package", CODEX, "--package", CLAUDE_CODE],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("kind: an ordinary root")
            && !stdout(&output).contains("a tester root"),
        "{}",
        stdout(&output)
    );
    assert!(
        stdout(&output).contains(&format!(
            "list read: {}",
            real_path(&workspace.repository.join("tester-roots.txt")).display()
        )),
        "{}",
        stdout(&output)
    );

    let three = workspace.generation("three");
    let output = workspace.build(
        &other,
        &three,
        &[
            "--package",
            CODEX,
            "--package",
            CLAUDE_CODE,
            "--package",
            THIRD,
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        packages_indexed(&three),
        BTreeSet::from([CODEX.to_owned(), CLAUDE_CODE.to_owned(), THIRD.to_owned()])
    );

    let listed = workspace.run(&["key-identifiers", "--signing-dir", text(&other.keys)]);
    assert!(listed.status.success(), "{}", stderr(&listed));
    assert!(
        stdout(&listed).contains("kind: an ordinary root"),
        "{}",
        stdout(&listed)
    );
    let listed = workspace.run(&["key-identifiers", "--signing-dir", text(&tester.keys)]);
    assert!(listed.status.success(), "{}", stderr(&listed));
    assert!(
        stdout(&listed).contains("kind: a tester root")
            && !stdout(&listed).contains("an ordinary root"),
        "{}",
        stdout(&listed)
    );

    let signed = snapshot(&workspace.generations());
    let unselected = workspace.generation("unselected");
    let output = workspace.tester_build(&tester, &unselected, &[], future());
    assert!(
        !output.status.success(),
        "a tester root signed every package of the repository"
    );
    assert!(
        stderr(&output).contains("a selection of packages: name them with --package"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        signed,
        snapshot(&workspace.generations()),
        "a refused generation left something behind"
    );
}

/// The command that names key identifiers prints public identifiers and the root's version and
/// date, prints nothing of a private key, and writes no file, for tester keys that the list names
/// and for plain keys that it names none of.
#[test]
fn naming_key_identifiers_prints_no_private_key_and_writes_nothing() {
    let workspace = Workspace::new();
    let tester = workspace.tester();
    let plain = workspace.signer("plain-keys");
    let before = snapshot(&workspace.base);

    for (signer, form, other, kind) in [
        (
            &tester,
            "tester form, listed",
            "not listed",
            "kind: a tester root",
        ),
        (
            &plain,
            "plain form, not listed",
            "tester form",
            "kind: an ordinary root",
        ),
    ] {
        let mut printed = String::new();
        for arguments in [
            ["--signing-dir", text(&signer.keys)],
            ["--root", text(&signer.intended)],
        ] {
            let output = workspace.run(&[&["key-identifiers"][..], &arguments].concat());
            assert!(output.status.success(), "{}", stderr(&output));
            printed.push_str(&stdout(&output));
            printed.push_str(&stderr(&output));
        }

        assert_eq!(
            snapshot(&workspace.base),
            before,
            "naming key identifiers wrote or changed a file, a mode, a link or a folder"
        );
        for identifier in &signer.identifiers {
            assert!(printed.contains(identifier.as_str()), "{printed}");
        }
        assert!(printed.contains("version 1"), "{printed}");
        assert!(printed.contains(future()), "{printed}");
        assert_eq!(printed.matches(form).count(), 4, "{printed}");
        assert!(!printed.contains(other), "{printed}");
        assert!(printed.contains(kind), "{printed}");
        for role in ["root", "targets", "snapshot", "timestamp"] {
            let key = std::fs::read_to_string(signer.keys.join(format!("{role}.pem")))
                .expect("a key reads");
            assert!(
                !printed.contains(key.trim()),
                "the output holds the whole {role} key"
            );
            for line in key.lines().map(str::trim).filter(|line| line.len() >= 16) {
                assert!(
                    !printed.contains(line),
                    "the output holds a line of the {role} key"
                );
            }
        }
    }
}

/// Key files of two forms sign nothing: not in one folder, and not across the two folders of a
/// rotation. Each refusal names the files of each form and writes nothing.
#[test]
fn key_files_of_two_forms_sign_nothing() {
    let workspace = Workspace::new();
    let tester = workspace.tester();
    let plain = workspace.signer("mixed-plain-keys");
    let roots = workspace.roots_folder("mixed-roots", &tester.intended);

    // Two tester files and two plain files in one folder, with a root beside them.
    let hand = workspace.base.join("mixed-hand");
    std::fs::create_dir_all(&hand).expect("the folder");
    for role in ["root", "targets"] {
        let name = format!("{role}.pem");
        std::fs::copy(tester.keys.join(&name), hand.join(&name)).expect("the key copies");
    }
    for role in ["snapshot", "timestamp"] {
        let name = format!("{role}.pem");
        std::fs::copy(plain.keys.join(&name), hand.join(&name)).expect("the key copies");
    }
    std::fs::copy(tester.intended.as_path(), hand.join("root.json")).expect("the root copies");
    let place = |name: &str| real_path(&hand).join(name).display().to_string();
    let words = format!(
        "are not of one form, so nothing is signed; under the tester label: {}, {}; not under it: \
         {}, {}",
        place("root.pem"),
        place("targets.pem"),
        place("snapshot.pem"),
        place("timestamp.pem")
    );
    let state = || {
        (
            snapshot(&hand),
            snapshot(&tester.keys),
            snapshot(&plain.keys),
            snapshot(&roots),
        )
    };
    let before = state();
    let mixed = Signer {
        keys: hand.clone(),
        intended: tester.intended.clone(),
        identifiers: Vec::new(),
    };
    let out = workspace.generation("mixed");
    let named = workspace.run(&["key-identifiers", "--signing-dir", text(&hand)]);
    assert!(
        stdout(&named).matches("tester form").count() == 2
            && stdout(&named).matches("plain form").count() == 2,
        "{}",
        stdout(&named)
    );
    for (what, output) in [
        ("key-identifiers", named),
        (
            "root",
            workspace.write_root(&hand, &["--expires-at", future()]),
        ),
        (
            "build",
            workspace.tester_build(&mixed, &out, &[CODEX, CLAUDE_CODE], future()),
        ),
    ] {
        assert!(
            !output.status.success(),
            "{what} took key files of two forms"
        );
        assert!(
            stderr(&output).contains(&words),
            "{what}: {}",
            stderr(&output)
        );
    }
    let output = workspace.rotate(&hand, &hand, &roots, &["--expires-at", later()]);
    assert!(
        !output.status.success(),
        "rotate-root took key files of two forms"
    );
    assert!(
        stderr(&output).contains("are not of one form, so nothing is signed"),
        "{}",
        stderr(&output)
    );

    // A tester folder and a plain folder in one rotation, in either order.
    for (current, next) in [(&tester.keys, &plain.keys), (&plain.keys, &tester.keys)] {
        let output = workspace.rotate(current, next, &roots, &["--expires-at", later()]);
        assert!(
            !output.status.success(),
            "a rotation took key files of two forms"
        );
        let message = stderr(&output);
        assert!(
            message
                .contains("the key files of the signing folders of a rotation are not of one form")
                && message.contains(&real_path(&tester.keys).display().to_string())
                && message.contains(&real_path(&plain.keys).display().to_string()),
            "{message}"
        );
    }
    assert_eq!(before, state(), "a refused command wrote");
    assert!(
        snapshot(&workspace.generations()).is_empty(),
        "a refused generation left something behind"
    );
}

/// A key file shows its form by its label: the key script's tester switch writes four files under
/// the tester label and none under the ordinary one, privately, and `key-identifiers` shows the
/// form of each file. A file that holds the tester label but is not exactly one block under it is no
/// key.
#[test]
fn a_key_file_shows_its_form_by_its_label() {
    let workspace = Workspace::new();
    let (tester, identifiers) = workspace.tester_keys("form-tester-keys");
    let opening = format!("-----BEGIN {TESTER_LABEL}-----");
    let closing = format!("-----END {TESTER_LABEL}-----");
    for role in ["root", "targets", "snapshot", "timestamp"] {
        let path = tester.join(format!("{role}.pem"));
        let key = std::fs::read_to_string(&path).expect("the key reads");
        assert_eq!(key.lines().next(), Some(opening.as_str()), "{role}");
        assert_eq!(key.lines().last(), Some(closing.as_str()), "{role}");
        assert!(
            !key.contains(&format!("-----BEGIN {PLAIN_LABEL}-----")),
            "the {role} key is on the disk under the ordinary label"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path)
                .expect("the key has metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "the {role} key is not private");
        }
    }

    let output = workspace.run(&["key-identifiers", "--signing-dir", text(&tester)]);
    assert!(output.status.success(), "{}", stderr(&output));
    let printed = stdout(&output);
    for identifier in &identifiers {
        assert!(
            printed.contains(&format!("{identifier} tester form, not listed")),
            "{printed}"
        );
    }
    assert!(
        printed.contains("kind: tester keys that the list does not name: they sign nothing")
            && !printed.contains("plain form"),
        "{printed}"
    );

    let plain = workspace.keys("form-plain-keys");
    let output = workspace.run(&["key-identifiers", "--signing-dir", text(&plain)]);
    assert!(output.status.success(), "{}", stderr(&output));
    let printed = stdout(&output);
    assert_eq!(
        printed.matches("plain form, not listed").count(),
        4,
        "{printed}"
    );
    assert!(
        printed.contains("kind: an ordinary root") && !printed.contains("tester form"),
        "{printed}"
    );

    // A second block after the key makes the file no key, and the refusal names the file.
    let path = tester.join("timestamp.pem");
    let mut key = std::fs::read_to_string(&path).expect("the key reads");
    key.push_str(&format!(
        "-----BEGIN {PLAIN_LABEL}-----\nAAAA\n-----END {PLAIN_LABEL}-----\n"
    ));
    std::fs::write(&path, key).expect("the key writes");
    let output = workspace.run(&["key-identifiers", "--signing-dir", text(&tester)]);
    assert!(
        !output.status.success(),
        "a file with a second block was read as a key"
    );
    assert!(
        stderr(&output).contains("timestamp.pem cannot be read as a signing key"),
        "{}",
        stderr(&output)
    );
}

/// The key script's tester switch ends with a failure and its own words where the key maker fails
/// part-way: the key file is left empty, no other key file is made, and nothing else in the folder
/// changes. A stand-in key maker in the case's own folder stands first on the script's search path
/// and prints half a block, then ends with a failure.
#[test]
fn the_key_script_ends_with_an_empty_key_file_where_the_key_maker_fails() {
    let workspace = Workspace::new();
    let stand_in = workspace.base.join("stand-in");
    std::fs::create_dir_all(&stand_in).expect("the stand-in folder");
    let maker = stand_in.join("openssl");
    std::fs::write(
        &maker,
        format!("#!/bin/sh\nprintf '%s\\n' '-----BEGIN {PLAIN_LABEL}-----' 'AAAA'\nexit 1\n"),
    )
    .expect("the stand-in writes");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&maker, std::fs::Permissions::from_mode(0o755))
            .expect("the stand-in runs");
    }
    let keys = workspace.base.join("failing-keys");
    std::fs::create_dir_all(&keys).expect("the key folder");
    std::fs::write(keys.join("kept.txt"), b"kept\n").expect("the other file writes");
    let before = snapshot(&keys);

    let path = format!(
        "{}:{}",
        stand_in.display(),
        std::env::var("PATH").expect("a search path")
    );
    let output = bounded(
        Command::new("bash")
            .arg(real_root().join("scripts/generate-development-keys.sh"))
            .arg("--tester")
            .arg(&keys)
            .env("PATH", path)
            .env("TMPDIR", &workspace.scratch)
            .env("TMP", &workspace.scratch)
            .env("TEMP", &workspace.scratch)
            .current_dir(&workspace.scratch),
    );
    assert!(
        !output.status.success(),
        "the script ended with success where the key maker failed"
    );
    let words = format!(
        "{} could not be written in the tester form",
        real_path(&keys).join("root.pem").display()
    );
    assert!(stderr(&output).contains(&words), "{}", stderr(&output));

    // The key file is empty, the other key files are not made, and the rest of the folder is as it
    // was: the half block that the key maker printed is in no file.
    let mut expected = before;
    expected.insert(
        "root.pem".to_owned(),
        Entry::File(if cfg!(unix) { 0o600 } else { 0 }, Vec::new()),
    );
    assert_eq!(expected, snapshot(&keys));
}

/// The signing library reads a plain key file and no file under the tester label. The claim that no
/// other tool, and no checkout from before this label, reads a tester key rests on this.
#[tokio::test]
async fn the_signing_library_reads_no_key_under_the_tester_label() {
    use tough::key_source::{KeySource as _, LocalKeySource};

    let workspace = Workspace::new();
    let plain = workspace.keys("library-plain-keys");
    let (tester, _) = workspace.tester_keys("library-tester-keys");
    for role in ["root", "targets", "snapshot", "timestamp"] {
        let source = LocalKeySource {
            path: plain.join(format!("{role}.pem")),
        };
        assert!(
            source.as_sign().await.is_ok(),
            "the library does not read the plain {role} key"
        );
        let source = LocalKeySource {
            path: tester.join(format!("{role}.pem")),
        };
        assert!(
            source.as_sign().await.is_err(),
            "the library reads the tester {role} key"
        );
    }
}

/// A root other than the intended one signs nothing, whichever root it is.
#[test]
fn a_root_other_than_the_intended_one_signs_nothing() {
    let workspace = Workspace::new();
    let tester = workspace.tester();
    let other = workspace.signer("other-keys");
    let selected = [CODEX, CLAUDE_CODE];

    // The intended root is another root's.
    let wrong = Signer {
        keys: tester.keys.clone(),
        intended: other.intended.clone(),
        identifiers: Vec::new(),
    };
    let refused = workspace.generation("wrong-keys");
    let output = workspace.tester_build(&wrong, &refused, &selected, future());
    assert!(
        !output.status.success(),
        "a tester root signed under another root's name"
    );
    assert!(
        stderr(&output)
            .contains("is not the intended root: its key identifiers are not the intended root's"),
        "{}",
        stderr(&output)
    );

    // The intended root has the same keys under another version.
    let mut document = json(&tester.intended);
    document["signed"]["version"] = serde_json::json!(2);
    let versioned = workspace.base.join("version-two-root.json");
    std::fs::write(&versioned, document.to_string()).expect("the root writes");
    let wrong = Signer {
        keys: tester.keys.clone(),
        intended: versioned,
        identifiers: Vec::new(),
    };
    let refused = workspace.generation("wrong-version");
    let output = workspace.tester_build(&wrong, &refused, &selected, future());
    assert!(
        !output.status.success(),
        "a root was signed under another version's name"
    );
    assert!(
        stderr(&output).contains("its version is 1 and the intended root's is 2"),
        "{}",
        stderr(&output)
    );

    // A tester root names its intended root.
    let refused = workspace.generation("none-named");
    let output = workspace.build(
        &tester,
        &refused,
        &[
            "--expires-at",
            future(),
            "--package",
            CODEX,
            "--package",
            CLAUDE_CODE,
        ],
    );
    assert!(
        !output.status.success(),
        "a tester root signed with no intended root"
    );
    assert!(
        stderr(&output).contains("--intended-root"),
        "{}",
        stderr(&output)
    );

    // Another root is held to the root that is intended too, when one is named.
    let refused = workspace.generation("other-root");
    let output = workspace.build(
        &other,
        &refused,
        &[
            "--package",
            CODEX,
            "--intended-root",
            text(&tester.intended),
        ],
    );
    assert!(
        !output.status.success(),
        "a root signed under the tester root's name"
    );
    assert!(
        stderr(&output)
            .contains("is not the intended root: its key identifiers are not the intended root's"),
        "{}",
        stderr(&output)
    );

    assert!(
        snapshot(&workspace.generations()).is_empty(),
        "a refused generation left something behind"
    );

    // The root that is intended signs.
    let signed = workspace.generation("intended");
    let output = workspace.tester_build(&tester, &signed, &selected, future());
    assert!(output.status.success(), "{}", stderr(&output));
}

/// One date stands in the root and in every role it names, and a tester root has no default
/// length.
#[test]
fn the_one_date_stands_in_the_root_and_in_every_role() {
    let workspace = Workspace::new();
    let tester = workspace.tester();
    let selected = [CODEX, CLAUDE_CODE];
    let root_file = tester.keys.join("root.json");
    let before = snapshot(&tester.keys);

    // A tester root names its date, and the date has not passed.
    for (extra, words, what) in [
        (
            vec![],
            "a tester root has no default length",
            "with a default length",
        ),
        (
            vec!["--expires-in-days", "30"],
            "a tester root has no default length",
            "with a count of days",
        ),
        (
            vec!["--expires-at", PAST],
            "is in the past",
            "with a date in the past",
        ),
    ] {
        let output = workspace.write_root(&tester.keys, &extra);
        assert!(!output.status.success(), "a tester root was written {what}");
        assert!(
            stderr(&output).contains(words),
            "{what}: {}",
            stderr(&output)
        );
    }
    assert_eq!(
        before,
        snapshot(&tester.keys),
        "a refused root wrote into the signing folder"
    );

    let output = workspace.write_root(&tester.keys, &["--expires-at", later()]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains(later()), "{}", stdout(&output));
    let date: Timestamp = later().parse().expect("a time");
    assert_eq!(expiry(&root_file), date);

    // The copy that was made for the first date is not this root: its date is another, and the
    // generation is refused although the keys and the version are the same.
    let refused = workspace.generation("refused");
    let output = workspace.tester_build(&tester, &refused, &selected, later());
    assert!(
        !output.status.success(),
        "a generation was signed with a stale copy of the root"
    );
    assert!(
        stderr(&output).contains("is not the intended root: it expires"),
        "{}",
        stderr(&output)
    );
    // A copy that differs in nothing the identifiers or the date show is another root too.
    let mut document = json(&root_file);
    document["signatures"][0]["sig"] = serde_json::json!("00");
    let tampered = workspace.base.join("tampered-root.json");
    std::fs::write(&tampered, document.to_string()).expect("the root writes");
    let wrong = Signer {
        keys: tester.keys.clone(),
        intended: tampered,
        identifiers: Vec::new(),
    };
    let output = workspace.tester_build(&wrong, &refused, &selected, later());
    assert!(
        !output.status.success(),
        "a generation was signed under a root that differs in its signatures"
    );
    assert!(
        stderr(&output).contains("its bytes are not the intended root's"),
        "{}",
        stderr(&output)
    );

    // A copy of this root names its date, and a generation names the root's date, and not another,
    // and not one that has passed.
    std::fs::copy(&root_file, &tester.intended).expect("the root copies");
    let output = workspace.build(
        &tester,
        &refused,
        &[
            "--intended-root",
            text(&tester.intended),
            "--package",
            CODEX,
        ],
    );
    assert!(
        !output.status.success(),
        "a tester generation was signed with a default length"
    );
    assert!(
        stderr(&output).contains("a tester root has no default length"),
        "{}",
        stderr(&output)
    );
    for (wrong, words) in [
        (future(), "a tester root has one date"),
        (PAST, "is in the past"),
    ] {
        let output = workspace.tester_build(&tester, &refused, &selected, wrong);
        assert!(
            !output.status.success(),
            "a tester generation was signed for {wrong}, and the root expires {}",
            later()
        );
        assert!(
            stderr(&output).contains(words),
            "{wrong}: {}",
            stderr(&output)
        );
    }
    assert!(
        snapshot(&workspace.generations()).is_empty(),
        "a refused generation left something behind"
    );

    let out = workspace.generation("signed");
    let output = workspace.tester_build(&tester, &out, &selected, later());
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains(later()), "{}", stdout(&output));
    for role in ["root", "targets", "snapshot", "timestamp"] {
        assert_eq!(
            expiry(&out.join("metadata").join(format!("{role}.json"))),
            date,
            "the {role} role expires on another date"
        );
    }
}

/// A selection holds exactly the selected packages in the index and the targets, and a package the
/// repository does not hold is refused before anything is written.
#[test]
fn a_selection_holds_exactly_the_selected_packages() {
    let workspace = Workspace::new();
    // A publisher that no package uses stands in the repository, so that a whole generation lists
    // it and a selection that does not narrow the publishers lists it too.
    std::fs::write(
        workspace.repository.join("publishers/northwind.json"),
        concat!(
            "{\n",
            "  \"record_version\": 1,\n",
            "  \"id\": \"northwind\",\n",
            "  \"display_name\": \"Northwind\",\n",
            "  \"homepage\": \"https://northwind.example\",\n",
            "  \"first_party\": false,\n",
            "  \"contact\": \"https://northwind.example/contact\"\n",
            "}\n"
        ),
    )
    .expect("the second publisher is written");
    let other = workspace.signer("other-keys");
    let repository = packages::load(&workspace.repository).expect("the repository loads");
    let every: BTreeSet<String> = repository
        .repository
        .packages
        .iter()
        .map(|loaded| loaded.package.manifest.plugin_id().to_string())
        .collect();
    assert!(every.contains(CODEX) && every.contains(CLAUDE_CODE) && every.contains(THIRD));

    // With no selection the generation holds every package, as it did before a selection existed.
    let whole = workspace.generation("whole");
    let output = workspace.build(&other, &whole, &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(packages_indexed(&whole), every);
    assert_eq!(packages_shipped(&whole), every);

    let selected = BTreeSet::from([CODEX.to_owned(), CLAUDE_CODE.to_owned()]);
    let two = workspace.generation("two");
    let output = workspace.build(
        &other,
        &two,
        &["--package", CODEX, "--package", CLAUDE_CODE],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(packages_indexed(&two), selected);
    assert_eq!(packages_shipped(&two), selected);
    let index = std::fs::read_to_string(two.join("targets/index.json")).expect("the index reads");
    for left_out in every.difference(&selected) {
        assert!(
            !index.contains(left_out.as_str()),
            "the index names {left_out}, which was not selected"
        );
    }
    let verified = workspace.run(&["verify", text(&two)]);
    assert!(verified.status.success(), "{}", stderr(&verified));

    // The whole generation lists both publishers of the repository, and the selection lists only
    // the publisher of its packages, not the one that none of them belongs to.
    let index_of = |generation: &Path| json(&generation.join("targets/index.json"));
    let (whole_index, two_index) = (index_of(&whole), index_of(&two));
    let publishers_of = |index: &serde_json::Value| -> BTreeSet<String> {
        index["publishers"]
            .as_array()
            .expect("a publisher list")
            .iter()
            .map(|publisher| {
                publisher["id"]
                    .as_str()
                    .expect("a publisher identifier")
                    .to_owned()
            })
            .collect()
    };
    assert_eq!(
        publishers_of(&whole_index),
        BTreeSet::from(["kalareach".to_owned(), "northwind".to_owned()]),
        "the whole generation does not list the publishers of the repository"
    );
    assert_eq!(
        publishers_of(&two_index),
        BTreeSet::from(["kalareach".to_owned()]),
        "the selection lists a publisher that none of its packages belongs to"
    );

    // Each selected package carries the builds and the qualification results that the repository's
    // build list names for its release, in the selection and in the whole generation.
    let entry_of = |index: &serde_json::Value, package: &str| {
        index["entries"]
            .as_array()
            .expect("an entry list")
            .iter()
            .find(|entry| entry["plugin_id"] == package)
            .expect("the package is in the index")
            .clone()
    };
    for package in [CODEX, CLAUDE_CODE] {
        let release = repository
            .repository
            .packages
            .iter()
            .find(|loaded| loaded.package.manifest.plugin_id().as_str() == package)
            .expect("the repository holds the package")
            .package
            .manifest
            .version
            .to_string();
        let builds =
            serde_json::to_value(repository.repository.builds.for_release(package, &release))
                .expect("the builds are written");
        let results =
            serde_json::to_value(repository.repository.builds.results_for(package, &release))
                .expect("the results are written");
        if package == CODEX {
            assert!(
                !builds.as_array().expect("a build list").is_empty(),
                "the build list names no build of {CODEX}"
            );
            assert!(
                !results.as_array().expect("a result list").is_empty(),
                "the build list carries no qualification result of {CODEX}"
            );
        }
        for (name, index) in [("whole", &whole_index), ("selected", &two_index)] {
            let entry = entry_of(index, package);
            // An entry that names no build leaves `builds` out, which reads as an empty list; its
            // qualification results are always written.
            let named = match &entry["builds"] {
                serde_json::Value::Null => serde_json::json!([]),
                value => value.clone(),
            };
            assert_eq!(
                named, builds,
                "the {name} generation names other builds of {package}"
            );
            assert_eq!(
                entry["qualification"], results,
                "the {name} generation carries other qualification results of {package}"
            );
        }
    }

    // A name is a package exactly: another spelling and an unknown name refuse, and nothing is
    // written.
    let signed = snapshot(&workspace.generations());
    for name in [
        "kalareach/no-such-package",
        "kalareach/Codex",
        "Kalareach/codex",
        "kalareach/codex/",
        " kalareach/codex",
        "codex",
    ] {
        let refused = workspace.generation("refused");
        let output = workspace.build(&other, &refused, &["--package", CODEX, "--package", name]);
        assert!(
            !output.status.success(),
            "{name:?} was taken for a package of the repository"
        );
        assert!(
            stderr(&output).contains(&format!("{name} is not a package of this repository")),
            "{name:?}: {}",
            stderr(&output)
        );
    }
    assert_eq!(
        signed,
        snapshot(&workspace.generations()),
        "a refused generation left something behind"
    );

    // A name given twice keeps one package.
    let once = workspace.generation("once");
    let output = workspace.build(&other, &once, &["--package", CODEX, "--package", CODEX]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(packages_indexed(&once), BTreeSet::from([CODEX.to_owned()]));
    assert_eq!(packages_shipped(&once), BTreeSet::from([CODEX.to_owned()]));
    assert_eq!(
        index_of(&once)["entries"]
            .as_array()
            .expect("an entry list")
            .len(),
        1,
        "a name given twice made two entries"
    );
}

/// The list is read whole or refused. Each bad form is refused with the file and its place, never
/// with a piece of what it read, so that a list read in part never reads as a list of fewer roots;
/// a list with CRLF line ends and a repeated identifier keeps every member; an empty list and a
/// list of comments name no root; a list that is not there is refused.
#[test]
fn a_list_that_cannot_be_read_whole_is_refused_with_its_place() {
    let workspace = Workspace::new();
    let signer = workspace.tester();
    let keys_before = snapshot(&signer.keys);
    let good = signer.identifiers[0].clone();
    let short = "a".repeat(63);
    let long = "a".repeat(65);
    let upper = "A".repeat(64);

    let table: Vec<(&str, Vec<u8>, &str)> = vec![
        (
            "another length, shorter",
            format!("# one\n{short}\n").into_bytes(),
            "line 2: not blank, not a comment and not exactly one key identifier",
        ),
        (
            "another length, longer",
            format!("{long}\n").into_bytes(),
            "line 1: not blank, not a comment and not exactly one key identifier",
        ),
        (
            "upper case",
            format!("{good}\n{upper}\n").into_bytes(),
            "line 2: not blank, not a comment and not exactly one key identifier",
        ),
        (
            "a trailing word",
            format!("{good} extra\n").into_bytes(),
            "line 1: not blank, not a comment and not exactly one key identifier",
        ),
        (
            "a comment after an identifier",
            format!("{good} # note\n").into_bytes(),
            "line 1: not blank, not a comment and not exactly one key identifier",
        ),
        (
            "white space before an identifier",
            format!("\n {good}\n").into_bytes(),
            "line 2: not blank, not a comment and not exactly one key identifier",
        ),
        (
            "a lone carriage return",
            format!("# a\r{good}\r").into_bytes(),
            "line 1 column 4: a carriage return with no line feed after it",
        ),
        (
            "a byte order mark",
            [&[0xef, 0xbb, 0xbf][..], good.as_bytes(), b"\n"].concat(),
            "line 1 column 1: a byte order mark",
        ),
        (
            "a byte that is not ASCII",
            "# caf\u{e9}\n".as_bytes().to_vec(),
            "line 1 column 6: a byte that is not ASCII",
        ),
        (
            "a control character",
            format!("{good}\n\u{b}\n").into_bytes(),
            "line 2 column 1: a control character",
        ),
    ];
    for (form, bytes, words) in table {
        workspace.plant_bytes(&bytes);
        let output = workspace.run(&["key-identifiers", "--root", text(&signer.intended)]);
        assert!(
            !output.status.success(),
            "a list with {form} was read: {}",
            stdout(&output)
        );
        let message = stderr(&output);
        assert!(
            message.contains("tester-roots.txt line") && message.contains(words),
            "{form}: {message}"
        );
        assert!(
            !message.contains(&good) && !message.contains(&short) && !message.contains(&upper),
            "{form}: the refusal holds a piece of the list: {message}"
        );
        let output = workspace.write_root(&signer.keys, &["--expires-at", future()]);
        assert!(
            !output.status.success(),
            "a root was written under a list with {form}"
        );
        let message = stderr(&output);
        assert!(
            message.contains("tester-roots.txt line") && message.contains(words),
            "{form}: {message}"
        );
        assert_eq!(
            keys_before,
            snapshot(&signer.keys),
            "{form}: a refused root wrote into the signing folder"
        );
    }

    // CRLF line ends, blank lines, a comment and a repeated identifier keep every member.
    let [a, b, c, d] = &signer.identifiers[..] else {
        panic!("a root names four keys");
    };
    workspace
        .plant_bytes(format!("# note\r\n{a}\r\n\r\n{b}\r\n{a}\r\n\t\r\n{c}\r\n{d}\r\n").as_bytes());
    let output = workspace.run(&["key-identifiers", "--signing-dir", text(&signer.keys)]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("kind: a tester root"),
        "{}",
        stdout(&output)
    );

    // An empty list and a list of comments name no root, and a missing list is refused.
    for list in [&b""[..], &b"# nothing here\n\n"[..]] {
        workspace.plant_bytes(list);
        let output = workspace.run(&["key-identifiers", "--signing-dir", text(&signer.keys)]);
        assert!(output.status.success(), "{}", stderr(&output));
        assert!(
            stdout(&output)
                .contains("kind: tester keys that the list does not name: they sign nothing"),
            "{}",
            stdout(&output)
        );
        let output = workspace.write_root(&signer.keys, &["--expires-at", future()]);
        assert!(
            !output.status.success(),
            "a root was written over tester keys that a list with no identifier does not name"
        );
    }
    std::fs::remove_file(workspace.repository.join("tester-roots.txt")).expect("the list goes");
    let output = workspace.run(&["key-identifiers", "--signing-dir", text(&signer.keys)]);
    assert!(
        !output.status.success(),
        "a repository with no list named a root: {}",
        stdout(&output)
    );
    assert!(
        stderr(&output).contains("tester-roots.txt"),
        "{}",
        stderr(&output)
    );
}

/// Tester keys that the list does not name sign nothing, as a checkout whose list lacks them sees
/// them: they never read as ordinary keys. The three commands that sign refuse before they write,
/// where the list names none of the keys and where it names some.
#[test]
fn tester_keys_that_the_list_does_not_name_sign_nothing() {
    let workspace = Workspace::new();
    let tester = workspace.tester();
    let roots = workspace.roots_folder("tester-roots", &tester.intended);
    let (next, _) = workspace.tester_keys("tester-next-keys");
    let state = || (snapshot(&tester.keys), snapshot(&next), snapshot(&roots));
    let before = state();

    for (listed, count) in [(&[][..], 0), (&tester.identifiers[..2], 2)] {
        workspace.plant(listed);
        let words = format!(
            "these keys are of the tester form, and the list names {count} of the 4 key \
             identifiers of these keys: tester keys sign only where this checkout's list names \
             all of their key identifiers, and never as an ordinary root"
        );
        let output = workspace.write_root(&tester.keys, &["--expires-at", future()]);
        assert!(
            !output.status.success(),
            "a root was written over tester keys that the list does not name"
        );
        assert!(stderr(&output).contains(&words), "{}", stderr(&output));
        let refused = workspace.generation("refused");
        let output = workspace.tester_build(&tester, &refused, &[CODEX, CLAUDE_CODE], future());
        assert!(
            !output.status.success(),
            "a generation was signed under tester keys that the list does not name"
        );
        assert!(stderr(&output).contains(&words), "{}", stderr(&output));
        let output = workspace.run(&[
            "build",
            "--signing-dir",
            text(&tester.keys),
            "--package",
            CODEX,
            "--package",
            CLAUDE_CODE,
            "--out",
            text(&refused),
        ]);
        assert!(
            !output.status.success(),
            "a generation was signed as an ordinary root over tester keys"
        );
        assert!(stderr(&output).contains(&words), "{}", stderr(&output));
        let output = workspace.rotate(&tester.keys, &next, &roots, &["--expires-at", later()]);
        assert!(
            !output.status.success(),
            "tester keys that the list does not name were rotated"
        );
        assert!(
            stderr(&output).contains("these keys are of the tester form"),
            "{}",
            stderr(&output)
        );
        assert_eq!(before, state(), "a refused command wrote");
        assert!(
            snapshot(&workspace.generations()).is_empty(),
            "a refused generation left something behind"
        );
    }

    // The command that signs nothing still names them, so that their identifiers can be listed.
    workspace.plant(&[]);
    let output = workspace.run(&["key-identifiers", "--signing-dir", text(&tester.keys)]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output)
            .contains("kind: tester keys that the list does not name: they sign nothing"),
        "{}",
        stdout(&output)
    );
    workspace.plant(&tester.identifiers[..2]);
    let output = workspace.run(&["key-identifiers", "--signing-dir", text(&tester.keys)]);
    assert!(
        !output.status.success(),
        "tester keys that the list names in part were named as a kind"
    );

    // Where the list names them all, the same commands sign.
    workspace.plant(&tester.identifiers);
    let signed = workspace.generation("signed");
    let output = workspace.tester_build(&tester, &signed, &[CODEX, CLAUDE_CODE], future());
    assert!(output.status.success(), "{}", stderr(&output));
}

/// A command told to require a tester root refuses where the keys make an ordinary root, before it
/// writes or signs; without the argument an ordinary root is written as it was.
#[test]
fn the_argument_that_requires_a_tester_root_refuses_ordinary_keys() {
    let workspace = Workspace::new();
    let refused = workspace.generation("refused");

    // Keys that no list names make an ordinary root, and the argument refuses before it writes.
    let fresh = workspace.keys("fresh-keys");
    let before = snapshot(&fresh);
    let output = workspace.write_root(&fresh, &["--expires-at", future(), "--require-tester-root"]);
    assert!(
        !output.status.success(),
        "a root was written over keys that make an ordinary root"
    );
    assert!(
        stderr(&output).contains("--require-tester-root: these keys make an ordinary root"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        before,
        snapshot(&fresh),
        "a refused root wrote into the signing folder"
    );
    let other = workspace.signer("other-keys");
    let output = workspace.build(
        &other,
        &refused,
        &["--package", CODEX, "--require-tester-root"],
    );
    assert!(
        !output.status.success(),
        "a generation was signed under an ordinary root that was required to be a tester root"
    );
    assert!(
        stderr(&output).contains("--require-tester-root: these keys make an ordinary root"),
        "{}",
        stderr(&output)
    );
    assert!(
        snapshot(&workspace.generations()).is_empty(),
        "a refused generation left something behind"
    );

    // An ordinary rotation is refused by its words, and the roots folder stays as it was.
    let roots = workspace.roots_folder("ordinary-roots", &other.intended);
    let next = workspace.keys("ordinary-next-keys");
    let (before_roots, before_keys) = (snapshot(&roots), snapshot(&next));
    let output = workspace.rotate(
        &other.keys,
        &next,
        &roots,
        &["--expires-at", later(), "--require-tester-root"],
    );
    assert!(
        !output.status.success(),
        "an ordinary rotation was made where a tester root was required"
    );
    assert!(
        stderr(&output).contains("--require-tester-root: these keys make an ordinary root"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        (before_roots, before_keys),
        (snapshot(&roots), snapshot(&next)),
        "a refused rotation wrote"
    );

    // The development keys make an ordinary root too: the argument refuses before the root that
    // anybody can derive is signed, for a generation and for a rotation.
    let development = workspace.base.join("required-development-root");
    let output = workspace.run(&["development-root", "--out", text(&development)]);
    assert!(output.status.success(), "{}", stderr(&output));
    let before = snapshot(&development);
    for (what, arguments) in [
        (
            "build --development",
            vec![
                "build",
                "--development",
                "--package",
                CODEX,
                "--out",
                text(&refused),
                "--require-tester-root",
            ],
        ),
        (
            "rotate-root --development",
            vec![
                "rotate-root",
                "--development",
                "--epoch",
                "0",
                "--roots-dir",
                text(&development),
                "--require-tester-root",
            ],
        ),
    ] {
        let output = workspace.run(&arguments);
        assert!(
            !output.status.success(),
            "{what} was signed where a tester root was required"
        );
        assert!(
            stderr(&output).contains("--require-tester-root: these keys make an ordinary root"),
            "{what}: {}",
            stderr(&output)
        );
    }
    assert_eq!(
        before,
        snapshot(&development),
        "a refused rotation wrote into the development roots"
    );
    assert!(!refused.exists(), "a refused build wrote a generation");

    // Without the argument an ordinary root is written as before.
    let output = workspace.write_root(&fresh, &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("kind: an ordinary root"),
        "{}",
        stdout(&output)
    );
    assert!(
        fresh.join("root.json").is_file(),
        "no ordinary root was written"
    );
}

/// A list is read only from a regular file: a link, a folder or a named pipe at the repository's
/// path refuses every command that reads it, and nothing is written.
#[cfg(unix)]
#[test]
fn a_list_at_a_link_is_refused() {
    let workspace = Workspace::new();
    let signer = workspace.signer("link-keys");
    let outside = workspace.base.join("outside-list.txt");
    std::fs::write(
        &outside,
        "# a list outside the repository that names nothing\n",
    )
    .expect("the outside list writes");

    // The repository's list is a link to a file outside it.
    let list = workspace.repository.join("tester-roots.txt");
    std::fs::remove_file(&list).expect("the list goes");
    std::os::unix::fs::symlink(&outside, &list).expect("the link is made");
    let before = snapshot(&signer.keys);
    // Every command that reads the list refuses what stands at its path, in these words.
    let refuses = |what: &str, words: &str| {
        for arguments in [
            vec!["key-identifiers", "--root", text(&signer.intended)],
            vec!["key-identifiers", "--signing-dir", text(&signer.keys)],
            vec![
                "root",
                "--signing-dir",
                text(&signer.keys),
                "--expires-at",
                future(),
            ],
        ] {
            let output = workspace.run(&arguments);
            assert!(
                !output.status.success(),
                "{arguments:?} read a list through {what}"
            );
            assert!(
                stderr(&output).contains(words),
                "{what}, {arguments:?}: {}",
                stderr(&output)
            );
        }
        assert_eq!(
            before,
            snapshot(&signer.keys),
            "a refused command wrote into the signing folder"
        );
    };
    refuses(
        "a link",
        "is a link: a list of tester key identifiers is read only from a regular file",
    );

    // A folder and a named pipe at the list's path are no regular file, and neither is opened.
    let words = "is not a regular file: a list of tester key identifiers is read only from a \
                 regular file";
    std::fs::remove_file(&list).expect("the link goes");
    std::fs::create_dir(&list).expect("a folder is made at the list's path");
    refuses("a folder", words);
    std::fs::remove_dir(&list).expect("the folder goes");
    let made = bounded(Command::new("mkfifo").arg(&list));
    assert!(made.status.success(), "{}", stderr(&made));
    refuses("a named pipe", words);
}

/// A rotation is classified as a build is: by the keys, the next keys, every root of its folders
/// and the list. Under a tester root it takes no unlisted next key and no default length, and it
/// writes into the roots folder alone.
#[test]
fn a_rotation_under_a_tester_root_is_held_to_the_limit() {
    let workspace = Workspace::new();
    let tester = workspace.tester();
    let roots = workspace.roots_folder("roots", &tester.keys.join("root.json"));
    // Tester keys with no root yet: only the classification of the next keys can see that the
    // list does not name them.
    let (unlisted, _) = workspace.tester_keys("unlisted-next-keys");
    let (next_keys, next_identifiers) = workspace.tester_keys("listed-next-keys");
    let next = Signer {
        keys: next_keys,
        intended: PathBuf::new(),
        identifiers: next_identifiers,
    };
    let arguments = ["--expires-at", later(), "--require-tester-root"];
    let state = || {
        (
            snapshot(&tester.keys),
            snapshot(&unlisted),
            snapshot(&next.keys),
            snapshot(&roots),
        )
    };

    // Next keys that no list names: the set is mixed, and nothing is written.
    let before = state();
    let output = workspace.rotate(&tester.keys, &unlisted, &roots, &arguments);
    assert!(
        !output.status.success(),
        "a tester root was rotated to keys that no list names"
    );
    assert!(
        stderr(&output).contains(
            "these keys are of the tester form, and the list names 4 of the 8 key identifiers"
        ),
        "{}",
        stderr(&output)
    );
    assert_eq!(before, state(), "a refused rotation wrote");

    // Next keys that a list names, and no date: a tester root has no default length.
    let all: Vec<String> = tester
        .identifiers
        .iter()
        .chain(&next.identifiers)
        .cloned()
        .collect();
    workspace.plant(&all);
    let before = state();
    let output = workspace.rotate(&tester.keys, &next.keys, &roots, &["--require-tester-root"]);
    assert!(
        !output.status.success(),
        "a tester root was rotated with a default length"
    );
    assert!(
        stderr(&output).contains("a tester root has no default length"),
        "{}",
        stderr(&output)
    );
    assert_eq!(before, state(), "a refused rotation wrote");

    // With its date, the rotation is made.
    let output = workspace.rotate(&tester.keys, &next.keys, &roots, &arguments);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("kind: a tester root"),
        "{}",
        stdout(&output)
    );
    let date: Timestamp = later().parse().expect("a time");
    assert_eq!(expiry(&roots.join("2.root.json")), date);
    assert_eq!(
        std::fs::read(roots.join("2.root.json")).expect("the root reads"),
        std::fs::read(roots.join("root.json")).expect("the root reads"),
    );
    // The rotation writes the two roots into the roots folder and nothing into the signing folders.
    assert_eq!(
        before.0,
        snapshot(&tester.keys),
        "a rotation wrote into the current signing folder"
    );
    assert_eq!(
        before.2,
        snapshot(&next.keys),
        "a rotation wrote into the next signing folder"
    );
}

/// A chain that a tester root rotated to keys that no list names reads as a mixed set, so `build`
/// refuses it: the keys of the first root are listed and the keys of the second are not.
#[test]
fn a_chain_rotated_to_unlisted_keys_reads_as_mixed_and_build_refuses() {
    let workspace = Workspace::new();
    let (first_keys, first_identifiers) = workspace.tester_keys("chain-first-keys");
    let (second, second_identifiers) = workspace.tester_keys("chain-second-keys");
    // The list names both sets while the chain is made, so the rotation is a tester root's.
    workspace.plant(&[&first_identifiers[..], &second_identifiers[..]].concat());
    let first = workspace.tester_root(first_keys, "chain-first-keys");
    let roots = workspace.roots_folder("chain-roots", &first.keys.join("root.json"));
    let output = workspace.rotate(
        &first.keys,
        &second,
        &roots,
        &["--expires-at", later(), "--require-tester-root"],
    );
    assert!(output.status.success(), "{}", stderr(&output));

    // A signing folder made by hand: the second keys and the whole chain.
    let hand = workspace.base.join("chain-hand");
    std::fs::create_dir_all(&hand).expect("the folder");
    for role in ["root", "targets", "snapshot", "timestamp"] {
        let name = format!("{role}.pem");
        std::fs::copy(second.join(&name), hand.join(&name)).expect("the key copies");
    }
    for name in ["1.root.json", "2.root.json", "root.json"] {
        std::fs::copy(roots.join(name), hand.join(name)).expect("the root copies");
    }
    let intended = workspace.base.join("chain-intended-root.json");
    std::fs::copy(roots.join("root.json"), &intended).expect("the root copies");

    // The list is cut back to the first keys: a tester root that went on to keys no list names.
    workspace.plant(&first.identifiers);
    let signer = Signer {
        keys: hand,
        intended,
        identifiers: Vec::new(),
    };
    let out = workspace.generation("chain");
    let output = workspace.tester_build(&signer, &out, &[CODEX, CLAUDE_CODE], later());
    assert!(
        !output.status.success(),
        "a generation was signed over a chain that rotated to keys no list names"
    );
    assert!(
        stderr(&output).contains(
            "these keys are of the tester form, and the list names 4 of the 8 key identifiers"
        ),
        "{}",
        stderr(&output)
    );
    assert!(
        snapshot(&workspace.generations()).is_empty(),
        "a refused generation left something behind"
    );
}

/// A root file or a key file that does not read is refused with its path and its place, never with
/// a piece of what it held: a marker planted in a member of a root, or in a key file, is nowhere in
/// the output.
#[test]
fn a_file_that_does_not_read_is_named_by_its_place_and_never_quoted() {
    const MARKER: &str = "MARKER-0d5c7e-NOT-A-KEY";
    let workspace = Workspace::new();
    let signer = workspace.signer("quoted-keys");

    let mut documents: Vec<(&str, String)> = Vec::new();
    for member in ["keys", "version", "expires", "roles"] {
        let mut document = json(&signer.intended);
        document["signed"][member] = serde_json::json!(MARKER);
        documents.push((member, document.to_string()));
    }
    documents.push(("syntax", format!("{{\"signed\": {MARKER}}}")));

    for (member, text_of_root) in documents {
        let broken = workspace.base.join(format!("broken-{member}-root.json"));
        std::fs::write(&broken, text_of_root).expect("the root writes");
        let named = broken.display().to_string();
        let refused = workspace.generation("refused");
        for (what, output) in [
            (
                "key-identifiers --root",
                workspace.run(&["key-identifiers", "--root", text(&broken)]),
            ),
            (
                "build --intended-root",
                workspace.build(
                    &signer,
                    &refused,
                    &["--package", CODEX, "--intended-root", text(&broken)],
                ),
            ),
        ] {
            assert!(
                !output.status.success(),
                "{what} read a root with {member} spoilt"
            );
            let printed = format!("{}{}", stdout(&output), stderr(&output));
            assert!(
                stderr(&output).contains(&format!(
                    "{named} is not a root document: it does not read at line"
                )),
                "{what}, {member}: {printed}"
            );
            assert!(
                stderr(&output).contains(" column "),
                "{what}, {member}: {printed}"
            );
            assert!(
                !printed.contains("MARKER") && !printed.contains(&MARKER[..8]),
                "{what}, {member}: the output holds a piece of the root: {printed}"
            );
        }
    }
    assert!(
        snapshot(&workspace.generations()).is_empty(),
        "a refused generation left something behind"
    );

    // A key file with the marker in it is named by its place and not read out.
    let bad = workspace.keys("bad-key");
    std::fs::write(bad.join("timestamp.pem"), format!("{MARKER}\n")).expect("the key writes");
    let output = workspace.run(&["key-identifiers", "--signing-dir", text(&bad)]);
    assert!(
        !output.status.success(),
        "a key file that is not a key was read"
    );
    let printed = format!("{}{}", stdout(&output), stderr(&output));
    assert!(
        stderr(&output).contains("timestamp.pem cannot be read as a signing key"),
        "{printed}"
    );
    assert!(
        !printed.contains("MARKER") && !printed.contains(&MARKER[..8]),
        "the output holds a piece of the key file: {printed}"
    );
}

/// An error about a root or a key names the real path of its file, and for a numbered root the
/// version, and a rotation names a bad key by its path.
#[test]
fn an_error_names_the_real_path_of_a_root_and_of_a_key() {
    const MARKER: &str = "MARKER-3b91f2-NOT-A-KEY";
    let workspace = Workspace::new();
    let signer = workspace.signer("named-keys");

    // A folder that holds a good version 1 and a version 2 that does not read.
    let hand = workspace.base.join("named-hand");
    std::fs::create_dir_all(&hand).expect("the folder");
    for role in ["root", "targets", "snapshot", "timestamp"] {
        let name = format!("{role}.pem");
        std::fs::copy(signer.keys.join(&name), hand.join(&name)).expect("the key copies");
    }
    std::fs::copy(&signer.intended, hand.join("1.root.json")).expect("the root copies");
    for name in ["2.root.json", "root.json"] {
        std::fs::write(hand.join(name), format!("{{\"signed\": {MARKER}}}")).expect("a root");
    }
    let mixed = Signer {
        keys: hand.clone(),
        intended: signer.intended.clone(),
        identifiers: Vec::new(),
    };
    let out = workspace.generation("named");
    let output = workspace.build(&mixed, &out, &["--package", CODEX]);
    assert!(
        !output.status.success(),
        "a root that does not read was read"
    );
    let named = real_path(&hand).join("2.root.json");
    assert!(
        stderr(&output).contains(&format!(
            "{} is not a root document: it does not read at line",
            named.display()
        )) && !stderr(&output).contains("MARKER"),
        "{}",
        stderr(&output)
    );

    // A rotation names a next key that does not read by the path of its file.
    let next = workspace.keys("named-next-keys");
    std::fs::write(next.join("timestamp.pem"), format!("{MARKER}\n")).expect("the key writes");
    let roots = workspace.roots_folder("named-roots", &signer.intended);
    let output = workspace.rotate(&signer.keys, &next, &roots, &["--expires-at", later()]);
    assert!(
        !output.status.success(),
        "a key that does not read was read"
    );
    assert!(
        stderr(&output).contains(&format!(
            "{} cannot be read as a signing key",
            real_path(&next).join("timestamp.pem").display()
        )) && !stderr(&output).contains("MARKER"),
        "{}",
        stderr(&output)
    );

    // A root of the roots folder that does not read is named by the real path of its file, not by
    // the folder as it was typed.
    std::fs::write(
        roots.join("2.root.json"),
        format!("{{\"signed\": {MARKER}}}"),
    )
    .expect("a root");
    let typed = roots.join("..").join("named-roots");
    let output = workspace.rotate(
        &signer.keys,
        &signer.keys,
        &typed,
        &["--expires-at", later()],
    );
    assert!(
        !output.status.success(),
        "a root that does not read was read"
    );
    let named = real_path(&roots).join("2.root.json");
    assert!(
        stderr(&output).contains(&format!("{} is not a root document", named.display()))
            && !stderr(&output).contains("MARKER")
            && !stderr(&output).contains("named-roots/.."),
        "{}",
        stderr(&output)
    );
}

/// Naming the identifiers of a signing folder classifies as a build does: where the folder holds a
/// root, the key files and every root decide, and keys beside a root over other keys are a mixed
/// set that is refused in the same words; before a root exists the key files decide, which is what
/// the procedure's second step reads.
#[test]
fn naming_the_identifiers_of_a_folder_classifies_as_a_build_does() {
    let workspace = Workspace::new();

    // Before a root exists the key files decide: tester keys that no list names yet, then the
    // same keys once the list names them.
    let (fresh, identifiers) = workspace.tester_keys("fresh-keys");
    let output = workspace.run(&["key-identifiers", "--signing-dir", text(&fresh)]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output)
            .contains("kind: tester keys that the list does not name: they sign nothing")
            && !fresh.join("root.json").exists(),
        "{}",
        stdout(&output)
    );
    workspace.plant(&identifiers);
    let output = workspace.run(&["key-identifiers", "--signing-dir", text(&fresh)]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("kind: a tester root"),
        "{}",
        stdout(&output)
    );

    // Tester keys beside a root over other keys: refused by both commands, in the same words.
    let tester = workspace.tester();
    let other = workspace.signer("other-keys");
    let hand = workspace.base.join("beside-hand");
    std::fs::create_dir_all(&hand).expect("the folder");
    for role in ["root", "targets", "snapshot", "timestamp"] {
        let name = format!("{role}.pem");
        std::fs::copy(tester.keys.join(&name), hand.join(&name)).expect("the key copies");
    }
    std::fs::copy(other.keys.join("root.json"), hand.join("root.json")).expect("the root copies");
    let mixed = Signer {
        keys: hand,
        intended: other.intended.clone(),
        identifiers: Vec::new(),
    };
    let named = workspace.run(&["key-identifiers", "--signing-dir", text(&mixed.keys)]);
    let built = workspace.tester_build(
        &mixed,
        &workspace.generation("mixed"),
        &[CODEX, CLAUDE_CODE],
        future(),
    );
    for (what, output) in [("key-identifiers", named), ("build", built)] {
        assert!(
            !output.status.success(),
            "{what} took keys beside a root over other keys"
        );
        assert!(
            stderr(&output).contains(
                "these keys are of the tester form, and the list names 4 of the 8 key identifiers"
            ),
            "{what}: {}",
            stderr(&output)
        );
    }
}

/// Keys that anybody can derive never read as a tester root: a list that names the identifier of a
/// development key refuses every command that reads it, before anything is signed or written.
#[test]
fn a_list_that_names_a_development_key_refuses_every_command() {
    let workspace = Workspace::new();
    let development = workspace.base.join("development-root");
    let output = workspace.run(&["development-root", "--out", text(&development)]);
    assert!(output.status.success(), "{}", stderr(&output));
    let output = workspace.run(&[
        "key-identifiers",
        "--root",
        text(&development.join("1.root.json")),
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    let identifiers: BTreeSet<String> = stdout(&output)
        .lines()
        .filter_map(|line| line.split(' ').nth(1))
        .filter(|word| word.len() == 64)
        .map(str::to_owned)
        .collect();
    assert_eq!(identifiers.len(), 4, "{}", stdout(&output));
    let named: Vec<String> = identifiers.into_iter().take(1).collect();

    let signer = workspace.signer("derivable-keys");
    let fresh = workspace.keys("fresh-keys");
    workspace.plant(&named);
    let words = "names the identifier of a development key, which anybody can derive";
    let again = workspace.base.join("development-root-again");
    let out = workspace.generation("derivable");
    let before = (
        snapshot(&development),
        snapshot(&signer.keys),
        snapshot(&fresh),
    );
    for (what, arguments) in [
        (
            "development-root",
            vec!["development-root", "--out", text(&again)],
        ),
        (
            "root",
            vec![
                "root",
                "--signing-dir",
                text(&fresh),
                "--expires-at",
                future(),
            ],
        ),
        (
            "build",
            vec![
                "build",
                "--signing-dir",
                text(&signer.keys),
                "--package",
                CODEX,
                "--out",
                text(&out),
            ],
        ),
        (
            "build --development",
            vec![
                "build",
                "--development",
                "--package",
                CODEX,
                "--out",
                text(&out),
            ],
        ),
        (
            "rotate-root --development",
            vec![
                "rotate-root",
                "--development",
                "--epoch",
                "0",
                "--roots-dir",
                text(&development),
            ],
        ),
        (
            "key-identifiers",
            vec![
                "key-identifiers",
                "--root",
                text(&development.join("1.root.json")),
            ],
        ),
    ] {
        let output = workspace.run(&arguments);
        assert!(
            !output.status.success(),
            "{what} read a list that names a development key"
        );
        assert!(
            stderr(&output).contains(words),
            "{what}: {}",
            stderr(&output)
        );
    }
    assert!(
        !again.exists() && !out.exists(),
        "a refused command wrote a generation or a root"
    );
    assert_eq!(
        before,
        (
            snapshot(&development),
            snapshot(&signer.keys),
            snapshot(&fresh)
        ),
        "a refused command wrote into a folder"
    );
}

/// The development keys are those of the 64 epochs 0 to 63: a list that names the key of the last
/// epoch refuses a command, and no key of epoch 64 is derived, so a command that takes an epoch
/// refuses it and says which epochs there are.
#[tokio::test]
async fn the_development_keys_are_those_of_the_64_epochs() {
    let workspace = Workspace::new();
    let last = development::key_sources(63).expect("epoch 63 is a development epoch");
    let identifier = tester::identifier_of_source(last[0].as_ref(), "a development key")
        .await
        .expect("a development key has an identifier");
    workspace.plant(&[identifier]);
    let out = workspace.generation("last-epoch");
    let output = workspace.run(&[
        "build",
        "--development",
        "--package",
        CODEX,
        "--out",
        text(&out),
    ]);
    assert!(
        !output.status.success(),
        "a list that names the key of epoch 63 was read"
    );
    assert!(
        stderr(&output).contains("names the identifier of a development key"),
        "{}",
        stderr(&output)
    );
    assert!(!out.exists(), "a refused build wrote a generation");

    // No key of epoch 64 is derived, and each command that takes an epoch says which there are.
    workspace.plant(&[]);
    let error = development::key_sources(64).expect_err("epoch 64 is refused");
    assert!(
        error.to_string().contains("the 64 epochs 0 to 63"),
        "{error}"
    );
    let roots = workspace.base.join("epoch-roots");
    let output = workspace.run(&["development-root", "--out", text(&roots)]);
    assert!(output.status.success(), "{}", stderr(&output));
    let words =
        "is not a development epoch: the development keys are those of the 64 epochs 0 to 63";
    for (what, arguments) in [
        (
            "rotate-root --epoch 64",
            vec![
                "rotate-root",
                "--development",
                "--epoch",
                "64",
                "--roots-dir",
                text(&roots),
            ],
        ),
        (
            "rotate-root --epoch 63",
            vec![
                "rotate-root",
                "--development",
                "--epoch",
                "63",
                "--roots-dir",
                text(&roots),
            ],
        ),
        (
            "build --epoch 64",
            vec![
                "build",
                "--development",
                "--epoch",
                "64",
                "--roots-dir",
                text(&roots),
                "--package",
                CODEX,
                "--out",
                text(&out),
            ],
        ),
        (
            "build --epoch 64 without a roots folder",
            vec![
                "build",
                "--development",
                "--epoch",
                "64",
                "--package",
                CODEX,
                "--out",
                text(&out),
            ],
        ),
    ] {
        let before = snapshot(&roots);
        let output = workspace.run(&arguments);
        assert!(
            !output.status.success(),
            "{what} took a development epoch that is not one"
        );
        assert!(
            stderr(&output).contains(words),
            "{what}: {}",
            stderr(&output)
        );
        assert_eq!(before, snapshot(&roots), "{what} wrote");
    }
    assert!(!out.exists(), "a refused build wrote a generation");

    // An epoch of the set other than 0 names keys of a rotated lineage, so it needs the roots
    // folder; it is never taken for epoch 0 without a word.
    let output = workspace.run(&[
        "build",
        "--development",
        "--epoch",
        "5",
        "--package",
        CODEX,
        "--out",
        text(&out),
    ]);
    assert!(
        !output.status.success(),
        "build --epoch 5 without a roots folder signed with another epoch"
    );
    assert!(
        stderr(&output).contains("--epoch 5 needs --roots-dir"),
        "{}",
        stderr(&output)
    );
    assert!(!out.exists(), "a refused build wrote a generation");
}

/// A date of a tester root, of a generation under one and of a rotation of one lies within 24
/// months, so a slip of the year is refused; another root takes a far date as before. A count of
/// days below one is refused for every root.
#[test]
fn a_tester_date_lies_within_24_months_and_a_count_of_days_is_one_or_more() {
    let workspace = Workspace::new();
    let tester = workspace.tester();
    let (next_keys, next_identifiers) = workspace.tester_keys("next-keys");
    let next = Signer {
        keys: next_keys,
        intended: PathBuf::new(),
        identifiers: next_identifiers,
    };
    let other = workspace.signer("other-keys");
    let roots = workspace.roots_folder("roots", &tester.keys.join("root.json"));
    let all: Vec<String> = tester
        .identifiers
        .iter()
        .chain(&next.identifiers)
        .cloned()
        .collect();
    workspace.plant(&all);
    let far_words = "is more than 24 months ahead";

    let before = (
        snapshot(&tester.keys),
        snapshot(&next.keys),
        snapshot(&roots),
    );
    let output = workspace.write_root(&tester.keys, &["--expires-at", far()]);
    assert!(
        !output.status.success(),
        "a tester root was written for a far date"
    );
    assert!(stderr(&output).contains(far_words), "{}", stderr(&output));
    let out = workspace.generation("far");
    let output = workspace.tester_build(&tester, &out, &[CODEX, CLAUDE_CODE], far());
    assert!(
        !output.status.success(),
        "a tester generation was signed for a far date"
    );
    assert!(stderr(&output).contains(far_words), "{}", stderr(&output));
    let output = workspace.rotate(&tester.keys, &next.keys, &roots, &["--expires-at", far()]);
    assert!(
        !output.status.success(),
        "a tester root was rotated to a far date"
    );
    assert!(stderr(&output).contains(far_words), "{}", stderr(&output));
    assert_eq!(
        before,
        (
            snapshot(&tester.keys),
            snapshot(&next.keys),
            snapshot(&roots)
        ),
        "a refused command wrote"
    );
    assert!(
        snapshot(&workspace.generations()).is_empty(),
        "a refused generation left something behind"
    );

    // Another root takes the date as it did.
    let output = workspace.write_root(&other.keys, &["--expires-at", far()]);
    assert!(output.status.success(), "{}", stderr(&output));

    // A count of days below one is no expiry, for any root.
    for days in ["--expires-in-days=0", "--expires-in-days=-3"] {
        let output = workspace.write_root(&other.keys, &[days]);
        assert!(!output.status.success(), "a root was written for {days}");
        assert!(
            stderr(&output).contains("a count of days is 1 or more"),
            "{days}: {}",
            stderr(&output)
        );
        let output = workspace.build(&other, &out, &["--package", CODEX, days]);
        assert!(
            !output.status.success(),
            "a generation was signed for {days}"
        );
        assert!(
            stderr(&output).contains("a count of days is 1 or more"),
            "{days}: {}",
            stderr(&output)
        );
    }
    assert!(
        snapshot(&workspace.generations()).is_empty(),
        "a refused generation left something behind"
    );
}

/// The signing the document gives, and two renewals of it, lead to generations that follow one
/// another. The case starts as the document's first signing does: keys in the tester form, the list
/// that names them, then each command with the arguments the document prints, `--require-tester-root`
/// among them. Each renewal keeps the root it holds under its own version, rotates over the same
/// keys with a later date, and builds into a new folder under a copy of the new root. At the end
/// the first root is as it was written, and the third generation follows the first.
#[test]
fn the_documented_renewal_leads_to_a_generation_that_follows_the_first() {
    let workspace = Workspace::new();
    let (keys, identifiers) = workspace.tester_keys("walk-keys");
    let package_arguments = ["--package", CODEX, "--package", CLAUDE_CODE];

    // Nothing signs before the list names the keys: an empty list lets no tester key sign.
    let output = workspace.write_root(&keys, &["--expires-at", future(), "--require-tester-root"]);
    assert!(
        !output.status.success() && !keys.join("root.json").exists(),
        "a root was written before the list named the keys"
    );
    workspace.plant(&identifiers);

    // The first signing, as the document's steps 4 and 5 give it.
    let output = workspace.write_root(&keys, &["--expires-at", future(), "--require-tester-root"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("kind: a tester root"),
        "{}",
        stdout(&output)
    );
    let first_copy = workspace.base.join("walk-copy-1.json");
    std::fs::copy(keys.join("root.json"), &first_copy).expect("the root copies");
    let output = workspace.run(&["key-identifiers", "--root", text(&first_copy)]);
    assert!(output.status.success(), "{}", stderr(&output));
    let printed = stdout(&output);
    assert!(
        printed.contains("version 1") && printed.contains(future()),
        "{printed}"
    );
    assert!(
        !printed.contains("not listed") && printed.contains("names 4 of the 4 key identifiers"),
        "{printed}"
    );
    let first = workspace.generation("walk-1");
    let mut build = vec![
        "--intended-root",
        text(&first_copy),
        "--expires-at",
        future(),
    ];
    build.extend(package_arguments);
    build.push("--require-tester-root");
    let signer = |copy: &Path| Signer {
        keys: keys.clone(),
        intended: copy.to_path_buf(),
        identifiers: identifiers.clone(),
    };
    let output = workspace.build_numbered(&signer(&first_copy), &first, "1", &build);
    assert!(output.status.success(), "{}", stderr(&output));
    let output = workspace.run(&["verify", text(&first)]);
    assert!(output.status.success(), "{}", stderr(&output));

    // Two renewals, as the document gives them, for the version n that is held: keep the root as
    // its numbered file once, rotate over the same keys, copy the new root, build, verify, check.
    let mut previous = first.clone();
    for (held, date) in [(1_u64, later()), (2, latest())] {
        let numbered = keys.join(format!("{held}.root.json"));
        if numbered.exists() {
            assert_eq!(
                std::fs::read(&numbered).expect("the numbered root reads"),
                std::fs::read(keys.join("root.json")).expect("the root reads"),
                "the numbered root of version {held} is not the root that is held"
            );
        } else {
            std::fs::copy(keys.join("root.json"), &numbered).expect("the root is kept");
        }
        let output = workspace.rotate(
            &keys,
            &keys,
            &keys,
            &["--expires-at", date, "--require-tester-root"],
        );
        assert!(output.status.success(), "{}", stderr(&output));
        assert!(
            stdout(&output).contains("kind: a tester root")
                && stdout(&output).contains(&format!("(expires {date})")),
            "{}",
            stdout(&output)
        );
        let version = held + 1;
        assert_eq!(
            json(&keys.join("root.json"))["signed"]["version"],
            version,
            "the rotation did not write version {version}"
        );
        assert_eq!(
            std::fs::read(keys.join(format!("{version}.root.json"))).expect("the root reads"),
            std::fs::read(keys.join("root.json")).expect("the root reads"),
        );
        let copy = workspace.base.join(format!("walk-copy-{version}.json"));
        std::fs::copy(keys.join("root.json"), &copy).expect("the root copies");
        let generation = workspace.generation(&format!("walk-{version}"));
        let mut build = vec!["--intended-root", text(&copy), "--expires-at", date];
        build.extend(package_arguments);
        build.push("--require-tester-root");
        let output =
            workspace.build_numbered(&signer(&copy), &generation, &version.to_string(), &build);
        assert!(output.status.success(), "{}", stderr(&output));
        let output = workspace.run(&["verify", text(&generation)]);
        assert!(output.status.success(), "{}", stderr(&output));
        let output = workspace.run(&[
            "check-generation",
            text(&generation),
            "--previous",
            text(&previous),
        ]);
        assert!(
            output.status.success(),
            "renewal {held} does not lead to a generation that follows the last: {} {}",
            stdout(&output),
            stderr(&output)
        );
        assert!(
            stdout(&output).contains(&format!("the roots go on from version {held} to {version}")),
            "{}",
            stdout(&output)
        );
        assert_eq!(
            expiry(&generation.join("metadata/root.json")),
            date.parse::<Timestamp>().expect("a time")
        );
        previous = generation;
    }

    // The first root is as it was written, and a host that holds it follows the chain to the third.
    assert_eq!(
        std::fs::read(keys.join("1.root.json")).expect("the first root reads"),
        std::fs::read(&first_copy).expect("the first copy reads"),
        "a renewal overwrote the first root"
    );
    let output = workspace.run(&[
        "check-generation",
        text(&previous),
        "--previous",
        text(&first),
    ]);
    assert!(
        output.status.success(),
        "a host that holds the first root does not follow the chain to the third: {} {}",
        stdout(&output),
        stderr(&output)
    );
    assert!(
        stdout(&output).contains("the roots go on from version 1 to 3"),
        "{}",
        stdout(&output)
    );
}

/// A child whose output a surviving process keeps open fails the case with its own words after the
/// grace, instead of holding the case for as long as that process lives; a child that leaves
/// nothing behind returns what it printed.
#[test]
fn a_child_whose_output_stays_open_fails_the_case_with_its_words() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    // A child that ends at once and leaves a process of its own that holds the output for four
    // seconds. That process ends by itself: nothing is signalled.
    let held = catch_unwind(AssertUnwindSafe(|| {
        bounded_with(
            Command::new("sh").arg("-c").arg("sleep 4 & exit 0"),
            Duration::from_secs(1),
        )
    }));
    let panic = held.expect_err("the output of a child that a process still holds was returned");
    let words = panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            panic
                .downcast_ref::<&str>()
                .map(|words| (*words).to_owned())
        })
        .unwrap_or_default();
    assert!(
        words.contains("the output of a child process stayed open for 1s after the child ended"),
        "{words}"
    );

    let output = bounded_with(
        Command::new("sh")
            .arg("-c")
            .arg("printf out; printf err >&2"),
        Duration::from_secs(30),
    );
    assert!(output.status.success());
    assert_eq!(output.stdout, b"out");
    assert_eq!(output.stderr, b"err");
}
