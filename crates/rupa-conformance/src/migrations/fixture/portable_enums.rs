//! Plans that create an enum, use it in columns and sets, and change it
//! later, and the entities an application reads them with before and after.

use enumset::{EnumSet, EnumSetType};
use rupa::core::ScalarColumn as _;
use rupa::core::custom::{CustomType, TypeName};
use rupa::core::ir::TableRef;
use rupa::migrate::Plan;
use rupa::migrate::schema::{
    ColumnDef, ColumnDefault, ColumnType, Table, TypeChange, TypeKind, TypeRef, ValuePosition,
};
use rupa::{Entity, EnumValue, Relation as _};

/// The enum of [`JobState`].
const JOB_STATE: TypeRef = TypeRef::named("job state");

/// The table the jobs move to.
const WORK: TableRef = TableRef::new("work");

/// The state of a job. Its first bit is free for a state before the others.
#[derive(EnumValue, EnumSetType, Debug)]
#[enum_value(name = "job state", rename_all = "lowercase")]
pub enum JobState {
    New = 1,
    #[enum_value(rename = "it's \"busy\"")]
    Busy = 2,
    Done = 3,
}

/// [`JobState`] once every migration ran.
#[derive(EnumValue, EnumSetType, Debug)]
#[enum_value(name = "work state", rename_all = "lowercase")]
pub enum WorkState {
    Late = 0,
    New = 1,
    #[enum_value(rename = "in 'progress'")]
    Busy = 2,
    Done = 3,
}

/// A job, with every state it was in.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "jobs", insert)]
pub struct Job {
    #[id]
    pub id: i64,
    pub state: JobState,
    pub previous: Option<JobState>,
    pub past: EnumSet<JobState>,
}

/// A [`Job`] once every migration ran.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "work", insert)]
pub struct Work {
    #[id]
    pub id: i64,
    pub status: WorkState,
    pub previous: Option<WorkState>,
    pub past: EnumSet<WorkState>,
}

/// Another table with a [`JobState`].
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "drafts", insert)]
pub struct Draft {
    #[id]
    pub id: i64,
    pub state: JobState,
}

/// The state a snapshot past [`rename_busy`] creates.
static LATER: CustomType = CustomType::enumeration(&["late", "new", "in 'progress'", "done"])
    .named(TypeName::new(None, "job state", r#""job state""#));

static LATER_SET: CustomType = CustomType::set(&LATER);

/// [`JobState`]'s enum by its name with a schema.
static QUALIFIED: CustomType = CustomType::enumeration(&["new", "it's \"busy\"", "done"]).named(
    TypeName::new(Some("public"), "job state", r#""public"."job state""#),
);

/// A table no plan creates.
const NOTES: TableRef = TableRef::new("notes");

/// [`NOTES`] once [`move_moods`] ran.
const ENTRIES: TableRef = TableRef::new("entries");

/// An enum whose labels hold a quote and a backslash.
static ODD: CustomType =
    CustomType::enumeration(&[r"a\b", "it's"]).named(TypeName::new(None, "odd", r#""odd""#));

const ODD_REF: TypeRef = TypeRef::named("odd");

fn add(ty: TypeRef, value: &'static str, position: ValuePosition) -> Plan {
    Plan::new().alter_type(ty, TypeChange::AddValue { value, position })
}

fn rename(ty: TypeRef, from: &'static str, to: &'static str) -> Plan {
    Plan::new().alter_type(ty, TypeChange::RenameValue { from, to })
}

/// Creates the enum of [`JobState`].
pub fn create_job_state() -> Plan {
    Plan::new().create_type(JobState::TYPE)
}

/// Creates the table of [`Job`], whose state is done by default, with a
/// column of the enum that goes away again, and a table that does.
pub fn create_jobs() -> Plan {
    Plan::new()
        .create_table(
            Table::of::<Job>()
                .column(
                    ColumnDef::new("state", JobState::COLUMN_TYPE)
                        .default(ColumnDefault::Value(JobState::Done.to_value())),
                )
                .column(ColumnDef::new("former", JobState::COLUMN_TYPE).nullable()),
        )
        .create_table(
            Table::named("archived_jobs").column(ColumnDef::new("state", JobState::COLUMN_TYPE)),
        )
}

/// Renames the table and a column of it, and drops the others.
pub fn move_jobs() -> Plan {
    Plan::new()
        .rename_table(Job::TABLE, "work")
        .rename_column(WORK, "state", "status")
        .drop_column(WORK, "former")
        .drop_table(TableRef::new("archived_jobs"))
}

/// Adds a label before every other one.
pub fn add_late() -> Plan {
    add(JOB_STATE, "late", ValuePosition::Before("new"))
}

/// Renames the label of [`JobState::Busy`], which rows have.
pub fn rename_busy() -> Plan {
    rename(JOB_STATE, "it's \"busy\"", "in 'progress'")
}

/// Takes [`rename_busy`] back.
pub fn restore_busy() -> Plan {
    rename(JOB_STATE, "in 'progress'", "it's \"busy\"")
}

/// Creates the table of [`Draft`].
pub fn create_drafts() -> Plan {
    Plan::new().create_table(Table::of::<Draft>())
}

/// Renames the label [`add_late`] added.
pub fn rename_late() -> Plan {
    rename(JOB_STATE, "late", "too late")
}

/// Renames the enum to that of [`WorkState`].
pub fn rename_job_state() -> Plan {
    Plan::new().rename_type(JOB_STATE, TypeKind::Enum, "work state")
}

/// Drops every table and then the enum.
pub fn drop_work() -> Plan {
    Plan::new()
        .drop_table(WORK)
        .drop_table(Draft::TABLE)
        .drop_type(TypeRef::named("work state"), TypeKind::Enum)
}

/// Creates what the plans through [`rename_busy`] leave.
pub fn create_work_as_moved() -> Plan {
    let state = ColumnType::Custom(&LATER);

    Plan::new().create_type(&LATER).create_table(
        Table::of::<Work>()
            .column(
                ColumnDef::new("status", state)
                    .default(ColumnDefault::Value(JobState::Done.to_value())),
            )
            .column(ColumnDef::new("previous", state).nullable())
            .column(ColumnDef::new("past", ColumnType::Custom(&LATER_SET))),
    )
}

/// Creates the enum and the tables of [`Job`] and [`Draft`].
pub fn create_jobs_and_drafts() -> Plan {
    Plan::new()
        .create_type(JobState::TYPE)
        .create_table(Table::of::<Job>())
        .create_table(Table::of::<Draft>())
}

/// Takes [`create_jobs_and_drafts`] back.
pub fn drop_jobs_and_drafts() -> Plan {
    Plan::new()
        .drop_table(Draft::TABLE)
        .drop_table(Job::TABLE)
        .drop_type(JOB_STATE, TypeKind::Enum)
}

/// Creates the enum and the table of [`Draft`], which is busy by default.
pub fn create_busy_drafts() -> Plan {
    let busy = ColumnDefault::Value(JobState::Busy.to_value());

    Plan::new().create_type(JobState::TYPE).create_table(
        Table::of::<Draft>().column(ColumnDef::new("state", JobState::COLUMN_TYPE).default(busy)),
    )
}

/// Creates an enum with a backslash in a label, and a table of it.
pub fn create_odd_labels() -> Plan {
    Plan::new()
        .create_type(&ODD)
        .create_table(Table::named("odds").column(ColumnDef::new("odd", ColumnType::Custom(&ODD))))
}

/// Adds a label with a backslash and quotes, and renames one to another.
pub fn change_odd_labels() -> Plan {
    let ends = r#"\'""#;

    add(ODD_REF, ends, ValuePosition::Last).alter_type(
        ODD_REF,
        TypeChange::RenameValue {
            from: r"a\b",
            to: r"it's a\\b",
        },
    )
}

/// Renames the label of [`JobState::Busy`] to itself.
pub fn keep_busy() -> Plan {
    rename(JOB_STATE, "it's \"busy\"", "it's \"busy\"")
}

/// Drops the table of [`Draft`] and the enum.
pub fn drop_drafts_and_job_state() -> Plan {
    Plan::new()
        .drop_table(Draft::TABLE)
        .drop_type(JOB_STATE, TypeKind::Enum)
}

/// Creates the table of [`Draft`], naming the enum with its schema.
pub fn create_drafts_by_another_name() -> Plan {
    Plan::new().create_table(
        Table::of::<Draft>().column(ColumnDef::new("state", ColumnType::Custom(&QUALIFIED))),
    )
}

/// Creates the enum and columns of it on [`NOTES`].
pub fn add_moods() -> Plan {
    Plan::new()
        .create_type(JobState::TYPE)
        .add_column_to(
            NOTES,
            ColumnDef::new("mood", JobState::COLUMN_TYPE).nullable(),
        )
        .add_column_to(
            NOTES,
            ColumnDef::new("former", JobState::COLUMN_TYPE).nullable(),
        )
}

/// Renames [`NOTES`] and a column of it, and drops the other.
pub fn move_moods() -> Plan {
    Plan::new()
        .rename_table(NOTES, "entries")
        .rename_column(ENTRIES, "mood", "state")
        .drop_column(ENTRIES, "former")
}

/// Adds a label, and then a comment to the column that has it.
pub fn add_and_comment_mood() -> Plan {
    add_late().comment_column(
        ENTRIES,
        ColumnDef::new("state", JobState::COLUMN_TYPE)
            .nullable()
            .comment("how it is"),
    )
}
