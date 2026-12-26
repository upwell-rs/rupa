//! A model with several written `#[loaded]` lists of one table: what a save
//! deletes, and in which order it writes.

use rupa::core::exec::Outcome;
use rupa::core::exec::graph::Graph;
use rupa::prelude::*;
use rupa::{DialectId, Sqlite};
use rupa_driver_memory::MemoryDb;

/// A board of tasks.
#[derive(Debug, PartialEq, Entity)]
#[entity(table = "boards", insert)]
struct Board {
    #[id(generated)]
    id: i64,
    name: String,
}

/// A task on a board, open or done.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "tasks", insert, delete)]
struct Task {
    #[id(generated)]
    id: i64,
    #[column(references = Board)]
    board_id: i64,
    title: String,
    done: bool,
    votes: i64,
}

/// A link between two boards, whose key is both.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "links", insert, delete)]
struct Link {
    #[id]
    #[column(references = Board)]
    from_id: i64,
    #[id]
    #[column(references = Board)]
    to_id: i64,
}

/// A task, which does not know its votes.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Task, update)]
struct TaskEdit {
    #[id]
    id: i64,
    title: String,
    done: bool,
}

/// A new task, or one to keep.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Task, insert(parent = board_id), update)]
struct NewTask {
    #[id]
    id: Option<i64>,
    title: String,
    done: bool,
    votes: i64,
}

/// A board with its tasks in two lists, by whether they are done.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Board, insert, update)]
struct BoardEdit {
    #[id]
    id: i64,
    name: String,
    #[loaded(insert, update, delete, filter = done == false)]
    open: Vec<NewTask>,
    #[loaded(update, delete, filter = done == true)]
    done: Vec<TaskEdit>,
}

/// A board that deletes tasks from one list, and only shows another.
#[derive(Debug, Model)]
#[model(entity = Board, update)]
struct ShownBoard {
    #[id]
    id: i64,
    name: String,
    #[loaded(delete, filter = done == false)]
    open: Vec<TaskEdit>,
    #[loaded]
    all: Vec<TaskEdit>,
}

/// A link of a board, whose own columns a save takes from the board.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Link, insert)]
struct LinkEdit {
    #[id]
    from_id: i64,
    #[id]
    to_id: i64,
}

/// A board with the links that leave it and those that reach it: two
/// relations, each with another part of the key.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Board, insert, update)]
struct LinkedBoard {
    #[id]
    id: i64,
    name: String,
    #[loaded(insert, delete, via = Link::from)]
    leaving: Vec<LinkEdit>,
    #[loaded(insert, delete, via = Link::to)]
    reaching: Vec<LinkEdit>,
}

fn task(id: i64, title: &str, done: bool, votes: i64) -> Task {
    Task {
        id,
        board_id: 1,
        title: title.into(),
        done,
        votes,
    }
}

fn link(from_id: i64, to_id: i64) -> Link {
    Link { from_id, to_id }
}

fn links(ends: &[(i64, i64)]) -> Vec<LinkEdit> {
    ends.iter()
        .map(|&(from_id, to_id)| LinkEdit { from_id, to_id })
        .collect()
}

/// A database with two boards, an open task and a done one.
fn database() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Board>();
    db.register::<Task>();
    db.register::<Link>();

    let boards = ["first", "second"].map(|name| Board {
        id: 0,
        name: name.into(),
    });

    insert::<Board>()
        .values(&boards)
        .affected()
        .execute(&db)
        .expect("inserts");
    insert::<Task>()
        .values(&[task(0, "write", false, 3), task(0, "read", true, 4)])
        .affected()
        .execute(&db)
        .expect("inserts");

    db
}

fn board(db: &MemoryDb) -> BoardEdit {
    select::<BoardEdit>()
        .filter(|_| Board::ID.eq(1))
        .one()
        .execute(db)
        .expect("the board")
}

fn tasks(db: &MemoryDb) -> Vec<Task> {
    select::<Task>()
        .order_by(Task::ID.asc())
        .all()
        .execute(db)
        .expect("reads")
}

fn stored_links(db: &MemoryDb) -> Vec<Link> {
    select::<Link>()
        .order_by(Link::FROM_ID.asc())
        .order_by(Link::TO_ID.asc())
        .all()
        .execute(db)
        .expect("reads")
}

#[test]
fn a_save_deletes_from_every_list_before_it_writes_a_row() {
    let done = TaskEdit {
        id: 2,
        title: "read".into(),
        done: true,
    };
    let board = BoardEdit {
        id: 1,
        name: "first".into(),
        open: vec![NewTask {
            id: None,
            title: "rest".into(),
            done: false,
            votes: 0,
        }],
        done: vec![done],
    };
    let mut graph = Graph::updating::<Board, _>(&board);
    let mut verbs = Vec::new();

    while let Some((statement, _)) = graph.next(DialectId::Sqlite).expect("it runs") {
        let sql = rupa::sql::render(statement, &Sqlite)
            .expect("it renders")
            .sql;

        verbs.push(sql.split(' ').next().expect("a verb").to_owned());
        graph.feed(Outcome::Affected(1)).expect("it wrote a row");
    }

    assert_eq!(verbs, ["UPDATE", "DELETE", "DELETE", "INSERT", "UPDATE"]);
}

#[test]
fn a_new_row_stays_when_another_list_would_have_loaded_it() {
    let db = database();
    let mut board = board(&db);

    board.open.push(NewTask {
        id: None,
        title: "done at once".into(),
        done: true,
        votes: 0,
    });

    update::<Board>()
        .values(&board)
        .execute(&db)
        .expect("saves");

    let titles: Vec<_> = tasks(&db).into_iter().map(|t| t.title).collect();

    assert_eq!(titles, ["write", "read", "done at once"]);
}

#[test]
fn a_row_moved_to_another_list_is_updated_and_not_deleted() {
    let db = database();
    let mut board = board(&db);
    let moved = board.open.remove(0);

    board.done.push(TaskEdit {
        id: moved.id.expect("a stored task"),
        title: moved.title,
        done: true,
    });

    update::<Board>()
        .values(&board)
        .execute(&db)
        .expect("saves");

    assert_eq!(
        tasks(&db),
        [task(1, "write", true, 3), task(2, "read", true, 4)]
    );
}

#[test]
fn a_list_that_is_only_loaded_keeps_no_row_from_being_deleted() {
    let db = database();
    let mut board = select::<ShownBoard>()
        .filter(|_| Board::ID.eq(1))
        .one()
        .execute(&db)
        .expect("the board");

    board.open.clear();

    update::<Board>()
        .values(&board)
        .execute(&db)
        .expect("saves");

    assert_eq!(board.all.len(), 2);
    assert_eq!(tasks(&db), [task(2, "read", true, 4)]);
}

/// The links stored after the first board, of all four between the two,
/// was saved with these lists.
fn links_after(leaving: &[(i64, i64)], reaching: &[(i64, i64)]) -> Vec<Link> {
    let db = database();
    let board = LinkedBoard {
        id: 1,
        name: "first".into(),
        leaving: links(leaving),
        reaching: links(reaching),
    };

    insert::<Link>()
        .values(&[link(1, 1), link(1, 2), link(2, 1), link(2, 2)])
        .affected()
        .execute(&db)
        .expect("inserts");
    update::<Board>()
        .values(&board)
        .execute(&db)
        .expect("saves");

    stored_links(&db)
}

#[test]
fn a_key_protects_only_its_own_row_from_a_list_of_another_relation() {
    assert_eq!(
        links_after(&[], &[(1, 1), (2, 1)]),
        [link(1, 1), link(2, 1), link(2, 2)],
        "a row that only the other list holds stays"
    );
    assert_eq!(
        links_after(&[(1, 2)], &[(2, 1)]),
        [link(1, 2), link(2, 1), link(2, 2)],
        "no list holds the link of the board to itself"
    );
}
