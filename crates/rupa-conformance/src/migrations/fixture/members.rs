//! Members and the plans that index their text case-insensitively.

use rupa::dsl_std::lower;
use rupa::migrate::Plan;
use rupa::migrate::schema::{BTree, IndexKind, Table};
use rupa::{ExprOps, VarChar};

/// A member: a bounded nickname and an unbounded display name.
#[derive(Debug, rupa::Entity)]
#[entity(table = "members", insert)]
pub struct Member {
    #[id(generated)]
    pub id: i64,
    pub nick: VarChar<64>,
    pub display: String,
}

/// Typed insert input for [`Member`]: no id.
#[derive(Debug, Clone, rupa::Insertable)]
#[insertable(entity = Member)]
pub struct NewMember {
    pub nick: VarChar<64>,
    pub display: String,
}

fn create_members() -> Plan {
    Plan::new().create_table(Table::of::<Member>())
}

/// Members with a unique index over the lowercased bounded nickname, which
/// keeps its `VarChar<64>` type and so builds on every dialect.
pub fn create_members_with_unique_lower_nick() -> Plan {
    create_members()
        .create_index(BTree::on_expr::<Member>("members_nick_lower", lower(Member::NICK)).unique())
}

/// Members with a unique index over the lowercased unbounded display name
/// cast to `VarChar<8>`, which builds on every dialect and keeps the first
/// eight characters.
pub fn create_members_with_unique_cast_display() -> Plan {
    create_members().create_index(
        BTree::on_expr::<Member>(
            "members_display_lower",
            lower(Member::DISPLAY).cast::<VarChar<8>>(),
        )
        .unique(),
    )
}
