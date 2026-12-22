#[doc = " The table `counters`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity, serde::Serialize)]
#[rupa(crate = __rupa)]
#[entity(table = "counters", get)]
#[serde(rename_all = "camelCase")]
pub struct Counters {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
    #[doc = " Database type `bigint`, with a default."]
    #[column(generated)]
    pub hits: i64,
}

#[doc = " The table `crm.People Records`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity, serde::Serialize, ::std::cmp::PartialEq)]
#[rupa(crate = __rupa)]
#[entity(table = "People Records", schema = "crm", get, insert, update, update_columns, delete)]
#[serde(rename_all = "camelCase")]
# [serde (rename = "person")] # [must_use]
pub struct Person {
    #[doc = " Database type `integer`."]
    #[id]
    #[column(name = "ID")]
    pub id: i32,
    #[doc = " Database type `text`."]
    pub r#type: ::std::string::String,
    #[doc = " Database type `text`."]
    #[column(name = "self")]
    #[serde(skip)]
    pub owner: ::std::option::Option<::std::string::String>,
    #[doc = " Database type `timestamp without time zone`."]
    #[column(name = "CreatedAt")]
    pub created_at: ::std::option::Option<__rupa::core::__deps::chrono::NaiveDateTime>,
    #[doc = " Database type `boolean`."]
    #[column(name = "2fa")]
    pub _2fa: ::std::option::Option<bool>,
    #[doc = " Database type `smallint`."]
    #[column(name = "HTTPStatus")]
    pub http_status: ::std::option::Option<i16>,
    #[doc = " Database type `jsonb`."]
    #[column(json)]
    pub prefs: ::std::option::Option<::std::collections::BTreeMap<String, String>>,
    #[doc = " Database type `citext`."]
    pub email: ::std::option::Option<::std::string::String>,
    #[doc = " Database type `text`, with a default."]
    pub status: ::std::string::String,
}

#[doc = " The table `sales.orders`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity, serde::Serialize)]
#[rupa(crate = __rupa)]
#[entity(table = "orders", schema = "sales", get)]
#[serde(rename_all = "camelCase")]
pub struct SalesOrder {
    #[doc = " Database type `bigint`."]
    #[id]
    pub id: i64,
}
