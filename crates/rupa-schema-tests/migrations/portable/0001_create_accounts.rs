//! Create the accounts and their logins from their entities.
//! rupa: { policy: nontransactional }

use rupa::Relation;
use rupa::migrate::schema::{Index, Table};
use rupa::migrate::{Plan, PlannedMigration};

use crate::{Account, Login};

/// A planned migration every engine can run: MySQL cannot roll back DDL.
#[derive(Debug)]
pub struct CreateAccounts;

impl PlannedMigration for CreateAccounts {
    fn plan(&self) -> Plan {
        Plan::new()
            .create_table(Table::of::<Account>())
            .create_table(Table::of::<Login>())
            .create_index(Index::on("logins_account", Login::ACCOUNT_ID))
    }

    fn down(&self) -> Option<Plan> {
        Some(
            Plan::new()
                .drop_index(Login::TABLE, "logins_account")
                .drop_table(Login::TABLE)
                .drop_table(Account::TABLE),
        )
    }
}
