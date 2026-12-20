//! Canonical checksum records for schema operations.
//!
//! Part of [`CHECKSUM_FORMAT`](super::CHECKSUM_FORMAT): every field is a
//! length-prefixed record in a fixed order, behind a tag naming its variant.
//! Changing any encoding changes applied checksums. From the first release
//! on, that requires a new format identity; before it, the change must be
//! declared as breaking in its commit. The exhaustive matches make every new
//! IR variant decide its encoding.

use rupa_core::ir::TableRef;
use rupa_core::schema::{
    BTree, ColumnDef, ColumnDefault, ColumnType, ForeignKey, Index, IndexKind, IndexPart,
    ReferentialAction, SchemaOp, Table,
};
use rupa_core::{Dialect, Generated, Value};
use sha2::Sha256;

mod comments;
mod constraints;
mod expr;
mod kinds;

use super::checksum::hash_field;

/// Writes canonical records into a running digest.
///
/// A DSL call is recorded as its lowering for `target`. Without a target
/// the encoder lowers nothing and only notes that it met a DSL call: the
/// digest of such a pass names no dialect, so it is discarded.
pub(super) struct Encoder<'h> {
    hash: &'h mut Sha256,
    target: Option<&'h dyn Dialect>,
    dsl: bool,
}

impl<'h> Encoder<'h> {
    pub(super) fn new(hash: &'h mut Sha256, target: Option<&'h dyn Dialect>) -> Self {
        Self {
            hash,
            target,
            dsl: false,
        }
    }

    /// Whether the encoded records reached a DSL call.
    pub(super) fn reached_dsl(&self) -> bool {
        self.dsl
    }
}

impl Encoder<'_> {
    pub(super) fn schema(&mut self, op: &SchemaOp) {
        match op {
            SchemaOp::CreateTable(table) => {
                self.str("create-table");
                self.table(table);
            }
            SchemaOp::DropTable(table) => {
                self.str("drop-table");
                self.table_ref(*table);
            }
            SchemaOp::RenameTable { table, to } => {
                self.str("rename-table");
                self.table_ref(*table);
                self.str(to);
            }
            SchemaOp::AddColumn { table, column } => {
                self.str("add-column");
                self.table_ref(*table);
                self.column(column);
                self.column_comment(column);
            }
            SchemaOp::DropColumn { table, column } => {
                self.str("drop-column");
                self.table_ref(*table);
                self.str(column);
            }
            SchemaOp::RenameColumn { table, from, to } => {
                self.str("rename-column");
                self.table_ref(*table);
                self.str(from);
                self.str(to);
            }
            SchemaOp::CreateIndex(index) => {
                self.str("create-index");
                self.index(index);
            }
            SchemaOp::DropIndex { table, name } => {
                self.str("drop-index");
                self.table_ref(*table);
                self.str(name);
            }
            SchemaOp::AddConstraint { table, constraint } => {
                self.str("add-constraint");
                self.table_ref(*table);
                self.constraint(constraint);
            }
            SchemaOp::DropConstraint { table, name, kind } => {
                self.str("drop-constraint");
                self.table_ref(*table);
                self.str(name);
                self.constraint_kind(*kind);
            }
            SchemaOp::CommentTable { table, comment } => {
                self.str("comment-table");
                self.table_ref(*table);
                self.opt(*comment);
            }
            SchemaOp::CommentColumn { table, column } => {
                self.str("comment-column");
                self.table_ref(*table);
                self.column(column);
                self.column_comment(column);
            }
        }
    }

    fn table(&mut self, definition: &Table) {
        let Table {
            table,
            columns,
            primary_key,
            foreign_keys,
            constraints,
            comment,
        } = definition;

        self.table_ref(*table);
        self.len(columns.len());

        for column in columns {
            self.column(column);
        }

        self.names(primary_key);
        self.len(foreign_keys.len());

        for foreign_key in foreign_keys {
            self.foreign_key(foreign_key);
        }

        self.table_constraints(constraints);
        self.table_comments(*comment, columns);
    }

    /// Everything of a column but its comment, which is recorded after the
    /// whole definition it belongs to.
    fn column(&mut self, column: &ColumnDef) {
        let ColumnDef {
            name,
            ty,
            nullable,
            generated,
            default,
            unique,
            comment: _,
        } = column;

        self.str(name);
        self.ty(*ty);
        self.flag(*nullable);
        self.str(match generated {
            None => "stored",
            Some(Generated::Identity) => "identity",
            Some(Generated::Database) => "database",
        });

        match default {
            None => self.str("no-default"),
            Some(ColumnDefault::Sql(sql)) => {
                self.str("sql-default");
                self.str(sql);
            }
            Some(ColumnDefault::Value(value)) => {
                self.str("value-default");
                self.value(value);
            }
        }

        self.flag(*unique);
    }

    fn ty(&mut self, ty: ColumnType) {
        match ty {
            ColumnType::Bool => self.str("bool"),
            ColumnType::SmallInt => self.str("smallint"),
            ColumnType::Int => self.str("int"),
            ColumnType::BigInt => self.str("bigint"),
            ColumnType::Real => self.str("real"),
            ColumnType::Double => self.str("double"),
            ColumnType::Decimal { precision, scale } => {
                self.str("decimal");
                self.len(precision.into());
                self.len(scale.into());
            }
            ColumnType::Text => self.str("text"),
            ColumnType::VarChar(n) => {
                self.str("varchar");
                self.len(n as usize);
            }
            ColumnType::Bytes => self.str("bytes"),
            ColumnType::VarBinary(n) => {
                self.str("varbinary");
                self.len(n as usize);
            }
            ColumnType::Binary(n) => {
                self.str("binary");
                self.len(n as usize);
            }
            ColumnType::Uuid => self.str("uuid"),
            ColumnType::Date => self.str("date"),
            ColumnType::Time => self.str("time"),
            ColumnType::Timestamp => self.str("timestamp"),
            ColumnType::TimestampTz => self.str("timestamptz"),
            ColumnType::Json => self.str("json"),
            ColumnType::Kind(spec) => {
                self.str("kind");
                self.spec(*spec);
            }
        }
    }

    /// Default literals. Values no dialect can write as a default are still
    /// recorded distinctly; validation rejects them before execution.
    fn value(&mut self, value: &Value) {
        match value {
            Value::Bool(b) => {
                self.str("bool");
                self.flag(*b);
            }
            Value::I16(n) => self.number("i16", &n.to_be_bytes()),
            Value::I32(n) => self.number("i32", &n.to_be_bytes()),
            Value::I64(n) => self.number("i64", &n.to_be_bytes()),
            Value::F32(n) => self.number("f32", &n.to_bits().to_be_bytes()),
            Value::F64(n) => self.number("f64", &n.to_bits().to_be_bytes()),
            Value::Text(text) => {
                self.str("text");
                self.str(text);
            }
            Value::Json(json) => {
                self.str("json");
                self.json(json);
            }
            other => {
                self.str("other");
                self.str(&format!("{other:?}"));
            }
        }
    }

    /// JSON in a canonical form of its own: object keys sorted, numbers by
    /// kind, independent of `serde_json`'s `preserve_order` or
    /// `arbitrary_precision` in the consuming build.
    fn json(&mut self, json: &serde_json::Value) {
        match json {
            serde_json::Value::Null => self.str("null"),
            serde_json::Value::Bool(b) => {
                self.str("bool");
                self.flag(*b);
            }
            serde_json::Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
                (Some(i), _, _) => self.number("int", &i.to_be_bytes()),
                (None, Some(u), _) => self.number("uint", &u.to_be_bytes()),
                (None, None, Some(f)) => self.number("float", &f.to_bits().to_be_bytes()),
                (None, None, None) => {
                    self.str("number");
                    self.str(&n.to_string());
                }
            },
            serde_json::Value::String(text) => {
                self.str("string");
                self.str(text);
            }
            serde_json::Value::Array(items) => {
                self.str("array");
                self.len(items.len());

                for item in items {
                    self.json(item);
                }
            }
            serde_json::Value::Object(map) => {
                let mut entries: Vec<_> = map.iter().collect();

                entries.sort_by(|a, b| a.0.cmp(b.0));
                self.str("object");
                self.len(entries.len());

                for (key, value) in entries {
                    self.str(key);
                    self.json(value);
                }
            }
        }
    }

    fn foreign_key(&mut self, foreign_key: &ForeignKey) {
        self.names(&foreign_key.columns);
        self.table_ref(foreign_key.references.table);
        self.names(foreign_key.references.columns);
        self.str(match foreign_key.on_delete {
            ReferentialAction::NoAction => "no-action",
            ReferentialAction::Restrict => "restrict",
            ReferentialAction::Cascade => "cascade",
            ReferentialAction::SetNull => "set-null",
        });
    }

    /// Column types are not part of an index's identity: they follow the
    /// entity the handles came from, as in `CREATE TABLE`. A B-tree, the
    /// kind every earlier index had, encodes as it always did; any other
    /// kind adds its whole rendering configuration. Expressions, a predicate
    /// and operator classes are appended last, only when present.
    fn index(&mut self, index: &Index) {
        self.str(index.name);
        self.table_ref(index.table);
        self.names(
            &index
                .columns()
                .map(|column| column.name)
                .collect::<Vec<_>>(),
        );
        self.flag(index.unique);

        if index.kind != BTree::METHOD {
            self.method(index.kind);
        }

        self.index_expressions(index);
        self.index_classes(index);
    }

    /// Where classed columns sit and each class's whole rendering
    /// configuration. An index without classes adds nothing, so it encodes
    /// as it did before classes existed.
    fn index_classes(&mut self, index: &Index) {
        let classes = || {
            index
                .parts
                .iter()
                .enumerate()
                .filter_map(|(position, part)| match part {
                    IndexPart::Column(column) => column.class.map(|class| (position, class)),
                    IndexPart::Expr(_) => None,
                })
        };
        let count = classes().count();

        if count == 0 {
            return;
        }

        self.str("operator-classes");
        self.len(count);

        for (position, class) in classes() {
            self.len(position);
            self.class(class);
        }
    }

    fn table_ref(&mut self, table: TableRef) {
        self.opt(table.schema);
        self.str(table.name);
    }

    fn names(&mut self, names: &[&str]) {
        self.len(names.len());

        for name in names {
            self.str(name);
        }
    }

    fn number(&mut self, tag: &str, bytes: &[u8]) {
        self.str(tag);
        hash_field(self.hash, bytes);
    }

    fn opt(&mut self, value: Option<&str>) {
        match value {
            Some(value) => {
                self.str("some");
                self.str(value);
            }
            None => self.str("none"),
        }
    }

    fn flag(&mut self, flag: bool) {
        self.str(if flag { "true" } else { "false" });
    }

    fn len(&mut self, len: usize) {
        hash_field(self.hash, &(len as u64).to_be_bytes());
    }

    fn str(&mut self, value: &str) {
        hash_field(self.hash, value.as_bytes());
    }
}
