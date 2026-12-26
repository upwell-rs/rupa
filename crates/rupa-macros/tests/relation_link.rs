//! The columns a declared relation names in constants are those its `ON`
//! condition equates.

use rupa::core::join::{Fwd, JoinTo, Rel, Rev};
use rupa::core::model::Part;
use rupa::prelude::*;

/// A setting, keyed by its stack and its own key.
#[derive(Entity)]
#[entity(table = "items")]
pub struct Item {
    #[id]
    pub stack: String,
    #[id]
    pub key: String,
}

rupa::table!(
    /// A member of a team, keyed by both.
    pub Members = "members" {
        #[id]
        team: i64,
        #[id]
        user: i64,
    }
);

/// A note about an item, a member and another note.
#[derive(Entity)]
#[entity(
    table = "notes",
    foreign_key(fields = (item_stack, item_key), references = Item, relation = item),
    foreign_key(fields = (team, user), references = Members, relation = member)
)]
pub struct Note {
    #[id]
    pub id: i64,
    pub item_stack: String,
    #[column(name = "item")]
    pub item_key: String,
    pub team: i64,
    pub user: i64,
    #[column(name = "answers", references = Note, relation = parent)]
    pub parent_id: Option<i64>,
}

/// A note, as a row of a list.
#[derive(Model)]
#[model(entity = Note)]
pub struct Brief {
    pub id: i64,
}

/// An item with its notes.
#[derive(Model)]
#[model(entity = Item)]
pub struct NotedItem {
    pub key: String,
    #[loaded(via = Note::item)]
    pub notes: Vec<Brief>,
}

/// A member with their notes.
#[derive(Model)]
#[model(entity = Members)]
pub struct NotedMember {
    pub user: i64,
    #[loaded(via = Note::member)]
    pub notes: Vec<Brief>,
}

/// A note with its answers.
#[derive(Model)]
#[model(entity = Note)]
pub struct Answered {
    pub id: i64,
    #[loaded(via = Note::parent)]
    pub answers: Vec<Brief>,
}

/// Checks both directions of the relation `rel` between `Note` and the table
/// of `P`, whose list is loaded by it.
fn assert_linked<P, R>(rel: Rel<R>, expected: &[(&str, &str)])
where
    P: Part,
    P::Base: JoinTo<Note, Rev, R>,
    Note: JoinTo<P::Base, Fwd, R>,
{
    let _ = rel;
    let swapped: Vec<_> = <Note as JoinTo<P::Base, Fwd, R>>::LINK
        .iter()
        .map(|&(new, earlier)| (earlier, new))
        .collect();

    assert_eq!(<P::Base as JoinTo<Note, Rev, R>>::LINK, expected);
    assert_eq!(swapped, expected);
    assert_eq!(P::LOADS[0].link(), expected);
}

#[test]
fn a_relation_names_the_columns_its_condition_equates() {
    assert_linked::<Answered, _>(Note::parent(), &[("id", "answers")]);
    assert_linked::<NotedItem, _>(Note::item(), &[("stack", "item_stack"), ("key", "item")]);
    assert_linked::<NotedMember, _>(Note::member(), &[("team", "team"), ("user", "user")]);
}
