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
/// One identifier on each line, as 64 lowercase hexadecimal digits; a line may end in a comment
/// that starts with `#`. A file with no identifier lists no tester root.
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
        let text = String::from_utf8(read(&path)?).map_err(|_| Error::Layout {
            detail: format!("{} is not text", path.display()),
        })?;
        Self::parse(&text)
    }

    /// Reads the identifiers from the text of the file.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Layout`] naming the first line that is neither empty, a comment nor an
    /// identifier.
    pub fn parse(text: &str) -> Result<Self> {
        let mut listed = BTreeSet::new();
        for (number, line) in text.lines().enumerate() {
            let identifier = line.split('#').next().unwrap_or_default().trim();
            if identifier.is_empty() {
                continue;
            }
            let well_formed = identifier.len() == 64
                && identifier
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
            if !well_formed {
                return Err(Error::Layout {
                    detail: format!(
                        "{TESTER_ROOTS_FILE} line {}: not a key identifier (64 lowercase \
                         hexadecimal digits)",
                        number + 1
                    ),
                });
            }
            listed.insert(identifier.to_owned());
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
