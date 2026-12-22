#[doc = " The labels of the MySQL columns `orders.status`, `invoices.status`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `invoices.status`"]
#[doc = " - `orders.status`"]
#[doc = ""]
#[doc = " Other enums with the same labels, which could share one: `OrdersPrevious`."]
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

#[doc = " The labels of the MySQL columns `orders.flags`, `invoices.tags`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `invoices.tags`"]
#[doc = " - `orders.flags`"]
#[doc = ""]
#[doc = " A `SET` column holds a set of it, an `enumset::EnumSet`: the application depends on `enumset` itself, since its derive doesn't work through a re-export. Each variant keeps the discriminant of its bit."]
#[derive(__rupa::EnumValue, ::enumset::EnumSetType, ::std::fmt::Debug, ::std::hash::Hash)]
#[rupa(crate = __rupa)]
#[enum_value(rename_all = "snake_case")]
pub enum Flag {
    #[doc = " The label `express`."]
    Express = 0,
    #[doc = " The label `urgent`."]
    Urgent = 1,
    #[doc = " The label `gift`."]
    Gift = 2,
}

#[doc = " The labels of the MySQL column `invoices.kind`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `invoices.kind`"]
#[derive(__rupa::EnumValue, ::std::fmt::Debug, ::std::clone::Clone, ::std::marker::Copy, ::std::cmp::PartialEq, ::std::cmp::Eq, ::std::hash::Hash)]
#[rupa(crate = __rupa)]
#[enum_value(rename_all = "snake_case")]
pub enum InvoicesKind {
    #[doc = " The label `a`."]
    A,
    #[doc = " The label `b`."]
    B,
}

#[doc = " The labels of the MySQL column `orders.previous`."]
#[doc = ""]
#[doc = " Used by:"]
#[doc = " - `orders.previous`"]
#[doc = ""]
#[doc = " Other enums with the same labels, which could share one: `Status`."]
#[derive(__rupa::EnumValue, ::std::fmt::Debug, ::std::clone::Clone, ::std::marker::Copy, ::std::cmp::PartialEq, ::std::cmp::Eq, ::std::hash::Hash)]
#[rupa(crate = __rupa)]
#[enum_value(rename_all = "snake_case")]
pub enum OrdersPrevious {
    #[doc = " The label `new`."]
    New,
    #[doc = " The label `in progress`."]
    #[enum_value(rename = "in progress")]
    InProgress,
    #[doc = " The label `done`."]
    Done,
}

#[doc = " The table `invoices`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "invoices", get, insert, update, update_columns, delete)]
pub struct Invoices {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
    #[doc = " Database type `enum('done','new','in progress')`."]
    pub status: Status,
    #[doc = " Database type `set('express','urgent','gift')`."]
    pub tags: ::enumset::EnumSet<Flag>,
    #[doc = " Database type `enum('a','b')`."]
    pub kind: ::std::option::Option<InvoicesKind>,
}

#[doc = " Orders of a shop\\."]
#[doc = ""]
#[doc = " The table `orders`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "orders", get, insert, update, update_columns, delete)]
pub struct Orders {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
    #[doc = " Database type `enum('new','in progress','done')`."]
    pub status: Status,
    #[doc = " Database type `set('express','urgent','gift')`."]
    pub flags: ::std::option::Option<::enumset::EnumSet<Flag>>,
    #[doc = " Database type `enum('new','in progress','done')`."]
    pub previous: ::std::option::Option<OrdersPrevious>,
}
