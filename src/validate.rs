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

/// Run a full JSON rule set against a table; returns one result per rule.
pub fn run_rules(table: &str, rules_json: &str) -> Vec<AssertionResult> {
    let parsed: Value = match serde_json::from_str(rules_json) {
        Ok(v) => v,
        Err(e) => {
            return vec![AssertionResult {
                rule: "json_parse_error".into(),
                table: table.into(),
                column: String::new(),
                passed: false,
                row_count: 0,
                failed_count: 0,
                execution_error: true,
                error: format!("invalid rules JSON: {}", e),
            }];
        }
    };

    let obj = match parsed.as_object() {
        Some(o) => o,
        None => {
            return vec![AssertionResult {
                rule: "json_shape_error".into(),
                table: table.into(),
                column: String::new(),
                passed: false,
                row_count: 0,
                failed_count: 0,
                execution_error: true,
                error: "rules must be a JSON object".into(),
            }];
        }
    };

    let mut results = Vec::new();
    for (rule, params) in obj {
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
                let (total, err) = match run_query_rows(&format!(
                    "SELECT COUNT(*), COUNT(DISTINCT {}) FROM {}", col, table
                )) {
                    Ok(rows) if !rows.is_empty() && rows[0].len() >= 2 => (
                        rows[0][0].parse::<i64>().unwrap_or(-1),
                        String::new(),
                    ),
                    Ok(_) => (0, "no rows returned".into()),
                    Err(e) => (0, e.to_string()),
                };
                let dupes = if err.is_empty() {
                    match run_query_rows(&format!("SELECT COUNT(DISTINCT {}) FROM {}", col, table)) {
                        Ok(rows) if !rows.is_empty() && !rows[0].is_empty() => {
                            total - rows[0][0].parse::<i64>().unwrap_or(-1)
                        }
                        _ => -1,
                    }
                } else { 0 };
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
                let lo = params.get("min").and_then(|v| v.as_f64()).unwrap_or(f64::MIN);
                let hi = params.get("max").and_then(|v| v.as_f64()).unwrap_or(f64::MAX);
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
            "expect_column_values_match_regex" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let pat = params.get("pattern").and_then(|v| v.as_str()).unwrap_or_default();
                let (total, matched, err) = count_rows(
                    table,
                    Some(&format!("{} IS NULL OR NOT regexp_matches(CAST({} AS VARCHAR), '{}')", col, col, pat)),
                );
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
                let lo = params.get("min").and_then(|v| v.as_f64()).unwrap_or(f64::MIN);
                let hi = params.get("max").and_then(|v| v.as_f64()).unwrap_or(f64::MAX);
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
            "expect_column_values_to_match_regex" => {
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
                let esc = table.replace('\'', "''");
                let (ncols, err) = match run_query_rows(&format!(
                    "SELECT COUNT(*) FROM duckdb_columns() WHERE table_name = '{}'",
                    esc
                )) {
                    Ok(rows) if !rows.is_empty() && !rows[0].is_empty() => (
                        rows[0][0].parse::<i64>().unwrap_or(-1),
                        String::new(),
                    ),
                    Ok(_) => (0, "no rows returned".into()),
                    Err(e) => (0, e.to_string()),
                };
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
                let lo = params.get("min").and_then(|v| v.as_f64()).unwrap_or(f64::MIN);
                let hi = params.get("max").and_then(|v| v.as_f64()).unwrap_or(f64::MAX);
                let agg = match rule_str {
                    "expect_column_min_to_be_between" => format!("MIN({})", col),
                    "expect_column_max_to_be_between" => format!("MAX({})", col),
                    "expect_column_mean_to_be_between" => format!("AVG({})", col),
                    "expect_column_stddev_to_be_between" => format!("STDDEV({})", col),
                    "expect_column_sum_to_be_between" => format!("SUM({})", col),
                    _ => format!("COUNT(DISTINCT {})", col),
                };
                let sql = format!("SELECT COUNT(*), {} FROM {}", agg, table);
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
            "expect_column_to_be_of_type" => {
                let col = params.get("column").and_then(|v| v.as_str()).unwrap_or_default();
                let expected = params.get("type").and_then(|v| v.as_str()).unwrap_or_default();
                let esc = |s: &str| s.replace('\'', "''");
                let (actual, err) = match run_query_rows(&format!(
                    "SELECT data_type FROM duckdb_columns() WHERE table_name = '{}' AND column_name = '{}'",
                    esc(table),
                    esc(col)
                )) {
                    Ok(rows) if !rows.is_empty() && !rows[0].is_empty() => (rows[0][0].clone(), String::new()),
                    Ok(_) => (String::new(), format!("column {}.{} not found", table, col)),
                    Err(e) => (String::new(), e.to_string()),
                };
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
                    let sql = format!(
                        "SELECT COUNT(*), COUNT(DISTINCT ({})::VARCHAR) FROM {}",
                        cols_sql, table
                    );
                    let (total, dupes, err) = match run_query_rows(&sql) {
                        Ok(rows) if !rows.is_empty() && rows[0].len() >= 2 => {
                            let total = rows[0][0].parse::<i64>().unwrap_or(-1);
                            let distinct = rows[0][1].parse::<i64>().unwrap_or(-1);
                            (total, total - distinct, String::new())
                        }
                        Ok(_) => (0, 0, "no rows returned".into()),
                        Err(e) => (0, 0, e.to_string()),
                    };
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