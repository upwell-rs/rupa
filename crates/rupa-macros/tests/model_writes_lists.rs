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

fn task(id: i64, title: &str, done: bool, votes: i64) -> Task {
    Task {
        id,
        board_id: 1,
        title: title.into(),
        done,
        votes,
    }
}

/// A database with two boards, an open task and a done one.
fn database() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Board>();
    db.register::<Task>();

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

    update::<Board>().one(&board).execute(&db).expect("saves");

    let titles: Vec<_> = tasks(&db).into_iter().map(|t| t.title).collect();

    assert_eq!(titles, ["write", "read", "done at once"]);
}
