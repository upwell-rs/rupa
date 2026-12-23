//! `up { .. }` and `down { .. }`: the steps in order, with the ends of
//! transactions between them.

use proc_macro2::Span;
use syn::ext::IdentExt as _;
use syn::parse::ParseStream;
use syn::{Attribute, Ident, LitStr, Token, braced};

use crate::copied::{EntityAttributes, Split, Target, doc_text};
use crate::name;
use crate::step::{CreateIndex, Step, TypeKind};
use crate::{table, types};

/// The steps every body takes, for an error.
const STEPS: &str = "expected `create_table`, `alter_table`, `rename_table`, `drop_table`, \
                     `create_index`, `create_unique_index`, `drop_index`, `add_unique`, \
                     `create_type`, `alter_type`, `rename_type`, `drop_type`, `transaction` or \
                     `sql`";

/// The steps of one direction of a migration.
#[non_exhaustive]
pub struct Body {
    /// The steps, each one operation of the plan.
    pub steps: Vec<Step>,
    /// Where each step is written, as many as `steps`: the word that names
    /// it, such as `add` for a change of `alter_table`. A commit has that of
    /// the step after it.
    pub spans: Vec<Span>,
    /// What the steps say about generated code, by position. A `down` has
    /// none.
    pub attributes: Vec<EntityAttributes>,
}

/// Which way a body goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Up,
    Down,
}

/// Whether the columns of an index are unique.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Uniqueness {
    Plain,
    Unique,
}

/// A body being read.
pub(crate) struct Builder {
    direction: Direction,
    steps: Vec<Step>,
    spans: Vec<Span>,
    /// The word of the step being read.
    at: Span,
    attributes: Vec<EntityAttributes>,
    created: Vec<(Ident, TypeKind)>,
    /// Whether a transaction ends before the next step.
    boundary: bool,
}

impl Body {
    /// Reads the steps between the braces of `up` or `down`.
    pub(crate) fn parse(input: ParseStream<'_>, direction: Direction) -> syn::Result<Self> {
        let mut builder = Builder {
            direction,
            steps: Vec::new(),
            spans: Vec::new(),
            at: Span::call_site(),
            attributes: Vec::new(),
            created: Vec::new(),
            boundary: false,
        };

        while !input.is_empty() {
            let attributes = input.call(Attribute::parse_outer)?;
            let step = input.call(Ident::parse_any)?;

            if step == "transaction" {
                builder.transaction(input, &step, &attributes)?;
            } else {
                builder.step(input, &step, attributes)?;
            }
        }

        Ok(Self {
            steps: builder.steps,
            spans: builder.spans,
            attributes: builder.attributes,
        })
    }
}

impl Builder {
    /// Says that the steps from here on are written at `word`.
    pub(crate) fn at(&mut self, word: &Ident) {
        self.at = word.span();
    }

    /// Adds `step`, after the end of a transaction if one is due.
    pub(crate) fn push(&mut self, step: Step) {
        if self.boundary && !self.steps.is_empty() {
            self.steps.push(Step::Commit);
            self.spans.push(self.at);
        }

        self.boundary = false;
        self.steps.push(step);
        self.spans.push(self.at);
    }

    /// Keeps what `split` says about the generated code of `target`, which
    /// has that name after the steps so far.
    pub(crate) fn describe(&mut self, target: Target, split: Split) -> syn::Result<()> {
        let Split { docs, copied, .. } = split;

        if self.direction == Direction::Down {
            return match copied.first() {
                Some(attribute) => Err(syn::Error::new_spanned(
                    attribute,
                    "an attribute for generated code belongs in `up`: code is generated from the \
                     migrations as they are applied",
                )),
                None => Ok(()),
            };
        }

        if docs.is_some() || !copied.is_empty() {
            self.attributes.push(EntityAttributes {
                after: self.steps.len(),
                span: self.at,
                target,
                docs,
                attributes: copied,
            });
        }

        Ok(())
    }

    /// The Rust types created so far.
    pub(crate) fn created(&self) -> &[(Ident, TypeKind)] {
        &self.created
    }

    /// Makes `ident` usable as a column's type from here on.
    pub(crate) fn declare(&mut self, ident: Ident, kind: TypeKind) {
        self.created.push((ident, kind));
    }

    fn transaction(
        &mut self,
        input: ParseStream<'_>,
        at: &Ident,
        attributes: &[Attribute],
    ) -> syn::Result<()> {
        let block;

        if self.direction == Direction::Down {
            return Err(syn::Error::new(
                at.span(),
                "a `down` runs in one transaction",
            ));
        }

        only_docs(attributes, at)?;
        braced!(block in input);
        self.boundary = true;

        while !block.is_empty() {
            let attributes = block.call(Attribute::parse_outer)?;
            let step = block.call(Ident::parse_any)?;

            if step == "transaction" {
                return Err(syn::Error::new(
                    step.span(),
                    "a transaction can't hold another; end this block first",
                ));
            }

            self.step(&block, &step, attributes)?;
        }

        self.boundary = true;

        end_block(input)
    }

    fn step(
        &mut self,
        input: ParseStream<'_>,
        at: &Ident,
        attributes: Vec<Attribute>,
    ) -> syn::Result<()> {
        let step = at.to_string();

        self.at(at);

        match step.as_str() {
            "create_table" => return table::create(self, input, attributes),
            "alter_table" => return table::alter(self, input, attributes),
            "create_type" => return types::create(self, input, attributes),
            _ => only_docs(&attributes, at)?,
        }

        let simple = match step.as_str() {
            "alter_type" => return types::alter(self, input),
            "drop_table" => Step::DropTable(name::object(input)?),
            "rename_table" => Step::RenameTable {
                table: name::object(input)?,
                to: to(input, name::quoted)?,
            },
            "create_index" => Step::CreateIndex(index(input, Uniqueness::Plain)?),
            "create_unique_index" => Step::CreateIndex(index(input, Uniqueness::Unique)?),
            "drop_index" => Step::DropIndex {
                name: name::quoted(input)?,
                table: on(input)?,
            },
            "add_unique" => {
                let CreateIndex {
                    name,
                    table,
                    columns,
                    ..
                } = index(input, Uniqueness::Unique)?;

                Step::AddUnique {
                    name,
                    table,
                    columns,
                }
            }
            "rename_type" => Step::RenameType {
                kind: types::kind(input)?,
                ty: name::object(input)?,
                to: to(input, name::quoted)?,
            },
            "drop_type" => Step::DropType {
                kind: types::kind(input)?,
                ty: name::object(input)?,
            },
            "sql" => Step::Sql(input.parse()?),
            _ => {
                return Err(syn::Error::new(
                    at.span(),
                    format!("unknown step `{step}`; {STEPS}"),
                ));
            }
        };

        input.parse::<Token![;]>()?;
        self.push(simple);

        Ok(())
    }
}

/// Reads `to` and the new name, which `name` reads.
pub(crate) fn to(
    input: ParseStream<'_>,
    name: fn(ParseStream<'_>) -> syn::Result<LitStr>,
) -> syn::Result<LitStr> {
    word(input, "to")?;

    name(input)
}

/// Reads the `;` a block may end with.
pub(crate) fn end_block(input: ParseStream<'_>) -> syn::Result<()> {
    input.parse::<Option<Token![;]>>().map(|_| ())
}

/// Refuses every attribute of the step `at` but doc comments.
pub(crate) fn only_docs(attributes: &[Attribute], at: &Ident) -> syn::Result<()> {
    for attribute in attributes {
        if !doc_text(attribute)? {
            return Err(syn::Error::new_spanned(
                attribute,
                format!("`{at}` takes no attributes"),
            ));
        }
    }

    Ok(())
}

/// Reads `"name" on "table" (a, b)`.
fn index(input: ParseStream<'_>, uniqueness: Uniqueness) -> syn::Result<CreateIndex> {
    let name = name::quoted(input)?;
    let table = on(input)?;
    let columns = table::columns(input)?;

    Ok(CreateIndex {
        name,
        table,
        columns,
        unique: uniqueness == Uniqueness::Unique,
    })
}

/// Reads `on` and a table.
fn on(input: ParseStream<'_>) -> syn::Result<name::ObjectName> {
    word(input, "on")?;

    name::object(input)
}

/// Reads the word `expected`.
fn word(input: ParseStream<'_>, expected: &str) -> syn::Result<()> {
    let refused = |at| syn::Error::new(at, format!("expected `{expected}`"));
    let found: Ident = input
        .parse()
        .map_err(|error: syn::Error| refused(error.span()))?;

    match found == expected {
        true => Ok(()),
        false => Err(refused(found.span())),
    }
}
