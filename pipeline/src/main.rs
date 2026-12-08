//! The KalaReach catalogue command.
//!
//! ```text
//! kalareach-catalogue validate            check every package, publisher record and build record
//! kalareach-catalogue root                write the trust root into the signing directory
//! kalareach-catalogue development-root    write the development lineage's version-1 root
//! kalareach-catalogue rotate-root         write the root that follows a root, signed under both
//! kalareach-catalogue build --out <dir>   build and sign one generation, of all packages or a selection
//! kalareach-catalogue key-identifiers     print the key identifiers of a signing directory or a root
//! kalareach-catalogue verify <dir>        verify a generation with the TUF client
//! kalareach-catalogue check-generation    accept a generation after its predecessor
//! kalareach-catalogue bench --entries N   measure a synthetic catalogue of N packages
//! ```
//!
//! Every command that signs first walks the working tree and refuses to run if a private key is
//! inside it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use jiff::{Span, Timestamp};
use kalareach_catalogue::development::DevelopmentSigning;
use kalareach_catalogue::keys::{KeyForm, PemKeySource, SigningDirectory, SigningMaterial};
use kalareach_catalogue::packages::Repository;
use kalareach_catalogue::tester::{self, RootIdentity, RootKind, TesterRoots};
use kalareach_catalogue::tuf::Expiries;
use kalareach_catalogue::{
    Error, Result, bench, fixtures, index, keys, packages, read, repository_root, tuf, write,
};
use kr_plugin_sdk::ids::RepositoryGeneration;
use kr_plugin_sdk::scalars::TimestampMs;

/// The KalaReach plugin catalogue.
#[derive(Debug, Parser)]
#[command(name = "kalareach-catalogue", version, about, long_about = None)]
struct Cli {
    /// The repository to work in. Defaults to the current directory or the first parent that
    /// holds both `plugins/` and `publishers/`.
    #[arg(long, global = true, value_name = "DIR")]
    repository: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Validate every package, publisher record and build record, and say which builds each
    /// release names.
    Validate,
    /// Write the trust root into the signing directory from the keys already there.
    Root(RootArgs),
    /// Write the development lineage's version-1 root, which anybody can derive.
    DevelopmentRoot(DevelopmentRootArgs),
    /// Write the root that follows a root, signed under both its keys and the next root's.
    RotateRoot(RotateArgs),
    /// Build and sign one catalogue generation.
    Build(BuildArgs),
    /// Print the key identifiers of a signing directory or a root file, and whether the
    /// repository's list names them. A signing directory also shows the form of each key file and
    /// the kind its keys make; it reads the key files and every root that the folder holds, so it can
    /// refuse where `root` signs, and never the reverse.
    KeyIdentifiers(KeyIdentifiersArgs),
    /// Verify a generation with the TUF client and read its index back.
    Verify(VerifyArgs),
    /// Accept a generation after the one it follows, or say why not.
    CheckGeneration(CheckArgs),
    /// Measure a synthetic catalogue.
    Bench(BenchArgs),
}

#[derive(Debug, Args)]
struct SigningArgs {
    /// The directory holding the signing keys. It must be outside the repository.
    #[arg(long, value_name = "DIR", env = "KALAREACH_SIGNING_DIR")]
    signing_dir: PathBuf,
}

#[derive(Debug, Args)]
struct RootArgs {
    #[command(flatten)]
    signing: SigningArgs,
    /// When the trust root expires, as an RFC 3339 time. A tester root, which the label of the key
    /// files and the repository's list of tester key identifiers decide together, has no default
    /// length and needs this date.
    #[arg(long, value_name = "TIME", conflicts_with = "expires_in_days")]
    expires_at: Option<String>,
    /// How many days the trust root is valid for (3650 when no date is given).
    #[arg(long)]
    expires_in_days: Option<i64>,
    /// Refuse, before anything is signed or written, unless the keys make a tester root. It never
    /// makes a root a tester root: the keys decide, and no option says so.
    #[arg(long)]
    require_tester_root: bool,
}

#[derive(Debug, Args)]
struct KeyIdentifiersArgs {
    /// The directory holding the signing keys.
    #[arg(
        long,
        value_name = "DIR",
        conflicts_with = "root_file",
        required_unless_present = "root_file"
    )]
    signing_dir: Option<PathBuf>,
    /// A root file to read instead of a signing directory.
    #[arg(long = "root", value_name = "FILE")]
    root_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct DevelopmentRootArgs {
    /// The metadata directory to write `1.root.json` and `root.json` into.
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
}

#[derive(Debug, Args)]
struct RotateArgs {
    /// Rotate the development lineage: the keys of the epoch after `--epoch` take over.
    #[arg(long, requires = "epoch", conflicts_with_all = ["signing_dir", "next_signing_dir"])]
    development: bool,
    /// The epoch whose keys sign the root being replaced (development only).
    #[arg(long)]
    epoch: Option<u32>,
    /// The directory holding the keys the root being replaced is signed with.
    #[arg(long, value_name = "DIR", requires = "next_signing_dir")]
    signing_dir: Option<PathBuf>,
    /// The directory holding the keys the new root names.
    #[arg(long, value_name = "DIR")]
    next_signing_dir: Option<PathBuf>,
    /// The directory holding the numbered roots; the new root is written into it.
    #[arg(long, value_name = "DIR")]
    roots_dir: PathBuf,
    /// When the new root expires, as an RFC 3339 time. A tester root, which the label of the key
    /// files and the repository's list of tester key identifiers decide together, has no default
    /// length and needs this date.
    #[arg(long, value_name = "TIME")]
    expires_at: Option<String>,
    /// Refuse, before anything is signed or written, unless the keys make a tester root. It never
    /// makes a root a tester root: the keys decide, and no option says so.
    #[arg(long)]
    require_tester_root: bool,
}

#[derive(Debug, Args)]
struct CheckArgs {
    /// The generation to accept.
    #[arg(value_name = "DIR")]
    generation: PathBuf,
    /// The generation it follows.
    #[arg(long, value_name = "DIR")]
    previous: PathBuf,
}

#[derive(Debug, Args)]
struct BuildArgs {
    /// The directory holding the signing keys. It must be outside the repository.
    #[arg(
        long,
        value_name = "DIR",
        env = "KALAREACH_SIGNING_DIR",
        required_unless_present = "development"
    )]
    signing_dir: Option<PathBuf>,
    /// Sign with the development keys, which anybody can derive, over the development lineage.
    #[arg(long, conflicts_with = "signing_dir")]
    development: bool,
    /// The epoch of the development keys that sign (with `--development`), one of the 64 epochs 0
    /// to 63; an epoch other than 0 needs `--roots-dir`.
    #[arg(long, default_value_t = 0, requires = "development")]
    epoch: u32,
    /// The directory holding the development lineage's numbered roots, where it has rotated
    /// (with `--development`); the version-1 root is the lineage otherwise.
    #[arg(long, value_name = "DIR", requires = "development")]
    roots_dir: Option<PathBuf>,
    /// When the targets, snapshot and timestamp metadata expire, as an RFC 3339 time, so a build
    /// can be reproduced exactly. A generation under a tester root has no default length and
    /// needs this date, which is the date of the root.
    #[arg(long, value_name = "TIME", conflicts_with = "expires_in_days")]
    expires_at: Option<String>,
    /// Build only these packages, each as `publisher/name`; give the option once for each. With
    /// none, the generation holds every package. A generation under a tester root needs them.
    #[arg(long = "package", value_name = "PUBLISHER/NAME")]
    package: Vec<String>,
    /// A copy of the root that this build is meant to be signed under. Where the signing
    /// directory's own root is not that root, byte for byte, nothing is signed. A generation under
    /// a tester root needs it.
    #[arg(long, value_name = "FILE")]
    intended_root: Option<PathBuf>,
    /// Where to write the generation.
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
    /// The generation number this build is.
    #[arg(long, default_value_t = 1)]
    generation: u64,
    /// The index timestamp in milliseconds, so a build can be reproduced exactly.
    #[arg(long, value_name = "MS")]
    produced_at: Option<u64>,
    /// How many days the targets, snapshot and timestamp metadata are valid for (30 when no date
    /// is given).
    #[arg(long)]
    expires_in_days: Option<i64>,
    /// Replace a generation that is already in the output directory.
    #[arg(long)]
    replace: bool,
    /// Refuse, before anything is signed or written, unless the keys make a tester root. It never
    /// makes a root a tester root: the keys decide, and no option says so.
    #[arg(long)]
    require_tester_root: bool,
    /// Name every pinned build with a `native` or `child` launch, without reading a qualification
    /// record, for one run on this machine. The signed metadata says the generation is a
    /// candidate. It is signed with the development keys only, and never made where CI or
    /// GITHUB_ACTIONS is set, or inside any checkout of this repository.
    #[arg(long)]
    candidate: bool,
}

#[derive(Debug, Args)]
struct VerifyArgs {
    /// The generation directory to verify.
    #[arg(value_name = "DIR")]
    generation: PathBuf,
    /// Read the generation even though its metadata has expired.
    #[arg(long)]
    ignore_expiry: bool,
}

#[derive(Debug, Args)]
struct BenchArgs {
    /// How many synthetic entries to build.
    #[arg(long, default_value_t = 10_000)]
    entries: usize,
    /// Where to write the measurement.
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli).await {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<ExitCode> {
    let start = cli.repository.clone().unwrap_or_else(|| PathBuf::from("."));
    let root = repository_root(&start)?;
    match cli.command {
        Command::Validate => validate(&root).map(|_| ExitCode::SUCCESS),
        Command::Root(args) => write_root(&root, &args).await.map(|()| ExitCode::SUCCESS),
        Command::DevelopmentRoot(args) => development_root(&root, &args)
            .await
            .map(|()| ExitCode::SUCCESS),
        Command::RotateRoot(args) => rotate_root(&root, &args).await.map(|()| ExitCode::SUCCESS),
        Command::Build(args) => build(&root, &args).await.map(|()| ExitCode::SUCCESS),
        Command::KeyIdentifiers(args) => key_identifiers(&root, &args)
            .await
            .map(|()| ExitCode::SUCCESS),
        Command::CheckGeneration(args) => check_generation(&args).await.map(|()| ExitCode::SUCCESS),
        Command::Verify(args) => verify(&args).await.map(|()| ExitCode::SUCCESS),
        Command::Bench(args) => bench(&root, &args).map(|()| ExitCode::SUCCESS),
    }
}

fn validate(root: &std::path::Path) -> Result<Repository> {
    let loaded = packages::load(root)?;
    for rejected in &loaded.rejected {
        eprintln!("{}:", rejected.relative);
        for finding in &rejected.report.findings {
            eprintln!("  {finding}");
        }
    }
    if !loaded.rejected.is_empty() {
        return Err(Error::InvalidPackages {
            count: loaded.rejected.len(),
        });
    }

    let mut cases = 0usize;
    for loaded_package in &loaded.repository.packages {
        cases += fixtures::check(
            &loaded_package.relative,
            &loaded_package.directory,
            &loaded_package.package,
        )?;
    }
    println!(
        "{} publisher(s), {} package(s), {cases} fixture case(s): valid",
        loaded.repository.publishers.len(),
        loaded.repository.packages.len()
    );
    let builds = &loaded.repository.builds;
    let named: Vec<_> = builds.named().collect();
    println!(
        "{} build(s) named, {} pinned build(s) left out",
        named.len(),
        builds.omitted().len()
    );
    for (plugin_id, release, build) in named {
        println!(
            "  named for {plugin_id} {release}: {} {} from {} on {} {}, executable {}",
            build.application,
            build.version,
            build.distribution,
            build.os.as_str(),
            build.architecture.as_str(),
            build.executable_digest
        );
    }
    for omitted in builds.omitted() {
        println!("  left out: {omitted}");
    }
    Ok(loaded.repository)
}

async fn write_root(root: &std::path::Path, args: &RootArgs) -> Result<()> {
    keys::refuse_keys_in_tree(root)?;
    let signing = SigningDirectory::open(&args.signing.signing_dir, root)?;
    let lists = TesterRoots::open(root).await?;
    let identifiers = tester::keys_of(&signing).await?;
    let kind = lists.decide(signing.form()?, &identifiers)?;
    say_kind(&lists, kind);
    require_kind(&lists, kind, args.require_tester_root)?;
    let expires = match (&args.expires_at, args.expires_in_days) {
        (Some(time), _) => parse_future(time)?,
        (None, _) if kind == RootKind::Tester => {
            return Err(Error::Signing {
                detail: "a tester root has no default length: name its one date with --expires-at"
                    .to_owned(),
            });
        }
        (None, days) => expires_in(days.unwrap_or(3650))?,
    };
    if kind == RootKind::Tester {
        refuse_a_far_date(expires)?;
    }
    let signed = keys::build_root(&signing, expires).await?;
    write(&signing.root_path(), signed.buffer())?;
    println!(
        "wrote {} (expires {expires})",
        signing.root_path().display()
    );
    Ok(())
}

/// Says what the keys make and which list decided it, before anything is signed.
fn say_kind(lists: &TesterRoots, kind: RootKind) {
    println!("kind: {}", kind.phrase());
    println!("list read: {}", lists.path().display());
}

/// Refuses, when `required`, unless the keys make a tester root.
fn require_kind(lists: &TesterRoots, kind: RootKind, required: bool) -> Result<()> {
    if required && kind != RootKind::Tester {
        return Err(Error::Signing {
            detail: format!(
                "--require-tester-root: these keys make an ordinary root, since they are of the \
                 plain form and the list names none of them (list read: {}); nothing is signed \
                 or written",
                lists.path().display()
            ),
        });
    }
    Ok(())
}

/// The nearest folder at or above `out` that exists, resolved, or nothing where `out` cannot be
/// resolved: a path that ends in `..` below a folder that is not there, or a folder that cannot be
/// resolved.
fn resolved_place(out: &Path) -> Option<PathBuf> {
    let absolute = std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf());
    let mut existing = absolute.as_path();
    while !existing.exists() {
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(_)) => existing = parent,
            _ => return None,
        }
    }
    std::fs::canonicalize(existing).ok()
}

/// What keeps a candidate generation from being made: one is made with development keys, on a
/// person's machine, outside every checkout of this repository, never over a generation that is
/// there, and where neither `CI` nor `GITHUB_ACTIONS` is set.
fn refuse_a_candidate_out_of_place(args: &BuildArgs) -> Result<()> {
    if args.signing_dir.is_some() || !args.development {
        return Err(Error::Signing {
            detail: "a candidate generation is signed with development keys only, so a host that \
                     trusts the release root refuses it; name --development and no signing \
                     directory"
                .to_owned(),
        });
    }
    let hosted = ["GITHUB_ACTIONS", "CI"]
        .into_iter()
        .any(|name| std::env::var_os(name).is_some());
    if hosted {
        return Err(Error::Layout {
            detail: "a candidate generation is made on a person's machine, not in a release or \
                     hosted job"
                .to_owned(),
        });
    }
    if args.replace {
        return Err(Error::Layout {
            detail: "a candidate generation is never written over a generation that is there: \
                     drop --replace"
                .to_owned(),
        });
    }
    let Some(place) = resolved_place(&args.out) else {
        return Err(Error::Layout {
            detail: format!(
                "a candidate generation is written outside the repository, and {} cannot be \
                 resolved (a `..` below a folder that is not there), so it is not shown to be \
                 outside",
                args.out.display()
            ),
        });
    };
    if let Ok(checkout) = repository_root(&place) {
        return Err(Error::Layout {
            detail: format!(
                "a candidate generation is not written inside any checkout of this repository, \
                 and {} is inside the one at {}",
                args.out.display(),
                checkout.display()
            ),
        });
    }
    Ok(())
}

/// What a generation under a tester root must be: a selection, of the tester packages alone, that
/// expires on the root's own date. Each is checked before anything is signed or written.
fn hold_to_the_tester_limit(
    args: &BuildArgs,
    repository: &Repository,
    expires: Timestamp,
    root: &RootIdentity,
) -> Result<()> {
    if args.package.is_empty() {
        return Err(Error::Signing {
            detail: "a generation under a tester root is a selection of packages: name them with \
                     --package"
                .to_owned(),
        });
    }
    let packages: Vec<String> = repository
        .packages
        .iter()
        .map(|loaded| loaded.package.manifest.plugin_id().to_string())
        .collect();
    tester::refuse_other_packages(&packages)?;
    refuse_a_far_date(expires)?;
    if expires != root.expires {
        return Err(Error::Signing {
            detail: format!(
                "a tester root has one date: the generation expires {expires} and the root \
                 expires {}",
                root.expires
            ),
        });
    }
    Ok(())
}

async fn build(root: &std::path::Path, args: &BuildArgs) -> Result<()> {
    if args.candidate {
        refuse_a_candidate_out_of_place(args)?;
    }
    keys::refuse_keys_in_tree(root)?;
    let mut repository = validate(root)?;
    repository.select(&args.package)?;
    let ordinary: Vec<_> = repository
        .builds
        .named()
        .map(|(plugin_id, release, build)| {
            (
                plugin_id.to_owned(),
                release.to_owned(),
                build.executable_digest.to_string(),
            )
        })
        .collect();
    if args.candidate {
        repository.builds =
            kalareach_catalogue::builds::load_candidate(root, &repository.packages)?;
    }
    let lists = TesterRoots::open(root).await?;
    let signing: Box<dyn SigningMaterial> = if args.development {
        // The development keys make an ordinary root, so the argument refuses before the derived
        // root is made and signed.
        require_kind(&lists, RootKind::Other, args.require_tester_root)?;
        kalareach_catalogue::development::check_epoch(args.epoch)?;
        match &args.roots_dir {
            Some(directory) => Box::new(DevelopmentSigning::from_directory(args.epoch, directory)?),
            None if args.epoch != 0 => {
                return Err(Error::Signing {
                    detail: format!(
                        "--epoch {} needs --roots-dir: without it the lineage is its version-1 \
                         root, which the keys of epoch 0 sign",
                        args.epoch
                    ),
                });
            }
            None => Box::new(DevelopmentSigning::first().await?),
        }
    } else {
        let directory = args.signing_dir.as_ref().ok_or_else(|| Error::Signing {
            detail: "--signing-dir or --development names what signs".to_owned(),
        })?;
        Box::new(SigningDirectory::open(directory, root)?)
    };

    let held = tester::hold(signing.as_ref()).await?;
    let kind = lists.decide(signing.key_form()?, &held.identifiers)?;
    say_kind(&lists, kind);
    require_kind(&lists, kind, args.require_tester_root)?;
    match &args.intended_root {
        Some(path) => {
            let intended = RootIdentity::parse(&read(path)?, &path.display().to_string())?;
            held.root.held_to(&intended)?;
        }
        None if kind == RootKind::Tester => {
            return Err(Error::Signing {
                detail: "a generation under a tester root is held to the root that was intended: \
                         name a copy of that root with --intended-root"
                    .to_owned(),
            });
        }
        None => {}
    }
    let expires = match (&args.expires_at, kind) {
        (Some(time), _) => parse_future(time)?,
        (None, RootKind::Tester) => {
            return Err(Error::Signing {
                detail: "a tester root has no default length: name its one date with --expires-at"
                    .to_owned(),
            });
        }
        (None, RootKind::Other) => expires_in(args.expires_in_days.unwrap_or(30))?,
    };
    if kind == RootKind::Tester {
        hold_to_the_tester_limit(args, &repository, expires, &held.root)?;
    }

    let produced_at = TimestampMs::new(args.produced_at.unwrap_or_else(now_ms));
    let generation = RepositoryGeneration::new(args.generation);
    let catalogue = index::build(&repository, generation, produced_at);

    let outcome = tuf::build(
        &repository,
        &catalogue,
        signing.as_ref(),
        Expiries {
            targets: expires,
            snapshot: expires,
            timestamp: expires,
        },
        &args.out,
        args.replace,
    )
    .await?;

    println!(
        "generation {} -> {}: {} entries, {} targets, metadata expires {expires}",
        args.generation,
        args.out.display(),
        catalogue.entries.len(),
        outcome.target_count
    );
    if args.candidate {
        let named: Vec<_> = repository
            .builds
            .named()
            .filter(|(plugin_id, release, build)| {
                !ordinary.contains(&(
                    (*plugin_id).to_owned(),
                    (*release).to_owned(),
                    build.executable_digest.to_string(),
                ))
            })
            .collect();
        println!(
            "candidate generation: it names {} pinned build(s) that no qualification record shows \
             passing, and it is signed with development keys, so it is no release:",
            named.len()
        );
        for (plugin_id, release, build) in named {
            println!(
                "  names for {plugin_id} {release}: {} {} on {} {}, executable {}",
                build.application,
                build.version,
                build.os.as_str(),
                build.architecture.as_str(),
                build.executable_digest
            );
        }
    }
    if let Some(retired) = &outcome.retired {
        println!(
            "the generation it replaced is at {}; remove it when you no longer want it",
            retired.display()
        );
    }
    Ok(())
}

async fn development_root(root: &Path, args: &DevelopmentRootArgs) -> Result<()> {
    // The lists are read first: one that names a development key refuses, before the root that
    // anybody can derive is signed.
    TesterRoots::open(root).await?;
    let bytes = kalareach_catalogue::development::version_one_root_bytes().await?;
    write(&args.out.join("1.root.json"), &bytes)?;
    write(&args.out.join("root.json"), &bytes)?;
    println!("wrote {}", args.out.join("1.root.json").display());
    Ok(())
}

async fn rotate_root(root: &std::path::Path, args: &RotateArgs) -> Result<()> {
    let roots = kalareach_catalogue::lineage::numbered_roots(&args.roots_dir)?;
    let (&highest, bytes) = roots.iter().next_back().ok_or_else(|| Error::Layout {
        detail: format!("{} holds no numbered root", args.roots_dir.display()),
    })?;
    // A root is named by the real path of its file, whatever way the folder was typed.
    let roots_folder = std::fs::canonicalize(&args.roots_dir).map_err(|source| Error::Io {
        path: args.roots_dir.clone(),
        source,
    })?;
    let root_place = |version: u64| {
        roots_folder
            .join(format!("{version}.root.json"))
            .display()
            .to_string()
    };
    let previous = tester::parse_root(bytes, &root_place(highest))?;
    // The folders that hold the keys, as they are named, and where each key is kept.
    let mut folders: Vec<SigningDirectory> = Vec::new();
    let (previous_sources, previous_places, next, next_places) = if args.development {
        let epoch = args.epoch.ok_or_else(|| Error::Signing {
            detail: "--epoch names the keys of the root being replaced".to_owned(),
        })?;
        let places = |epoch: u32| -> Vec<String> {
            keys::ROLE_KEY_FILES
                .iter()
                .map(|(role, _)| format!("the development {role} key of epoch {epoch}"))
                .collect()
        };
        (
            kalareach_catalogue::development::key_sources(epoch)?,
            places(epoch),
            kalareach_catalogue::development::role_sources(epoch.saturating_add(1))?,
            places(epoch.saturating_add(1)),
        )
    } else {
        keys::refuse_keys_in_tree(root)?;
        let current = args.signing_dir.as_ref().ok_or_else(|| Error::Signing {
            detail: "--signing-dir or --development names what signs".to_owned(),
        })?;
        let next = args
            .next_signing_dir
            .as_ref()
            .ok_or_else(|| Error::Signing {
                detail: "--next-signing-dir names the keys the new root names".to_owned(),
            })?;
        folders.push(SigningDirectory::open(current, root)?);
        folders.push(SigningDirectory::open(next, root)?);
        let next_places = keys::ROLE_KEY_FILES
            .iter()
            .map(|(role, _)| folders[1].key_path(*role).display().to_string())
            .collect();
        (
            folders[0].key_sources()?,
            folders[0].key_places(),
            folders[1].role_sources(),
            next_places,
        )
    };

    // What the rotation classifies: the keys, the next keys and every root of the roots folder and
    // of each signing folder, against the form of the key files of both folders.
    let lists = TesterRoots::open(root).await?;
    let mut files = Vec::new();
    for folder in &folders {
        for (_, path, form) in folder.forms()? {
            files.push((path, form));
        }
    }
    let form = keys::common_form(files, "the signing folders of a rotation")?;
    let mut identifiers = BTreeSet::new();
    for (source, place) in previous_sources.iter().zip(&previous_places) {
        identifiers.insert(tester::identifier_of_source(source.as_ref(), place).await?);
    }
    for ((_, source), place) in next.iter().zip(&next_places) {
        identifiers.insert(tester::identifier_of_source(source.as_ref(), place).await?);
    }
    for (version, bytes) in &roots {
        identifiers.extend(RootIdentity::parse(bytes, &root_place(*version))?.identifiers());
    }
    for folder in &folders {
        if folder.root_path().is_file() {
            for (name, bytes) in folder.roots()? {
                identifiers.extend(RootIdentity::parse(&bytes, &name)?.identifiers());
            }
        }
    }
    let kind = lists.decide(form, &identifiers)?;
    say_kind(&lists, kind);
    require_kind(&lists, kind, args.require_tester_root)?;
    let expires = match (&args.expires_at, kind) {
        (Some(time), _) => parse_future(time)?,
        (None, RootKind::Tester) => {
            return Err(Error::Signing {
                detail: "a tester root has no default length: name the new root's date with \
                         --expires-at"
                    .to_owned(),
            });
        }
        (None, RootKind::Other) => parse_time(kalareach_catalogue::development::ROOT_EXPIRES)?,
    };
    if kind == RootKind::Tester {
        refuse_a_far_date(expires)?;
    }
    let signed = keys::rotate_root(&previous, &previous_sources, next, expires).await?;
    let version = signed.signed.version;
    let rendered = kalareach_catalogue::canonical::canonical(&signed)?;
    write(
        &args.roots_dir.join(format!("{version}.root.json")),
        &rendered,
    )?;
    write(&args.roots_dir.join("root.json"), &rendered)?;
    println!(
        "wrote {} (expires {expires})",
        args.roots_dir
            .join(format!("{version}.root.json"))
            .display()
    );
    Ok(())
}

async fn check_generation(args: &CheckArgs) -> Result<()> {
    if tuf::verify(&args.generation, false).await?.candidate {
        return Err(Error::Layout {
            detail: "the generation is a candidate, which is no successor: a candidate is made \
                     for one run"
                .to_owned(),
        });
    }
    let lineage =
        kalareach_catalogue::lineage::check_generation(&args.generation, &args.previous).await?;
    println!(
        "{} follows {}: {}",
        args.generation.display(),
        args.previous.display(),
        match lineage {
            kalareach_catalogue::lineage::Lineage::Same => "the same root".to_owned(),
            kalareach_catalogue::lineage::Lineage::Chain { from, to } =>
                format!("the roots go on from version {from} to {to}"),
            kalareach_catalogue::lineage::Lineage::Break =>
                "the development lineage's one break".to_owned(),
        }
    );
    Ok(())
}

fn parse_time(time: &str) -> Result<Timestamp> {
    time.parse().map_err(|error| Error::Layout {
        detail: format!("{time} is not an RFC 3339 time: {error}"),
    })
}

/// A time given as an expiry, which has not come yet.
fn parse_future(time: &str) -> Result<Timestamp> {
    let expires = parse_time(time)?;
    if expires <= Timestamp::now() {
        return Err(Error::Layout {
            detail: format!("{time} is in the past: an expiry is a date that has not come"),
        });
    }
    Ok(expires)
}

/// What the list says of an identifier, in the words the commands print.
fn listed_word(lists: &TesterRoots, identifier: &str) -> &'static str {
    if lists.lists(identifier) {
        "listed"
    } else {
        "not listed"
    }
}

async fn key_identifiers(root: &Path, args: &KeyIdentifiersArgs) -> Result<()> {
    let lists = TesterRoots::open(root).await?;
    if let Some(file) = &args.root_file {
        let identity = RootIdentity::parse(&read(file)?, &file.display().to_string())?;
        println!(
            "{}: version {}, expires {}",
            file.display(),
            identity.version,
            identity.expires
        );
        for (role, role_identifiers) in identity.roles() {
            for identifier in role_identifiers {
                println!("{role} {identifier} {}", listed_word(&lists, identifier));
            }
        }
        let identifiers = identity.identifiers();
        let named = identifiers
            .iter()
            .filter(|identifier| lists.lists(identifier))
            .count();
        println!(
            "the list names {named} of the {} key identifiers of this root",
            identifiers.len()
        );
        println!(
            "a root file cannot show the form of the key files: read the key files with \
             --signing-dir to see it"
        );
        println!("list read: {}", lists.path().display());
        return Ok(());
    }
    let directory = args.signing_dir.as_ref().ok_or_else(|| Error::Signing {
        detail: "--signing-dir or --root names what to read".to_owned(),
    })?;
    keys::refuse_keys_in_tree(root)?;
    let signing = SigningDirectory::open(directory, root)?;
    let forms = signing.forms()?;
    if let Ok(bytes) = read(&signing.root_path()) {
        let name = signing.root_path().display().to_string();
        let identity = RootIdentity::parse(&bytes, &name)?;
        println!(
            "{name}: version {}, expires {}",
            identity.version, identity.expires
        );
    }
    for (role, path, form) in &forms {
        let place = path.display().to_string();
        let source = PemKeySource { path: path.clone() };
        let identifier = tester::identifier_of_source(&source, &place).await?;
        println!(
            "{role} {identifier} {}, {}",
            form.word(),
            listed_word(&lists, &identifier)
        );
    }
    let form = keys::common_form(
        forms.into_iter().map(|(_, path, form)| (path, form)),
        "this signing folder",
    )?;
    let identifiers = tester::collect(&signing).await?;
    match lists.decide(form, &identifiers) {
        Ok(kind) => say_kind(&lists, kind),
        // Tester keys that no commit of the list names yet: a command that signs refuses them, and
        // this one, which signs nothing, says so, so that the identifiers can be read and listed.
        Err(_)
            if form == KeyForm::Tester
                && !identifiers.iter().any(|identifier| lists.lists(identifier)) =>
        {
            println!("kind: tester keys that the list does not name: they sign nothing");
            println!("list read: {}", lists.path().display());
        }
        Err(refusal) => return Err(refusal),
    }
    Ok(())
}

async fn verify(args: &VerifyArgs) -> Result<()> {
    let verified = tuf::verify(&args.generation, !args.ignore_expiry).await?;
    println!(
        "{}: verified, {} targets, index generation {} with {} entries",
        args.generation.display(),
        verified.target_count,
        verified.index.generation,
        verified.index.entries.len()
    );
    if verified.candidate {
        println!(
            "{}: a candidate generation: its signed metadata says its builds were named without \
             requiring a qualification record, so it is no release",
            args.generation.display()
        );
    }
    Ok(())
}

fn bench(root: &std::path::Path, args: &BenchArgs) -> Result<()> {
    let loaded = packages::load(root)?;
    let template = loaded
        .repository
        .packages
        .iter()
        .find(|package| package.package.manifest.plugin_name.as_str() == "example-declarative")
        .or_else(|| loaded.repository.packages.first())
        .ok_or_else(|| Error::Layout {
            detail: "the repository holds no package to build synthetic entries from".to_owned(),
        })?;
    let measurement = bench::measure(&template.package.manifest, args.entries);
    let report = measurement.report();
    print!("{report}");
    if let Some(path) = &args.out {
        write(path, report.as_bytes())?;
        println!("wrote {}", path.display());
    }
    Ok(())
}

/// How far ahead a tester root, or a generation under one, may expire: twenty-four months. A date
/// further off is read as a slip of the year, and refused.
fn refuse_a_far_date(expires: Timestamp) -> Result<()> {
    let limit = Timestamp::now()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .checked_add(Span::new().months(24))
        .map_err(|error| Error::Layout {
            detail: format!("the latest date of a tester root cannot be worked out: {error}"),
        })?
        .timestamp();
    if expires > limit {
        return Err(Error::Layout {
            detail: format!(
                "{expires} is more than 24 months ahead: a tester root's date lies within 24 \
                 months, so a date further off is taken for a slip of the year"
            ),
        });
    }
    Ok(())
}

fn expires_in(days: i64) -> Result<Timestamp> {
    if days < 1 {
        return Err(Error::Layout {
            detail: format!("{days} days is not an expiry: a count of days is 1 or more"),
        });
    }
    // A timestamp carries no calendar, so an expiry is expressed in hours.
    Timestamp::now()
        .checked_add(Span::new().hours(days.saturating_mul(24)))
        .map_err(|error| Error::Layout {
            detail: format!("{days} days is not a usable expiry: {error}"),
        })
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or_default()
}
