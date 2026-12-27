//! Pure rule compilation. Never resolve `candidate` through the engine.
use serde::Deserialize;
use std::collections::HashSet;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "snake_case", deny_unknown_fields)]
enum Rule {
    NotNull {
        column: String,
    },
    Unique {
        column: String,
    },
    Pair {
        column: String,
        other: String,
    },
    AcceptedValues {
        column: String,
        values: Vec<String>,
    },
    Range {
        column: String,
        #[serde(default)]
        min: String,
        #[serde(default)]
        max: String,
    },
    RowCount {
        #[serde(default)]
        min: String,
        #[serde(default)]
        max: String,
    },
}

fn safe(s: &str) -> bool {
    !s.is_empty() && !s.contains([';', '$', '{', '}']) && !s.chars().any(char::is_control)
}

fn ident(s: &str) -> Result<String> {
    if !safe(s) || s.trim() != s {
        return Err("invalid column name");
    }
    Ok(format!("\"{}\"", s.replace('"', "\"\"")))
}

// Compare decimal strings at a common scale. At most 36 digits fit in i128.
fn scaled(s: &str, count: bool) -> Result<i128> {
    let err = "invalid bound";
    let digits = |v: &str| (1..=18).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit());
    let unsigned = if count {
        s
    } else {
        s.strip_prefix('-').unwrap_or(s)
    };
    let (whole, frac) = match unsigned.split_once('.') {
        Some((a, b)) if !count && digits(b) => (a, b),
        Some(_) => return Err(err),
        None => (unsigned, ""),
    };
    if !digits(whole) {
        return Err(err);
    }
    let value = format!("{whole}{frac:0<18}")
        .parse::<i128>()
        .map_err(|_| err)?;
    Ok(if s.starts_with('-') { -value } else { value })
}

fn bounds(expr: &str, min: &str, max: &str, count: bool) -> Result<String> {
    let mut parts = Vec::new();
    let mut lower = None;
    if !min.is_empty() {
        lower = Some(scaled(min, count)?);
        parts.push(format!("{expr} < {min}"));
    }
    if !max.is_empty() {
        let high = scaled(max, count)?;
        if lower.is_some_and(|v| v > high) {
            return Err("reversed bounds");
        }
        parts.push(format!("{expr} > {max}"));
    }
    if parts.is_empty() {
        return Err("missing bounds");
    }
    Ok(parts.join(" OR "))
}

/// Return one native DuckDB violation query. The caller must provide a candidate relation.
pub fn compile(json: &str) -> Result<String> {
    let rule: Rule = serde_json::from_str(json).map_err(|_| "invalid rule JSON or fields")?;
    let duplicates = |keys: String| format!("QUALIFY count(*) OVER (PARTITION BY {keys}) > 1");
    let clause = match rule {
        Rule::NotNull { column } => format!("WHERE {} IS NULL", ident(&column)?),
        Rule::Unique { column } => duplicates(ident(&column)?),
        Rule::Pair { column, other } => {
            if column.eq_ignore_ascii_case(&other) {
                return Err("expected distinct columns");
            }
            duplicates(format!("{}, {}", ident(&column)?, ident(&other)?))
        }
        Rule::AcceptedValues { column, values } => {
            let c = ident(&column)?;
            let mut seen = HashSet::new();
            if values.is_empty() || values.iter().any(|v| !safe(v) || !seen.insert(v)) {
                return Err("invalid accepted values");
            }
            let args = values
                .iter()
                .map(|v| format!("encode('{}')", v.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(", ");
            format!("WHERE {c} IS NULL OR encode({c}::VARCHAR) NOT IN ({args})")
        }
        Rule::Range { column, min, max } => {
            format!("WHERE {}", bounds(&ident(&column)?, &min, &max, false)?)
        }
        Rule::RowCount { min, max } => {
            return Ok(format!(
                "SELECT count(*) AS actual_rows FROM candidate HAVING {}",
                bounds("count(*)", &min, &max, true)?
            ))
        }
    };
    Ok(format!("SELECT * FROM candidate {clause}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_invalid_fields() {
        for spec in [
            r#"{"rule":"range","column":"a","min":"1 OR true"}"#,
            r#"{"rule":"range","column":"a","min":"-0.01","max":"-0.010000000000000001"}"#,
            r#"{"rule":"row_count","min":"-1"}"#,
            r#"{"rule":"row_count","min":null,"max":"3"}"#,
            r#"{"rule":"row_count"}"#,
            r#"{"rule":"pair","column":"a","other":"A"}"#,
            r#"{"rule":"unique","column":"x;drop"}"#,
            r#"{"rule":"unique","column":"${x}"}"#,
            r#"{"rule":"not_null","column":"a\u0000"}"#,
            r#"{"rule":"accepted_values","column":"a","values":["a","a"]}"#,
        ] {
            assert!(compile(spec).is_err(), "{spec}");
        }
    }
    #[test]
    fn exact_bounds() {
        for bad in [
            "+1",
            "NaN",
            "1e3",
            "1.",
            ".1",
            "--1",
            "1234567890123456789",
            "1.0000000000000000001",
        ] {
            assert!(scaled(bad, false).is_err());
        }
        assert_eq!(scaled("-0.000000000000000001", false), Ok(-1));
        assert_eq!(
            scaled("999999999999999999.999999999999999999", false),
            Ok(10_i128.pow(36) - 1)
        );
    }
}
