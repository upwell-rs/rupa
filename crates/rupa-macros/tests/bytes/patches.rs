//! Update shapes made from an entity.

use super::*;

/// The same tests over an entity whose byte fields are `$field`, with
/// `$other` the other byte type.
macro_rules! patches {
    ($module:ident, [$($field:tt)+], [$($other:tt)+]) => {
        mod $module {
            use super::*;

            /// A row with two byte columns and a nullable one.
            #[derive(Debug, Clone, PartialEq, Entity)]
            #[entity(table = "pages", update, update_columns)]
            pub struct Page {
                #[id]
                id: i64,
                head: $($field)+,
                body: $($field)+,
                foot: Option<$($field)+>,
            }

            /// Borrowed from the entity as slices and `Cow`s.
            #[derive(Updatable)]
            #[updatable(entity = Page, from)]
            struct Slices<'a> {
                #[id]
                id: i64,
                head: Option<&'a [u8]>,
                body: Option<Cow<'a, [u8]>>,
                foot: Option<Option<Cow<'a, [u8]>>>,
            }

            /// Borrowed from the entity as references to its fields.
            #[derive(Updatable)]
            #[updatable(entity = Page, from)]
            struct Refs<'a> {
                #[id]
                id: i64,
                head: Option<&'a $($field)+>,
                body: Option<Cow<'a, $($field)+>>,
                foot: Option<Option<&'a $($field)+>>,
            }

            /// Moved out of an owned entity, the columns into either type.
            #[derive(Updatable)]
            #[updatable(entity = Page, from)]
            struct Moved {
                #[id]
                id: i64,
                head: Option<Vec<u8>>,
                body: Option<Bytes>,
                foot: Option<Option<$($other)+>>,
            }

            fn page() -> Page {
                let field = || <$($field)+>::from(BODY.to_vec());

                Page {
                    id: 1,
                    head: field(),
                    body: field(),
                    foot: Some(field()),
                }
            }

            /// The address of each byte value a patch sets.
            fn set<'v>(values: impl Iterator<Item = Option<ValueRef<'v>>>) -> Vec<Option<*const u8>> {
                values
                    .map(|value| match value {
                        Some(ValueRef::Bytes(bytes)) => Some(bytes.as_ptr()),
                        _ => None,
                    })
                    .collect()
            }

            #[test]
            fn a_patch_borrows_its_entitys_bytes() {
                let page = page();
                let (head, body, foot) = (
                    page.head.as_ptr(),
                    page.body.as_ptr(),
                    page.foot.as_ref().map(|foot| foot.as_ptr()),
                );

                let slices = Slices::from(&page);
                let refs = Refs::from(&page);

                for patch in [set(slices.update_values()), set(refs.update_values())] {
                    assert_eq!(patch, [Some(head), Some(body), foot]);
                }
            }

            #[test]
            fn a_patch_moves_its_entitys_bytes_into_either_type() {
                let page = page();
                let buffers = set(page.update_values());

                let patch = Moved::from(page);

                assert_eq!(
                    patch
                        .update_values()
                        .map(|value| value.map(ValueRef::into_value))
                        .collect::<Vec<_>>(),
                    vec![Some(body()); 3]
                );
                assert_eq!(set(patch.update_values()), buffers, "each buffer is moved, not copied");
            }

            #[test]
            fn an_absent_nullable_field_clears_the_column() {
                let page = Page { foot: None, ..page() };

                let patch = Slices::from(&page);

                assert_eq!(
                    patch.update_values().last(),
                    Some(Some(ValueRef::Null(SqlType::Bytes)))
                );
            }
        }
    };
}

patches!(vec_fields, [Vec<u8>], [Bytes]);
patches!(bytes_fields, [Bytes], [Vec<u8>]);
