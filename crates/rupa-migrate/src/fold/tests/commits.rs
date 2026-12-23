//! Plans with commits fold like the migrations their parts could be.

use super::*;

#[test]
fn parts_fold_as_one_migration_does() {
    let parts = Plan::new()
        .create_table(authors())
        .commit()
        .create_table(notes());

    assert_eq!(
        fold(Engine::Postgres, &[parts]),
        fold(Engine::Postgres, &[both()])
    );
}

#[test]
fn a_step_after_a_commit_keeps_its_position() {
    let error = refusal(
        Engine::Postgres,
        &[Plan::new()
            .create_table(authors())
            .commit()
            .create_table(authors())],
    );

    assert_eq!(error.step, Some(3));
}
