//! Operands that carry the type of one's own they compare as.

use super::ExprNode;
use crate::custom::CustomType;
use crate::value::{SqlType, Value};

impl ExprNode {
    /// `node`, marked as being of `ty` when `ty` is a type of one's own, so
    /// a comparison with it uses that type's operators. Other types leave
    /// `node` as it is.
    pub fn of_type(node: ExprNode, ty: SqlType) -> ExprNode {
        match ty {
            SqlType::Custom(ty) => ExprNode::OfType(Box::new(node), ty),
            _ => node,
        }
    }

    /// The type of one's own this operand is known to be of: a marked
    /// operand, a label, or a cast to such a type.
    pub fn custom_type(&self) -> Option<&'static CustomType> {
        match self {
            ExprNode::OfType(_, ty) | ExprNode::Cast(_, SqlType::Custom(ty)) => Some(ty),
            ExprNode::Value(Value::Enum(label)) | ExprNode::Const(Value::Enum(label)) => {
                Some(label.ty())
            }
            _ => None,
        }
    }
}
