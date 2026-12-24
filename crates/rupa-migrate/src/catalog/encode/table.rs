//! The records of a table, its columns, foreign keys and indexes.

use rupa_core::Generated;
use rupa_core::schema::{
    BTree, ColumnDef, ColumnDefault, ColumnType, ForeignKey, Index, IndexKind, IndexPart,
    ReferentialAction, Table,
};

use super::Encoder;

impl Encoder<'_> {
    pub(super) fn table(&mut self, definition: &Table) {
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
    pub(super) fn column(&mut self, column: &ColumnDef) {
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
            Some(ColumnDefault::Sql(sql) | ColumnDefault::Verbatim(sql)) => {
                self.str("sql-default");
                self.str(sql);
            }
            Some(ColumnDefault::Value(value)) => {
                self.str("value-default");
                self.value(value);
            }
            Some(ColumnDefault::Now) => self.str("now-default"),
        }

        self.flag(*unique);
    }

    pub(super) fn ty(&mut self, ty: ColumnType) {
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
            ColumnType::Custom(ty) => self.custom(ty),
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
    pub(super) fn index(&mut self, index: &Index) {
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
}
