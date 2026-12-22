//! Plans that create, change, rename and drop an enum and a composite type,
//! and a table of both.

use rupa::migrate::Plan;
use rupa::migrate::schema::{ColumnType, Table, TypeChange, TypeKind, TypeRef, ValuePosition};
use rupa::{Composite, Entity, EnumValue, Relation as _};

/// The PostgreSQL enum of [`ParcelState`].
pub const PARCEL_STATE: TypeRef = TypeRef::named("parcel_state");

/// The PostgreSQL composite of [`Address`].
pub const ADDRESS: TypeRef = TypeRef::named("address");

/// The state of a parcel.
#[derive(EnumValue, Debug, Clone, Copy, PartialEq, Eq)]
#[enum_value(name = "parcel_state", rename_all = "kebab-case")]
pub enum ParcelState {
    Packed,
    InTransit,
}

/// Where a parcel goes.
#[derive(Composite, Debug, Clone, PartialEq)]
#[composite(name = "address")]
pub struct Address {
    pub street: Option<String>,
    pub city: Option<String>,
}

/// A parcel with an enum and a composite column.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "parcels", insert)]
pub struct Parcel {
    #[id]
    pub id: i64,
    pub state: ParcelState,
    pub ship_to: Option<Address>,
}

/// Creates the enum, the composite and the table of [`Parcel`].
pub fn create_parcels() -> Plan {
    Plan::new()
        .create_type(ParcelState::TYPE)
        .create_type(Address::TYPE)
        .create_table(Table::of::<Parcel>())
}

/// Creates only the enum of [`ParcelState`].
pub fn create_parcel_state() -> Plan {
    Plan::new().create_type(ParcelState::TYPE)
}

/// Creates the composite of [`Address`] and the table of [`Parcel`], whose
/// column of it only PostgreSQL can hold.
pub fn create_address_and_parcels() -> Plan {
    Plan::new()
        .create_type(Address::TYPE)
        .create_table(Table::of::<Parcel>())
}

/// Creates the composite of [`Address`] alone.
pub fn create_address() -> Plan {
    Plan::new().create_type(Address::TYPE)
}

/// Adds `lost` before every other label and renames `in-transit`.
pub fn change_parcel_state() -> Plan {
    Plan::new()
        .alter_type(
            PARCEL_STATE,
            TypeChange::AddValue {
                value: "lost",
                position: ValuePosition::Before("packed"),
            },
        )
        .alter_type(
            PARCEL_STATE,
            TypeChange::RenameValue {
                from: "in-transit",
                to: "shipped",
            },
        )
}

/// Adds, renames and drops a field of [`ADDRESS`].
pub fn change_address() -> Plan {
    Plan::new()
        .alter_type(
            ADDRESS,
            TypeChange::AddAttribute {
                name: "zip",
                ty: ColumnType::VarChar(10),
            },
        )
        .alter_type(
            ADDRESS,
            TypeChange::RenameAttribute {
                from: "street",
                to: "line",
            },
        )
        .alter_type(ADDRESS, TypeChange::DropAttribute { name: "zip" })
}

/// Renames the field `line` of [`ADDRESS`] back to `street`.
pub fn restore_street() -> Plan {
    Plan::new().alter_type(
        ADDRESS,
        TypeChange::RenameAttribute {
            from: "line",
            to: "street",
        },
    )
}

/// Renames [`ADDRESS`] to `place`.
pub fn rename_address() -> Plan {
    Plan::new().rename_type(ADDRESS, TypeKind::Composite, "place")
}

/// Renames `place` back to [`ADDRESS`].
pub fn rename_place() -> Plan {
    Plan::new().rename_type(TypeRef::named("place"), TypeKind::Composite, "address")
}

/// Drops [`ADDRESS`].
pub fn drop_address() -> Plan {
    Plan::new().drop_type(ADDRESS, TypeKind::Composite)
}

/// Drops the table of [`Parcel`], then both types.
pub fn drop_parcels() -> Plan {
    Plan::new()
        .drop_table(Parcel::TABLE)
        .drop_type(ADDRESS, TypeKind::Composite)
        .drop_type(PARCEL_STATE, TypeKind::Enum)
}

/// Adds the label `lost` and uses it in the same transaction, which
/// PostgreSQL refuses.
pub fn add_and_use_a_label() -> Plan {
    Plan::new()
        .alter_type(
            PARCEL_STATE,
            TypeChange::AddValue {
                value: "lost",
                position: ValuePosition::Last,
            },
        )
        .sql("UPDATE parcels SET state = 'lost'")
}

/// Changes the type of a field of [`ADDRESS`], which a column uses.
pub fn retype_a_used_field() -> Plan {
    Plan::new().alter_type(
        ADDRESS,
        TypeChange::AlterAttribute {
            name: "street",
            ty: ColumnType::VarChar(10),
        },
    )
}

/// Drops [`PARCEL_STATE`], which columns use.
pub fn drop_a_used_type() -> Plan {
    Plan::new().drop_type(PARCEL_STATE, TypeKind::Enum)
}
