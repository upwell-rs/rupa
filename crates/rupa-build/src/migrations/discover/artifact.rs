//! A discovered migration.

use std::path::{Path, PathBuf};

use rupa_migrate::{Policy, SchemaEffect, Version};
use rupa_schema_syntax::SchemaChange;

use super::super::Error;
use super::super::kind::Kind;

/// One discovered migration: its metadata and how it executes.
#[derive(Debug)]
pub(in crate::migrations) struct Artifact {
    /// The file that holds it: its script, or the root of its module.
    #[cfg_attr(
        not(feature = "schema"),
        expect(dead_code, reason = "only schema generation names it")
    )]
    pub(in crate::migrations) file: PathBuf,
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
    /// `kind.down` marks a scripted migration whose impl defines `down`, and
    /// `change` holds the steps of a planned one written with
    /// `schema_change!`.
    Rust {
        module: PathBuf,
        source: String,
        kind: Kind,
        change: Option<Box<SchemaChange>>,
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
    pub(super) fn new(path: String, contents: &str, source: &Path) -> Result<Self, Error> {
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
