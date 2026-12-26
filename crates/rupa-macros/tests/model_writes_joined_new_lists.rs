//! New joined rows beside `#[loaded]` lists: those of listed rows, and those
//! that `delete` on a list has to keep.

#[path = "support/joined_models.rs"]
mod joined_models;

use joined_models::{
    Customer, CustomerEdit, Line, LineEdit, Order, Step, StepEdit, customer, names, refused, row,
    stored,
};
use rupa::core::error::WriteError;
use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;

/// An order with steps that insert their owners.
#[derive(Clone, Model)]
#[model(entity = Order, insert, update)]
struct Planned {
    #[id]
    id: Option<i64>,
    customer_id: i64,
    note: String,
    #[loaded(insert, update)]
    steps: Vec<StepEdit>,
}

/// A step that only updates its owner.
#[derive(Clone, Model)]
#[model(entity = Step, insert(parent = order_id), update)]
struct Assigned {
    #[id]
    code: String,
    title: String,
    owner_id: i64,
    #[inner_join(update)]
    owner: CustomerEdit,
}

/// An order with steps that only update their owners.
#[derive(Clone, Model)]
#[model(entity = Order, insert, update)]
struct Delegated {
    #[id]
    id: Option<i64>,
    note: String,
    customer_id: i64,
    #[loaded(insert, update)]
    steps: Vec<Assigned>,
}

/// A line that says itself which order it is of.
#[derive(Clone, Model)]
#[model(entity = Line, insert, update)]
struct OwnLine {
    #[id]
    id: Option<i64>,
    order_id: i64,
    sku: String,
}

/// An order with its main line beside its list of them.
#[derive(Clone, Model)]
#[model(entity = Order, update)]
struct Headed {
    #[id]
    id: i64,
    #[left_join(via = Order::main, insert, update)]
    main: Option<OwnLine>,
    #[loaded(via = Line::order, update, delete)]
    lines: Vec<LineEdit>,
}

fn step(code: &str, owner: &str) -> StepEdit {
    StepEdit {
        code: code.into(),
        title: "by hand".into(),
        owner: customer(None, owner),
    }
}

fn assigned(code: &str, owner: CustomerEdit) -> Assigned {
    Assigned {
        code: code.into(),
        title: "by hand".into(),
        owner_id: 1,
        owner,
    }
}

/// The code of each step, and who owns it.
fn owners(db: &MemoryDb) -> Vec<(String, i64)> {
    select::<Step>()
        .order_by(Step::CODE.asc())
        .all()
        .execute(db)
        .expect("reads")
        .into_iter()
        .map(|step| (step.code, step.owner_id))
        .collect()
}

/// The key of each line, and its stock unit.
fn lines(db: &MemoryDb) -> Vec<(i64, String)> {
    select::<Line>()
        .order_by(Line::ID.asc())
        .all()
        .execute(db)
        .expect("reads")
        .into_iter()
        .map(|line| (line.id, line.sku))
        .collect()
}

#[test]
fn a_listed_row_adds_one_joined_row_whether_it_is_stored_or_not() {
    let (db, _) = stored();
    let mut planned = Planned {
        id: Some(1),
        customer_id: 1,
        note: "first".into(),
        steps: vec![step("pack", "Grace")],
    };

    update::<Order>()
        .values(&planned)
        .execute(&db)
        .expect("saves");

    assert_eq!(names(&db), ["Ada", "Grace"]);
    assert_eq!(owners(&db), [("pack".into(), 2)]);

    planned.steps = vec![step("pack", "Edsger"), step("ship", "Barbara")];

    update::<Order>()
        .values(&planned)
        .execute(&db)
        .expect("saves");

    assert_eq!(names(&db), ["Ada", "Grace", "Edsger", "Barbara"]);
    assert_eq!(owners(&db), [("pack".into(), 3), ("ship".into(), 4)]);

    planned.id = Some(9);

    assert_eq!(
        refused!(&db, Order, &planned),
        WriteError::NotFound {
            table: Order::TABLE
        }
    );
    assert_eq!(names(&db).len(), 4);
}

#[test]
fn a_new_row_of_a_join_that_only_updates_undoes_the_save() {
    let (db, _) = stored();
    let mut delegated = Delegated {
        id: Some(1),
        note: "first".into(),
        customer_id: 1,
        steps: vec![assigned("pack", customer(Some(1), "Ada"))],
    };

    update::<Order>()
        .values(&delegated)
        .execute(&db)
        .expect("saves");

    delegated.note = "second".into();
    delegated.steps = vec![
        assigned("pack", customer(None, "Eve")),
        assigned("ship", customer(Some(1), "Ada")),
    ];

    assert_eq!(
        refused!(&db, Order, &delegated),
        WriteError::NoKey {
            table: Customer::TABLE
        }
    );
    assert_eq!(row(&db).note, "first");
    assert_eq!(names(&db), ["Ada"]);
    assert_eq!(owners(&db), [("pack".into(), 1)]);
}

#[test]
fn delete_keeps_the_new_joined_row_and_not_the_one_it_replaces() {
    let (db, _) = stored();
    let line = |id, sku: &str| OwnLine {
        id,
        order_id: 1,
        sku: sku.into(),
    };
    let headed = |main, lines| Headed { id: 1, main, lines };
    let listed = |id| LineEdit {
        id: Some(id),
        sku: "listed".into(),
    };

    update::<Order>()
        .values(&headed(Some(line(None, "bolt")), Vec::new()))
        .execute(&db)
        .expect("saves");

    assert_eq!(lines(&db), [(1, "bolt".into())]);

    update::<Order>()
        .values(&headed(Some(line(None, "nut")), vec![listed(1)]))
        .execute(&db)
        .expect("saves");

    assert_eq!(lines(&db), [(1, "listed".into()), (2, "nut".into())]);

    update::<Order>()
        .values(&headed(Some(line(None, "screw")), vec![listed(1)]))
        .execute(&db)
        .expect("saves");

    assert_eq!(lines(&db), [(1, "listed".into()), (3, "screw".into())]);
    assert_eq!(row(&db).main_id, Some(3));
}
