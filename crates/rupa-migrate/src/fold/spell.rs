//! A planned column as a database reports it: its type spelled the way the
//! engine's catalog spells it, and what supplies its value.

use rupa_core::Generated;
use rupa_core::custom::{CustomKind, CustomType};
use rupa_core::dialect::DynDialect;
use rupa_core::schema::{ColumnDef, ColumnType, TypeRef};
use rupa_sql::RenderError;

use super::names::{Name, Space};
use super::state::TypeUse;
use crate::{DatabaseColumn, DatabaseColumnType, Engine, Supplied};

/// `def` as `engine` reports it once a plan created it.
pub(super) fn column(engine: Engine, def: &ColumnDef) -> Result<DatabaseColumn, RenderError> {
    let identity = def.generated == Some(Generated::Identity);
    let declared = match (engine, uses(def.ty)) {
        (Engine::Postgres, Some(used)) => used.spelling(),
        _ => {
            let rendered =
                rupa_sql::ddl::column_type_name(def, &DynDialect::new(engine.dialect()))?;

            match engine {
                Engine::Postgres => postgres(&rendered),
                Engine::MySql => mysql(&rendered),
                Engine::Sqlite => rendered,
            }
        }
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
        ..DatabaseColumn::new(def.name, declared, column_type(engine, def.ty))
    })
}

/// A comment as `engine` keeps it: SQLite keeps none.
pub(super) fn comment(engine: Engine, comment: Option<&str>) -> Option<String> {
    comment
        .filter(|_| engine != Engine::Sqlite)
        .map(str::to_owned)
}

/// The named type a column of `ty` is of, or holds an array of.
pub(super) fn uses(ty: ColumnType) -> Option<TypeUse> {
    let ColumnType::Custom(custom) = ty else {
        return None;
    };

    match custom.kind {
        CustomKind::Enum { .. } | CustomKind::Composite { .. } => named(custom),
        CustomKind::Array {
            column: ColumnType::Custom(element),
            ..
        } => named(element).map(|element| TypeUse {
            array: true,
            ..element
        }),
        _ => None,
    }
}

/// The use of `custom` itself, if it has a PostgreSQL name.
fn named(custom: &CustomType) -> Option<TypeUse> {
    let name = custom.name?;

    Some(TypeUse {
        schema: name.schema().map(str::to_owned),
        name: name.name().to_owned(),
        array: false,
    })
}

impl TypeUse {
    /// The name of the type.
    pub(super) fn name(&self) -> Name<'_> {
        Name {
            space: Space::Type,
            schema: self.schema.as_deref(),
            name: &self.name,
        }
    }

    /// Whether it is a use of `ty`.
    pub(super) fn is(&self, ty: TypeRef) -> bool {
        self.name().is(Engine::Postgres, ty.into())
    }

    /// How PostgreSQL spells the type of a column of this use.
    pub(super) fn spelling(&self) -> String {
        let mut out = String::new();

        if let Some(schema) = &self.schema {
            out.push_str(&postgres_ident(schema));
            out.push('.');
        }

        out.push_str(&postgres_ident(&self.name));

        if self.array {
            out.push_str("[]");
        }

        out
    }
}

/// The type `ty` stands for in a schema read from plans, which keeps what a
/// plan knows: an enum or composite with a PostgreSQL name is that type, an
/// enum without one, or any on MySQL, its labels.
fn column_type(engine: Engine, ty: ColumnType) -> DatabaseColumnType {
    let ColumnType::Custom(custom) = ty else {
        return DatabaseColumnType::Known(ty);
    };
    let labels = |labels: &[&str]| labels.iter().map(|label| (*label).to_owned()).collect();

    match (custom.kind, custom.name) {
        (CustomKind::Enum { labels: these }, None) => DatabaseColumnType::Enum(labels(these)),
        (CustomKind::Enum { labels: these }, _) if engine == Engine::MySql => {
            DatabaseColumnType::Enum(labels(these))
        }
        (CustomKind::Enum { .. } | CustomKind::Composite { .. }, Some(name)) => {
            DatabaseColumnType::Named {
                schema: name.schema().map(str::to_owned),
                name: name.name().to_owned(),
            }
        }
        (CustomKind::Array { column, .. }, _) => {
            DatabaseColumnType::Array(Box::new(column_type(engine, column)))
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
/// lower-case name, quoted otherwise.
fn postgres_ident(name: &str) -> String {
    let mut chars = name.chars();
    let plain = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');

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
