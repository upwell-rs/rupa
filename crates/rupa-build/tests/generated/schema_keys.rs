#[doc = " The table `categories`."]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "categories", get, insert, update, update_columns, delete)]
pub struct Categories {
    #[doc = " Database type `bigint`, an identity."]
    #[id(generated)]
    pub id: i64,
    #[doc = " Database type `bigint`."]
    #[column(references = Categories)]
    pub parent_id: ::std::option::Option<i64>,
    #[doc = " Database type `bigint`."]
    #[column(references = Categories, relation = parent_2)]
    pub parent: ::std::option::Option<i64>,
}

#[doc = " The table `order_lines`."]
#[doc = ""]
#[doc = " Foreign keys:"]
#[doc = " - (`legacy_product`) references `products` (`id`)"]
#[doc = " - (`code`) references `orders` (`code`)"]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "order_lines", get, insert, update, update_columns, delete, foreign_key(fields = (region, number), references = Orders, relation = orders))]
pub struct OrderLines {
    #[doc = " Database type `integer`."]
    #[id]
    pub region: i32,
    #[doc = " Database type `bigint`."]
    #[id]
    pub number: i64,
    #[doc = " Database type `integer`."]
    #[id]
    pub line: i32,
    #[doc = " Database type `bigint`."]
    #[column(references = Products)]
    pub product_id: ::std::option::Option<i64>,
    #[doc = " Database type `integer`."]
    pub legacy_product: ::std::option::Option<i32>,
    #[doc = " Database type `text`."]
    pub code: ::std::option::Option<::std::string::String>,
}

#[doc = " The table `orders`."]
#[doc = ""]
#[doc = " Indexes:"]
#[doc = " - `orders_reference`: unique on `region`, `reference`"]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "orders", get, insert, update, update_columns, delete, unique_keys("orders_code_key" = (code), "orders_reference" = (region, reference)))]
pub struct Orders {
    #[doc = " Database type `integer`."]
    #[id]
    pub region: i32,
    #[doc = " Database type `bigint`."]
    #[id]
    pub number: i64,
    #[doc = " Database type `text`."]
    pub code: ::std::string::String,
    #[doc = " Database type `text`."]
    pub reference: ::std::string::String,
}

#[doc = " The table `products`."]
#[doc = ""]
#[doc = " Unique keys:"]
#[doc = " - (`sku`)"]
#[doc = ""]
#[doc = " Indexes:"]
#[doc = " - `products_sku_live`: unique on `sku` where `(sku <> '')`"]
#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity)]
#[rupa(crate = __rupa)]
#[entity(table = "products", get, insert, update, update_columns, delete)]
pub struct Products {
    #[doc = " Database type `bigint`."]
    #[id]
    pub id: i64,
    #[doc = " Database type `text`."]
    pub sku: ::std::string::String,
}
