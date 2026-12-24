//! [`DbConfig`] as an aquifer config type.
//!
//! The other config structs derive it. `DbConfig` reads its serialized form by
//! hand, so it takes its schema and defaults from that form and reads through
//! serde.

#[cfg(test)]
mod tests;

use ::aquifer::schema::{ConfigSchema, DescribedValue, ValueSchema, config_value_schema};
use ::aquifer::{Config, DefaultSpec, codec_via_serde};

use super::DbConfig;
use super::db::Raw;

codec_via_serde!(DbConfig);

impl Config for DbConfig {
    const NAME: &'static str = "DbConfig";
    const DEFAULTS: DefaultSpec = Raw::DEFAULTS;
    const SCHEMA: ConfigSchema = Raw::SCHEMA;
}

impl DescribedValue for DbConfig {
    fn describe() -> ValueSchema {
        config_value_schema::<Self>()
    }
}
