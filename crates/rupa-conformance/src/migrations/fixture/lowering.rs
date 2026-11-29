//! Plans indexing a DSL call whose lowering differs only on one dialect.

use rupa::core::expr::IntoExpr;
use rupa::core::ir::{DslCall, DslFnDef, ExprNode};
use rupa::dsl::{Dialect, DialectId, DslError};
use rupa::migrate::Plan;
use rupa::migrate::schema::{BTree, IndexKind};
use rupa::{Expr, VarChar};

use super::Account;
use super::expressions::create_accounts;

/// `lower(arg)`: what `fold` lowers to wherever it is unchanged.
fn lowered(mut args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    Ok(ExprNode::Call("lower", vec![args.remove(0)]))
}

/// `upper(arg)`: what a changed lowering of `fold` renders instead.
fn changed(mut args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    Ok(ExprNode::Call("upper", vec![args.remove(0)]))
}

fn fold(_: &dyn Dialect, args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    lowered(args)
}

/// `fold` with its lowering changed on `target` only.
fn fold_changed_on(
    target: DialectId,
    dialect: &dyn Dialect,
    args: Vec<ExprNode>,
) -> Result<ExprNode, DslError> {
    if dialect.id() == target {
        changed(args)
    } else {
        lowered(args)
    }
}

fn fold_changed_on_postgres(
    dialect: &dyn Dialect,
    args: Vec<ExprNode>,
) -> Result<ExprNode, DslError> {
    fold_changed_on(DialectId::Postgres, dialect, args)
}

fn fold_changed_on_mysql(dialect: &dyn Dialect, args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    fold_changed_on(DialectId::MySql, dialect, args)
}

fn fold_changed_on_sqlite(
    dialect: &dyn Dialect,
    args: Vec<ExprNode>,
) -> Result<ExprNode, DslError> {
    fold_changed_on(DialectId::Sqlite, dialect, args)
}

static FOLD: DslFnDef = DslFnDef {
    name: "fold",
    lower: fold,
    eval: None,
};
static FOLD_CHANGED_ON_POSTGRES: DslFnDef = DslFnDef {
    name: "fold",
    lower: fold_changed_on_postgres,
    eval: None,
};
static FOLD_CHANGED_ON_MYSQL: DslFnDef = DslFnDef {
    name: "fold",
    lower: fold_changed_on_mysql,
    eval: None,
};
static FOLD_CHANGED_ON_SQLITE: DslFnDef = DslFnDef {
    name: "fold",
    lower: fold_changed_on_sqlite,
    eval: None,
};

/// Accounts with a unique index over `def` of the bounded email.
fn create_accounts_folded_by(def: &'static DslFnDef) -> Plan {
    let folded = Expr::<VarChar<120>>::from_node(ExprNode::Dsl(DslCall {
        def,
        args: vec![Account::EMAIL.into_node()],
    }));

    create_accounts()
        .create_index(BTree::on_expr::<Account>("accounts_email_folded", folded).unique())
}

/// Accounts with a unique index over `fold(email)`, a DSL call that lowers
/// to `lower(email)` on every dialect.
pub fn create_accounts_folded() -> Plan {
    create_accounts_folded_by(&FOLD)
}

/// [`create_accounts_folded`], with `fold`'s lowering for `dialect` changed
/// to `upper(email)` and every other dialect's left as it was.
pub fn create_accounts_folded_changed_on(dialect: DialectId) -> fn() -> Plan {
    match dialect {
        DialectId::Postgres => || create_accounts_folded_by(&FOLD_CHANGED_ON_POSTGRES),
        DialectId::MySql => || create_accounts_folded_by(&FOLD_CHANGED_ON_MYSQL),
        _ => || create_accounts_folded_by(&FOLD_CHANGED_ON_SQLITE),
    }
}

/// `fold` with a lowering that panics on `target` only, a bug in user code.
fn fold_panicking_on(
    target: DialectId,
    dialect: &dyn Dialect,
    args: Vec<ExprNode>,
) -> Result<ExprNode, DslError> {
    assert_ne!(dialect.id(), target, "a broken lowering");

    lowered(args)
}

fn fold_panicking_on_postgres(
    dialect: &dyn Dialect,
    args: Vec<ExprNode>,
) -> Result<ExprNode, DslError> {
    fold_panicking_on(DialectId::Postgres, dialect, args)
}

fn fold_panicking_on_mysql(
    dialect: &dyn Dialect,
    args: Vec<ExprNode>,
) -> Result<ExprNode, DslError> {
    fold_panicking_on(DialectId::MySql, dialect, args)
}

fn fold_panicking_on_sqlite(
    dialect: &dyn Dialect,
    args: Vec<ExprNode>,
) -> Result<ExprNode, DslError> {
    fold_panicking_on(DialectId::Sqlite, dialect, args)
}

static FOLD_PANICKING_ON_POSTGRES: DslFnDef = DslFnDef {
    name: "fold",
    lower: fold_panicking_on_postgres,
    eval: None,
};
static FOLD_PANICKING_ON_MYSQL: DslFnDef = DslFnDef {
    name: "fold",
    lower: fold_panicking_on_mysql,
    eval: None,
};
static FOLD_PANICKING_ON_SQLITE: DslFnDef = DslFnDef {
    name: "fold",
    lower: fold_panicking_on_sqlite,
    eval: None,
};

/// [`create_accounts_folded`], with `fold`'s lowering for `dialect`
/// panicking and every other dialect's left as it was.
pub fn create_accounts_folded_panicking_on(dialect: DialectId) -> fn() -> Plan {
    match dialect {
        DialectId::Postgres => || create_accounts_folded_by(&FOLD_PANICKING_ON_POSTGRES),
        DialectId::MySql => || create_accounts_folded_by(&FOLD_PANICKING_ON_MYSQL),
        _ => || create_accounts_folded_by(&FOLD_PANICKING_ON_SQLITE),
    }
}
