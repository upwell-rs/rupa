//! The `rename_all` of a generated enum: the casing of `EnumValue`, which
//! is serde's, that gives the most of its labels from its variants.

use std::borrow::Cow;

use super::names;

/// A casing `#[enum_value(rename_all = "..")]` takes, by its name there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Casing {
    Snake,
    Kebab,
    Lower,
    Upper,
    ScreamingSnake,
    ScreamingKebab,
    Camel,
}

impl Casing {
    /// Every casing but `PascalCase`, which a variant is as written, in the
    /// order a tie is settled in.
    const ALL: [Self; 7] = [
        Self::Snake,
        Self::Kebab,
        Self::Lower,
        Self::Upper,
        Self::ScreamingSnake,
        Self::ScreamingKebab,
        Self::Camel,
    ];

    /// The name `rename_all` gives the casing.
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Snake => "snake_case",
            Self::Kebab => "kebab-case",
            Self::Lower => "lowercase",
            Self::Upper => "UPPERCASE",
            Self::ScreamingSnake => "SCREAMING_SNAKE_CASE",
            Self::ScreamingKebab => "SCREAMING-KEBAB-CASE",
            Self::Camel => "camelCase",
        }
    }

    /// The label `EnumValue` gives `variant` in this casing, as serde does:
    /// a word starts at each upper-case letter.
    fn apply(self, variant: &str) -> String {
        match self {
            Self::Lower => variant.to_ascii_lowercase(),
            Self::Upper => variant.to_ascii_uppercase(),
            Self::Camel => {
                let mut camel = variant.to_owned();

                if let Some(first) = camel.get_mut(..1) {
                    first.make_ascii_lowercase();
                }

                camel
            }
            Self::Snake => snake(variant),
            Self::Kebab => snake(variant).replace('_', "-"),
            Self::ScreamingSnake => snake(variant).to_ascii_uppercase(),
            Self::ScreamingKebab => snake(variant).replace('_', "-").to_ascii_uppercase(),
        }
    }
}

/// The label of `variant` under `casing`, or as written without one.
pub(super) fn label(casing: Option<Casing>, variant: &str) -> Cow<'_, str> {
    let variant = names::unraw(variant);

    match casing {
        Some(casing) => Cow::Owned(casing.apply(variant)),
        None => Cow::Borrowed(variant),
    }
}

/// The casing that gives the most of `labels` from `variants`, the variant
/// of each label, or `None` when the variants as written give as many.
pub(super) fn choose(variants: &[String], labels: &[String]) -> Option<Casing> {
    let fits = |casing: Option<Casing>| {
        variants
            .iter()
            .zip(labels)
            .filter(|(variant, given)| label(casing, variant) == **given)
            .count()
    };
    let as_written = fits(None);
    let (best, count) = Casing::ALL
        .iter()
        .map(|casing| (*casing, fits(Some(*casing))))
        .fold((None, as_written), |(best, most), (casing, count)| {
            match count > most {
                true => (Some(casing), count),
                false => (best, most),
            }
        });

    best.filter(|_| count > 0)
}

/// `variant` in lower case, with `_` before each word but the first.
fn snake(variant: &str) -> String {
    let mut out = String::with_capacity(variant.len() + 4);

    for (i, c) in variant.char_indices() {
        if i > 0 && c.is_uppercase() {
            out.push('_');
        }

        out.push(c.to_ascii_lowercase());
    }

    out
}
