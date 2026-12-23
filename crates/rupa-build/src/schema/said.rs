//! What the migrations say of the generated code: the documentation and
//! attributes of `schema_change!`, looked up for each item made.

use rupa_migrate::{
    DatabaseSchema, DatabaseTable, DatabaseType, DatabaseTypeKind, DeclaredAttributes,
    DeclaredItem, Engine,
};

use super::resolve::{label, qualified, type_key};
use super::retype::{Same, is_named, position};
use super::text::{Derive, Given, Site};
use super::warning::Warning;
use super::{Capabilities, SchemaError, text};

/// How errors name where the attributes come from.
const SOURCE: &str = "MigrationInfo::entity_attributes";

/// What the migrations say of one table, column, type, variant or field.
#[derive(Debug, Clone)]
struct Entry {
    of: DeclaredItem,
    /// The table or type, as the options name it.
    key: String,
    /// The column, label or field, unless it is of the whole.
    member: Option<String>,
    docs: Option<String>,
    attributes: Vec<String>,
}

/// Everything the migrations say, in their order.
#[derive(Debug, Clone, Default)]
pub(super) struct Said(Vec<Entry>);

/// What the migrations say of one item, field or variant.
#[derive(Debug, Clone, Default)]
pub(super) struct Own<'a> {
    /// The lines of its documentation, as Markdown.
    pub(super) docs: Vec<&'a str>,
    /// The derives of a type.
    pub(super) derives: Vec<Derive>,
    /// The other attributes.
    pub(super) attributes: Vec<String>,
    /// The capabilities of a table, if they name any.
    pub(super) capabilities: Option<Capabilities>,
}

impl Own<'_> {
    /// Whether anything but documentation is said.
    pub(super) const fn has_attributes(&self) -> bool {
        !self.derives.is_empty() || !self.attributes.is_empty() || self.capabilities.is_some()
    }
}

impl Said {
    /// Adds what one history says, after what is there, under the names
    /// `schema` has. Returns a warning for each table, column or type that
    /// `schema` doesn't have.
    pub(super) fn add(
        &mut self,
        more: Vec<DeclaredAttributes>,
        schema: &DatabaseSchema,
    ) -> Vec<Warning> {
        let mut warnings = Vec::new();

        for mut said in more {
            match place(schema, &mut said) {
                Some((key, member)) => self.0.push(Entry {
                    of: said.of,
                    key,
                    member,
                    docs: said.docs,
                    attributes: said.attributes,
                }),
                None => warnings.push(Warning::AttributesGone { item: name(&said) }),
            }
        }

        warnings
    }

    /// What is said of the table `label`.
    pub(super) fn table(&self, label: &str) -> Result<Own<'_>, SchemaError> {
        self.item(DeclaredItem::Table, &[label], Site::table(SOURCE, label))
    }

    /// What is said of the enum or composite of the types `keys`, the first
    /// of which names it in an error.
    pub(super) fn types(&self, keys: &[&str]) -> Result<Own<'_>, SchemaError> {
        let name = keys.first().copied().unwrap_or_default();

        self.item(DeclaredItem::Type, keys, Site::named_type(SOURCE, name))
    }

    /// What is said of `column` of the table `label`.
    pub(super) fn column(&self, label: &str, column: &str) -> Result<Own<'_>, SchemaError> {
        let site = Site::column(SOURCE, label, column);

        self.member(DeclaredItem::Table, &[label], column, site)
    }

    /// What is said of the label or field `member` of the types `keys`.
    pub(super) fn type_member(&self, keys: &[&str], member: &str) -> Result<Own<'_>, SchemaError> {
        let name = keys.first().copied().unwrap_or_default();
        let site = Site::named_type(SOURCE, name);

        self.member(DeclaredItem::Type, keys, member, site)
    }

    fn item(
        &self,
        of: DeclaredItem,
        keys: &[&str],
        site: Site<'_>,
    ) -> Result<Own<'_>, SchemaError> {
        let mut own = Own::default();

        for entry in self.entries(of, keys, None) {
            own.document(entry);

            for source in &entry.attributes {
                own.give(of, site, source)?;
            }
        }

        Ok(own)
    }

    fn member(
        &self,
        of: DeclaredItem,
        keys: &[&str],
        member: &str,
        site: Site<'_>,
    ) -> Result<Own<'_>, SchemaError> {
        let mut own = Own::default();

        for entry in self.entries(of, keys, Some(member)) {
            own.document(entry);

            for source in &entry.attributes {
                own.attributes.push(text::attributes(site, source)?);
            }
        }

        Ok(own)
    }

    fn entries(
        &self,
        of: DeclaredItem,
        keys: &[&str],
        member: Option<&str>,
    ) -> impl Iterator<Item = &Entry> {
        self.0.iter().filter(move |entry| {
            entry.of == of
                && entry.member.as_deref() == member
                && keys.contains(&entry.key.as_str())
        })
    }
}

impl<'a> Own<'a> {
    /// Takes the documentation of `entry`, if it has any, instead of what an
    /// earlier one gave.
    fn document(&mut self, entry: &'a Entry) {
        if let Some(docs) = &entry.docs {
            self.docs = docs.lines().collect();
        }
    }

    /// Adds the attributes in `source`, given to a table or type.
    fn give(&mut self, of: DeclaredItem, site: Site<'_>, source: &str) -> Result<(), SchemaError> {
        for given in text::given(site, source)? {
            match given {
                Given::Derives(derives) => self.derives.extend(derives),
                Given::Capabilities(named) if of == DeclaredItem::Table => {
                    self.capabilities = Some(named);
                }
                Given::Capabilities(_) => {
                    return Err(SchemaError::ReservedAttribute("entity".to_owned()));
                }
                Given::Other(attribute) => self.attributes.push(attribute),
            }
        }

        Ok(())
    }
}

/// How options name what `said` is of in `schema`, and its member, if
/// `schema` has them. The member can be taken out of `said` then. Only PostgreSQL keeps types to look in, so another
/// engine is taken to have them.
fn place(
    schema: &DatabaseSchema,
    said: &mut DeclaredAttributes,
) -> Option<(String, Option<String>)> {
    let engine = schema.engine;
    let wanted = (said.schema.as_deref(), said.name.as_str());
    let of_table = |table: &DatabaseTable, same: Same| {
        is_named((table.schema.as_deref(), &table.name), wanted, same)
    };
    let of_type =
        |ty: &DatabaseType, same: Same| is_named((ty.schema.as_deref(), &ty.name), wanted, same);

    if said.of == DeclaredItem::Table {
        let table = &schema.tables[position(engine, &schema.tables, of_table)?];
        let member = match &said.member {
            Some(member) => {
                let at = position(engine, &table.columns, |own, same| same(&own.name, member))?;

                Some(table.columns[at].name.clone())
            }
            None => None,
        };

        return Some((label(table), member));
    }

    if engine != Engine::Postgres {
        let key = qualified(said.schema.as_deref(), &said.name).into_owned();

        return Some((key, said.member.take()));
    }

    let ty = &schema.types[position(engine, &schema.types, of_type)?];
    let has = |member: &String| match &ty.kind {
        DatabaseTypeKind::Enum(labels) => labels.contains(member),
        DatabaseTypeKind::Composite(fields) => fields.iter().any(|field| field.name == *member),
        _ => false,
    };

    said.member
        .as_ref()
        .is_none_or(has)
        .then(|| (type_key(ty).into_owned(), said.member.take()))
}

/// What `said` is of, for a warning.
fn name(said: &DeclaredAttributes) -> String {
    let key = qualified(said.schema.as_deref(), &said.name);

    match &said.member {
        Some(member) => format!("{key}.{member}"),
        None => key.into_owned(),
    }
}
