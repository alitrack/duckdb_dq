//! validate_expectations: batch assertion engine.
//!
//! Accepts a JSON object of rules, e.g.:
//! {
//!   "expect_table_row_count_between": {"min": 100, "max": 100000},
//!   "expect_column_values_not_null": {"column": "order_id"},
//!   "expect_column_values_unique": {"column": "order_id"},
//!   "expect_column_values_in_range": {"column": "amount", "min": 0, "max": 100000}
//! }
//!
//! Each rule dispatches to the same underlying SQL counting helpers as the
//! standalone expect_* functions and yields one AssertionResult row.

use crate::engine::run_query_rows;
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct AssertionResult {
    pub rule: String,
    pub table: String,
    pub column: String,
    pub passed: bool,
    pub row_count: i64,
    pub failed_count: i64,
    // The public error text also carries ordinary failure diagnostics.
    pub execution_error: bool,
    pub error: String,
}

pub(crate) fn summarize(results: &[AssertionResult]) -> (i64, i64, i64) {
    let (mut passed, mut failed, mut errors) = (0, 0, 0);
    for result in results {
        if result.execution_error {
            errors += 1;
        } else if result.passed {
            passed += 1;
        } else {
            failed += 1;
        }
    }
    (passed, failed, errors)
}

#[test]
fn failure_messages_are_not_execution_errors() {
    let result = |passed, execution_error, message: &str| AssertionResult {
        rule: String::new(),
        table: String::new(),
        column: String::new(),
        passed,
        row_count: 0,
        failed_count: 0,
        execution_error,
        error: message.into(),
    };
    assert_eq!(summarize(&[
        result(true, false, ""),
        result(false, false, ""),
        result(false, false, "null count below minimum"),
        result(false, true, "missing column"),
    ]), (1, 2, 1));
}

// Resolve the relation on the same secondary connection used by the assertions.
// pragma_table_info binds one table or view and rejects missing names.
fn columns(table: &str) -> Result<Vec<Vec<String>>, String> {
    let name = table.replace('\'', "''");
    run_query_rows(&format!("SELECT name, type FROM pragma_table_info('{name}')"))
        .map_err(|e| e.to_string())
}

pub(crate) fn column_type(table: &str, column: &str) -> (String, String) {
    let rows = match columns(table) {
        Ok(rows) => rows,
        Err(e) => return (String::new(), e),
    };
    let key = column.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
        .map(|s| s.replace("\"\"", "\""))
        .unwrap_or_else(|| column.into());
    for row in rows {
        if let [name, ty] = row.as_slice() {
            if name.eq_ignore_ascii_case(&key) {
                return (ty.clone(), String::new());
            }
        }
    }
    (String::new(), format!("column {table}.{column} not found"))
}

pub(crate) fn column_count(table: &str) -> (i64, String) {
    match columns(table) {
        Ok(rows) => (rows.len() as i64, String::new()),
        Err(e) => (0, e),
    }
}

fn count_pair(sql: &str) -> (i64, i64, String) {
    let rows = match run_query_rows(sql) {
        Ok(rows) => rows,
        Err(e) => return (0, 0, e.to_string()),
    };
    if let [row] = rows.as_slice() {
        if let [total, count] = row.as_slice() {
            if let (Ok(total), Ok(count)) = (total.parse(), count.parse()) {
                return (total, count, String::new());
            }
        }
    }
    (0, 0, "invalid aggregate result".into())
}

pub(crate) fn duplicates(table: &str, key: &str) -> (i64, i64, String) {
    // COUNT(DISTINCT scalar) skips NULL. A multi-column key is a typed tuple.
    count_pair(&format!(
        "SELECT count(*), count(*) - count(DISTINCT ({key})) FROM {table}"
    ))
}

pub(crate) fn metric_bound(value: f64) -> String {
    if value.is_infinite() {
        format!("'{value}'::DOUBLE")
    } else if value.is_nan() {
        "NULL".into()
    } else {
        value.to_string()
    }
}

fn bound(params: &Value, key: &str, fallback: f64) -> String {
    match params.get(key) {
        Some(Value::Number(n)) => n.as_i64().map(|v| v.to_string())
            .or_else(|| n.as_u64().map(|v| v.to_string()))
            .unwrap_or_else(|| n.as_f64().unwrap_or(fallback).to_string()),
        _ => format!("{fallback:e}"),
    }
}

// Compare before converting query results to text. A round trip through f64
// would erase low BIGINT bits and high-scale DECIMAL differences.
pub(crate) fn metric_check(table: &str, agg: &str, lo: &str, hi: &str) -> (i64, bool, String) {
    let (total, ok, err) = count_pair(&format!(
        "SELECT n, CASE WHEN v >= {lo} AND v <= {hi} THEN 1 ELSE 0 END \
         FROM (SELECT count(*) AS n, {agg} AS v FROM {table}) AS metrics"
    ));
    (total, ok == 1, err)
}

pub(crate) fn relationship_condition(col: &str, to_table: &str, to_col: &str) -> String {
    // A NULL in the reference set would turn every missing match into UNKNOWN.
    format!("{col} IS NOT NULL AND {col} NOT IN (SELECT {to_col} FROM {to_table} WHERE {to_col} IS NOT NULL)")
}

pub(crate) fn length_result(
    rule: &str, table: &str, col: &str, lo: i64, hi: i64, show_checked: bool,
) -> AssertionResult {
    let sql = format!(
        "SELECT count(*), count(n), min(n), max(n), count(*) FILTER (n < {lo} OR n > {hi}) \
         FROM (SELECT length({col}) AS n FROM {table}) AS lengths"
    );
    let counts = run_query_rows(&sql).map_err(|e| e.to_string()).and_then(|rows| {
        let [row] = rows.as_slice() else { return Err("expected one length summary".into()) };
        let [total, checked, min, max, failed] = row.as_slice() else {
            return Err("expected five length metrics".into());
        };
        let parse = |s: &str| s.parse::<i64>().map_err(|e| e.to_string());
        Ok((parse(total)?, parse(checked)?, min.clone(), max.clone(), parse(failed)?))
    });
    let (row_count, failed_count, execution_error, error) = match counts {
        Err(e) => (0, 0, true, e),
        Ok((total, checked, min, max, failed)) => {
            let mut message = String::new();
            if failed > 0 {
                message = format!("length range [{min}, {max}] not within [{lo}, {hi}]");
                if show_checked {
                    message.push_str(&format!(" (checked {checked} rows)"));
                }
            }
            (total, failed, false, message)
        }
    };
    AssertionResult {
        rule: rule.into(), table: table.into(), column: col.into(),
        passed: !execution_error && failed_count == 0,
        row_count, failed_count, execution_error, error,
    }
}

pub(crate) fn count_rows(table: &str, cond: Option<&str>) -> (i64, i64, String) {
    let total_sql = format!("SELECT COUNT(*) FROM {}", table);
    let total = match run_query_rows(&total_sql) {
        Ok(rows) if !rows.is_empty() && !rows[0].is_empty() => rows[0][0].parse::<i64>().unwrap_or(-1),
        Ok(_) => return (0, 0, format!("no rows returned for {}", total_sql)),
        Err(e) => return (0, 0, e.to_string()),
    };
    match cond {
        None => (total, 0, String::new()),
        Some(c) => {
            let sql = format!("SELECT COUNT(*) FROM {} WHERE {}", table, c);
            match run_query_rows(&sql) {
                Ok(rows) => {
                    let matched = if rows.is_empty() || rows[0].is_empty() {
                        0
                    } else {
                        rows[0][0].parse::<i64>().unwrap_or(-1)
                    };
                    (total, matched, String::new())
                }
                Err(e) => (0, 0, e.to_string()),
            }
        }
    }
}

// Preserve repeated top-level rules (e.g. not-null on two columns) instead
// of silently keeping only the last entry in a JSON object.
struct Rules(Vec<(String, Value)>);
impl<'de> serde::Deserialize<'de> for Rules {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Entries;
        impl<'de> serde::de::Visitor<'de> for Entries {
            type Value = Rules;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON object of rules")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<Rules, M::Error> {
                let mut rows = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    rows.push(entry);
                }
                Ok(Rules(rows))
            }
        }
        d.deserialize_map(Entries)
    }
}

fn invalid(table: &str, rule: &str, error: String) -> AssertionResult {
    AssertionResult {
        rule: rule.into(), table: table.into(), column: String::new(),
        passed: false, row_count: 0, failed_count: 0, execution_error: true, error,
    }
}

fn check_params(rule: &str, p: &Value) -> Result<(), String> {
    let args = p.as_object().ok_or("expected a parameter object")?;
    let fields = match rule {
        "expect_table_row_count_between" | "expect_table_column_count_between" => "min max",
        "expect_table_row_count_to_equal" => "value",
        "expect_custom_sql" => "sql",
        "expect_columns_unique_together" => "columns",
        "expect_column_value_lengths_to_be_between" => "column min_length max_length",
        "expect_column_quantile_to_be_between" => "column min max quantile",
        "expect_column_values_to_be_sorted" => "column descending",
        "expect_column_to_be_of_type" => "column type",
        "expect_column_values_to_exist_in_table" | "expect_column_relationship" => "column to_table to_column",
        "expect_column_values_to_match_strftime_format" => "column strftime_format",
        "expect_column_values_to_be_in_set" | "expect_column_values_to_be_in" => "column values",
        "expect_column_values_to_not_be_in_set" => "column value_set",
        "expect_column_values_not_null" | "expect_column_values_unique" => "column",
        _ if rule.ends_with("match_regex") => "column pattern",
        _ if rule.ends_with("_between") || rule.ends_with("_in_range") => "column min max",
        _ => return Ok(()), // reported by the unsupported-rule branch
    };
    for key in args.keys() {
        if !fields.split_whitespace().any(|k| k == key) {
            return Err(format!("unexpected parameter {key}"));
        }
    }
    for key in fields.split_whitespace() {
        let value = &p[key];
        let valid = match key {
            "descending" => !args.contains_key(key) || value.is_boolean(),
            "quantile" => !args.contains_key(key) || value.as_f64().is_some_and(|v| (0.0..=1.0).contains(&v)),
            "min" | "max" | "min_length" | "max_length" if !args.contains_key(key) => true,
            "min" | "max" if !rule.starts_with("expect_table_") && rule != "expect_column_null_count_to_be_between" => value.is_number(),
            "min" | "max" | "min_length" | "max_length" | "value" => value.as_i64().is_some_and(|n| n >= 0),
            "columns" | "values" | "value_set" => value.as_array().is_some_and(|a| {
                !a.is_empty() && a.iter().all(|v| v.as_str().is_some_and(|s| key != "columns" || !s.trim().is_empty()))
            }),
            "pattern" => value.is_string(),
            _ => value.as_str().is_some_and(|s| !s.trim().is_empty()),
        };
        if !valid {
            return Err(format!("invalid or missing parameter {key}"));
        }
    }
    for (lo, hi) in [("min", "max"), ("min_length", "max_length")] {
        let reversed = match (p[lo].as_u64(), p[hi].as_u64()) {
            (Some(a), Some(b)) => a > b,
            _ => p[lo].as_f64().zip(p[hi].as_f64()).is_some_and(|(a,b)| a > b),
        };
        if reversed { return Err(format!("{lo} exceeds {hi}")); }
    }
    Ok(())
}

#[test]
fn invalid_parameters_do_not_fall_back_to_defaults() {
    let rule = "expect_table_row_count_between";
    for input in ["{}", "[]", "{", r#"{"expect_table_row_count_between":{"min":"9"}}"#] {
        let rows = run_rules("t", input);
        assert_eq!(summarize(&rows), (0, 0, 1));
    }
    assert!(check_params(rule, &serde_json::json!({"min":0})).is_ok());
    assert!(check_params(rule, &serde_json::json!({"min":5,"max":4})).is_err());
    assert!(check_params(rule, &serde_json::json!({"mim":5})).is_err());
}

pub fn run_rules(table: &str, rules_json: &str) -> Vec<AssertionResult> {
    let obj = match serde_json::from_str::<Rules>(rules_json) {
        Ok(Rules(rows)) if !rows.is_empty() => rows,
        Ok(_) => return vec![invalid(table, "json_shape_error", "empty rules object".into())],
        Err(e) => return vec![invalid(table, "json_parse_error", e.to_string())],
    };
    let mut results = Vec::new();
    for (rule, params) in &obj {
        if let Err(error) = check_params(rule, params) {
            results.push(invalid(table, rule, error));
            continue;
        }
        let r = match rule.as_str() {
            "expect_table_row_count_between" => {
                let min = params.get("min").and_then(|v| v.as_i64()).unwrap_or(0);
                let max = params.get("max").and_then(|v| v.as_i64()).unwrap_or(i64::MAX);
                let (total, _, err) = count_rows(table, None);
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: String::new(),
                    passed: err.is_empty() && total >= min && total <= max,
                    row_count: total,
                    failed_count: if err.is_empty() && (total < min || total > max) { 1 } else { 0 },
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            "expect_column_values_not_null" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let (total, matched, err) = count_rows(table, Some(&format!("{} IS NULL", col)));
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed: err.is_empty() && matched == 0,
                    row_count: total,
                    failed_count: matched,
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            "expect_column_values_unique" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let (total, dupes, err) = duplicates(table, col);
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed: err.is_empty() && dupes == 0,
                    row_count: total,
                    failed_count: dupes,
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            "expect_column_values_in_range" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let lo = bound(params, "min", f64::MIN);
                let hi = bound(params, "max", f64::MAX);
                let cond = format!("{} IS NULL OR {} < {} OR {} > {}", col, col, lo, col, hi);
                let (total, matched, err) = count_rows(table, Some(&cond));
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed: err.is_empty() && matched == 0,
                    row_count: total,
                    failed_count: matched,
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            "expect_column_values_to_be_between" => {
                // alias of in_range for GX naming compat
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let lo = bound(params, "min", f64::MIN);
                let hi = bound(params, "max", f64::MAX);
                let cond = format!("{} IS NULL OR {} < {} OR {} > {}", col, col, lo, col, hi);
                let (total, matched, err) = count_rows(table, Some(&cond));
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed: err.is_empty() && matched == 0,
                    row_count: total,
                    failed_count: matched,
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            "expect_column_values_to_be_in_set" | "expect_column_values_to_be_in" => {
                // accepted_values: values: ["a","b","c"]
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let values: Vec<String> = params
                    .get("values")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                if values.is_empty() {
                    AssertionResult {
                        rule: rule.clone(),
                        table: table.into(),
                        column: col.into(),
                        passed: false,
                        row_count: 0,
                        failed_count: 0,
                        execution_error: true,
                        error: "values list is empty".into(),
                    }
                } else {
                    let quoted: Vec<String> = values.iter().map(|v| format!("'{}'", v.replace('\'', "''"))).collect();
                    let cond = format!("{} IS NULL OR {} NOT IN ({})", col, col, quoted.join(", "));
                    let (total, matched, err) = count_rows(table, Some(&cond));
                    AssertionResult {
                        rule: rule.clone(),
                        table: table.into(),
                        column: col.into(),
                        passed: err.is_empty() && matched == 0,
                        row_count: total,
                        failed_count: matched,
                        execution_error: !err.is_empty(),
                        error: err,
                    }
                }
            }
            "expect_column_values_match_regex" | "expect_column_values_to_match_regex" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let pat = params.get("pattern").and_then(|v| v.as_str()).unwrap_or_default().replace('\'', "''");
                let cond = format!(
                    "{} IS NULL OR NOT regexp_matches(CAST({} AS VARCHAR), '{}')",
                    col, col, pat
                );
                let (total, matched, err) = count_rows(table, Some(&cond));
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed: err.is_empty() && matched == 0,
                    row_count: total,
                    failed_count: matched,
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            "expect_column_values_to_exist_in_table" | "expect_column_relationship" => {
                // relationship: to_table, to_column (orphan check)
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let to_table = params.get("to_table").and_then(|v| v.as_str()).unwrap_or_default();
                let to_col = params.get("to_column").and_then(|v| v.as_str()).unwrap_or_default();
                let cond = relationship_condition(col, to_table, to_col);
                let (total, matched, err) = count_rows(table, Some(&cond));
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed: err.is_empty() && matched == 0,
                    row_count: total,
                    failed_count: matched,
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            "expect_custom_sql" => {
                let where_sql = params.get("sql").and_then(|v| v.as_str()).unwrap_or_default().replace("{table}", table);
                let (total, matched, err) = count_rows(table, Some(&where_sql));
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: String::new(),
                    passed: err.is_empty() && matched == 0,
                    row_count: total,
                    failed_count: matched,
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            "expect_table_column_count_between" => {
                let min = params.get("min").and_then(|v| v.as_i64()).unwrap_or(0);
                let max = params.get("max").and_then(|v| v.as_i64()).unwrap_or(i64::MAX);
                let (ncols, err) = column_count(table);
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: String::new(),
                    passed: err.is_empty() && ncols >= min && ncols <= max,
                    row_count: ncols,
                    failed_count: if err.is_empty() && (ncols < min || ncols > max) { 1 } else { 0 },
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            rule_str @ ("expect_column_min_to_be_between"
            | "expect_column_max_to_be_between"
            | "expect_column_mean_to_be_between"
            | "expect_column_stddev_to_be_between"
            | "expect_column_sum_to_be_between"
            | "expect_column_distinct_count_to_be_between") => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let lo = bound(params, "min", f64::MIN);
                let hi = bound(params, "max", f64::MAX);
                let agg = match rule_str {
                    "expect_column_min_to_be_between" => format!("MIN({})", col),
                    "expect_column_max_to_be_between" => format!("MAX({})", col),
                    "expect_column_mean_to_be_between" => format!("AVG({})", col),
                    "expect_column_stddev_to_be_between" => format!("STDDEV({})", col),
                    "expect_column_sum_to_be_between" => format!("SUM({})", col),
                    _ => format!("COUNT(DISTINCT {})", col),
                };
                let (total, passed, err) = metric_check(table, &agg, &lo, &hi);
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed,
                    row_count: total,
                    failed_count: if err.is_empty() && !passed { 1 } else { 0 },
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            "expect_column_to_be_of_type" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let expected = params.get("type").and_then(|v| v.as_str()).unwrap_or_default();
                let (actual, err) = column_type(table, col);
                let norm = |s: &str| s.trim().to_uppercase();
                let passed = err.is_empty() && norm(&actual) == norm(expected);
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed,
                    row_count: 0,
                    failed_count: if err.is_empty() && !passed { 1 } else { 0 },
                    execution_error: !err.is_empty(),
                    error: if err.is_empty() && !passed {
                        format!("actual type {} != expected {}", actual, expected)
                    } else {
                        err
                    },
                }
            }
            "expect_column_null_proportion_to_be_between"
            | "expect_column_unique_proportion_to_be_between" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let lo = params.get("min").and_then(|v| v.as_f64()).unwrap_or(f64::MIN);
                let hi = params.get("max").and_then(|v| v.as_f64()).unwrap_or(f64::MAX);
                let is_null = rule == "expect_column_null_proportion_to_be_between";
                let expr = if is_null {
                    format!("SUM(CASE WHEN {} IS NULL THEN 1 ELSE 0 END)::DOUBLE / COUNT(*)", col)
                } else {
                    format!("COUNT(DISTINCT {})::DOUBLE / COUNT(*)", col)
                };
                let sql = format!("SELECT COUNT(*), {} FROM {}", expr, table);
                let (total, ratio, err) = match run_query_rows(&sql) {
                    Ok(rows) if !rows.is_empty() && rows[0].len() >= 2 => {
                        let total = rows[0][0].parse::<i64>().unwrap_or(-1);
                        let v = rows[0][1].parse::<f64>().unwrap_or(f64::NAN);
                        (total, v, String::new())
                    }
                    Ok(_) => (0, f64::NAN, "no rows returned".into()),
                    Err(e) => (0, f64::NAN, e.to_string()),
                };
                let passed = err.is_empty() && !ratio.is_nan() && ratio >= lo && ratio <= hi;
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed,
                    row_count: total,
                    failed_count: if err.is_empty() && !passed { 1 } else { 0 },
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            "expect_column_quantile_to_be_between" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let q = params.get("quantile").and_then(|v| v.as_f64()).unwrap_or(0.5);
                let lo = params.get("min").and_then(|v| v.as_f64()).unwrap_or(f64::MIN);
                let hi = params.get("max").and_then(|v| v.as_f64()).unwrap_or(f64::MAX);
                let sql = format!(
                    "SELECT COUNT(*), quantile_cont({}, {}) FROM {}",
                    col, q, table
                );
                let (total, val, err) = match run_query_rows(&sql) {
                    Ok(rows) if !rows.is_empty() && rows[0].len() >= 2 => {
                        let total = rows[0][0].parse::<i64>().unwrap_or(-1);
                        let v = rows[0][1].parse::<f64>().unwrap_or(f64::NAN);
                        (total, v, String::new())
                    }
                    Ok(_) => (0, f64::NAN, "no rows returned".into()),
                    Err(e) => (0, f64::NAN, e.to_string()),
                };
                let passed = err.is_empty() && !val.is_nan() && val >= lo && val <= hi;
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed,
                    row_count: total,
                    failed_count: if err.is_empty() && !passed { 1 } else { 0 },
                    execution_error: !err.is_empty(),
                    error: err,
                }
            }
            "expect_columns_unique_together" => {
                let cols: Vec<String> = params
                    .get("columns")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                if cols.len() < 2 {
                    AssertionResult {
                        rule: rule.clone(),
                        table: table.into(),
                        column: String::new(),
                        passed: false,
                        row_count: 0,
                        failed_count: 0,
                        execution_error: true,
                        error: "columns list must have at least 2 entries".into(),
                    }
                } else {
                    let cols_sql = cols.join(", ");
                    let (total, dupes, err) = duplicates(table, &cols_sql);
                    AssertionResult {
                        rule: rule.clone(),
                        table: table.into(),
                        column: cols.join(","),
                        passed: err.is_empty() && dupes == 0,
                        row_count: total,
                        failed_count: if err.is_empty() { dupes } else { 0 },
                        execution_error: !err.is_empty(),
                        error: err,
                    }
                }
            }
            "expect_column_value_lengths_to_be_between" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let lo = params.get("min_length").and_then(|v| v.as_i64()).unwrap_or(0);
                let hi = params.get("max_length").and_then(|v| v.as_i64()).unwrap_or(i64::MAX);
                length_result(rule, table, col, lo, hi, false)
            }
            "expect_column_null_count_to_be_between" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let lo = params.get("min").and_then(|v| v.as_i64()).unwrap_or(0);
                let hi = params.get("max").and_then(|v| v.as_i64()).unwrap_or(i64::MAX);
                let sql = format!("SELECT COUNT(*), COUNT(*) - COUNT({}) FROM {}", col, table);
                let (total, nulls, err) = match run_query_rows(&sql) {
                    Ok(rows) if !rows.is_empty() && rows[0].len() >= 2 => {
                        let total = rows[0][0].parse::<i64>().unwrap_or(-1);
                        let nulls = rows[0][1].parse::<i64>().unwrap_or(-1);
                        (total, nulls, String::new())
                    }
                    Ok(_) => (0, 0, "no rows returned".into()),
                    Err(e) => (0, 0, e.to_string()),
                };
                let passed = err.is_empty() && nulls >= lo && nulls <= hi;
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed,
                    row_count: total,
                    failed_count: if err.is_empty() && !passed { nulls } else { 0 },
                    execution_error: !err.is_empty(),
                    error: if err.is_empty() && !passed {
                        format!("null count {} not within [{}, {}]", nulls, lo, hi)
                    } else {
                        err
                    },
                }
            }
            "expect_table_row_count_to_equal" => {
                let expected = params.get("value").and_then(|v| v.as_i64()).unwrap_or(-1);
                let (total, err) = match run_query_rows(&format!("SELECT COUNT(*) FROM {}", table)) {
                    Ok(rows) if !rows.is_empty() && !rows[0].is_empty() => (
                        rows[0][0].parse::<i64>().unwrap_or(-1),
                        String::new(),
                    ),
                    Ok(_) => (0, "no rows returned".into()),
                    Err(e) => (0, e.to_string()),
                };
                let passed = err.is_empty() && total == expected;
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: String::new(),
                    passed,
                    row_count: total,
                    failed_count: if err.is_empty() && !passed { 1 } else { 0 },
                    execution_error: !err.is_empty(),
                    error: if err.is_empty() && !passed {
                        format!("row count {} != expected {}", total, expected)
                    } else {
                        err
                    },
                }
            }
            "expect_column_values_to_not_be_in_set" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let values: Vec<String> = params
                    .get("value_set")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let quoted: Vec<String> = values
                    .iter()
                    .map(|v| format!("'{}'", v.replace('\'', "''")))
                    .collect();
                if quoted.is_empty() {
                    AssertionResult {
                        rule: rule.clone(),
                        table: table.into(),
                        column: col.into(),
                        passed: false,
                        row_count: 0,
                        failed_count: 0,
                        execution_error: true,
                        error: "empty value_set".into(),
                    }
                } else {
                    let cond = format!("{}::VARCHAR IN ({})", col, quoted.join(", "));
                    let (total, matched, err) = count_rows(table, Some(&cond));
                    AssertionResult {
                        rule: rule.clone(),
                        table: table.into(),
                        column: col.into(),
                        passed: err.is_empty() && matched == 0,
                        row_count: total,
                        failed_count: matched,
                        execution_error: !err.is_empty(),
                        error: if err.is_empty() && matched > 0 {
                            format!("{} rows in forbidden set", matched)
                        } else {
                            err
                        },
                    }
                }
            }
            "expect_column_values_to_not_match_regex" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let pattern = params.get("pattern").and_then(|v| v.as_str()).unwrap_or_default();
                let esc = pattern.replace('\'', "''");
                let cond = format!("regexp_matches({}::VARCHAR, '{}')", col, esc);
                let (total, matched, err) = count_rows(table, Some(&cond));
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed: err.is_empty() && matched == 0,
                    row_count: total,
                    failed_count: matched,
                    execution_error: !err.is_empty(),
                    error: if err.is_empty() && matched > 0 {
                        format!("{} rows matched forbidden pattern", matched)
                    } else {
                        err
                    },
                }
            }
            "expect_column_values_to_match_strftime_format" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let format = params.get("strftime_format").and_then(|v| v.as_str()).unwrap_or_default();
                let esc_fmt = format.replace('\'', "''");
                let cond = format!(
                    "{} IS NOT NULL AND try_strptime({}::VARCHAR, '{}') IS NULL",
                    col, col, esc_fmt
                );
                let (total, matched, err) = count_rows(table, Some(&cond));
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed: err.is_empty() && matched == 0,
                    row_count: total,
                    failed_count: matched,
                    execution_error: !err.is_empty(),
                    error: if err.is_empty() && matched > 0 {
                        format!("{} rows failed strptime format '{}'", matched, format)
                    } else {
                        err
                    },
                }
            }
            "expect_column_values_to_be_sorted" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let desc = params.get("descending").and_then(|v| v.as_bool()).unwrap_or(false);
                let cmp = if desc { ">" } else { "<" };
                let sql = format!(
                    "SELECT (SELECT COUNT(*) FROM {t}), \
                     COALESCE((SELECT COUNT(*) FROM (SELECT {c} AS v, LAG({c}) OVER (ORDER BY rowid) AS prev FROM {t}) sub WHERE v {cmp} prev), 0)",
                    c = col,
                    t = table
                );
                let (total, bad, err) = match run_query_rows(&sql) {
                    Ok(rows) if !rows.is_empty() && rows[0].len() >= 2 => {
                        let total = rows[0][0].parse::<i64>().unwrap_or(-1);
                        let bad = rows[0][1].parse::<i64>().unwrap_or(-1);
                        (total, bad, String::new())
                    }
                    Ok(_) => (0, 0, "no rows returned".into()),
                    Err(e) => (0, 0, e.to_string()),
                };
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed: err.is_empty() && bad == 0,
                    row_count: total,
                    failed_count: bad,
                    execution_error: !err.is_empty(),
                    error: if err.is_empty() && bad > 0 {
                        format!("{} adjacent inversions ({})", bad, if desc { "desc" } else { "asc" })
                    } else {
                        err
                    },
                }
            }
            "expect_column_median_to_be_between" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let lo = params.get("min").and_then(|v| v.as_f64()).unwrap_or(f64::MIN);
                let hi = params.get("max").and_then(|v| v.as_f64()).unwrap_or(f64::MAX);
                let sql = format!("SELECT COUNT(*), median({}) FROM {}", col, table);
                let (total, val, err) = match run_query_rows(&sql) {
                    Ok(rows) if !rows.is_empty() && rows[0].len() >= 2 => {
                        let total = rows[0][0].parse::<i64>().unwrap_or(-1);
                        let v = rows[0][1].parse::<f64>().unwrap_or(f64::NAN);
                        (total, v, String::new())
                    }
                    Ok(_) => (0, f64::NAN, "no rows returned".into()),
                    Err(e) => (0, f64::NAN, e.to_string()),
                };
                let passed = err.is_empty() && !val.is_nan() && val >= lo && val <= hi;
                AssertionResult {
                    rule: rule.clone(),
                    table: table.into(),
                    column: col.into(),
                    passed,
                    row_count: total,
                    failed_count: if err.is_empty() && !passed { 1 } else { 0 },
                    execution_error: !err.is_empty(),
                    error: if err.is_empty() && !passed {
                        format!("median {} not within [{}, {}]", val, lo, hi)
                    } else {
                        err
                    },
                }
            }
            _ => AssertionResult {
                rule: rule.clone(),
                table: table.into(),
                column: String::new(),
                passed: false,
                row_count: 0,
                failed_count: 0,
                execution_error: true,
                error: format!("unsupported rule: {}", rule),
            },
        };
        results.push(r);
    }
    results
}
