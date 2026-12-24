//! What the foreign keys of SQLite reference, which it keeps as written.

use crate::DatabaseTable;

/// Writes every foreign key's table and columns as they are declared, and
/// names the primary key where a key leaves the columns out: SQLite reports
/// the reference as it was written, in any case.
pub(crate) fn resolve_references(tables: &mut [DatabaseTable]) {
    for at in 0..tables.len() {
        let mut foreign_keys = std::mem::take(&mut tables[at].foreign_keys);

        for foreign_key in &mut foreign_keys {
            let Some(referenced) = tables
                .iter()
                .find(|table| table.name.eq_ignore_ascii_case(&foreign_key.table))
            else {
                continue;
            };

            foreign_key.table.clone_from(&referenced.name);

            if foreign_key.references.is_empty() {
                foreign_key.references.clone_from(&referenced.primary_key);
            }

            for column in &mut foreign_key.references {
                if let Some(declared) = referenced
                    .columns
                    .iter()
                    .find(|declared| declared.name.eq_ignore_ascii_case(column))
                {
                    column.clone_from(&declared.name);
                }
            }
        }

        tables[at].foreign_keys = foreign_keys;
    }
}
