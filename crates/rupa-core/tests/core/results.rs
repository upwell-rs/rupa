//! How a query's answer decodes into the shape it asked for.

use rupa_core::prelude::*;
use rupa_core::query::Output;
use rupa_core::{ResultError, Value};

use super::fixtures::User;
use super::{decode, rows};

fn sample_row() -> Vec<Value> {
    User::sample().to_values()
}

#[test]
fn rows_decode_into_each_shape() {
    let u = User::sample();
    assert_eq!(
        decode(
            &select::<User>().all(),
            rows(vec![sample_row(), sample_row()])
        )
        .unwrap(),
        vec![u.clone(), u.clone()]
    );
    assert_eq!(
        decode(&select::<User>().all(), rows(vec![])).unwrap(),
        vec![]
    );
    assert_eq!(
        decode(&select::<User>().optional(), rows(vec![])).unwrap(),
        None
    );
    assert_eq!(
        decode(&select::<User>().optional(), rows(vec![sample_row()])).unwrap(),
        Some(u.clone())
    );
    assert_eq!(
        decode(&select::<User>().one(), rows(vec![sample_row()])).unwrap(),
        u
    );
}

#[test]
fn single_row_shapes_reject_wrong_counts() {
    assert!(matches!(
        decode(&select::<User>().one(), rows(vec![])),
        Err(ResultError::NotFound)
    ));
    assert!(matches!(
        decode(
            &select::<User>().one(),
            rows(vec![sample_row(), sample_row()])
        ),
        Err(ResultError::TooManyRows)
    ));
    assert!(matches!(
        decode(
            &select::<User>().optional(),
            rows(vec![sample_row(), sample_row()])
        ),
        Err(ResultError::TooManyRows)
    ));
}

#[test]
fn affected_and_exists() {
    let del = delete::<User>().filter(User::ID.eq(1));
    assert!(matches!(
        del.clone().affected().decode(Output::Affected(3)),
        Ok(3)
    ));
    assert!(matches!(
        del.clone().build::<bool>().decode(Output::Affected(0)),
        Ok(false)
    ));
    assert!(matches!(
        del.affected().decode(Output::Rows(&mut rows(vec![]))),
        Err(ResultError::ShapeMismatch)
    ));
    assert!(matches!(
        decode(
            &select::<User>().exists(),
            rows(vec![vec![Value::Bool(true)]])
        ),
        Ok(true)
    ));
    assert!(matches!(
        select::<User>().all().decode(Output::Affected(1)),
        Err(ResultError::ShapeMismatch)
    ));
}

#[test]
fn decode_errors_name_the_column() {
    let mut row = sample_row();
    row[1] = Value::I64(1);
    let Err(ResultError::Decode(e)) = decode(&select::<User>().one(), rows(vec![row])) else {
        panic!()
    };
    assert_eq!(e.column(), Some("email"));
}
