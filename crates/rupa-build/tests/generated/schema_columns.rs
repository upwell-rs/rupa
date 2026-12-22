#[doc = " The table `all_types`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "all_types", get, insert, update, update_columns, delete)]
pub struct AllTypes {
    #[doc = " Database type `integer`."]
    #[id]
    pub id: i32,
    #[doc = " Database type `boolean`."]
    pub flag: bool,
    #[doc = " Database type `smallint`."]
    pub small: i16,
    #[doc = " Database type `bigint`."]
    pub big: ::std::option::Option<i64>,
    #[doc = " Database type `real`."]
    pub single: f32,
    #[doc = " Database type `double precision`."]
    pub double: f64,
    #[doc = " Database type `numeric(10,2)`."]
    pub amount: ::std::option::Option<__rupa::Decimal<10, 2>>,
    #[doc = " Database type `varchar(8)`."]
    pub code: __rupa::VarChar<8>,
    #[doc = " Database type `bytea`."]
    pub data: ::std::option::Option<__rupa::core::__deps::bytes::Bytes>,
    #[doc = " Database type `varbinary(32)`."]
    pub digest: __rupa::VarBinary<32>,
    #[doc = " Database type `binary(16)`."]
    pub hash: [u8; 16],
    #[doc = " Database type `uuid`."]
    pub external: __rupa::core::__deps::uuid::Uuid,
    #[doc = " Database type `date`."]
    pub day: __rupa::core::__deps::chrono::NaiveDate,
    #[doc = " Database type `time without time zone`."]
    pub at: __rupa::core::__deps::chrono::NaiveTime,
    #[doc = " Database type `timestamp without time zone`."]
    pub local: __rupa::core::__deps::chrono::NaiveDateTime,
    #[doc = " Database type `jsonb`."]
    pub prefs: ::std::option::Option<__rupa::Json<__rupa::core::__deps::serde_json::Value>>,
    #[doc = " Database type `text[]`."]
    pub labels: ::std::option::Option<::std::vec::Vec<::std::string::String>>,
}

#[doc = " The table `files`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "files", get, insert, update, update_columns, delete)]
pub struct Files {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
    #[doc = " Database type `text`."]
    pub name: ::std::string::String,
    #[doc = " Database type `bytea`."]
    pub body: __rupa::core::__deps::bytes::Bytes,
}

#[doc = " Notes users write\\."]
#[doc = " One per \\\"author\\\"\\, kept in C\\:\\\\notes\\."]
#[doc = " indented"]
#[doc = " \\`\\`\\`rust"]
#[doc = " panic\\!\\(\\\"run me\\\"\\)"]
#[doc = " \\`\\`\\`"]
#[doc = " \\> \\`\\`\\`"]
#[doc = " \\> panic\\!\\(\\)"]
#[doc = " \\> \\`\\`\\`"]
#[doc = " \\>     panic\\!\\(\\)"]
#[doc = " \\- code"]
#[doc = ""]
#[doc = " panic\\!\\(\\)"]
#[doc = " 1\\. first"]
#[doc = " \\<script\\>alert\\(1\\)\\<\\/script\\>"]
#[doc = " \\<img src\\=x onerror\\=alert\\(1\\)\\>"]
#[doc = ""]
#[doc = " The table `notes`."]
#[doc = ""]
#[doc = " Indexes:"]
#[doc = " - `notes_body`: on `body`"]
#[doc = " - `notes_title_lower`: on `lower((title)::text)` where `(body IS NOT NULL)`"]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "notes", get, insert, update, update_columns, delete)]
pub struct Notes {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
    #[doc = " The title\\,"]
    #[doc = " shown in lists\\."]
    #[doc = ""]
    #[doc = " Database type `character varying(200)`."]
    pub title: __rupa::VarChar<200>,
    #[doc = " Database type `text`."]
    pub body: ::std::option::Option<::std::string::String>,
    #[doc = " Database type `timestamp with time zone`, with a default."]
    #[column(generated)]
    pub created_at: __rupa::core::__deps::chrono::DateTime<__rupa::core::__deps::chrono::Utc>,
    #[doc = " Database type `integer`, computed."]
    #[column(generated)]
    pub word_count: ::std::option::Option<i32>,
}

#[doc = " The table `odd \"name\\`."]
#[doc = ""]
#[doc = " Indexes:"]
#[doc = " - ```` odd `index` > ``` ````: on ``back`tick``"]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "odd \"name\\", get, insert, update, update_columns, delete)]
pub struct OddName {
    #[doc = " Database type `integer`."]
    #[id]
    pub id: i32,
    #[doc = " Database type `text`."]
    #[column(name = "quoted\"col")]
    pub quoted_col: ::std::option::Option<::std::string::String>,
    #[doc = " Database type `text`."]
    #[column(name = "back`tick")]
    pub back_tick: ::std::option::Option<::std::string::String>,
    #[doc = " Database type ```` text ``` panic!() ``` ````."]
    #[column(name = "`edge``")]
    pub edge: ::std::option::Option<::std::string::String>,
}
