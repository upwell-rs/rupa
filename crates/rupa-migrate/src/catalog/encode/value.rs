//! The records of default values, and of JSON in a canonical form.

use rupa_core::Value;

use super::Encoder;

impl Encoder<'_> {
    /// Default literals. Values no dialect can write as a default are still
    /// recorded distinctly; validation rejects them before execution.
    pub(super) fn value(&mut self, value: &Value) {
        match value {
            Value::Bool(b) => {
                self.str("bool");
                self.flag(*b);
            }
            Value::I16(n) => self.number("i16", &n.to_be_bytes()),
            Value::I32(n) => self.number("i32", &n.to_be_bytes()),
            Value::I64(n) => self.number("i64", &n.to_be_bytes()),
            Value::F32(n) => self.number("f32", &n.to_bits().to_be_bytes()),
            Value::F64(n) => self.number("f64", &n.to_bits().to_be_bytes()),
            Value::Text(text) => {
                self.str("text");
                self.str(text);
            }
            Value::Json(json) => {
                self.str("json");
                self.json(json);
            }
            Value::Enum(label) => {
                self.str("enum");
                self.str(label.as_str());
            }
            Value::Composite(composite) => {
                self.str("composite");
                self.custom(composite.ty());
                self.len(composite.fields().len());

                for field in composite.fields() {
                    self.value(field);
                }
            }
            Value::Array(array) => {
                self.str("array");
                self.custom(array.ty());
                self.len(array.elements().len());

                for element in array.elements() {
                    self.value(element);
                }
            }
            Value::Set(set) => {
                self.custom(set.ty());
                self.number("set", &set.bits().to_be_bytes());
            }
            other => {
                self.str("other");
                self.str(&format!("{other:?}"));
            }
        }
    }

    /// JSON in a canonical form of its own: object keys sorted, numbers by
    /// kind, independent of `serde_json`'s `preserve_order` or
    /// `arbitrary_precision` in the consuming build.
    fn json(&mut self, json: &serde_json::Value) {
        match json {
            serde_json::Value::Null => self.str("null"),
            serde_json::Value::Bool(b) => {
                self.str("bool");
                self.flag(*b);
            }
            serde_json::Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
                (Some(i), _, _) => self.number("int", &i.to_be_bytes()),
                (None, Some(u), _) => self.number("uint", &u.to_be_bytes()),
                (None, None, Some(f)) => self.number("float", &f.to_bits().to_be_bytes()),
                (None, None, None) => {
                    self.str("number");
                    self.str(&n.to_string());
                }
            },
            serde_json::Value::String(text) => {
                self.str("string");
                self.str(text);
            }
            serde_json::Value::Array(items) => {
                self.str("array");
                self.len(items.len());

                for item in items {
                    self.json(item);
                }
            }
            serde_json::Value::Object(map) => {
                let mut entries: Vec<_> = map.iter().collect();

                entries.sort_by(|a, b| a.0.cmp(b.0));
                self.str("object");
                self.len(entries.len());

                for (key, value) in entries {
                    self.str(key);
                    self.json(value);
                }
            }
        }
    }
}
