//! Reading the files of a directory into [`Artifact`]s.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rupa_migrate::{Policy, SchemaEffect, Version, VersionScheme};

use super::super::Error;
use super::super::header::{self, Header};
use super::super::isolation::{self, Layout};
use super::super::kind::{self, Kind};
use super::super::render::pascal;
use super::name::{self, Entry};

const SQL_MARKER: &str = "--";
const RUST_MARKER: &str = "//!";
const RUST_ROOT: &str = "mod.rs";

/// One discovered migration: its metadata and how it executes.
#[derive(Debug)]
pub(in crate::migrations) struct Artifact {
    pub(in crate::migrations) version: Version,
    pub(in crate::migrations) name: String,
    pub(in crate::migrations) description: String,
    pub(in crate::migrations) documented: bool,
    pub(in crate::migrations) policy: Policy,
    pub(in crate::migrations) schema: SchemaEffect,
    /// Whether it is a snapshot rather than an incremental.
    pub(in crate::migrations) snapshot: bool,
    pub(in crate::migrations) body: Body,
}

/// How a discovered migration executes.
#[derive(Debug)]
pub(in crate::migrations) enum Body {
    /// A planned script; its inputs are the executed SQL and, when a
    /// `.down.sql` file pairs with it, the down script. `first_line` is the
    /// line of the file the executed SQL starts on, after its header.
    Sql {
        up: Input,
        down: Option<Input>,
        #[cfg_attr(
            not(feature = "schema"),
            expect(dead_code, reason = "only schema generation reads the SQL")
        )]
        first_line: u32,
    },
    /// A compiled module rooted at `module`, whose code is never hashed: a
    /// planned migration is identified by its plan and a scripted one by its
    /// metadata. `source` is the root's logical path, shown in reports.
    /// `kind.down` marks a scripted migration whose impl defines `down`.
    Rust {
        module: PathBuf,
        source: String,
        kind: Kind,
    },
}

/// A logical SQL input path and its hashed contents.
#[derive(Debug)]
pub(in crate::migrations) struct Input {
    pub(in crate::migrations) path: String,
    pub(in crate::migrations) contents: String,
}

impl Input {
    /// Applies the runtime catalog's input rules at build time, so a malformed
    /// entry fails the build instead of every later `catalog()` call.
    fn new(path: String, contents: &str, source: &Path) -> Result<Self, Error> {
        if path.split('/').any(|c| c.contains([':', '\\'])) {
            return Err(Error::InputPath(path));
        }

        if contents.replace("\r\n", "\n").contains('\r') {
            return Err(Error::CarriageReturn(source.to_path_buf()));
        }

        Ok(Self {
            path,
            contents: contents.to_owned(),
        })
    }
}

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

pub(in crate::migrations) fn entries(dir: &Path) -> Result<Vec<PathBuf>, Error> {
    let io = |source| Error::Io {
        path: dir.to_path_buf(),
        source,
    };
    let mut paths = Vec::new();

    for entry in fs::read_dir(dir).map_err(io)? {
        let path = entry.map_err(io)?.path();
        let hidden = path
            .file_name()
            .is_some_and(|n| n.as_encoded_bytes().starts_with(b"."));

        if hidden {
            continue;
        }

        if fs::symlink_metadata(&path)
            .map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })?
            .is_symlink()
        {
            return Err(Error::Symlink(path));
        }

        paths.push(path);
    }

    paths.sort();

    Ok(paths)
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
    let kind = match entry {
        Entry::RustFile(_) | Entry::RustDir(_) => rust_kind(&root, file_name, &name)?,
        Entry::Sql(_) | Entry::SqlDown => Kind::default(),
    };
    if snapshot && kind.down {
        return Err(Error::SnapshotDown(root));
    }

    let (header, body) = match entry {
        Entry::Sql(_) | Entry::SqlDown => {
            let source = read(path)?;
            let split = header::split(&source, SQL_MARKER);
            let up = Input::new(file_name.to_owned(), split.body, path)?;
            let first_line = first_line(&source, split.body);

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
            planned_body(&root, path, file_name)?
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
                },
            )
        }
        Entry::RustDir(_) => rust_dir(path, file_name, kind)?,
    };
    let documented = header.description.is_some();
    let description = header.description.unwrap_or_else(|| name.replace('_', " "));
    let frontmatter = header.frontmatter.unwrap_or_default();

    Ok(Artifact {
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

/// The line of `source` that `body`, its end, starts on.
fn first_line(source: &str, body: &str) -> u32 {
    let header = &source[..source.len() - body.len()];
    let lines = header.bytes().filter(|&byte| byte == b'\n').count();

    u32::try_from(lines).map_or(u32::MAX, |lines| lines.saturating_add(1))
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
        },
    ))
}

/// How the Rust migration rooted at `root` executes. A directory without
/// `mod.rs` is left to [`rust_dir`] to reject.
fn rust_kind(root: &Path, logical: &str, name: &str) -> Result<Kind, Error> {
    if !root.is_file() {
        return Ok(Kind::default());
    }

    kind::kind(logical, &read(root)?, &pascal(name))
}

/// A planned Rust migration: its root's header; its plan identifies it.
fn planned_body(root: &Path, module: &Path, file_name: &str) -> Result<(Header, Body), Error> {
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

/// Every regular file below `dir`, with its path components relative to `dir`.
fn files(dir: &Path) -> Result<Vec<(PathBuf, Vec<String>)>, Error> {
    let mut found = Vec::new();
    let mut pending = vec![(dir.to_path_buf(), Vec::new())];

    while let Some((current, relative)) = pending.pop() {
        for path in entries(&current)? {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| Error::Utf8(path.clone()))?
                .to_owned();
            let mut components = relative.clone();

            components.push(name);

            if path.is_dir() {
                pending.push((path, components));
            } else {
                found.push((path, components));
            }
        }
    }

    found.sort_by(|a, b| a.1.cmp(&b.1));

    Ok(found)
}

fn read(path: &Path) -> Result<String, Error> {
    let bytes = fs::read(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;

    String::from_utf8(bytes).map_err(|_| Error::Utf8(path.to_path_buf()))
}
