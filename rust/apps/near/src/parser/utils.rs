use alloc::format;
use alloc::string::String;
use core::ops::Div;
use serde::Serializer;

pub const YOCTO_PER_NEAR: u128 = 1_000_000_000_000_000_000_000_000;
pub const GAS_DIVIDER: f64 = 1_000_000_000_000_f64;

use serde_json;
use serde_json::Value;

pub trait Merge {
    fn merge(&mut self, new_json_value: Value);
}

impl Merge for serde_json::Value {
    fn merge(&mut self, new_json_value: Value) {
        merge(self, &new_json_value);
    }
}

fn merge(a: &mut Value, b: &Value) {
    match (a, b) {
        (Value::Object(ref mut a), Value::Object(b)) => {
            for (k, v) in b {
                merge(a.entry(k).or_insert(Value::Null), v);
            }
        }
        (Value::Array(ref mut a), Value::Array(b)) => {
            a.extend(b.clone());
        }
        (Value::Array(ref mut a), Value::Object(b)) => {
            a.extend([Value::Object(b.clone())]);
        }
        (a, b) => {
            *a = b.clone();
        }
    }
}

pub fn format_amount(value: u128) -> String {
    let whole = value / YOCTO_PER_NEAR;
    let fraction = value % YOCTO_PER_NEAR;
    if fraction == 0 {
        return format!("{} NEAR", whole);
    }
    let mut fraction_digits = format!("{:024}", fraction);
    while fraction_digits.ends_with('0') {
        fraction_digits.pop();
    }
    format!("{}.{} NEAR", whole, fraction_digits)
}

pub fn format_option_u128_amount<S>(v: &Option<u128>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(&format_amount(v.unwrap_or_default()))
}

pub fn format_u128_amount<S>(v: &u128, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(&format_amount(*v))
}

pub fn format_gas(value: u64) -> String {
    format!("{} {}", (value as f64).div(GAS_DIVIDER), "TGas")
}

pub fn format_gas_amount<S>(v: &u64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(&format_gas(*v))
}

#[cfg(test)]
mod serde_json_value_updater_test {
    use super::*;
    use alloc::string::ToString;
    use serde_json;
    use serde_json::Value;

    #[test]
    fn it_should_merge_array_string() {
        let mut first_json_value: Value = serde_json::from_str(r#"["a","b"]"#).unwrap();
        let secound_json_value: Value = serde_json::from_str(r#"["b","c"]"#).unwrap();
        first_json_value.merge(secound_json_value);
        assert_eq!(r#"["a","b","b","c"]"#, first_json_value.to_string());
    }

    #[test]
    fn it_should_merge_array_object() {
        let mut first_json_value: Value =
            serde_json::from_str(r#"[{"value":"a"},{"value":"b"}]"#).unwrap();
        let secound_json_value: Value =
            serde_json::from_str(r#"[{"value":"b"},{"value":"c"}]"#).unwrap();
        first_json_value.merge(secound_json_value);
        assert_eq!(
            r#"[{"value":"a"},{"value":"b"},{"value":"b"},{"value":"c"}]"#,
            first_json_value.to_string()
        );
    }

    #[test]
    fn it_should_merge_object() {
        let mut first_json_value: Value =
            serde_json::from_str(r#"{"value1":"a","value2":"b"}"#).unwrap();
        let secound_json_value: Value =
            serde_json::from_str(r#"{"value1":"a","value2":"c","value3":"d"}"#).unwrap();
        first_json_value.merge(secound_json_value);
        assert_eq!(
            r#"{"value1":"a","value2":"c","value3":"d"}"#,
            first_json_value.to_string()
        );
    }

    #[test]
    fn formats_yocto_as_near_with_trimmed_decimals() {
        assert_eq!("0 NEAR", format_amount(0));
        assert_eq!("1 NEAR", format_amount(YOCTO_PER_NEAR));
        assert_eq!("0.00125 NEAR", format_amount(1_250_000_000_000_000_000_000));
        assert_eq!(
            "0.000000000000000000000123 NEAR",
            format_amount(123)
        );
        assert_eq!(
            "0.000000000000000000000001 NEAR",
            format_amount(1)
        );
    }

    #[test]
    fn it_should_merge_string() {
        let mut value_a: Value = Value::String("a".to_string());
        let value_b: Value = Value::String("b".to_string());
        value_a.merge(value_b.clone());
        assert_eq!(value_b.to_string(), value_a.to_string());
    }
}
