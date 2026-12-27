CREATE TABLE dq_input AS SELECT * FROM (VALUES (1),(NULL)) t(i);
WITH invalid AS (
    SELECT * FROM validate_expectations('dq_input','{}')
    UNION ALL SELECT * FROM validate_expectations('dq_input','[]')
    UNION ALL SELECT * FROM validate_expectations('dq_input','{')
    UNION ALL SELECT * FROM validate_expectations('dq_input','{
        "expect_table_row_count_between":{"min":"9"},
        "expect_table_column_count_between":null,
        "expect_column_values_in_range":{"column":"i","min":4,"max":2},
        "expect_column_values_match_regex":{"column":"i"},
        "expect_column_values_to_be_in_set":{"column":"i","values":["1",2]},
        "expect_column_values_not_null":{},
        "expect_column_quantile_to_be_between":{"column":"i","quantile":2},
        "expect_table_row_count_to_equal":{"value":2.5},
        "unknown":{}}')
)
SELECT CASE WHEN count(*)=12 AND countif(NOT passed AND failed_count=0 AND error<>'')=12
    THEN 'invalid rules passed' ELSE error('invalid rules silently skipped or accepted') END FROM invalid;
SELECT CASE WHEN dq_run('no_rules','dq_input','{}') LIKE '%0/1 passed, 0 failed, 1 errors'
    THEN 'empty report passed' ELSE error('empty rule set accepted') END;
SELECT CASE WHEN count(*)=1 AND countif(NOT passed)=1 THEN 'persisted failure passed'
    ELSE error('incorrect report status') END FROM dq_reports() WHERE name='no_rules';
SELECT CASE WHEN count(*)=2 AND countif(passed)=1 AND countif(NOT passed AND failed_count=1)=1
    THEN 'null handling passed' ELSE error('NULL rule mismatch') END
FROM validate_expectations('dq_input','{
    "expect_column_values_not_null":{"column":"i"},
    "expect_column_null_count_to_be_between":{"column":"i","min":1,"max":1}}');
SELECT CASE WHEN count(*)=2 AND countif(passed)=1 AND countif(failed_count=1)=1
    THEN 'repeated rules passed' ELSE error('repeated rule lost') END
FROM validate_expectations('dq_input','{
    "expect_column_values_not_null":{"column":"i"},
    "expect_column_values_not_null":{"column":"rowid"}}');
