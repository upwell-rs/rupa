//! Joins at the limit: 16 sources, through declared relations, `on!` and a
//! `#[derive(Model)]`, rendered and run on the memory backend.

use rupa::Postgres;
use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;

/// The first link of the chain.
#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "l0", insert)]
pub struct L0 {
    #[id]
    id: i64,
}

macro_rules! links {
    ($($link:ident $table:literal -> $prev:ident;)+) => {$(
        /// A link holding a reference to the previous one.
        #[derive(Debug, Clone, PartialEq, Entity, Insertable)]
        #[entity(table = $table, insert)]
        pub struct $link {
            #[id]
            id: i64,
            #[column(references = $prev)]
            prev_id: i64,
        }
    )+};
}

links! {
    L1 "l1" -> L0;
    L2 "l2" -> L1;
    L3 "l3" -> L2;
    L4 "l4" -> L3;
    L5 "l5" -> L4;
    L6 "l6" -> L5;
    L7 "l7" -> L6;
    L8 "l8" -> L7;
    L9 "l9" -> L8;
    L10 "l10" -> L9;
    L11 "l11" -> L10;
    L12 "l12" -> L11;
    L13 "l13" -> L12;
    L14 "l14" -> L13;
    L15 "l15" -> L14;
}

/// Fields of the first and the last two sources of a 16-source join: every
/// link but the last through its declared relation, the last on a condition.
#[derive(Debug, PartialEq, Model)]
#[model(
    entity = L0,
    inner_join = L1,
    inner_join = L2,
    inner_join = L3,
    inner_join = L4,
    inner_join = L5,
    inner_join = L6,
    inner_join = L7,
    inner_join = L8,
    inner_join = L9,
    inner_join = L10,
    inner_join = L11,
    inner_join = L12,
    inner_join = L13,
    inner_join = L14,
    left_join = L15 on L15::prev_id == L14::id,
)]
pub struct Ends {
    #[from(L0::id)]
    first: i64,
    #[from(L14::id)]
    fifteenth: i64,
    #[from(L15::id)]
    last: Option<i64>,
}

/// Every link but the last through its declared relation; the last on `on!`.
#[allow(clippy::type_complexity, reason = "the row of a 16-source join")]
fn chain() -> rupa::core::JoinBuilder<
    (
        rupa::core::Src<L0, 0>,
        rupa::core::Src<L1, 1>,
        rupa::core::Src<L2, 2>,
        rupa::core::Src<L3, 3>,
        rupa::core::Src<L4, 4>,
        rupa::core::Src<L5, 5>,
        rupa::core::Src<L6, 6>,
        rupa::core::Src<L7, 7>,
        rupa::core::Src<L8, 8>,
        rupa::core::Src<L9, 9>,
        rupa::core::Src<L10, 10>,
        rupa::core::Src<L11, 11>,
        rupa::core::Src<L12, 12>,
        rupa::core::Src<L13, 13>,
        rupa::core::Src<L14, 14>,
        rupa::core::Src<L15, 15>,
    ),
    (
        L0,
        L1,
        L2,
        L3,
        L4,
        L5,
        L6,
        L7,
        L8,
        L9,
        L10,
        L11,
        L12,
        L13,
        L14,
        Option<L15>,
    ),
> {
    select::<L0>()
        .join::<L1>()
        .inner()
        .join::<L2>()
        .inner()
        .join::<L3>()
        .inner()
        .join::<L4>()
        .inner()
        .join::<L5>()
        .inner()
        .join::<L6>()
        .inner()
        .join::<L7>()
        .inner()
        .join::<L8>()
        .inner()
        .join::<L9>()
        .inner()
        .join::<L10>()
        .inner()
        .join::<L11>()
        .inner()
        .join::<L12>()
        .inner()
        .join::<L13>()
        .inner()
        .join::<L14>()
        .inner()
        .left_join_on::<L15>(on!(L15::prev_id == L14::id))
}

fn pg<R>(q: &Query<R>) -> String {
    rupa_sql::render_query(q, &Postgres).expect("render").sql
}

/// Two chains: 1 runs through all 16 tables, 2 stops after `l14`.
fn db() -> MemoryDb {
    let mut db = MemoryDb::new();
    db.register::<L0>()
        .register::<L1>()
        .register::<L2>()
        .register::<L3>()
        .register::<L4>()
        .register::<L5>()
        .register::<L6>()
        .register::<L7>()
        .register::<L8>()
        .register::<L9>()
        .register::<L10>()
        .register::<L11>()
        .register::<L12>()
        .register::<L13>()
        .register::<L14>()
        .register::<L15>();

    macro_rules! seed {
        ($($link:ident),+) => {$(
            insert::<$link>()
                .values(&[$link { id: 1, prev_id: 1 }, $link { id: 2, prev_id: 2 }])
                .affected()
                .execute(&db)
                .expect("seed");
        )+};
    }

    insert::<L0>()
        .values(&[L0 { id: 1 }, L0 { id: 2 }])
        .affected()
        .execute(&db)
        .expect("seed");
    seed!(L1, L2, L3, L4, L5, L6, L7, L8, L9, L10, L11, L12, L13, L14);
    insert::<L15>()
        .value(&L15 { id: 1, prev_id: 1 })
        .affected()
        .execute(&db)
        .expect("seed");

    db
}

#[test]
fn a_sixteen_source_join_renders_every_source() {
    let q = chain()
        .order_by(|(first, ..)| first.col(L0::ID).asc())
        .all();

    insta::assert_snapshot!(pg(&q));
}

#[test]
fn a_sixteen_source_join_decodes_tuples() {
    let db = db();

    let rows = chain()
        .order_by(|(first, ..)| first.col(L0::ID).asc())
        .all()
        .execute(&db)
        .expect("run");

    assert_eq!(rows.len(), 2);
    let (l0, l1, .., l14, l15) = &rows[0];
    assert_eq!((l0.id, l1.prev_id, l14.id), (1, 1, 1));
    assert_eq!(l15.as_ref().map(|l| l.prev_id), Some(1));
    let (l0, .., l14, l15) = &rows[1];
    assert_eq!((l0.id, l14.id), (2, 2));
    assert_eq!(l15, &None, "the left join found no `l15` row for chain 2");
}

#[test]
fn a_sixteen_source_model_decodes_and_filters_the_last_source() {
    let db = db();

    let all = select::<Ends>()
        .order_by(|e| e.first.asc())
        .all()
        .execute(&db)
        .expect("run");
    let last = select::<Ends>()
        .filter(|e| e.last.eq(1))
        .one()
        .execute(&db)
        .expect("run");

    assert_eq!(
        all,
        [
            Ends {
                first: 1,
                fifteenth: 1,
                last: Some(1),
            },
            Ends {
                first: 2,
                fifteenth: 2,
                last: None,
            },
        ]
    );
    assert_eq!(
        last,
        Ends {
            first: 1,
            fifteenth: 1,
            last: Some(1),
        }
    );
}
