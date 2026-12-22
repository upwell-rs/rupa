#[doc = " How someone feels\\."]
#[doc = ""]
#[doc = " The PostgreSQL enum `mood`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `profiles.mood`"]
#[doc = " - `profiles.moods`"]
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

#[doc = " The PostgreSQL composite type `address`. Every field is an `Option`, since PostgreSQL can't make one `NOT NULL`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `profiles.home`"]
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
#[doc = " - `profiles.shipments`"]
#[derive(__rupa::Composite, ::std::fmt::Debug, ::std::clone::Clone, ::std::cmp::PartialEq)]
#[rupa(crate = __rupa)]
#[composite(name = "shipment")]
pub struct Shipment {
    #[doc = " Database type `address`."]
    pub origin: ::std::option::Option<Address>,
    #[doc = " Database type `address[]`."]
    pub stops: ::std::option::Option<::std::vec::Vec<Address>>,
}

#[doc = " The table `accounts`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity, PartialEq)]
#[rupa(crate = __rupa)]
#[entity(table = "accounts", get, insert, update, update_columns, delete)]
pub struct Accounts {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
    #[doc = " Database type `character varying(80)`."]
    pub name: __rupa::VarChar<80>,
    #[doc = " Database type `boolean`."]
    pub active: bool,
    #[doc = " Database type `double precision`."]
    pub score: ::std::option::Option<f64>,
    #[doc = " Database type `bytea`."]
    pub avatar: ::std::option::Option<__rupa::core::__deps::bytes::Bytes>,
}

#[doc = " The table `logins`."]
#[doc = ""]
#[doc = " Indexes:"]
#[doc = " - `logins_account`: on `account_id`"]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity, PartialEq)]
#[rupa(crate = __rupa)]
#[entity(table = "logins", get, insert, update, update_columns, delete)]
pub struct Logins {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
    #[doc = " Database type `bigint`."]
    #[column(references = Accounts)]
    pub account_id: i64,
    #[doc = " Database type `text`."]
    pub address: ::std::string::String,
}

#[doc = " The table `profiles`."]
#[doc = ""]
#[doc = " Columns left out:"]
#[doc = " - `search`, of the type `tsvector`"]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity, PartialEq)]
#[rupa(crate = __rupa)]
#[entity(table = "profiles", get, insert, update, update_columns, delete)]
pub struct Profiles {
    #[doc = " Database type `bigint`."]
    #[id]
    pub id: i64,
    #[doc = " Database type `mood`."]
    pub mood: Mood,
    #[doc = " Database type `mood[]`."]
    pub moods: ::std::option::Option<::std::vec::Vec<Mood>>,
    #[doc = " Database type `address`."]
    pub home: ::std::option::Option<Address>,
    #[doc = " Database type `shipment[]`."]
    pub shipments: ::std::vec::Vec<Shipment>,
    #[doc = " Database type `email`, a domain over `text`."]
    pub email: ::std::string::String,
    #[doc = " Database type `sales.priority`."]
    pub priority: crate::Priority,
}

#[doc = " The table `tagged`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity, PartialEq)]
#[rupa(crate = __rupa)]
#[entity(table = "tagged", get, insert, update, update_columns, delete)]
pub struct Tagged {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
    #[doc = " Database type `text[]`."]
    pub labels: ::std::vec::Vec<::std::string::String>,
    #[doc = " Database type `double precision[]`."]
    pub scores: ::std::option::Option<::std::vec::Vec<f64>>,
}
