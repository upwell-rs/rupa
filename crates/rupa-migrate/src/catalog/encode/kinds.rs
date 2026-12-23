//! Canonical records for column kinds, index methods and operator classes:
//! their whole rendering configuration.

use rupa_core::SqlType;
use rupa_core::custom::{CustomKind, CustomType};
use rupa_core::schema::{
    ClassSupport, ColumnSpec, IndexMethod, IndexSupport, OperatorClass, TypeSupport,
};

use super::Encoder;

impl Encoder<'_> {
    /// A kind's rendering configuration, so changing any of it changes the
    /// checksum. The reason a dialect lacks a type is a diagnostic: rewording
    /// it does not change what is applied.
    pub(super) fn spec(&mut self, spec: ColumnSpec) {
        self.str(spec.name);

        for support in [spec.postgres, spec.mysql, spec.sqlite] {
            match support {
                TypeSupport::Named { name, args } => {
                    self.str("named");
                    self.str(name);
                    self.len(args.len());

                    for arg in args {
                        self.len(*arg as usize);
                    }
                }
                TypeSupport::Unsupported(_) => self.str("unsupported"),
            }
        }

        self.sql_type(spec.sql_type);
        self.flag(spec.bounded);
    }

    pub(super) fn method(&mut self, kind: IndexMethod) {
        self.str("using");
        self.str(kind.name);

        for support in [kind.postgres, kind.mysql, kind.sqlite] {
            match support {
                IndexSupport::Default => self.str("default"),
                IndexSupport::Using(method) => {
                    self.str("using-method");
                    self.str(method);
                }
                IndexSupport::Unsupported(_) => self.str("unsupported"),
            }
        }

        self.flag(kind.unique);
        self.flag(kind.multi_column);
    }

    /// A class's rendering configuration, including the kind it belongs to
    /// and the extension providing it. As for kinds, the reason a dialect
    /// lacks the class is a diagnostic and not recorded.
    pub(super) fn class(&mut self, class: OperatorClass) {
        self.str(class.name);
        self.str(class.kind);
        self.opt(class.extension);

        for support in [class.postgres, class.mysql, class.sqlite] {
            match support {
                ClassSupport::Default => self.str("default"),
                ClassSupport::Named(name) => {
                    self.str("named");
                    self.str(name);
                }
                ClassSupport::Unsupported(_) => self.str("unsupported"),
            }
        }
    }

    /// A value's SQL type, and all of one of the application's own.
    pub(super) fn sql_type(&mut self, ty: SqlType) {
        self.str(match ty {
            SqlType::Bool => "bool",
            SqlType::I16 => "i16",
            SqlType::I32 => "i32",
            SqlType::I64 => "i64",
            SqlType::F32 => "f32",
            SqlType::F64 => "f64",
            SqlType::Text => "text",
            SqlType::Bytes => "bytes",
            SqlType::Uuid => "uuid",
            SqlType::Date => "date",
            SqlType::Time => "time",
            SqlType::Timestamp => "timestamp",
            SqlType::TimestampTz => "timestamptz",
            SqlType::Json => "json",
            SqlType::Decimal => "decimal",
            SqlType::Custom(ty) => return self.custom(ty),
        });
    }

    /// A type of one's own: its PostgreSQL name, and what it stores.
    pub(super) fn custom(&mut self, ty: &CustomType) {
        self.str("custom");

        match ty.name {
            None => self.str("unnamed"),
            Some(name) => {
                self.str("named");
                self.opt(name.schema());
                self.str(name.name());
            }
        }

        match ty.kind {
            CustomKind::Enum { labels } => {
                self.str("enum");
                self.names(labels);
            }
            CustomKind::Composite { fields } => {
                self.str("composite");
                self.len(fields.len());

                for field in fields {
                    self.str(field.name);
                    self.ty(field.column_type);
                }
            }
            CustomKind::Array { column, .. } => {
                self.str("array");
                self.ty(column);
            }
            CustomKind::Set { of } => {
                self.str("set");
                self.custom(of);
            }
            CustomKind::Named => self.str("by_name"),
            other => {
                self.str("other");
                self.str(&format!("{other:?}"));
            }
        }
    }
}
