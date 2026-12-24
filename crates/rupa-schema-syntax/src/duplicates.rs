//! Names two members of a type can't share.

use std::collections::HashMap;

use syn::Ident;

/// Refuses a name two of `members` have, with the error `duplicate` makes of
/// the earlier member, the later one and the name. Every such name is told.
pub(crate) fn refuse_duplicates<'a>(
    members: impl IntoIterator<Item = (&'a Ident, &'a str)>,
    duplicate: impl Fn(&Ident, &Ident, &str) -> syn::Error,
) -> syn::Result<()> {
    let mut seen: HashMap<&str, &Ident> = HashMap::new();
    let mut errors: Option<syn::Error> = None;

    for (ident, name) in members {
        let Some(earlier) = seen.insert(name, ident) else {
            continue;
        };
        let error = duplicate(earlier, ident, name);

        match &mut errors {
            Some(errors) => errors.combine(error),
            None => errors = Some(error),
        }
    }

    errors.map_or(Ok(()), Err)
}
