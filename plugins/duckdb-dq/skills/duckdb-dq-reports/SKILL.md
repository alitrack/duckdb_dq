---
name: duckdb-dq-reports
description: >
  Profile tables, get rule suggestions, persist data-quality run history, and
  emit dashboard-ready quality reports with the dq DuckDB extension
  (profile_table, dq_suggest, dq_run, dq_reports, dq_dashboard,
  dq_federated). Use for exploratory profiling, recurring quality checks with
  history, or cross-database quality baselines.
version: 0.1.0
---

# dq: profiling, suggestions & persisted reports

## Profile a table

```sql
SELECT * FROM profile_table('sales');
-- per column: count, null %, distinct, min, max
```

## Suggested rules (recall-first)

Don't invent checks from scratch — let the profiler surface them:

```sql
SELECT * FROM dq_suggest('sales');
-- rule | column_name | severity | reason | params
-- high-severity NULL / duplication / near-constant signals, with ready-to-run
-- params that feed straight into validate_expectations
```

Workflow: `dq_suggest` → curate → `validate_expectations` / `dq_run`.

## Run + persist (recurring checks)

```sql
SELECT dq_run('daily_sales', 'sales', '{
  "expect_table_row_count_between": {"min": 100, "max": 10000000}
}');
-- → "dq_run 'daily_sales': 1/1 passed, 0 failed, 0 errors"

SELECT * FROM dq_reports();   -- run history: name, table, summary, passed, run_at
```

`dq_run` persists one report row per execution — time-series quality tracking
for monitoring drift in pass rates.

## Dashboard output

```sql
SELECT * FROM dq_dashboard('sales', '{ ...rules... }');
-- dash-compatible dashboard JSON + checks/passed/failed/pass_rate columns
```

## Cross-database baselines

```sql
SELECT * FROM dq_federated('[{"path":"db1.duckdb"},{"path":"db2.duckdb"}]',
                           'sales', '{ ...rules... }');
```

Runs the same rule set across multiple DuckDB files (via duckdb_universal)
and reports per-source results — for comparing prod/staging/legacy copies.

## Pattern: nightly quality gate

```sql
-- cron / CI script
SELECT dq_run('orders_nightly', 'orders', $rules);
SELECT name, passed, run_at FROM dq_reports()
WHERE name = 'orders_nightly' ORDER BY run_at DESC LIMIT 7;  -- 7-day trend
```
