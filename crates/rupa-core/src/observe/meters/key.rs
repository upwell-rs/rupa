//! [`key!`]: the key of a metric with its labels.

/// The `&'static Key` of the metric `$name` with the given labels, such as
/// `key!(NAME, dialect(info.dialect), outcome(end))`.
///
/// It expands to a `match` for each label, one inside the other, with a
/// `static` key for each combination of values. A value a label could newly
/// have is therefore a missing match arm and fails the build until it is
/// listed here.
macro_rules! key {
    ($name:ident, $($label:ident($value:expr)),+ $(,)?) => {
        key!(@next $name [$($label($value))+] [])
    };

    (@next $name:ident [] [$(($label:ident $ty:ident $variant:ident $spelled:ident))+]) => {{
        static LABELS: &[Label] =
            &[$(Label::from_static_parts($label, $ty::$variant.$spelled())),+];
        static KEY: Key = Key::from_static_parts($name, LABELS);

        &KEY
    }};
    (@next $name:ident [dialect($value:expr) $($rest:tt)*] $done:tt) => {
        key!(@arms $name ($value) DialectId [
            Postgres MySql Sqlite Memory
        ] [(DIALECT as_str)] [$($rest)*] $done)
    };
    (@next $name:ident [operation($value:expr) $($rest:tt)*] $done:tt) => {
        key!(@arms $name ($value) Operation [
            Select Exists Count Insert Update Delete Raw Lock Security
        ] [(OPERATION as_str)] [$($rest)*] $done)
    };
    (@next $name:ident [outcome($value:expr) $($rest:tt)*] $done:tt) => {
        key!(@arms $name (Outcome::from($value)) Outcome [
            Succeeded Failed Cancelled
        ] [(OUTCOME as_str)] [$($rest)*] $done)
    };
    (@next $name:ident [transaction_kind($value:expr) $($rest:tt)*] $done:tt) => {
        key!(@arms $name ($value) TransactionKind [
            Transaction Savepoint
        ] [(KIND as_str)] [$($rest)*] $done)
    };
    (@next $name:ident [transaction_outcome($value:expr) $($rest:tt)*] $done:tt) => {
        key!(@transaction_outcome $name ($value) [(OUTCOME as_str)] [$($rest)*] $done)
    };
    (@next $name:ident [transaction_outcome_and_step($value:expr) $($rest:tt)*] $done:tt) => {
        key!(@transaction_outcome $name ($value) [
            (OUTCOME as_str) (FAILED_STEP failed_step)
        ] [$($rest)*] $done)
    };
    (@next $name:ident [command($value:expr) $($rest:tt)*] $done:tt) => {
        key!(@arms $name ($value) MigrationCommand [
            Apply Revert Recover Adopt Inspect ReadSchema
        ] [(COMMAND as_str)] [$($rest)*] $done)
    };
    (@next $name:ident [direction($value:expr) $($rest:tt)*] $done:tt) => {
        key!(@arms $name ($value) MigrationDirection [
            Apply Undo
        ] [(DIRECTION as_str)] [$($rest)*] $done)
    };
    (@next $name:ident [schema_change($value:expr) $($rest:tt)*] $done:tt) => {
        key!(@arms $name ($value) SchemaChangeKind [
            CreateTable DropTable RenameTable
            AddColumn DropColumn RenameColumn
            CreateIndex DropIndex
            AddConstraint DropConstraint
            CommentTable CommentColumn
            CreateType AlterType RenameType DropType
        ] [(KIND as_str)] [$($rest)*] $done)
    };

    (@transaction_outcome $name:ident ($value:expr) $labels:tt $rest:tt $done:tt) => {
        key!(@arms $name (TransactionOutcome::from($value)) TransactionOutcome [
            Committed RolledBack Dropped BeginFailed CommitFailed RollbackFailed
        ] $labels $rest $done)
    };
    (@arms $name:ident ($value:expr) $ty:ident [$($variant:ident)+] $labels:tt $rest:tt $done:tt) => {
        match $value {
            $($ty::$variant => key!(@push $name $rest $done $ty $variant $labels),)+
        }
    };
    (@push $name:ident $rest:tt [$($done:tt)*] $ty:ident $variant:ident
        [$(($label:ident $spelled:ident))+]) => {
        key!(@next $name $rest [$($done)* $(($label $ty $variant $spelled))+])
    };
}

pub(super) use key;
