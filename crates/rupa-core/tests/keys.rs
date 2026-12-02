//! By-id lookups with borrowed keys: what they build, what they refuse before
//! running, and that a borrowed key spares the caller's copy. Its own test
//! binary, because it installs a counting global allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use rupa_core::capability::key_of;
use rupa_core::column::{ScalarCodec, column_meta};
use rupa_core::ir::{BinOp, ColumnRef, ExprNode, Statement, TableRef};
use rupa_core::sync::Executor;
use rupa_core::{
    Column, ColumnMeta, DatabaseError, Deletable, Engine, Entity, ExecError, Expect, FromRow,
    Gettable, Immediate, KeyError, Outcome, Postgres, Query, Relation, ResultError, Row, Scalar,
    TooLong, Value, VarChar, delete, get,
};

/// The system allocator, counting the allocations of each thread.
struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call is forwarded unchanged to `System`; the thread-local
// counter has a const initializer and no destructor, so touching it never
// allocates or recurses into the allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));

        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was allocated by `System` through `alloc` above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The value `run` returns and how many allocations it made on this thread.
fn allocations<T>(run: impl FnOnce() -> T) -> (T, usize) {
    let before = ALLOCATIONS.with(Cell::get);
    let value = run();
    let after = ALLOCATIONS.with(Cell::get);

    (value, after - before)
}

/// A stack, keyed by a bounded name.
#[derive(Debug, Clone, PartialEq)]
struct Stack {
    name: VarChar<8>,
    title: String,
}

impl Stack {
    const NAME: Column<Stack, VarChar<8>, Scalar> =
        Column::scalar_in(<Stack as Relation>::TABLE, "name");
    const TITLE: Column<Stack, String, Scalar> =
        Column::scalar_in(<Stack as Relation>::TABLE, "title");
}

const STACK_COLUMNS: [ColumnMeta; 2] = [
    column_meta::<VarChar<8>, ScalarCodec<VarChar<8>>>("name", "name").primary_key(),
    column_meta::<String, ScalarCodec<String>>("title", "title"),
];

impl Relation for Stack {
    const TABLE: TableRef = TableRef::new("stacks");
    const ID_COLUMNS: &'static [&'static str] = &["name"];
    const COLUMNS: &'static [ColumnMeta] = &STACK_COLUMNS;
}

impl FromRow for Stack {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        Ok(Stack {
            name: Self::NAME.read(row, 0)?,
            title: Self::TITLE.read(row, 1)?,
        })
    }
}

impl Entity for Stack {
    type Id = VarChar<8>;
    type IdRef<'a> = &'a VarChar<8>;

    fn id(&self) -> &VarChar<8> {
        &self.name
    }

    fn to_values(&self) -> Vec<Value> {
        vec![
            Self::NAME.encode(&self.name),
            Self::TITLE.encode(&self.title),
        ]
    }
}

impl Gettable<Stack> for Stack {}

impl Deletable<Stack> for Stack {
    fn delete_key(&self) -> Vec<Value> {
        key_of(self)
    }
}

/// A setting of a stack, keyed by the stack and its own key.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    stack: String,
    key: String,
}

impl Entry {
    const STACK: Column<Entry, String, Scalar> =
        Column::scalar_in(<Entry as Relation>::TABLE, "stack");
    const KEY: Column<Entry, String, Scalar> = Column::scalar_in(<Entry as Relation>::TABLE, "key");
}

const ENTRY_COLUMNS: [ColumnMeta; 2] = [
    column_meta::<String, ScalarCodec<String>>("stack", "stack").primary_key(),
    column_meta::<String, ScalarCodec<String>>("key", "key").primary_key(),
];

impl Relation for Entry {
    const TABLE: TableRef = TableRef::new("entries");
    const ID_COLUMNS: &'static [&'static str] = &["stack", "key"];
    const COLUMNS: &'static [ColumnMeta] = &ENTRY_COLUMNS;
}

impl FromRow for Entry {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        Ok(Entry {
            stack: Self::STACK.read(row, 0)?,
            key: Self::KEY.read(row, 1)?,
        })
    }
}

impl Entity for Entry {
    type Id = (String, String);
    type IdRef<'a> = (&'a String, &'a String);

    fn id(&self) -> (&String, &String) {
        (&self.stack, &self.key)
    }

    fn to_values(&self) -> Vec<Value> {
        vec![Self::STACK.encode(&self.stack), Self::KEY.encode(&self.key)]
    }
}

impl Gettable<Entry> for Entry {}

impl Deletable<Entry> for Entry {
    fn delete_key(&self) -> Vec<Value> {
        key_of(self)
    }
}

/// An executor that must never be reached: a refused query fails before it.
struct NeverRuns;

impl Engine for NeverRuns {
    type Completion = Immediate;
}

impl Executor for NeverRuns {
    type Dialect = Postgres;
    type Error = DatabaseError;

    fn dialect(&self) -> &Postgres {
        &Postgres
    }

    fn execute(&self, _: &Statement, _: Expect) -> Result<Outcome, DatabaseError> {
        panic!("a refused query must not reach the executor")
    }
}

fn eq(column: &'static str, value: Value) -> ExprNode {
    ExprNode::Binary(
        BinOp::Eq,
        Box::new(ExprNode::Column(ColumnRef::new(column))),
        Box::new(ExprNode::Param(value)),
    )
}

fn filter<R>(query: &Query<R>) -> &ExprNode {
    let filter = match query.statement() {
        Statement::Select(select) => &select.filter,
        Statement::Delete(delete) => &delete.filter,
        other => panic!("not a keyed statement: {other:?}"),
    };

    filter.as_ref().expect("a by-id statement filters")
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

#[test]
fn a_borrowed_key_builds_the_same_query_as_the_id() {
    let id = VarChar::<8>::new("main").expect("fits");
    let by_id = get::<Stack>(&id);
    let by_str = get::<Stack>("main");
    let by_string = get::<Stack>(&String::from("main"));

    assert_eq!(filter(&by_str), &eq("name", text("main")));
    assert_eq!(by_str.statement(), by_id.statement());
    assert_eq!(by_string.statement(), by_id.statement());
    assert_eq!(by_str.refused(), None);
    assert_eq!(
        delete::<Stack>().by_id("main").affected().statement(),
        delete::<Stack>().by_id(&id).affected().statement()
    );
}

#[test]
fn a_composite_key_filters_on_every_id_column_in_order() {
    let query = get::<Entry>(&("main", "a.b"));
    let owned = get::<Entry>(&(String::from("main"), String::from("a.b")));
    let expected = ExprNode::Binary(
        BinOp::And,
        Box::new(eq("stack", text("main"))),
        Box::new(eq("key", text("a.b"))),
    );

    assert_eq!(filter(&query), &expected);
    assert_eq!(owned.statement(), query.statement());
    assert_eq!(
        filter(&delete::<Entry>().by_id(&("main", "a.b")).affected()),
        &expected
    );
}

#[test]
fn an_oversized_key_is_refused_before_the_query_runs() {
    let refused = KeyError::Text(TooLong { max: 8, len: 9 });
    let get = get::<Stack>("main-long");
    let delete = delete::<Stack>().by_id("main-long").affected();

    assert_eq!(get.refused(), Some(&refused));
    assert_eq!(delete.refused(), Some(&refused));
    assert_eq!(
        get.clone().refused(),
        Some(&refused),
        "a clone stays refused"
    );
    assert!(matches!(get.ensure_runnable(), Err(ResultError::Key(key)) if key == refused));

    let got = get.execute(&NeverRuns).expect_err("refused");
    let deleted = delete.execute(&NeverRuns).expect_err("refused");

    assert!(matches!(got.result_error(), Some(ResultError::Key(key)) if *key == refused));
    assert!(matches!(deleted.result_error(), Some(ResultError::Key(key)) if *key == refused));
    assert!(!got.outcome_unknown(), "nothing was sent");
}

#[test]
fn a_refused_key_matches_no_row_even_if_its_statement_runs() {
    let never = ExprNode::Param(Value::Bool(false));

    assert_eq!(filter(&get::<Stack>("main-long")), &never);
    assert_eq!(
        filter(&delete::<Stack>().by_id("main-long").affected()),
        &never
    );
}

#[test]
fn a_borrowed_key_spares_the_callers_copy() {
    let name = "main";

    let ((), with_str) = allocations(|| drop(get::<Stack>(name)));
    let ((), with_string) = allocations(|| drop(get::<Stack>(&name.to_owned())));

    assert_eq!(
        with_string,
        with_str + 1,
        "only the caller's `String` differs: {with_str} with `&str`, {with_string} with `&String`"
    );
}
