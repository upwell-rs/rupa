//! The traits of array and set columns, and their filters.

use super::array::ARRAY_CONTAINS;
use super::lowering::IS_EMPTY;
use crate::expr::{Base, Expr, ExprOps, IntoExpr};
use crate::ir::{DslFnDef, ExprNode};
use crate::scope::{Merge, Merged};
use crate::value::{ScalarColumn, SqlType};

/// A column type that holds several values: an array or a set. Its columns
/// and expressions take the filters of [`CollectionOps`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` holds no several values",
    note = "these filters take an array column (`Vec<T>`) or a set column (`EnumSet<E>`)"
)]
pub trait Collection: ScalarColumn<Base = Self> {
    /// The filter `contains_all`. Not public API.
    #[doc(hidden)]
    const CONTAINS_ALL: &'static DslFnDef;
    /// The filter `overlaps`. Not public API.
    #[doc(hidden)]
    const OVERLAPS: &'static DslFnDef;

    /// The collection that holds nothing.
    fn empty() -> Self;
}

/// An array column type: a [`Collection`] of elements that a filter can
/// look for one by one.
pub trait ArrayColumn: Collection {
    /// The type of one element, without the `Option` of an array whose
    /// elements may be `NULL`.
    type Element: ScalarColumn;
}

/// Filters on array and set columns and expressions. Each is `NULL` for a
/// `NULL` collection, which no filter keeps.
#[allow(
    clippy::wrong_self_convention,
    reason = "builder methods consume their operand, like every other operator"
)]
pub trait CollectionOps: ExprOps {
    /// Whether the array holds `element`: `element = ANY(array)`.
    fn contains<R>(self, element: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: ArrayColumn,
        R: IntoExpr<<Base<Self::Ty> as ArrayColumn>::Element>,
        Self::Scope: Merge<R::Scope>,
    {
        let element = match <<Base<Self::Ty> as ArrayColumn>::Element>::SQL_TYPE {
            SqlType::Custom(ty) if ty.is_composite() => {
                ExprNode::Cast(Box::new(element.into_node()), SqlType::Custom(ty))
            }
            _ => element.into_node(),
        };

        Expr::dsl(&ARRAY_CONTAINS, vec![self.into_expr_node(), element])
    }

    /// Whether the collection holds every value of `other`.
    fn contains_all<R>(self, other: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: Collection,
        R: IntoExpr<Base<Self::Ty>>,
        Self::Scope: Merge<R::Scope>,
    {
        collection_call::<Base<Self::Ty>, _>(
            <Base<Self::Ty>>::CONTAINS_ALL,
            self.into_expr_node(),
            other.into_node(),
        )
    }

    /// Whether the collection shares a value with `other`.
    fn overlaps<R>(self, other: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: Collection,
        R: IntoExpr<Base<Self::Ty>>,
        Self::Scope: Merge<R::Scope>,
    {
        collection_call::<Base<Self::Ty>, _>(
            <Base<Self::Ty>>::OVERLAPS,
            self.into_expr_node(),
            other.into_node(),
        )
    }

    /// Whether the collection holds nothing.
    fn is_empty(self) -> Expr<bool, Self::Scope>
    where
        Base<Self::Ty>: Collection,
    {
        Expr::dsl(
            &IS_EMPTY,
            vec![
                self.into_expr_node(),
                ExprNode::Const(<Base<Self::Ty>>::empty().into_value()),
            ],
        )
    }
}

impl<X: ExprOps> CollectionOps for X {}

/// A call of `def` on `collection` and `other`, with the empty collection
/// of `C` as a constant a set's lowering compares with.
fn collection_call<C: Collection, S>(
    def: &'static DslFnDef,
    collection: ExprNode,
    other: ExprNode,
) -> Expr<bool, S> {
    Expr::dsl(
        def,
        vec![collection, other, ExprNode::Const(C::empty().into_value())],
    )
}
