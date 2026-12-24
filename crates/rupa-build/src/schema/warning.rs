//! What generating a schema warns of.

use thiserror::Error;

/// Something to check about the generated types, which doesn't stop the
/// build.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum Warning {
    /// A planned Rust migration is left out.
    #[error(
        "{migration}: the planned migration is ignored, so what it changes is missing from the \
         generated types"
    )]
    PlannedIgnored {
        /// The migration.
        migration: String,
    },
    /// The schema no longer has a column of an enum.
    #[error(
        "the column `{column}`, which the migrations give the enum `{enumeration}`, is gone, so \
         the enum is not given to it"
    )]
    Gone {
        /// The column, written `table.column`.
        column: String,
        /// The enum.
        enumeration: String,
    },
    /// A column of an enum has another type by now.
    #[error(
        "the column `{column}` has the type `{declared}`, not the one the migrations give it with \
         the enum `{enumeration}`, so the enum is not given to it"
    )]
    OtherType {
        /// The column, written `table.column`.
        column: String,
        /// The type as the database spells it.
        declared: String,
        /// The enum.
        enumeration: String,
    },
    /// A MySQL column of an enum lists other labels by now.
    #[error(
        "the column `{column}` lists other labels than the migrations give the enum \
         `{enumeration}`, or in another order, so the enum is not given to it"
    )]
    LabelsDiffer {
        /// The column, written `table.column`.
        column: String,
        /// The enum.
        enumeration: String,
    },
    /// The schema doesn't have what a migration gives attributes to.
    #[error(
        "the migrations give `{item}` documentation or attributes, but the schema doesn't have \
         it, so they are left out"
    )]
    AttributesGone {
        /// The table or type, or `table.column` or `type.member`.
        item: String,
    },
    /// The migrations disagree on a label's bit, and no set of the enum
    /// stores one.
    #[error(
        "the migrations give the label `{label}` of the enum `{enumeration}` different bits; no \
         column stores them yet, but a set of the enum on PostgreSQL or SQLite would"
    )]
    ContradictedBits {
        /// The enum.
        enumeration: String,
        /// The label.
        label: String,
    },
    /// No migration tells a label's bit, and no set of the enum stores one.
    #[error(
        "no migration that can be read tells when the label `{label}` was added to the enum \
         `{enumeration}`, so the discriminants of its variants are their positions; MySQL stores \
         none of them"
    )]
    UntoldBits {
        /// The enum.
        enumeration: String,
        /// The label.
        label: String,
    },
}
