//! Felder aus fremdem JSON lesen. Fehlt eines oder hat es einen anderen Typ, kommt der leere Wert.

use serde_json::Value;

pub fn text<'a>(v: &'a Value, feld: &str) -> &'a str {
    v.get(feld).and_then(Value::as_str).unwrap_or("")
}

pub fn liste<'a>(v: &'a Value, feld: &str) -> &'a [Value] {
    v.get(feld).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// Ganze Zahl ab 0; None, wenn sie fehlt
pub fn zahl(v: &Value, feld: &str) -> Option<u64> {
    v.get(feld).and_then(Value::as_u64)
}

/// true nur, wenn dort wirklich `true` steht
pub fn ja(v: &Value, feld: &str) -> bool {
    v.get(feld).and_then(Value::as_bool) == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fehlendes_ist_leer() {
        let v = json!({"t": "x", "l": [1, 2], "z": 7, "j": true, "falsch": 1.5});
        assert_eq!((text(&v, "t"), text(&v, "z"), text(&Value::Null, "t")), ("x", "", ""));
        assert_eq!((liste(&v, "l").len(), liste(&v, "t").len()), (2, 0));
        assert_eq!((zahl(&v, "z"), zahl(&v, "falsch")), (Some(7), None));
        assert!(ja(&v, "j") && !ja(&v, "z") && !ja(&v, "fehlt"));
    }
}
