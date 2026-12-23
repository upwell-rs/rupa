//! A planned column as a database reports it: its type spelled the way the
//! engine's catalog spells it, and what supplies its value.

use rupa_core::Generated;
use rupa_core::custom::{CustomKind, CustomType};
use rupa_core::dialect::DynDialect;
use rupa_core::schema::{ColumnDef, ColumnType, TypeRef};
use rupa_sql::RenderError;
use rupa_sql::ddl::CurrentType;

use super::keywords;
use super::label_bit::Kept;
use super::names::{Name, Qualified};
use super::parts::{Form, TypeUse, Written};
use crate::database::types;
use crate::{DatabaseColumn, DatabaseColumnType, Engine, Supplied};

/// `def`, which uses the type `uses`, as `engine` reports it once a plan
/// created it. One of a name that is no type a step made is of the type that
/// text is to `engine`.
pub(super) fn column(
    engine: Engine,
    def: &ColumnDef,
    uses: Option<&TypeUse>,
) -> Result<DatabaseColumn, RenderError> {
    let identity = def.generated == Some(Generated::Identity);
    let declared = match uses {
        Some(used) if engine == Engine::Postgres && used.form != Form::Set => used.spelling(),
        _ => declared(engine, def, uses)?,
    };
    let ty = match (named(def.ty), uses) {
        (Some((Form::One, custom)), None) if custom.is_by_name() => {
            types::column_type(engine, &declared)
        }
        _ => column_type(engine, def.ty, uses),
    };
    let supplied = if identity {
        Some(Supplied::Identity)
    } else {
        def.default.as_ref().map(|_| Supplied::Default)
    };

    Ok(DatabaseColumn {
        nullable: def.nullable && !identity,
        supplied,
        comment: comment(engine, def.comment),
        ..DatabaseColumn::new(def.name, declared, ty)
    })
}

/// The type `def` is declared with, with the labels `uses` has for it, as
/// `engine` spells it.
pub(super) fn declared(
    engine: Engine,
    def: &ColumnDef,
    uses: Option<&TypeUse>,
) -> Result<String, RenderError> {
    let current = |_| {
        uses.filter(|used| !used.labels.is_empty())
            .map(|used| CurrentType::Enum(used.labels.iter().map(String::as_str).collect()))
    };
    let rendered =
        rupa_sql::ddl::column_type_name(def, &DynDialect::new(engine.dialect()), &current)?;

    Ok(match engine {
        Engine::Postgres => postgres(&rendered),
        Engine::MySql => mysql(&rendered),
        Engine::Sqlite => rendered,
    })
}

/// A comment as `engine` keeps it: SQLite keeps none.
pub(super) fn comment(engine: Engine, comment: Option<&str>) -> Option<String> {
    comment
        .filter(|_| engine != Engine::Sqlite)
        .map(str::to_owned)
}

/// The enum or composite that `ty` is, or holds an array or a set of.
pub(super) fn named(ty: ColumnType) -> Option<(Form, &'static CustomType)> {
    let ColumnType::Custom(custom) = ty else {
        return None;
    };

    match custom.kind {
        CustomKind::Enum { .. } | CustomKind::Composite { .. } | CustomKind::Named => {
            Some((Form::One, custom))
        }
        CustomKind::Array {
            column: ColumnType::Custom(element),
            ..
        } => Some((Form::Array, element)),
        CustomKind::Set { of } => Some((Form::Set, of)),
        _ => None,
    }
}

/// The named type the column `def` is of, or holds an array or a set of,
/// with the labels it was declared with.
pub(super) fn uses(def: &ColumnDef) -> Option<TypeUse> {
    let (form, named) = named(def.ty)?;

    Some(TypeUse {
        ty: Name::from(TypeRef::from(named.name?)).into(),
        form,
        written: Some(Written {
            column: def.name,
            ty: def.ty,
        }),
        labels: named.labels().iter().map(|&l| l.to_owned()).collect(),
        kept: Kept::default(),
    })
}

impl TypeUse {
    /// The name of the type.
    pub(super) fn name(&self) -> Name<'_> {
        self.ty.ty()
    }

    /// How PostgreSQL spells the type of a column of this use.
    pub(super) fn spelling(&self) -> String {
        let mut out = String::new();

        if let Some(schema) = &self.ty.schema {
            out.push_str(&postgres_ident(schema));
            out.push('.');
        }

        out.push_str(&postgres_ident(&self.ty.name));

        if self.form == Form::Array {
            out.push_str("[]");
        }

        out
    }
}

/// The type `ty` stands for in a schema read from plans, which keeps what a
/// plan knows: an enum or composite with a PostgreSQL name is that type, by
/// the name `uses` has for it, an
/// enum without one, or any on MySQL, its labels, which are those of `uses`
/// if the enum has a name.
pub(super) fn column_type(
    engine: Engine,
    ty: ColumnType,
    uses: Option<&TypeUse>,
) -> DatabaseColumnType {
    let ColumnType::Custom(custom) = ty else {
        return DatabaseColumnType::Known(ty);
    };
    let labels = |declared: &[&str]| match uses {
        Some(used) => used.labels.clone(),
        None => declared.iter().map(|&label| label.to_owned()).collect(),
    };

    match (custom.kind, custom.name) {
        (CustomKind::Enum { labels: these }, None) => DatabaseColumnType::Enum(labels(these)),
        (CustomKind::Enum { labels: these }, _) if engine == Engine::MySql => {
            DatabaseColumnType::Enum(labels(these))
        }
        (CustomKind::Named, _) if engine == Engine::MySql => DatabaseColumnType::Enum(labels(&[])),
        (
            CustomKind::Enum { .. } | CustomKind::Composite { .. } | CustomKind::Named,
            Some(name),
        ) => {
            let declared = Name::from(TypeRef::from(name));
            let Qualified { schema, name } = uses.map_or(declared, TypeUse::name).into();

            DatabaseColumnType::Named { schema, name }
        }
        (CustomKind::Array { column, .. }, _) => {
            DatabaseColumnType::Array(Box::new(column_type(engine, column, uses)))
        }
        (CustomKind::Set { of }, _) => DatabaseColumnType::Set(labels(of.labels())),
        _ => DatabaseColumnType::Unknown,
    }
}

/// A built-in type rupa writes as `rendered`, as PostgreSQL's
/// `format_type` spells it.
fn postgres(rendered: &str) -> String {
    let (base, array) = rendered
        .strip_suffix("[]")
        .map_or((rendered, ""), |base| (base, "[]"));
    let lower = base.to_ascii_lowercase().replace(", ", ",");
    let spelled = match lower.as_str() {
        "time" => "time without time zone".to_owned(),
        "timestamp" => "timestamp without time zone".to_owned(),
        "timestamptz" => "timestamp with time zone".to_owned(),
        _ => match lower.strip_prefix("varchar") {
            Some(length) => format!("character varying{length}"),
            None => lower,
        },
    };

    spelled + array
}

/// `name` as PostgreSQL's `quote_ident` writes it: bare if it is a plain
/// lower-case name and no keyword, quoted otherwise.
pub(super) fn postgres_ident(name: &str) -> String {
    let mut chars = name.chars();
    let plain = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !keywords::is_quoted(name);

    if plain {
        name.to_owned()
    } else {
        format!("\"{}\"", name.replace('"', "\"\""))
    }
}

/// A type rupa writes as `rendered`, as MySQL's `COLUMN_TYPE` spells it:
/// in lower case without the character set, labels as written, and a
/// boolean as `tinyint(1)`.
fn mysql(rendered: &str) -> String {
    let rendered = rendered
        .split_once(" CHARACTER SET")
        .map_or(rendered, |(ty, _)| ty);

    if rendered == "BOOLEAN" {
        return "tinyint(1)".to_owned();
    }

    match rendered.split_once('(') {
        Some((kind @ ("ENUM" | "SET"), labels)) => {
            format!(
                "{}({}",
                kind.to_ascii_lowercase(),
                labels.replace("', '", "','")
            )
        }
        _ => rendered.to_ascii_lowercase().replace(", ", ","),
    }
}
