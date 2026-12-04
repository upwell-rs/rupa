//! Exact decimal columns and the tables built from them.

use rupa::Decimal;
use rupa::migrate::Plan;
use rupa::migrate::schema::Table;

/// A ledger line whose amounts every dialect stores exactly: SQLite as a
/// scaled integer, so at most 18 digits.
#[derive(Debug, PartialEq, rupa::Entity)]
#[entity(table = "ledger_lines", insert)]
pub struct LedgerLine {
    #[id(generated)]
    pub id: i64,
    pub amount: Decimal<12, 2>,
    pub rate: Option<Decimal<18, 18>>,
}

/// Typed insert input for [`LedgerLine`]: no id.
#[derive(Debug, Clone, rupa::Insertable)]
#[insertable(entity = LedgerLine)]
pub struct NewLedgerLine {
    pub amount: Decimal<12, 2>,
    pub rate: Option<Decimal<18, 18>>,
}

/// A balance of 28 digits, more than SQLite's 64-bit scaled integer holds.
#[derive(Debug, rupa::Entity)]
#[entity(table = "ledger_balances")]
pub struct LedgerBalance {
    #[id(generated)]
    pub id: i64,
    pub total: Decimal<28, 10>,
}

/// Creates a table of decimals every dialect stores.
pub fn create_ledger_lines_table() -> Plan {
    Plan::new().create_table(Table::of::<LedgerLine>())
}

/// Creates a table of decimals SQLite cannot store exactly.
pub fn create_ledger_balances_table() -> Plan {
    Plan::new().create_table(Table::of::<LedgerBalance>())
}
