#[doc = " The labels of the MySQL columns `orders.status`, `invoices.status`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `invoices.status`"]
#[doc = " - `orders.status`"]
#[derive(__rupa::EnumValue, ::std::fmt::Debug, ::std::clone::Clone, ::std::marker::Copy, ::std::cmp::PartialEq, ::std::cmp::Eq, ::std::hash::Hash)]
#[rupa(crate = __rupa)]
#[enum_value(rename_all = "snake_case")]
pub enum Status {
    #[doc = " The label `new`."]
    New,
    #[doc = " The label `in progress`."]
    #[enum_value(rename = "in progress")]
    InProgress,
    #[doc = " The label `done`."]
    Done,
}

#[doc = " The labels of the MySQL column `invoices.tags`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `invoices.tags`"]
#[doc = ""]
#[doc = " A `SET` column holds a set of it, an `enumset::EnumSet`: the application depends on `enumset` itself, since its derive doesn't work through a re-export. Each variant keeps the discriminant of its bit."]
#[derive(__rupa::EnumValue, ::enumset::EnumSetType, ::std::fmt::Debug, ::std::hash::Hash)]
#[rupa(crate = __rupa)]
#[enum_value(rename_all = "snake_case")]
pub enum InvoicesTags {
    #[doc = " The label `express`."]
    Express = 0,
    #[doc = " The label `urgent`."]
    Urgent = 1,
    #[doc = " The label `gift`."]
    Gift = 2,
}

#[doc = " The labels of the MySQL column `orders.flags`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `orders.flags`"]
#[doc = ""]
#[doc = " A `SET` column holds a set of it, an `enumset::EnumSet`: the application depends on `enumset` itself, since its derive doesn't work through a re-export. Each variant keeps the discriminant of its bit."]
#[derive(__rupa::EnumValue, ::enumset::EnumSetType, ::std::fmt::Debug, ::std::hash::Hash)]
#[rupa(crate = __rupa)]
#[enum_value(rename_all = "snake_case")]
pub enum OrdersFlags {
    #[doc = " The label `fragile`."]
    Fragile = 0,
    #[doc = " The label `express`."]
    Express = 1,
    #[doc = " The label `urgent`."]
    Urgent = 2,
    #[doc = " The label `gift`."]
    Gift = 3,
}

#[doc = " The table `accounts`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity, PartialEq)]
#[rupa(crate = __rupa)]
#[entity(table = "accounts", get, insert, update, update_columns, delete)]
pub struct Accounts {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
    #[doc = " Database type `varchar(80)`."]
    pub name: __rupa::VarChar<80>,
    #[doc = " Database type `tinyint(1)`."]
    pub active: bool,
    #[doc = " Database type `double`."]
    pub score: ::std::option::Option<f64>,
    #[doc = " Database type `longblob`."]
    pub avatar: ::std::option::Option<__rupa::core::__deps::bytes::Bytes>,
}

#[doc = " The table `invoices`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity, PartialEq)]
#[rupa(crate = __rupa)]
#[entity(table = "invoices", get, insert, update, update_columns, delete)]
pub struct Invoices {
    #[doc = " Database type `bigint`."]
    #[id]
    pub id: i64,
    #[doc = " Database type `enum('done','new','in progress')`."]
    pub status: Status,
    #[doc = " Database type `set('express','urgent','gift')`."]
    pub tags: ::enumset::EnumSet<InvoicesTags>,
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
    #[doc = " Database type `longtext`."]
    pub address: ::std::string::String,
}

#[doc = " Orders of a shop\\."]
#[doc = ""]
#[doc = " The table `orders`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity, PartialEq)]
#[rupa(crate = __rupa)]
#[entity(table = "orders", get, insert, update, update_columns, delete)]
pub struct Orders {
    #[doc = " Database type `bigint`."]
    #[id]
    pub id: i64,
    #[doc = " Database type `enum('new','in progress','done')`."]
    pub status: Status,
    #[doc = " Database type `set('fragile','express','urgent','gift')`."]
    pub flags: ::std::option::Option<::enumset::EnumSet<OrdersFlags>>,
}
