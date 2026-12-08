//! The tester root.
//!
//! A tester build of KalaReach trusts one signing root, and that root signs the Codex and Claude
//! Code packages and nothing else. This limit stops a mistake at the signing step; a host holds its
//! own rules against a stolen key.
//!
//! The pipeline knows a tester root by the root's own key identifiers, as a host does, and by
//! nothing a caller says. The repository commits those identifiers in one file, [`TESTER_ROOTS_FILE`].
//! A signing directory whose root names only identifiers that stand there holds a tester root; one
//! that names none of them does not; one that names some of them is refused, since a root that is
//! half a tester root is neither. The file holds public identifiers alone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use tough::key_source::KeySource;
use tough::schema::key::Key;
use tough::schema::{Root, Signed};

use crate::keys::SigningMaterial;
use crate::{Error, Result, read};

/// The file, at the repository root, that lists the key identifiers of the tester roots.
///
/// One identifier on a line of its own, as 64 lowercase hexadecimal digits and nothing else; a line
/// that starts with `#` is a comment, and a blank line is allowed. A file with no identifier lists
/// no tester root.
pub const TESTER_ROOTS_FILE: &str = "tester-roots.txt";

/// The packages a tester root signs: the Codex and Claude Code packages only. This is the project
/// owner's word for the tester builds, and no other package is signed under a tester root.
pub const TESTER_PACKAGES: [&str; 2] = ["kalareach/codex", "kalareach/claude-code"];

/// Whether a root is a tester root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootKind {
    /// Every key identifier of the root stands in [`TESTER_ROOTS_FILE`].
    Tester,
    /// None does.
    Other,
}

/// The key identifiers [`TESTER_ROOTS_FILE`] lists.
#[derive(Clone, Debug, Default)]
pub struct TesterRoots {
    listed: BTreeSet<String>,
}

impl TesterRoots {
    /// Reads the file from the repository at `repository_root`.
    ///
    /// # Errors
    ///
    /// Returns an error when the file is missing, since a repository without it could not say that
    /// a root is a tester root, or when a line is not an identifier.
    pub fn load(repository_root: &Path) -> Result<Self> {
        let path = repository_root.join(TESTER_ROOTS_FILE);
        Self::parse(&read(&path)?, &path.display().to_string())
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
        Ok(Self { listed })
    }

    /// Whether the file lists `identifier`.
    #[must_use]
    pub fn lists(&self, identifier: &str) -> bool {
        self.listed.contains(identifier)
    }

    /// Decides what a root with the key identifiers `identifiers` is.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Signing`] when some of the identifiers are listed and some are not.
    pub fn kind_of(&self, identifiers: &BTreeSet<String>) -> Result<RootKind> {
        let unlisted: Vec<&String> = identifiers
            .iter()
            .filter(|identifier| !self.listed.contains(*identifier))
            .collect();
        if unlisted.len() == identifiers.len() {
            return Ok(RootKind::Other);
        }
        if unlisted.is_empty() {
            return Ok(RootKind::Tester);
        }
        Err(Error::Signing {
            detail: format!(
                "{} of the {} key identifiers of this root stand in {TESTER_ROOTS_FILE} and {} do \
                 not; a root is a tester root through all its keys or through none, so nothing is \
                 signed",
                identifiers.len() - unlisted.len(),
                identifiers.len(),
                unlisted.len()
            ),
        })
    }
}

/// The identifier of a key: what a root names the key by.
///
/// # Errors
///
/// Returns an error when the key cannot be put in its canonical form.
pub fn identifier_of(key: &Key) -> Result<String> {
    Ok(hex::encode(&key.key_id()?[..]))
}

/// The identifier of the public half of the key `source` reads.
///
/// # Errors
///
/// Returns [`Error::Signing`] when the key cannot be read.
pub async fn identifier_of_source(source: &dyn KeySource) -> Result<String> {
    let sign = source.as_sign().await.map_err(|error| Error::Signing {
        detail: format!("a signing key: {error}"),
    })?;
    identifier_of(&sign.tuf_key())
}

/// What a root says of its keys: the facts that make it the root a caller intends.
#[derive(Clone, Debug)]
pub struct RootIdentity {
    /// The root's version.
    pub version: u64,
    /// When the root expires. It is not part of which root this is.
    pub expires: jiff::Timestamp,
    keys: BTreeSet<String>,
    roles: BTreeMap<String, BTreeSet<String>>,
}

impl RootIdentity {
    /// Reads the identity of a root document.
    ///
    /// # Errors
    ///
    /// Returns an error when the document is not a root, or when it names a key under an
    /// identifier that is not the key's own.
    pub fn parse(bytes: &[u8], name: &str) -> Result<Self> {
        let signed: Signed<Root> = serde_json::from_slice(bytes).map_err(|source| Error::Json {
            path: name.into(),
            source,
        })?;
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

    /// Checks that this is the root `intended` is: the same version and the same key identifiers,
    /// in the keys and in each role.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Signing`] saying which of the two differs.
    pub fn held_to(&self, intended: &Self) -> Result<()> {
        let difference = if self.version != intended.version {
            format!(
                "its version is {} and the intended root's is {}",
                self.version, intended.version
            )
        } else if self.keys != intended.keys || self.roles != intended.roles {
            "its key identifiers are not the intended root's".to_owned()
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
    let mut identifiers = BTreeSet::new();
    for source in signing.key_sources()? {
        identifiers.insert(identifier_of_source(source.as_ref()).await?);
    }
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
