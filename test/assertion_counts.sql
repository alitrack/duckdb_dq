-- Run with dq loaded in a fresh database and bail on the first SQL error.
-- A scalar aggregate is one check. Row rules count individual violations.
CREATE TABLE dq_parent AS SELECT * FROM (VALUES (1),(NULL)) t(k);
CREATE TABLE dq_cases AS SELECT * FROM (VALUES
 (1,'ab',1,'2024-02-29'),(2,'ab',2,'bad'),(2,'ab',2,NULL),
 (5,'中',NULL,'bad'),(2,'',1,NULL),(4,'abcd',1,NULL)) t(i,s,fk,d);
WITH truth AS (
    SELECT 'expect_not_null' AS fn, 'expect_column_values_not_null' AS batch, (count(*)-count(s))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_unique' AS fn, 'expect_column_values_unique' AS batch, (count(*)-count(distinct i))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_in_range' AS fn, 'expect_column_values_in_range' AS batch, (count(*)-countif(i between 1 and 3))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_row_count_between' AS fn, 'expect_table_row_count_between' AS batch, (count(*) not between 3 and 5)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_accepted_values' AS fn, 'expect_column_values_to_be_in_set' AS batch, (count(*)-countif(s='ab' or s='中'))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_match_regex' AS fn, 'expect_column_values_match_regex' AS batch, (count(*)-countif(starts_with(s,'a')))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_relationship' AS fn, 'expect_column_relationship' AS batch, ((select count(*) from dq_cases c anti join dq_parent p on c.fk=p.k where fk is not null))::BIGINT AS bad
    UNION ALL
    SELECT 'expect_custom_sql' AS fn, 'expect_custom_sql' AS batch, (countif(i=2))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_min_between' AS fn, 'expect_column_min_to_be_between' AS batch, (min(i) not between 1 and 1)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_max_between' AS fn, 'expect_column_max_to_be_between' AS batch, (max(i) not between 0 and 3)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_mean_between' AS fn, 'expect_column_mean_to_be_between' AS batch, (avg(i) not between 2 and 3)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_stddev_between' AS fn, 'expect_column_stddev_to_be_between' AS batch, (sqrt(var_samp(i)) not between 0 and 1)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_sum_between' AS fn, 'expect_column_sum_to_be_between' AS batch, (sum(i) not between 0 and 10)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_distinct_count_between' AS fn, 'expect_column_distinct_count_to_be_between' AS batch, (count(distinct i) not between 3 and 5)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_null_proportion_between' AS fn, 'expect_column_null_proportion_to_be_between' AS batch, (1-count(s)/count(*) not between 0 and 0.2)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_unique_proportion_between' AS fn, 'expect_column_unique_proportion_to_be_between' AS batch, (count(distinct i)/count(*) not between 0.9 and 1)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_median_between' AS fn, 'expect_column_median_to_be_between' AS batch, (quantile_cont(i,0.5) not between 2 and 2)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_column_type' AS fn, 'expect_column_to_be_of_type' AS batch, (typeof(first(i)) <> 'INTEGER')::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_table_column_count_between' AS fn, 'expect_table_column_count_between' AS batch, ((select count(*)<>4 from pragma_table_info('dq_cases')))::BIGINT AS bad
    UNION ALL
    SELECT 'expect_quantile_between' AS fn, 'expect_column_quantile_to_be_between' AS batch, (median(i)<>2)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_columns_unique_together' AS fn, 'expect_columns_unique_together' AS batch, (count(*)-count(distinct (i,s)))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_column_length_between' AS fn, 'expect_column_value_lengths_to_be_between' AS batch, (count(s)-countif(length(s) between 2 and 3))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_null_count_between' AS fn, 'expect_column_null_count_to_be_between' AS batch, (count(*)-count(s))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_row_count_to_equal' AS fn, 'expect_table_row_count_to_equal' AS batch, (count(*)<>6)::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_not_in_set' AS fn, 'expect_column_values_to_not_be_in_set' AS batch, (countif(s='ab'))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_not_match_regex' AS fn, 'expect_column_values_to_not_match_regex' AS batch, (countif(starts_with(s,'a')))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_match_date_format' AS fn, 'expect_column_values_to_match_strftime_format' AS batch, (countif(d='bad'))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'expect_sorted' AS fn, 'expect_column_values_to_be_sorted' AS batch, ((select count(*) from dq_cases a join dq_cases b on a.rowid+1=b.rowid where a.i>b.i))::BIGINT AS bad
    UNION ALL
    SELECT 'alias_expect_in_range' AS fn, 'expect_column_values_to_be_between' AS batch, (count(*)-countif(i between 1 and 3))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'alias_expect_accepted_values' AS fn, 'expect_column_values_to_be_in' AS batch, (count(*)-countif(s='ab' or s='中'))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'alias_expect_match_regex' AS fn, 'expect_column_values_to_match_regex' AS batch, (count(*)-countif(starts_with(s,'a')))::BIGINT AS bad FROM dq_cases
    UNION ALL
    SELECT 'alias_expect_relationship' AS fn, 'expect_column_values_to_exist_in_table' AS batch, ((select count(*) from dq_cases c anti join dq_parent p on c.fk=p.k where fk is not null))::BIGINT AS bad
), direct AS (
    SELECT rule, passed, failed_count FROM expect_not_null('dq_cases','s')
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_unique('dq_cases','i')
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_in_range('dq_cases','i',1,3)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_row_count_between('dq_cases',3,5)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_accepted_values('dq_cases','s','ab,中')
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_match_regex('dq_cases','s','^a')
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_relationship('dq_cases','fk','dq_parent','k')
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_custom_sql('dq_cases','i=2')
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_min_between('dq_cases','i',1,1)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_max_between('dq_cases','i',0,3)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_mean_between('dq_cases','i',2,3)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_stddev_between('dq_cases','i',0,1)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_sum_between('dq_cases','i',0,10)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_distinct_count_between('dq_cases','i',3,5)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_null_proportion_between('dq_cases','s',0,0.2)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_unique_proportion_between('dq_cases','i',0.9,1)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_median_between('dq_cases','i',2,2)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_column_type('dq_cases','i','INTEGER')
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_table_column_count_between('dq_cases',4,4)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_quantile_between('dq_cases','i',0.5,2,2)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_columns_unique_together('dq_cases','i','s')
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_column_length_between('dq_cases','s',2,3)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_null_count_between('dq_cases','s',0,0)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_row_count_to_equal('dq_cases',6)
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_not_in_set('dq_cases','s','ab')
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_not_match_regex('dq_cases','s','^a')
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_match_date_format('dq_cases','d','%Y-%m-%d')
    UNION ALL
    SELECT rule, passed, failed_count FROM expect_sorted('dq_cases','i','asc')
), batch_results AS (
    SELECT * FROM validate_expectations('dq_cases', '{
  "expect_column_values_not_null": {"column": "s"},
  "expect_column_values_unique": {"column": "i"},
  "expect_column_values_in_range": {"column": "i", "min": 1, "max": 3},
  "expect_table_row_count_between": {
    "min": 3,
    "max": 5
  },
  "expect_column_values_to_be_in_set": {"column": "s", "values": ["ab", "中"]},
  "expect_column_values_match_regex": {"column": "s", "pattern": "^a"},
  "expect_column_relationship": {"column": "fk", "to_table": "dq_parent", "to_column": "k"},
  "expect_custom_sql": {
    "sql": "i=2"
  },
  "expect_column_min_to_be_between": {"column": "i", "min": 1, "max": 1},
  "expect_column_max_to_be_between": {"column": "i", "min": 0, "max": 3},
  "expect_column_mean_to_be_between": {"column": "i", "min": 2, "max": 3},
  "expect_column_stddev_to_be_between": {"column": "i", "min": 0, "max": 1},
  "expect_column_sum_to_be_between": {"column": "i", "min": 0, "max": 10},
  "expect_column_distinct_count_to_be_between": {"column": "i", "min": 3, "max": 5},
  "expect_column_null_proportion_to_be_between": {"column": "s", "min": 0, "max": 0.2},
  "expect_column_unique_proportion_to_be_between": {"column": "i", "min": 0.9, "max": 1},
  "expect_column_median_to_be_between": {"column": "i", "min": 2, "max": 2},
  "expect_column_to_be_of_type": {"column": "i", "type": "INTEGER"},
  "expect_table_column_count_between": {
    "min": 4,
    "max": 4
  },
  "expect_column_quantile_to_be_between": {"column": "i", "quantile": 0.5, "min": 2, "max": 2},
  "expect_columns_unique_together": {
    "columns": [
      "i",
      "s"
    ]
  },
  "expect_column_value_lengths_to_be_between": {"column": "s", "min_length": 2, "max_length": 3},
  "expect_column_null_count_to_be_between": {"column": "s", "min": 0, "max": 0},
  "expect_table_row_count_to_equal": {
    "value": 6
  },
  "expect_column_values_to_not_be_in_set": {"column": "s", "value_set": ["ab"]},
  "expect_column_values_to_not_match_regex": {"column": "s", "pattern": "^a"},
  "expect_column_values_to_match_strftime_format": {"column": "d", "strftime_format": "%Y-%m-%d"},
  "expect_column_values_to_be_sorted": {"column": "i", "descending": false},
  "expect_column_values_to_be_between": {"column": "i", "min": 1, "max": 3},
  "expect_column_values_to_be_in": {"column": "s", "values": ["ab", "中"]},
  "expect_column_values_to_match_regex": {"column": "s", "pattern": "^a"},
  "expect_column_values_to_exist_in_table": {"column": "fk", "to_table": "dq_parent", "to_column": "k"}
}')
), expected AS (
    SELECT 'sql:' || fn AS rule, bad FROM truth WHERE NOT starts_with(fn,'alias_')
    UNION ALL SELECT batch, bad FROM truth
), actual AS (
    SELECT 'sql:' || rule AS rule, passed, failed_count FROM direct UNION ALL SELECT rule, passed, failed_count FROM batch_results
)
SELECT CASE WHEN count(*) = 60 AND count(DISTINCT rule) = 60
    AND countif(bad IS DISTINCT FROM failed_count OR passed IS DISTINCT FROM (bad=0)) = 0
    THEN '60 checks passed' ELSE error('DQ mismatches: ' || coalesce(
        string_agg(rule, ', ') FILTER (bad IS DISTINCT FROM failed_count OR passed IS DISTINCT FROM (bad=0)),
        'unexpected rule count')) END
FROM expected FULL JOIN actual USING(rule);
CREATE TABLE dq_ok AS SELECT * FROM (VALUES ('中文',1),('abc',NULL),(NULL,1)) t(s,fk);
CREATE TABLE dq_none AS SELECT NULL::VARCHAR AS s;
CREATE TABLE dq_empty AS SELECT * FROM dq_none WHERE false;
SELECT CASE WHEN count(*)=4 AND countif(passed AND failed_count=0 AND error='')=4
    THEN 'controls passed' ELSE error('NULL, bounds or empty control') END
FROM (
    SELECT * FROM expect_column_length_between('dq_ok','s',2,3)
    UNION ALL SELECT * FROM expect_relationship('dq_ok','fk','dq_parent','k')
    UNION ALL SELECT * FROM expect_column_length_between('dq_none','s',2,3)
    UNION ALL SELECT * FROM expect_column_length_between('dq_empty','s',2,3)
);
-- The zero NULL count fails the lower bound, even with zero offending rows.
SELECT CASE WHEN dq_run('mixed','dq_cases','{"expect_column_value_lengths_to_be_between":{"column":"s","min_length":2,"max_length":3},"expect_column_values_not_null":{"column":"missing"},"expect_column_null_count_to_be_between":{"column":"s","min":1}}')
    LIKE '%0/3 passed, 2 failed, 1 errors' THEN 'summary passed' ELSE error('mixed summary') END;
SELECT CASE WHEN count(*)=1 AND countif(checks=3 AND passed=0 AND failed=2)=1
    THEN 'dashboard passed' ELSE error('mixed dashboard') END
FROM dq_dashboard('dq_cases','{"expect_column_value_lengths_to_be_between":{"column":"s","min_length":2,"max_length":3},"expect_column_values_not_null":{"column":"missing"},"expect_column_null_count_to_be_between":{"column":"s","min":1}}');
