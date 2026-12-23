//! Reading the migrations of a directory into [`Artifact`]s.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rupa_migrate::{Version, VersionScheme};
use rupa_schema_syntax::SchemaChange;

use super::super::Error;
use super::super::header::{self, Header};
use super::super::isolation::{self, Layout};
use super::super::kind::{self, Kind, Root};
use super::super::render::pascal;
use super::artifact::{Artifact, Body, Input};
use super::files::{files, read};
use super::name::{self, Entry};

const SQL_MARKER: &str = "--";
const RUST_MARKER: &str = "//!";
const RUST_ROOT: &str = "mod.rs";

/// Reads every migration in `dir`, ordered by version with a snapshot after
/// the incremental of its version. Snapshots are `.snapshot.sql` or
/// `.snapshot.rs` files or the entries of `snapshots/`; down scripts are
/// `.down.sql` files or the `.sql` files of `down/`, each paired with the
/// SQL migration of its version and name.
pub(in crate::migrations) fn discover(
    dir: &Path,
    scheme: VersionScheme,
) -> Result<Vec<Artifact>, Error> {
    let mut seen: BTreeMap<(Version, bool), PathBuf> = BTreeMap::new();
    let mut downs: BTreeMap<Version, (String, PathBuf)> = BTreeMap::new();
    let mut artifacts = Vec::new();

    for (path, place) in name::places(dir)? {
        let (version, name, entry) = name::parse(&path, scheme, place)?;
        let earlier = match entry {
            Entry::SqlDown => downs
                .insert(version, (name.clone(), path.clone()))
                .map(|(_, first)| first),
            _ => seen.insert((version, entry.snapshot()), path.clone()),
        };

        if let Some(first) = earlier {
            return Err(Error::Duplicate {
                version: version.to_string(),
                first,
                second: path,
            });
        }

        if !matches!(entry, Entry::SqlDown) {
            artifacts.push(load(&path, version, name, entry)?);
        }
    }

    if artifacts.is_empty() {
        return Err(Error::Empty(dir.to_path_buf()));
    }

    for (version, (name, path)) in downs {
        let artifact = artifacts.iter_mut().find(|artifact| {
            artifact.version == version && artifact.name == name && !artifact.snapshot
        });

        match artifact.map(|artifact| &mut artifact.body) {
            Some(Body::Sql { down, .. }) => *down = Some(down_input(&path)?),
            Some(Body::Rust { .. }) => return Err(Error::RustDown(path)),
            None => return Err(Error::UnpairedDown(path)),
        }
    }

    artifacts.sort_by_key(|a| (a.version, a.snapshot));

    Ok(artifacts)
}

fn load(path: &Path, version: Version, name: String, entry: Entry) -> Result<Artifact, Error> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| Error::Utf8(path.to_path_buf()))?;
    let root = match entry {
        Entry::RustDir(_) => path.join(RUST_ROOT),
        _ => path.to_path_buf(),
    };
    let snapshot = entry.snapshot();
    let Root { kind, change } = match entry {
        Entry::RustFile(_) | Entry::RustDir(_) => rust_root(&root, file_name, &name)?,
        Entry::Sql(_) | Entry::SqlDown => Root::default(),
    };
    let has_down = kind.down || change.as_ref().is_some_and(|change| change.down.is_some());

    if snapshot && has_down {
        return Err(Error::SnapshotDown(root));
    }

    let (header, body) = match entry {
        Entry::Sql(_) | Entry::SqlDown => {
            let source = read(path)?;
            let split = header::split(&source, SQL_MARKER);
            let up = Input::new(file_name.to_owned(), split.body, path)?;
            let first_line = split.first_line;

            (
                split.header(path)?,
                Body::Sql {
                    up,
                    down: None,
                    first_line,
                },
            )
        }
        Entry::RustFile(_) | Entry::RustDir(_) if kind.planned => {
            planned_body(&root, path, file_name, change)?
        }
        Entry::RustFile(_) => {
            let source = file_name.to_owned();
            let header = rust_header(path, &source, Layout::File)?;
            let module = path.to_path_buf();

            (
                header,
                Body::Rust {
                    module,
                    source,
                    kind,
                    change: None,
                },
            )
        }
        Entry::RustDir(_) => rust_dir(path, file_name, kind)?,
    };
    let documented = header.description.is_some();
    let description = header.description.unwrap_or_else(|| name.replace('_', " "));
    let frontmatter = header.frontmatter.unwrap_or_default();

    Ok(Artifact {
        file: root,
        version,
        name,
        description,
        documented,
        policy: frontmatter.policy,
        schema: frontmatter.schema,
        snapshot,
        body,
    })
}

/// The input of a `.down.sql` file: its body after any comment header,
/// which may not declare frontmatter.
fn down_input(path: &Path) -> Result<Input, Error> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| Error::Utf8(path.to_path_buf()))?;
    let source = read(path)?;
    let split = header::split(&source, SQL_MARKER);

    if split.frontmatter.is_some() {
        return Err(Error::DownFrontmatter(path.to_path_buf()));
    }

    Input::new(file_name.to_owned(), split.body, path)
}

/// A scripted directory migration. Every Rust file in it is checked for
/// isolation; other files are left to the code that includes them.
fn rust_dir(dir: &Path, prefix: &str, kind: Kind) -> Result<(Header, Body), Error> {
    let module = dir.join(RUST_ROOT);
    let source = format!("{prefix}/{RUST_ROOT}");
    let mut root = None;

    if !module.is_file() {
        return Err(Error::Name(dir.to_path_buf()));
    }

    for (path, relative) in files(dir)? {
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }

        let logical = format!("{prefix}/{}", relative.join("/"));
        let depth = relative.len() - usize::from(relative.last().is_some_and(|f| f == RUST_ROOT));
        let header = rust_header(
            &path,
            &logical,
            Layout::Directory {
                depth,
                relative: &relative,
            },
        )?;

        if depth == 0 {
            root = Some(header);
        } else if header.frontmatter.is_some() {
            return Err(Error::HelperFrontmatter(path));
        }
    }

    let header = root.ok_or_else(|| Error::Name(dir.to_path_buf()))?;

    Ok((
        header,
        Body::Rust {
            module,
            source,
            kind,
            change: None,
        },
    ))
}

/// What `root` says of its Rust migration. A directory without `mod.rs` is
/// left to [`rust_dir`] to reject.
fn rust_root(root: &Path, logical: &str, name: &str) -> Result<Root, Error> {
    if !root.is_file() {
        return Ok(Root::default());
    }

    kind::root(logical, &read(root)?, &pascal(name))
}

/// A planned Rust migration: its root's header; its plan, whose steps are
/// `change` if `schema_change!` declares it, identifies it.
fn planned_body(
    root: &Path,
    module: &Path,
    file_name: &str,
    change: Option<Box<SchemaChange>>,
) -> Result<(Header, Body), Error> {
    let text = read(root)?;
    let header = header::split(&text, RUST_MARKER).header(root)?;
    let (module, source) = if module.is_dir() {
        (root.to_path_buf(), format!("{file_name}/{RUST_ROOT}"))
    } else {
        (module.to_path_buf(), file_name.to_owned())
    };

    Ok((
        header,
        Body::Rust {
            module,
            source,
            kind: Kind {
                planned: true,
                down: false,
            },
            change,
        },
    ))
}

/// The header of a scripted migration's Rust file, once its code is checked
/// for isolation.
fn rust_header(path: &Path, logical: &str, layout: Layout<'_>) -> Result<Header, Error> {
    let source = read(path)?;

    isolation::check(logical, &source, layout)?;

    header::split(&source, RUST_MARKER).header(path)
}
