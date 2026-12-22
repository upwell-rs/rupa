//! What the server reports of a table's columns, and the parts of a
//! definition a restated column replaces.

use rupa_core::{DialectId, Value};

use super::super::rename::quoted;
use crate::labels::{self, Labelled};
use crate::quote::literal;
use crate::{EnumColumnKind, LabelRename};

/// A column of a table as `information_schema` reports it.
#[derive(Debug)]
pub(super) struct Reported {
    pub(super) name: String,
    pub(super) ty: String,
    extra: String,
}

impl Reported {
    /// A row of [`COLUMNS`](super::COLUMNS); `None` if it can't be read.
    pub(super) fn read(row: Vec<Value>) -> Option<Self> {
        match <[Value; 3]>::try_from(row) {
            Ok([Value::Text(name), Value::Text(ty), Value::Text(extra)]) => {
                Some(Self { name, ty, extra })
            }
            _ => None,
        }
    }

    /// Whether the column is an `ENUM` or a `SET`; `None` if it is neither.
    pub(super) fn kind(&self) -> Option<EnumColumnKind> {
        labels::kind(&self.ty).map(|(kind, _)| kind)
    }

    /// Whether the server computes the column, so that no row is updated.
    pub(super) fn is_generated(&self) -> bool {
        self.extra.contains("VIRTUAL GENERATED") || self.extra.contains("STORED GENERATED")
    }

    /// Whether an update of the row sets the column by itself.
    pub(super) fn follows_updates(&self) -> bool {
        self.extra
            .to_ascii_lowercase()
            .contains("on update current_timestamp")
    }
}

/// The quoted name and the type of the column `name`, from its line in the
/// `CREATE TABLE` the server reports, which writes each column on its own
/// and escapes line breaks.
pub(super) fn definition<'c>(create: &'c str, name: &str) -> Option<(&'c str, Labelled<'c>)> {
    create.lines().map(str::trim_start).find_map(|line| {
        let (ident, rest) = quoted(line)?;

        if ident != name {
            return None;
        }

        let own = &line[..line.len() - rest.len()];
        let mut found = labels::parse(rest.trim_start())?;

        found.rest = found.rest.strip_suffix(',').unwrap_or(found.rest);

        Some((own, found))
    })
}

/// `rest` of a definition with the label `from` in its default replaced by
/// `to`. The default is the first literal, before any comment, written as
/// `DEFAULT 'a'` or `DEFAULT (_utf8mb4'a')`; another expression is kept.
pub(super) fn renamed_default(
    rest: &str,
    LabelRename { from, to }: LabelRename,
    kind: EnumColumnKind,
) -> String {
    let unchanged = || rest.to_owned();
    let Some(at) = rest.find('\'') else {
        return unchanged();
    };
    let (before, input) = rest.split_at(at);
    let plain = before.ends_with(" DEFAULT ");
    let expression = before
        .rsplit_once(" DEFAULT (")
        .is_some_and(|(_, charset)| {
            charset.is_empty() || (charset.starts_with('_') && !charset.contains(' '))
        });
    let Some((default, after)) =
        labels::literal(input).filter(|(_, after)| plain || (expression && after.starts_with(')')))
    else {
        return unchanged();
    };
    let renamed = |label| if label == from { to } else { label };
    let default = match kind {
        EnumColumnKind::Enum => renamed(default.as_str()).to_owned(),
        EnumColumnKind::Set => {
            let labels: Vec<_> = default.split(',').map(renamed).collect();

            labels.join(",")
        }
    };

    format!("{before}{}{after}", literal(&default, DialectId::MySql))
}
