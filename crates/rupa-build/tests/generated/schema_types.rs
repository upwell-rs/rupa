#[doc = " The PostgreSQL enum `grade`."]
#[doc = ""]
#[doc = " No column uses it."]
#[derive(__rupa::EnumValue, ::std::fmt::Debug, ::std::clone::Clone, ::std::marker::Copy, ::std::cmp::PartialEq, ::std::cmp::Eq, ::std::hash::Hash)]
#[rupa(crate = __rupa)]
#[enum_value(name = "grade")]
pub enum Grade {
    #[doc = " The label `Low Value`."]
    #[enum_value(rename = "Low Value")]
    LowValue,
    #[doc = " The label `high.value`."]
    #[enum_value(rename = "high.value")]
    HighValue,
}

#[doc = " How someone \\*feels\\*\\."]
#[doc = ""]
#[doc = " The PostgreSQL enum `mood`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `people.mood`"]
#[doc = " - `people.moods`"]
#[doc = " - `visits.mood`"]
#[doc = " - `address.mood`"]
#[derive(__rupa::EnumValue, ::std::fmt::Debug, ::std::clone::Clone, ::std::marker::Copy, ::std::cmp::PartialEq, ::std::cmp::Eq, ::std::hash::Hash)]
#[rupa(crate = __rupa)]
#[enum_value(name = "mood", rename_all = "snake_case")]
pub enum Mood {
    #[doc = " The label `happy`."]
    Happy,
    #[doc = " The label `in_progress`."]
    InProgress,
    #[doc = " The label `very sad`."]
    #[enum_value(rename = "very sad")]
    VerySad,
}

const _: () = ::std::assert!(
    __rupa::core::__macro_support::has_labels::<crate::Priority>(&["low", "high"]),
    "the enum `crate::Priority` doesn't have the labels of `sales.priority`",
);

#[doc = " The PostgreSQL enum `sales.status`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `visits.status`"]
#[derive(__rupa::EnumValue, ::std::fmt::Debug, ::std::clone::Clone, ::std::marker::Copy, ::std::cmp::PartialEq, ::std::cmp::Eq, ::std::hash::Hash, ::std::cmp::PartialOrd)]
#[rupa(crate = __rupa)]
#[enum_value(schema = "sales", name = "status")]
pub enum Status {
    #[doc = " The label `New`."]
    New,
    #[doc = " The label `InProgress`."]
    #[enum_value(rename = "InProgress")]
    Doing,
}

#[doc = " The PostgreSQL composite type `address`. Every field is an `Option`, since PostgreSQL can't make one `NOT NULL`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `people.home`"]
#[doc = " - `shipment.origin`"]
#[doc = " - `shipment.stops`"]
#[derive(__rupa::Composite, ::std::fmt::Debug, ::std::clone::Clone, ::std::cmp::PartialEq)]
#[rupa(crate = __rupa)]
#[composite(name = "address")]
pub struct Address {
    #[doc = " Database type `text`."]
    pub street: ::std::option::Option<::std::string::String>,
    #[doc = " Database type `character varying(10)`."]
    #[composite(rename = "zip code")]
    pub zip_code: ::std::option::Option<__rupa::VarChar<10>>,
    #[doc = " Database type `mood`."]
    pub mood: ::std::option::Option<Mood>,
    #[doc = " Database type `text[]`."]
    pub lines: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}

#[doc = " The PostgreSQL composite type `shipment`. Every field is an `Option`, since PostgreSQL can't make one `NOT NULL`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `visits.shipments`"]
#[derive(__rupa::Composite, ::std::fmt::Debug, ::std::clone::Clone, ::std::cmp::PartialEq)]
#[rupa(crate = __rupa)]
#[composite(name = "shipment")]
#[must_use]
pub struct Shipment {
    #[doc = " Database type `address`."]
    pub origin: ::std::option::Option<Address>,
    #[doc = " Database type `address[]`."]
    pub stops: ::std::option::Option<::std::vec::Vec<Address>>,
}

#[doc = " The table `people`."]
#[doc = ""]
#[doc = " Columns left out:"]
#[doc = " - `search`, of the type `tsvector`"]
#[doc = " - `legacy`, of the type `tsvector`"]
#[doc = ""]
#[doc = " A column left out is `NOT NULL` without a default, so rows can't be inserted through this type."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "people", get, update, update_columns, delete)]
pub struct People {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
    #[doc = " Database type `mood`."]
    pub mood: Mood,
    #[doc = " Database type `mood[]`."]
    pub moods: ::std::option::Option<::std::vec::Vec<Mood>>,
    #[doc = " Database type `address`."]
    pub home: ::std::option::Option<Address>,
    #[doc = " Database type `email`, a domain over `text`."]
    pub email: ::std::string::String,
    #[doc = " Database type `sales.priority`."]
    pub priority: crate::Priority,
}

#[doc = " The table `visits`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "visits", get, insert, update, update_columns, delete)]
pub struct Visits {
    #[doc = " Database type `bigint`."]
    #[id]
    pub id: i64,
    #[doc = " Database type `mood`."]
    pub mood: ::std::option::Option<Mood>,
    #[doc = " Database type `sales.status`."]
    pub status: Status,
    #[doc = " Database type `shipment[]`."]
    pub shipments: ::std::vec::Vec<Shipment>,
}
