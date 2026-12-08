//! The tester root.
//!
//! In the design, a tester build of KalaReach trusts one signing root, and that root signs the
//! Codex and Claude Code packages and nothing else; the host's own part builds what a host does.
//! This limit stops a mistake at the signing step; a host's own rules against a stolen key are the
//! design's too.
//!
//! The pipeline knows a tester root by two things that must agree, and by nothing a caller says.
//! The keys carry their kind in their own files: a tester key is a private key under a label of
//! its own ([`crate::keys::TESTER_LABEL`]), which the signing library does not read, so no other
//! tool and no checkout from before that label reads such a file as a key. The repository commits
//! the key identifiers of its tester roots in one file, [`TESTER_ROOTS_FILE`], which holds public
//! identifiers alone and is the one list and the public record.
//!
//! [`TesterRoots::decide`] is the one decision. Keys of the tester form sign as a tester root only
//! where the list names every one of their key identifiers; keys of the plain form sign as an
//! ordinary root only where the list names none; every other state is refused. So tester keys never
//! read as ordinary in a checkout that has this code, and the list alone never makes a plain key a
//! tester key.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use tough::key_source::KeySource;
use tough::schema::key::Key;
use tough::schema::{Root, Signed};

use crate::development;
use crate::keys::{KeyForm, SigningDirectory, SigningMaterial};
use crate::{Error, Result, read};

/// How many epochs of the development keys a list is checked against. Anybody can derive those
/// keys, so no list may name one of them.
const DEVELOPMENT_EPOCHS: u32 = 64;

/// The file, at the repository root, that lists the key identifiers of the tester roots.
///
/// One identifier on a line of its own, as 64 lowercase hexadecimal digits and nothing else; a line
/// that starts with `#` is a comment, and a blank line is allowed. A file with no identifier lists
/// no tester root.
pub const TESTER_ROOTS_FILE: &str = "tester-roots.txt";

/// The packages a tester root signs: the Codex and Claude Code packages only. This is the project
/// owner's word for the tester builds, and no other package is signed under a tester root.
pub const TESTER_PACKAGES: [&str; 2] = ["kalareach/codex", "kalareach/claude-code"];

/// Whether keys make a tester root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootKind {
    /// The keys are of the tester form and the list names every one of their key identifiers.
    Tester,
    /// The keys are of the plain form and the list names none of them.
    Other,
}

impl RootKind {
    /// What the kind is called in what the commands print.
    #[must_use]
    pub const fn phrase(self) -> &'static str {
        match self {
            Self::Tester => "a tester root",
            Self::Other => "an ordinary root",
        }
    }
}

/// The key identifiers the repository's list names, and where it was read.
#[derive(Clone, Debug, Default)]
pub struct TesterRoots {
    listed: BTreeSet<String>,
    path: PathBuf,
}

impl TesterRoots {
    /// Reads the repository's list.
    ///
    /// The list is read only from a regular file whose real path lies inside the repository; a link
    /// at its path refuses. A list that names an identifier of the development keys refuses, since
    /// those keys must never read as a tester root.
    ///
    /// # Errors
    ///
    /// Returns an error when the list is missing, is not read whole, or names a development key.
    pub async fn open(repository_root: &Path) -> Result<Self> {
        let development = development_identifiers().await?;
        let path = repository_root.join(TESTER_ROOTS_FILE);
        let Some((real, bytes)) = read_regular(&path, repository_root)? else {
            return Err(Error::Layout {
                detail: format!(
                    "{} is missing: a repository without its list of tester key identifiers could \
                     not say that a root is a tester root",
                    path.display()
                ),
            });
        };
        let mut list = Self::parse(&bytes, &real.display().to_string())?;
        if list
            .listed
            .iter()
            .any(|identifier| development.contains(identifier))
        {
            return Err(Error::Layout {
                detail: format!(
                    "{} names the identifier of a development key, which anybody can derive: no \
                     list may name one, so nothing is signed",
                    real.display()
                ),
            });
        }
        list.path = real;
        Ok(list)
    }

    /// The absolute path of the list that was read.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the identifiers from the bytes of the file `name`.
    ///
    /// The file holds printable ASCII, tabs and line feeds, and a carriage return only directly
    /// before a line feed. A line is blank, or a comment (the first character that is not white
    /// space is `#`), or exactly one identifier of 64 lowercase hexadecimal digits with nothing
    /// before or after it. A file that holds anything else is refused whole, so that a list that is
    /// read in part can never read as a list that names fewer roots.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Layout`] naming the place of the first byte that is not allowed, or the
    /// number of the first line that is not one of the three. The text of the file is never part
    /// of the error.
    pub fn parse(bytes: &[u8], name: &str) -> Result<Self> {
        let refuse = |line: usize, column: Option<usize>, what: &str| Error::Layout {
            detail: match column {
                Some(column) => format!("{name} line {line} column {column}: {what}"),
                None => format!("{name} line {line}: {what}"),
            },
        };
        let (mut line, mut column) = (1usize, 1usize);
        for (index, &byte) in bytes.iter().enumerate() {
            let problem = match byte {
                b'\n' => {
                    line += 1;
                    column = 1;
                    continue;
                }
                b'\t' | 0x20..=0x7e => None,
                b'\r' if bytes.get(index + 1) == Some(&b'\n') => None,
                b'\r' => Some("a carriage return with no line feed after it"),
                0xef if bytes.starts_with(&[0xef, 0xbb, 0xbf]) && index == 0 => {
                    Some("a byte order mark")
                }
                0x80..=0xff => Some("a byte that is not ASCII"),
                _ => Some("a control character"),
            };
            if let Some(what) = problem {
                return Err(refuse(line, Some(column), what));
            }
            column += 1;
        }

        let mut listed = BTreeSet::new();
        for (index, raw) in bytes.split(|&byte| byte == b'\n').enumerate() {
            let line = raw.strip_suffix(b"\r").unwrap_or(raw);
            let blank = line.iter().all(|&byte| byte == b' ' || byte == b'\t');
            let comment = line
                .iter()
                .find(|&&byte| byte != b' ' && byte != b'\t')
                .is_some_and(|&byte| byte == b'#');
            if blank || comment {
                continue;
            }
            let identifier = line.len() == 64
                && line
                    .iter()
                    .all(|&byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
            if !identifier {
                return Err(refuse(
                    index + 1,
                    None,
                    "not blank, not a comment and not exactly one key identifier of 64 \
                     lowercase hexadecimal digits",
                ));
            }
            listed.insert(String::from_utf8_lossy(line).into_owned());
        }
        Ok(Self {
            listed,
            path: PathBuf::new(),
        })
    }

    /// Whether the file lists `identifier`.
    #[must_use]
    pub fn lists(&self, identifier: &str) -> bool {
        self.listed.contains(identifier)
    }

    /// Decides what keys of `form`, whose root key identifiers are `identifiers`, make. Every
    /// command that signs asks this one question.
    ///
    /// Keys of the tester form make a tester root where the list names every identifier. Keys of
    /// the plain form make an ordinary root where the list names none. Every other state is
    /// refused, with words that say which of the keys and the list disagrees.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Signing`] for tester keys that the list does not name in full, and for
    /// plain keys that the list names in part or in full.
    pub fn decide(&self, form: KeyForm, identifiers: &BTreeSet<String>) -> Result<RootKind> {
        let listed = identifiers
            .iter()
            .filter(|identifier| self.listed.contains(*identifier))
            .count();
        let total = identifiers.len();
        let state = format!("the list names {listed} of the {total} key identifiers of these keys");
        match form {
            KeyForm::Tester if listed == total => Ok(RootKind::Tester),
            KeyForm::Tester => Err(Error::Signing {
                detail: format!(
                    "these keys are of the tester form, and {state}: tester keys sign only where \
                     this checkout's list names all of their key identifiers, and never as an \
                     ordinary root, so nothing is signed or written"
                ),
            }),
            KeyForm::Plain if listed == 0 => Ok(RootKind::Other),
            KeyForm::Plain => Err(Error::Signing {
                detail: format!(
                    "these keys are of the plain form, and {state}: a key that the list names is a \
                     tester key and carries the tester label, so nothing is signed or written"
                ),
            }),
        }
    }
}

/// Reads a list from a regular file whose real path lies inside `inside`, or finds that nothing is
/// there. A link at the path refuses, and so does a path that leaves `inside`.
///
/// # Errors
///
/// Returns an error when the path is a link, is not a regular file, lies outside `inside`, or
/// cannot be read.
fn read_regular(path: &Path, inside: &Path) -> Result<Option<(PathBuf, Vec<u8>)>> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(Error::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let refuse = |why: &str| Error::Layout {
        detail: format!(
            "{} {why}: a list of tester key identifiers is read only from a regular file inside {}",
            path.display(),
            inside.display()
        ),
    };
    if metadata.file_type().is_symlink() {
        return Err(refuse("is a link"));
    }
    if !metadata.is_file() {
        return Err(refuse("is not a regular file"));
    }
    let canonical = |place: &Path| {
        std::fs::canonicalize(place).map_err(|source| Error::Io {
            path: place.to_path_buf(),
            source,
        })
    };
    let real = canonical(path)?;
    if !real.starts_with(canonical(inside)?) {
        return Err(refuse("lies outside it"));
    }
    let bytes = read(&real)?;
    Ok(Some((real, bytes)))
}

/// The identifiers of the development keys of the first epochs, which anybody can derive.
async fn development_identifiers() -> Result<BTreeSet<String>> {
    let mut identifiers = BTreeSet::new();
    for epoch in 0..DEVELOPMENT_EPOCHS {
        for source in development::key_sources(epoch) {
            identifiers.insert(identifier_of_source(source.as_ref(), "a development key").await?);
        }
    }
    Ok(identifiers)
}

/// The identifier of a key: what a root names the key by.
///
/// # Errors
///
/// Returns an error when the key cannot be put in its canonical form.
pub fn identifier_of(key: &Key) -> Result<String> {
    Ok(hex::encode(&key.key_id()?[..]))
}

/// The identifier of the public half of the key `source` reads, which is kept at `place`.
///
/// # Errors
///
/// Returns [`Error::Signing`] naming `place` when the key cannot be read. The error holds nothing
/// of what the file held.
pub async fn identifier_of_source(source: &dyn KeySource, place: &str) -> Result<String> {
    let sign = source.as_sign().await.map_err(|_| Error::Signing {
        detail: format!("{place} cannot be read as a signing key"),
    })?;
    identifier_of(&sign.tuf_key())
}

/// The identifiers of the keys `signing` reads, from its key files alone.
///
/// # Errors
///
/// Returns an error when a key is missing or cannot be read.
pub async fn keys_of(signing: &dyn SigningMaterial) -> Result<BTreeSet<String>> {
    let places = signing.key_places();
    let mut identifiers = BTreeSet::new();
    for (source, place) in signing.key_sources()?.iter().zip(&places) {
        identifiers.insert(identifier_of_source(source.as_ref(), place).await?);
    }
    Ok(identifiers)
}

/// Every identifier a signing directory names: its key files and, where it holds a root, every
/// root it ships. This is the collection `build` classifies; before a root exists the key files
/// decide.
///
/// # Errors
///
/// Returns an error when a key or a root cannot be read.
pub async fn collect(signing: &SigningDirectory) -> Result<BTreeSet<String>> {
    if signing.root_path().is_file() {
        return Ok(hold(signing).await?.identifiers);
    }
    keys_of(signing).await
}

/// Reads a root document, or says where it does not read.
///
/// # Errors
///
/// Returns [`Error::Layout`] naming `name`, the line and the column. The parser's own words are
/// not used, since they can quote the member that failed, and a root file that was a key file or a
/// secret pasted by mistake would then be printed.
pub fn parse_root(bytes: &[u8], name: &str) -> Result<Signed<Root>> {
    serde_json::from_slice(bytes).map_err(|error| Error::Layout {
        detail: format!(
            "{name} is not a root document: it does not read at line {} column {}",
            error.line(),
            error.column()
        ),
    })
}

/// What a root says of its keys: the facts that make it the root a caller intends.
#[derive(Clone, Debug)]
pub struct RootIdentity {
    /// The root's version.
    pub version: u64,
    /// When the root expires.
    pub expires: jiff::Timestamp,
    keys: BTreeSet<String>,
    roles: BTreeMap<String, BTreeSet<String>>,
    /// The root as it was read, which is what an intended root is compared with.
    bytes: Vec<u8>,
}

impl RootIdentity {
    /// Reads the identity of a root document.
    ///
    /// # Errors
    ///
    /// Returns an error when the document is not a root, or when it names a key under an
    /// identifier that is not the key's own.
    pub fn parse(bytes: &[u8], name: &str) -> Result<Self> {
        let signed = parse_root(bytes, name)?;
        let root = &signed.signed;
        let mut keys = BTreeSet::new();
        for (declared, key) in &root.keys {
            if declared[..] != key.key_id()?[..] {
                return Err(Error::Signing {
                    detail: format!(
                        "{name} names the key {} under an identifier that is not its own",
                        identifier_of(key)?
                    ),
                });
            }
            keys.insert(hex::encode(&declared[..]));
        }
        let roles = root
            .roles
            .iter()
            .map(|(role, role_keys)| {
                (
                    role.to_string(),
                    role_keys
                        .keyids
                        .iter()
                        .map(|identifier| hex::encode(&identifier[..]))
                        .collect(),
                )
            })
            .collect();
        Ok(Self {
            version: root.version.get(),
            expires: root.expires,
            keys,
            roles,
            bytes: bytes.to_vec(),
        })
    }

    /// Every key identifier the root names, in its key list and in its roles.
    #[must_use]
    pub fn identifiers(&self) -> BTreeSet<String> {
        let mut identifiers = self.keys.clone();
        identifiers.extend(self.roles.values().flatten().cloned());
        identifiers
    }

    /// The key identifiers each role names, by the role's name.
    #[must_use]
    pub const fn roles(&self) -> &BTreeMap<String, BTreeSet<String>> {
        &self.roles
    }

    /// Checks that this is the root `intended` is: the same bytes. A root that differs in its
    /// version, its keys, its date, its thresholds or its signatures is another root, so the
    /// whole file is compared, and the words say the first difference that can be named.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Signing`] saying how the two differ.
    pub fn held_to(&self, intended: &Self) -> Result<()> {
        let difference = if self.version != intended.version {
            format!(
                "its version is {} and the intended root's is {}",
                self.version, intended.version
            )
        } else if self.keys != intended.keys || self.roles != intended.roles {
            "its key identifiers are not the intended root's".to_owned()
        } else if self.expires != intended.expires {
            format!(
                "it expires {} and the intended root expires {}",
                self.expires, intended.expires
            )
        } else if self.bytes != intended.bytes {
            "its bytes are not the intended root's: its thresholds, its signatures or its other \
             fields differ"
                .to_owned()
        } else {
            return Ok(());
        };
        Err(Error::Signing {
            detail: format!(
                "the signing directory's root is not the intended root: {difference}; nothing is \
                 signed"
            ),
        })
    }
}

/// What a signing directory (or the development keys) holds: every key identifier it reads, from
/// its key files and from each root it ships, and its highest root.
#[derive(Clone, Debug)]
pub struct Held {
    /// Every identifier the keys and the roots name.
    pub identifiers: BTreeSet<String>,
    /// The root a generation is signed under.
    pub root: RootIdentity,
}

/// Reads what `signing` holds.
///
/// # Errors
///
/// Returns an error when a key or a root cannot be read.
pub async fn hold(signing: &dyn SigningMaterial) -> Result<Held> {
    let mut identifiers = keys_of(signing).await?;
    let mut highest = None;
    for bytes in signing.roots()? {
        let identity = RootIdentity::parse(&bytes, "root.json")?;
        identifiers.extend(identity.identifiers());
        highest = Some(identity);
    }
    let root = highest.ok_or_else(|| Error::Layout {
        detail: "the signing material holds no root".to_owned(),
    })?;
    Ok(Held { identifiers, root })
}

/// Refuses a generation under a tester root that lists a package of any other name.
///
/// `packages` are the generation's packages as `publisher/name`, which is how the repository
/// narrows to a selection, so a generation of the whole repository is refused by the first of its
/// packages that is not one of the two.
///
/// # Errors
///
/// Returns [`Error::Signing`] naming the package and the rule.
pub fn refuse_other_packages(packages: &[String]) -> Result<()> {
    match packages
        .iter()
        .find(|package| !TESTER_PACKAGES.contains(&package.as_str()))
    {
        Some(package) => Err(Error::Signing {
            detail: format!(
                "{package} is not signed under a tester root: a tester root signs {} and {} only",
                TESTER_PACKAGES[0], TESTER_PACKAGES[1]
            ),
        }),
        None => Ok(()),
    }
}
