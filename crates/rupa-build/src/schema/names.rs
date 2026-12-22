//! Rust names for database names: PascalCase types, snake_case fields.

use proc_macro2::Ident;

/// `name` in PascalCase, if that is a Rust identifier: `order_lines` and
/// `OrderLines` become `OrderLines`. Never made singular.
pub(super) fn type_name(name: &str) -> Option<String> {
    let pascal: String = words(name)
        .iter()
        .map(|word| {
            let mut chars = word.chars();
            let first = chars.next().into_iter().flat_map(char::to_uppercase);

            first
                .chain(chars.flat_map(char::to_lowercase))
                .collect::<String>()
        })
        .collect();

    plain(&pascal).then_some(pascal)
}

/// `name` in snake_case as a field: `CreatedAt` becomes `created_at`, a
/// leading digit gets an underscore, a keyword becomes a raw identifier, and
/// one with no raw form (`self`) gets a trailing underscore.
pub(super) fn field_name(name: &str) -> Option<String> {
    let snake = words(name)
        .iter()
        .map(|word| word.to_lowercase())
        .collect::<Vec<_>>()
        .join("_");
    let snake = match snake.chars().next() {
        Some(first) if first.is_numeric() => format!("_{snake}"),
        Some(_) => snake,
        None => return None,
    };

    if plain(&snake) {
        return Some(snake);
    }

    let raw = format!("r#{snake}");

    if parses(&raw) {
        return Some(raw);
    }

    let suffixed = format!("{snake}_");

    plain(&suffixed).then_some(suffixed)
}

/// Whether `name` is an identifier as written, not a keyword or raw.
pub(super) fn plain(name: &str) -> bool {
    !name.starts_with("r#") && parses(name)
}

/// Whether `name` is an identifier, raw ones included.
pub(super) fn parses(name: &str) -> bool {
    syn::parse_str::<Ident>(name).is_ok()
}

/// `name` without its `r#`.
pub(super) fn unraw(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

/// The words of `name`: split at anything but a letter or digit, and where
/// a lower-case letter or digit meets an upper-case one (`createdAt`), or an
/// upper-case run ends (`HTTPStatus` is `HTTP`, `Status`).
fn words(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words = Vec::new();
    let mut word = String::new();

    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }

            continue;
        }

        let previous = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        let boundary = c.is_uppercase()
            && previous.is_some_and(|p| {
                p.is_lowercase()
                    || p.is_numeric()
                    || (p.is_uppercase() && next.is_some_and(char::is_lowercase))
            });

        if boundary && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }

        word.push(c);
    }

    if !word.is_empty() {
        words.push(word);
    }

    words
}
