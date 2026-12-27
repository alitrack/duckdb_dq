# duckdb_dq

Data quality assertion framework for DuckDB — SQL-native `expect_*` rules, profiling, and persisted quality reports. DuckDB runs the checks without Python or external services. Table assertions use a secondary connection. `dq_compile` builds SQL for execution by the caller.

## Functions

| Function | Type | Description |
|----------|------|-------------|
| `expect_not_null(table, column)` | table | Fails if any NULL in column |
| `expect_unique(table, column)` | table | Fails if duplicate values in column |
| `expect_in_range(table, column, lo, hi)` | table | Fails on NULL / below lo / above hi |
| `expect_row_count_between(table, lo, hi)` | table | Fails if row count outside [lo, hi] |
| `expect_accepted_values(table, column, 'a,b,c')` | table | Fails on NULL / values outside allowed set |
| `expect_match_regex(table, column, pattern)` | table | Fails on NULL / values not matching regex |
| `expect_relationship(table, column, to_table, to_column)` | table | Fails on orphan values (broken FK) |
| `expect_custom_sql(table, where_clause)` | table | Fails on rows returned by custom WHERE (supports `{table}`) |
| `expect_min_between(table, column, lo, hi)` | table | Fails if MIN(column) outside [lo, hi] |
| `expect_max_between(table, column, lo, hi)` | table | Fails if MAX(column) outside [lo, hi] |
| `expect_mean_between(table, column, lo, hi)` | table | Fails if AVG(column) outside [lo, hi] |
| `expect_stddev_between(table, column, lo, hi)` | table | Fails if STDDEV(column) outside [lo, hi] |
| `expect_sum_between(table, column, lo, hi)` | table | Fails if SUM(column) outside [lo, hi] |
| `expect_distinct_count_between(table, column, lo, hi)` | table | Fails if COUNT(DISTINCT column) outside [lo, hi] |
| `expect_column_type(table, column, type)` | table | Fails if column's logical type ≠ expected |
| `expect_table_column_count_between(table, lo, hi)` | table | Fails if table column count outside [lo, hi] |
| `expect_null_proportion_between(table, column, lo, hi)` | table | Fails if NULL ratio outside [lo, hi] |
| `expect_unique_proportion_between(table, column, lo, hi)` | table | Fails if distinct ratio outside [lo, hi] |
| `expect_quantile_between(table, column, q, lo, hi)` | table | Fails if quantile_cont(col, q) outside [lo, hi] |
| `expect_columns_unique_together(table, col1, col2)` | table | Fails if (col1, col2) tuple has duplicates |
| `expect_column_length_between(table, column, lo, hi)` | table | Fails if any non-null value length outside [lo, hi] |
| `expect_null_count_between(table, column, lo, hi)` | table | Fails if NULL row count outside [lo, hi] |
| `expect_row_count_to_equal(table, n)` | table | Fails if table row count ≠ n |
| `expect_not_in_set(table, column, 'a,b,c')` | table | Fails on values in forbidden set |
| `expect_not_match_regex(table, column, pattern)` | table | Fails on values matching forbidden regex |
| `expect_match_date_format(table, column, strptime_fmt)` | table | Fails on values not parsing per strptime format |
| `expect_sorted(table, column, 'asc'\|'desc')` | table | Fails on adjacent inversions (physical order) |
| `expect_median_between(table, column, lo, hi)` | table | Fails if median outside [lo, hi] |
| `profile_table(table)` | table | Per-column profiling (count, null %, distinct, min, max) |
| `validate_expectations(table, json_rules)` | table | Batch assertions from a JSON rule set |
| `dq_run(name, table, json_rules)` | scalar | Run rule set, persist one report row, return summary |
| `dq_reports()` | table | Persisted run history (name, table, summary, passed, run_at) |
| `dq_dashboard(table, json_rules)` | table | dash-compatible dashboard JSON + checks/passed/failed/pass_rate |
| `dq_federated(sources_json, table, json_rules)` | table | Cross-DB quality baseline via duckdb_universal (per-source results) |
| `dq_suggest(table)` | table | Profile-driven candidate rules (rule, column, severity, reason, params) — recall-first: surfaces checks worth running instead of waiting for you to invent them; fill in suggested value lists before running `validate_expectations` |

## Quick start

```sql
LOAD 'dq.duckdb_extension';

-- Single assertion → result table
SELECT * FROM expect_not_null('sales', 'amount');
-- rule | table_name | column_name | passed | row_count | failed_count | error

-- Enumerated values, regex, foreign keys, custom SQL
SELECT * FROM expect_accepted_values('customers', 'status', 'active,inactive,suspended');
SELECT * FROM expect_match_regex('customers', 'email', '^[^@]+@[^@]+\\.com$');
SELECT * FROM expect_relationship('orders', 'customer_id', 'customers', 'id');
SELECT * FROM expect_custom_sql('orders', 'amount < 0');

-- Profiling
SELECT * FROM profile_table('sales');

-- Batch assertions (GX-style JSON rule set)
SELECT * FROM validate_expectations('sales', '{
  "expect_table_row_count_between":   {"min": 100, "max": 10000000},
  "expect_column_values_not_null":    {"column": "order_id"},
  "expect_column_values_unique":      {"column": "order_id"},
  "expect_column_values_in_range":    {"column": "amount", "min": 0, "max": 100000},
  "expect_column_values_match_regex": {"column": "email", "pattern": "^[^@]+@[^@]+$"},
  "expect_column_relationship":       {"column": "customer_id", "to_table": "customers", "to_column": "id"},
  "expect_custom_sql":                {"sql": "{table}.amount < 0"}
}');

-- Run + persist a named quality check
SELECT dq_run('daily_sales', 'sales', '{
  "expect_table_row_count_between": {"min": 100, "max": 10000000}
}');
-- → "dq_run 'daily_sales': 1/1 passed, 0 failed, 0 errors"

-- Report history (time-series quality tracking)
SELECT * FROM dq_reports();

-- Profile-driven suggestions: what should I be checking? (recall-first)
SELECT * FROM dq_suggest('sales');
-- rule | column_name | severity | reason | params
-- → high-severity NULL / duplication / near-constant signals, each with
--   ready-to-run params you can feed into validate_expectations
```

## Compile a rule for a local batch

`dq_compile(VARCHAR)` returns one violation query as text without reading data.
Rust callers can also use `dq::compile(&str)`. The rule format below is independent
of the batch format accepted by `validate_expectations`.

```sql
SELECT dq_compile('{"rule":"unique","column":"id"}');
-- Execute the returned SELECT under a candidate CTE in the consuming connection.
WITH candidate AS MATERIALIZED (SELECT * FROM (VALUES (1),(1),(2)) t(id))
SELECT * FROM candidate QUALIFY count(*) OVER (PARTITION BY "id") > 1;
```

Always bind `candidate` explicitly to the intended data. Otherwise a stored table
of that name may be used. The consumer needs only DuckDB. Reject SQL NULL results
(NULL input), compilation errors and execution errors. Only a successfully executed
query returning no rows passes. Verify the schema before execution.

| Rule | Example fields | Rows returned |
|---|---|---|
| `not_null` | `"column":"id"` | NULLs |
| `unique` | `"column":"id"` | Every member of a duplicate group, including repeated NULLs |
| `pair` | `"column":"id","other":"day"` | All rows with a repeated two-column key |
| `accepted_values` | `"column":"status","values":["A","B"]` | NULLs or values outside the set after bytewise VARCHAR comparison |
| `range` | `"column":"price","min":"0.01"` | Non-NULL numeric values outside inclusive bounds |
| `row_count` | `"min":"1","max":"10"` | One `actual_rows` summary if outside inclusive bounds |

Supply at least one bound as a string. An empty bound means omitted. Counts take
up to 18 unsigned digits. Range bounds accept an optional minus and up to 18 digits
on each side of the decimal point. DuckDB applies its normal type coercions when
executing comparisons. Use compatible fixed-point types for monetary data.
Column names and set members must be nonempty and exclude controls, semicolons,
dollar signs and braces. Column names must be trimmed. Set members must be distinct.

## Design

- **Assertions compile to SQL** — `expect_in_range('t','c',0,100)` becomes
  `SELECT COUNT(*) FROM t WHERE c IS NULL OR c < 0 OR c > 100`. DuckDB counts,
  Rust does zero per-row work.
- **Database isolation** — each registration opens a secondary connection for
  that database. Callbacks share committed data in that database. They cannot
  see caller-local temporary tables, session settings or uncommitted changes.
  Use qualified names and trusted SQL inputs. Parameter validation does not
  sandbox SQL expressions or identifiers.
- **Shutdown** — in a long-lived host, stop all DQ work, then run
  `SELECT dq_disconnect()` before closing the last database connection.
  A true result releases the secondary connection for every user of that
  database. Retry a false result after pending work finishes. This is terminal
  for that registration. Reopen the database to use DQ again. Skipping this
  step can retain database files and locks until process exit.
- **Rule inputs** — pass a nonempty JSON object. Invalid parameters count as
  errors. DQ evaluates repeated top-level rule names in the supplied text.
  Some JSON serializers discard duplicate keys before DQ receives the input.
- **Result is a first-class table** — assertions can be `WHERE NOT passed`'d,
  joined, aggregated, or fed into dashboards/CI.
- **Rule JSON = data contract seed** — a `validate_expectations` rule set is a
  machine-verifiable contract in the direction Gartner predicts for 2030.

## Build

```sh
make configure   # once: venv + platform stamp
make release     # → build/release/dq.duckdb_extension
```

Test locally:

```sh
(echo "LOAD './build/release/dq.duckdb_extension';"; cat test/dq_test.sql) | duckdb -unsigned
```

## Roadmap

- [x] Core assertions (not_null / unique / in_range / row_count_between)
- [x] Statistical assertions (min / max / mean / stddev / sum / distinct_count)
- [x] Schema assertions (column type / table column count)
- [x] Proportion + quantile assertions (null % / unique % / quantile_cont)
- [x] Composite uniqueness (columns_unique_together)
- [x] GX-parity (string length / null count / exact row count)
- [x] GX batch 2 (forbidden set / negated regex / date format / sorted / median)
- [x] profile_table (SUMMARIZE-based)
- [x] validate_expectations JSON batch engine
- [x] dq_run + dq_reports persistence
- [x] dq_dashboard → duckdb_dashboard (dash_create-compatible JSON, verified end-to-end)
- [x] dq_federated → duckdb_universal (cross-DB quality baselines, SQLite fixtures verified)
- [x] dq_suggest → profile-driven candidate rules (recall-first: NULL / duplication / near-constant signals with severity + runnable params)
- [ ] 30+ assertions (GX full parity: set membership of expected, match_like)

## License

MIT
