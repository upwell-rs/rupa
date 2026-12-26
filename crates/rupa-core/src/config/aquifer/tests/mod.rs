//! The config structs read through aquifer: values and defaults, the schema
//! and the errors, each in their own module.

use std::collections::HashMap;

use ::aquifer::schema::{ConfigShape, FieldSchema};
use ::aquifer::sources::Memory;
use ::aquifer::{Config, ConfigError, ConfigManager, MapResolver, Toml};

mod errors;
mod schema;
mod values;

fn load<T: Config>(text: &str) -> Result<T, ConfigError> {
    let values = HashMap::from([
        (
            "DB_URL".to_owned(),
            "postgres://app:s3cret@db/app".to_owned(),
        ),
        ("DB_NAME".to_owned(), "replica".to_owned()),
        ("DB_POOL".to_owned(), "4".to_owned()),
    ]);

    ConfigManager::builder()
        .formats::<Toml>()
        .source(Memory::new(Toml, text))
        .resolver(Box::new(MapResolver(values)))
        .load()?
        .get_config("db")
}

fn loaded<T: Config>(text: &str) -> T {
    load(text).expect("the config is valid")
}

fn fields<T: Config>() -> &'static [FieldSchema] {
    let ConfigShape::Struct(fields) = T::SCHEMA.shape else {
        panic!("{} declares no struct", T::NAME);
    };

    fields
}
