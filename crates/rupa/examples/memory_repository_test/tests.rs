//! The example's unit tests: the service on a fresh in-memory database.

use super::*;

#[test]
fn sign_up_normalizes_the_address() {
    let signups = memory_signups();

    let account = signups
        .sign_up(" Ada@Example.com ")
        .expect("sign-up succeeds");

    assert_eq!(account.email, "ada@example.com");
    assert_eq!(account.id, 1, "the backend generates ids");
}

#[test]
fn a_taken_address_is_refused() {
    let signups = memory_signups();

    signups.sign_up("ada@example.com").expect("first sign-up");
    let again = signups.sign_up("ADA@example.com");

    assert!(
        matches!(again, Err(SignupError::Taken)),
        "the unique violation becomes `Taken`, got {again:?}"
    );
    assert!(
        signups
            .accounts
            .email_taken("ada@example.com")
            .expect("email_taken runs")
    );
    assert_eq!(signups.accounts.active().expect("active runs").len(), 1);
}

#[test]
fn other_database_errors_pass_through() {
    let signups = Signups {
        accounts: Arc::new(AccountsRepo::new(MemoryDb::new())),
    };

    let failed = signups.sign_up("ada@example.com");

    assert!(
        matches!(&failed, Err(SignupError::Database(e)) if e.kind() == ErrorKind::Other),
        "an unregistered table is no unique violation, got {failed:?}"
    );
}
