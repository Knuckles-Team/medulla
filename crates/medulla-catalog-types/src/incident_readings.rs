//! The readings of one evidence row as one text value (MEDULLA-UNIFIED-DATA-PLANE-R760.6).
//!
//! The text is the JSON list `[[at_ms, observed, baseline], ...]` in the order of the times. The
//! row names the form and the number of the readings beside it. Equal readings have one text, so
//! the text that is read back must be the one that would be written.

use serde_json::{Map, Value};

/// The class of an evidence row.
pub const HEALTH_ANOMALY_TYPE: &str = "HealthAnomaly";
/// The property that holds the readings. This is the one place where a reading is stored.
pub const READINGS_PROPERTY: &str = "readings";
/// The property that names what a reading of the text is made of.
pub const READINGS_FORM_PROPERTY: &str = "readings_form";
/// The property that holds the number of the readings.
pub const READING_COUNT_PROPERTY: &str = "reading_count";
/// The one form there is.
pub const READINGS_FORM: &str = "at_ms,observed,baseline";
/// Most readings of one evidence row. A series with more of them in one call has further rows.
pub const MAX_READINGS_OF_A_ROW: usize = 4_096;

/// Time in milliseconds, observed value, baseline.
pub type Reading = (u64, f64, f64);

fn invalid(what: &str) -> String {
    format!("INVALID_ARGUMENT: the readings of an evidence row {what}")
}

/// The one text of `readings`.
pub fn readings_text(readings: &[Reading]) -> Result<String, String> {
    if readings.is_empty() || readings.len() > MAX_READINGS_OF_A_ROW {
        return Err(invalid(&format!("are 1 to {MAX_READINGS_OF_A_ROW}")));
    }
    let finite = |(_, observed, baseline): &Reading| observed.is_finite() && baseline.is_finite();
    if !readings.iter().all(finite) {
        return Err(invalid("are finite numbers"));
    }
    if !readings.is_sorted_by_key(|(at_ms, ..)| *at_ms) {
        return Err(invalid("are in the order of their times"));
    }
    serde_json::to_string(readings).map_err(|_| invalid("have no text"))
}

/// The readings that `row` holds; `None` for a row without any. A row whose text, form and number
/// do not agree is refused and never repaired.
pub fn readings_of_row(row: &Map<String, Value>) -> Result<Option<Vec<Reading>>, String> {
    let (kept, form) = (row.get(READINGS_PROPERTY), row.get(READINGS_FORM_PROPERTY));
    if kept.is_none() && form.is_none() {
        return Ok(None);
    }
    if form.and_then(Value::as_str) != Some(READINGS_FORM) {
        return Err(invalid(&format!("have the form '{READINGS_FORM}'")));
    }
    let text = kept.and_then(Value::as_str);
    let text = text.ok_or_else(|| invalid("are one text"))?;
    let readings: Vec<Reading> =
        serde_json::from_str(text).map_err(|_| invalid("do not read in their form"))?;
    if readings_text(&readings)? != text {
        return Err(invalid("have one spelling, and this is another"));
    }
    if row.get(READING_COUNT_PROPERTY).and_then(Value::as_u64) != Some(readings.len() as u64) {
        return Err(invalid(&format!(
            "are not as many as '{READING_COUNT_PROPERTY}' says"
        )));
    }
    Ok(Some(readings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(readings: Value, form: Value, count: Value) -> Map<String, Value> {
        let row = json!({
            READINGS_PROPERTY: readings,
            READINGS_FORM_PROPERTY: form,
            READING_COUNT_PROPERTY: count,
        });
        row.as_object().unwrap().clone()
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R760.6
    #[test]
    fn every_number_comes_back_as_it_went_in() {
        let whole = 9_007_199_254_740_993_u64;
        let values = [
            f64::MIN,
            f64::MAX,
            f64::MIN_POSITIVE,
            5e-324,
            -0.0,
            0.0,
            0.1 + 0.2,
            whole as f64,
            1e23,
            -123_456_789.123_456_78,
        ];
        let mut readings: Vec<Reading> = Vec::new();
        for (at, observed) in values.into_iter().enumerate() {
            readings.push((at as u64, observed, values[values.len() - 1 - at]));
        }
        readings.push((whole, 1.0, 2.0));
        readings.push((u64::MAX, 1.0, 2.0));
        // Many more, drawn from their bits.
        let mut bits = 7_u64;
        while readings.len() < MAX_READINGS_OF_A_ROW {
            bits = bits.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let drawn = f64::from_bits(bits);
            if drawn.is_finite() {
                readings.push((u64::MAX, drawn, -drawn));
            }
        }
        let text = readings_text(&readings).unwrap();
        let read = row(text.into(), READINGS_FORM.into(), readings.len().into());
        let read = readings_of_row(&read).unwrap().unwrap();
        let exact = |readings: &[Reading]| -> Vec<(u64, u64, u64)> {
            let bits = readings
                .iter()
                .map(|(at, observed, baseline)| (*at, observed.to_bits(), baseline.to_bits()));
            bits.collect()
        };
        assert_eq!(exact(&read), exact(&readings));
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R760.6
    #[test]
    fn what_does_not_fit_is_refused_by_name() {
        for (readings, named) in [
            (vec![], "1 to"),
            (vec![(1, 1.0, 1.0); MAX_READINGS_OF_A_ROW + 1], "1 to"),
            (vec![(1, f64::NAN, 1.0)], "finite"),
            (vec![(1, 1.0, f64::NEG_INFINITY)], "finite"),
            (vec![(2, 1.0, 1.0), (1, 1.0, 1.0)], "order"),
        ] {
            let refused = readings_text(&readings).unwrap_err();
            assert!(refused.starts_with("INVALID_ARGUMENT") && refused.contains(named));
        }
        let text = "[[1,2.0,3.0],[2,2.0,3.0]]";
        let good = row(text.into(), READINGS_FORM.into(), 2.into());
        assert_eq!(readings_of_row(&good).unwrap().unwrap().len(), 2);
        assert_eq!(readings_of_row(&Map::new()), Ok(None));
        for (readings, form, count, named) in [
            (json!(text), json!("observed,at_ms"), json!(2), "form"),
            (json!(text), Value::Null, json!(2), "form"),
            (Value::Null, json!(READINGS_FORM), json!(2), "one text"),
            (
                json!([[1, 2.0, 3.0]]),
                json!(READINGS_FORM),
                json!(1),
                "one text",
            ),
            (json!(text), json!(READINGS_FORM), json!(3), "as many"),
            (json!(text), json!(READINGS_FORM), json!("2"), "as many"),
            (
                json!("[[1,2.0]]"),
                json!(READINGS_FORM),
                json!(1),
                "read in",
            ),
            (
                json!("[[1,null,1.0]]"),
                json!(READINGS_FORM),
                json!(1),
                "read in",
            ),
            (
                json!("[[1,2.0,3.0]"),
                json!(READINGS_FORM),
                json!(1),
                "read in",
            ),
            (
                json!("[[1,2,3.0]]"),
                json!(READINGS_FORM),
                json!(1),
                "spelling",
            ),
            (
                json!("[[1, 2.0, 3.0]]"),
                json!(READINGS_FORM),
                json!(1),
                "spelling",
            ),
        ] {
            let refused = readings_of_row(&row(readings, form, count)).unwrap_err();
            assert!(refused.contains(named), "{refused}, wanted {named}");
        }
    }
}
