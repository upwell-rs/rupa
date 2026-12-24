//! The casings of `rename_all`, which give what serde's of the same name do.

/// A casing of variant names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Casing {
    Lower,
    Upper,
    Pascal,
    Camel,
    Snake,
    ScreamingSnake,
    Kebab,
    ScreamingKebab,
}

impl Casing {
    /// Every casing, by the name `rename_all` gives it.
    pub(super) const ALL: [(&'static str, Self); 8] = [
        ("lowercase", Self::Lower),
        ("UPPERCASE", Self::Upper),
        ("PascalCase", Self::Pascal),
        ("camelCase", Self::Camel),
        ("snake_case", Self::Snake),
        ("SCREAMING_SNAKE_CASE", Self::ScreamingSnake),
        ("kebab-case", Self::Kebab),
        ("SCREAMING-KEBAB-CASE", Self::ScreamingKebab),
    ];

    /// The casing `rename_all` names `name`.
    pub(super) fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, casing)| *casing)
    }

    /// The names of every casing, for an error.
    pub(super) fn names() -> String {
        Self::ALL.map(|(name, _)| format!("`{name}`")).join(", ")
    }

    /// The variant name `variant` in this casing. A word starts at each
    /// uppercase letter, so a digit stays with the word before it.
    pub(super) fn apply(self, variant: &str) -> String {
        match self {
            Self::Pascal => variant.to_owned(),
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

/// `variant` in lowercase, with `_` before each word but the first.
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
