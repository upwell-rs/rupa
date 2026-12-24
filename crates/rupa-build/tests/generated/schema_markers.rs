__rupa::table! {
    #[doc = " Every change\\."]
    #[doc = ""]
    #[doc = " A marker for the table `audit_log`, which has no primary key: its rows can be written, but not read as an entity."]
    #[doc = ""]
    #[doc = " Foreign keys:"]
    #[doc = " - (`note_id`) references `notes` (`id`)"]
    #[rupa(crate = __rupa)]
    pub AuditLog = "audit_log" {
        #[doc = " Database type `timestamp with time zone`, with a default."]
        #[column(generated)]
        at: __rupa::core::__deps::chrono::DateTime<__rupa::core::__deps::chrono::Utc>,
        #[doc = " Database type `bigint`."]
        note_id: ::std::option::Option<i64>,
        #[doc = " Database type `jsonb`."]
        entry: ::std::option::Option<__rupa::Json<__rupa::core::__deps::serde_json::Value>>,
    }
}

#[doc = " The table `notes`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "notes", get, insert, update_columns, delete)]
pub struct Notes {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
}

__rupa::table! {
    #[doc = " A marker for the table `archive.wide`, whose primary key has 5 columns, more than an entity can have: its rows can be written, but not read as an entity."]
    #[doc = ""]
    #[doc = " Primary key: (`k1`, `k2`, `k3`, `k4`, `k5`)."]
    #[rupa(crate = __rupa)]
    pub Wide = "archive"."wide" {
        #[doc = " Database type `integer`."]
        k1: i32,
        #[doc = " Database type `integer`."]
        k2: i32,
        #[doc = " Database type `integer`."]
        k3: i32,
        #[doc = " Database type `integer`."]
        k4: i32,
        #[doc = " Database type `integer`."]
        k5: i32,
    }
}
