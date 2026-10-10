---
name: duckdb-dq-assertions
description: >
  Write data-quality assertions in pure DuckDB SQL with the dq extension:
  expect_* table functions for nulls, uniqueness, ranges, regex, foreign keys,
  statistical bounds, and JSON batch rule sets (Great Expectations style).
  Use when validating tables, building CI data checks, or enforcing data
  contracts without Python or an external quality service.
version: 0.1.0
---

# dq: SQL-native data quality assertions

Extension: `dq` (Rust, zero Python). `INSTALL dq FROM community; LOAD dq;`
Assertions compile to SQL and run on DuckDB's vectorized engine — the result
is a first-class table you can filter (`WHERE NOT passed`), join, or gate CI on.

## Single assertions

```sql
SELECT * FROM expect_not_null('sales', 'amount');
-- rule | table_name | column_name | passed | row_count | failed_count | error

SELECT * FROM expect_unique('customers', 'id');
SELECT * FROM expect_in_range('sales', 'amount', 0, 100000);
SELECT * FROM expect_row_count_between('sales', 100, 10000000);
SELECT * FROM expect_accepted_values('customers', 'status', 'active,inactive,suspended');
SELECT * FROM expect_match_regex('customers', 'email', '^[^@]+@[^@]+\.com$');
SELECT * FROM expect_relationship('orders', 'customer_id', 'customers', 'id'); -- FK / orphan check
SELECT * FROM expect_custom_sql('orders', 'amount < 0');                       -- {table} placeholder supported
```

Statistical bounds: `expect_min_between`, `expect_max_between`,
`expect_mean_between`, `expect_stddev_between`, `expect_sum_between`,
`expect_median_between`, `expect_quantile_between(t, c, q, lo, hi)`,
`expect_distinct_count_between`, `expect_null_count_between`,
`expect_null_proportion_between`, `expect_unique_proportion_between`.

Schema checks: `expect_column_type(t, c, 'INTEGER')`,
`expect_table_column_count_between(t, lo, hi)`,
`expect_column_length_between`, `expect_columns_unique_together(t, c1, c2)`.

Order/format: `expect_sorted(t, c, 'asc')`, `expect_match_date_format(t, c, fmt)`,
`expect_not_in_set`, `expect_not_match_regex`, `expect_row_count_to_equal(t, n)`.

## Batch assertions — JSON rule set (GX-style)

One call runs a whole contract:

```sql
SELECT * FROM validate_expectations('sales', '{
  "expect_table_row_count_between":   {"min": 100, "max": 10000000},
  "expect_column_values_not_null":    {"column": "order_id"},
  "expect_column_values_unique":      {"column": "order_id"},
  "expect_column_values_in_range":    {"column": "amount", "min": 0, "max": 100000},
  "expect_column_values_match_regex": {"column": "email", "pattern": "^[^@]+@[^@]+$"},
  "expect_column_relationship":       {"column": "customer_id", "to_table": "customers", "to_column": "id"},
  "expect_custom_sql":                {"sql": "{table}.amount < 0"}
}');
```

Rule keys mirror the single-assertion names. The rule set is a
machine-verifiable data contract — commit it next to the table definition.

## Gotchas

- Every `expect_*` is a **table function**: wrap in `SELECT * FROM`, never call bare.
- `expect_custom_sql` receives a WHERE clause (rows returned = failures);
  `{table}` substitutes the target table name.
- Assertions run on a persistent secondary connection inside the extension —
  they see tables in the current database, not temp views from other sessions.
