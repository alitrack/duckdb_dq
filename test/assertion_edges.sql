CREATE SCHEMA aux;
CREATE TABLE items(id INTEGER, amount DECIMAL(18,2));
CREATE TABLE aux.items(id VARCHAR, "Odd Name" INTEGER, d DATE);
CREATE TABLE edge AS SELECT * FROM (VALUES (NULL,1),(1,2),(2,2)) t(i,j);
CREATE TABLE nums AS SELECT 9007199254740993::BIGINT AS n, 1.000000000000000001::DECIMAL(30,18) AS d;
CREATE TABLE empt(i INTEGER);
CREATE TABLE dq_keys AS SELECT * FROM (VALUES ('-0.0'::DOUBLE,1),(0.0::DOUBLE,1)) t(i,j);
CREATE TABLE dq_words AS SELECT 'O''Brien' AS s;
CREATE TABLE "a'b" ("x""y" INTEGER);

-- Check the bound relation, including quoted and mixed-case names.
WITH checks AS (
    SELECT * FROM expect_table_column_count_between('items',2,2)
    UNION ALL SELECT * FROM expect_table_column_count_between('aux.items',3,3)
    UNION ALL SELECT * FROM expect_column_type('aux.items','ID','VARCHAR')
    UNION ALL SELECT * FROM expect_column_type('items','ID','INTEGER')
    UNION ALL SELECT * FROM expect_column_type('"aux"."items"','"Odd Name"','INTEGER')
    UNION ALL SELECT * FROM expect_column_type('"a''b"','"x""y"','INTEGER')
    UNION ALL SELECT * FROM validate_expectations('aux.items','{
        "expect_table_column_count_between":{"min":3,"max":3},
        "expect_column_to_be_of_type":{"column":"id","type":"VARCHAR"}}')
    UNION ALL SELECT * FROM validate_expectations('dq_words','{
        "expect_column_values_match_regex":{"column":"s","pattern":"^O''B"},
        "expect_column_values_to_match_regex":{"column":"s","pattern":"^O''B"}}')
)
SELECT CASE WHEN count(*)=10 AND countif(passed AND failed_count=0 AND error='')=10
    THEN 'metadata passed' ELSE error('metadata or regex mismatch') END FROM checks;

WITH checks AS (
    SELECT * FROM expect_table_column_count_between('absent',0,0)
    UNION ALL SELECT * FROM validate_expectations('absent','{"expect_table_column_count_between":{"min":0,"max":0}}')
    UNION ALL SELECT * FROM expect_column_type('items','missing','VARCHAR')
)
SELECT CASE WHEN count(*)=3 AND countif(NOT passed AND failed_count=0 AND error<>'')=3
    THEN 'missing passed' ELSE error('missing relation or column') END FROM checks;

-- DuckDB groups signed zeros together. Single-column uniqueness also rejects NULL.
WITH checks AS (
    SELECT * FROM expect_columns_unique_together('dq_keys','i','j')
    UNION ALL SELECT * FROM validate_expectations('dq_keys','{"expect_columns_unique_together":{"columns":["i","j"]}}')
    UNION ALL SELECT * FROM expect_unique('edge','i')
    UNION ALL SELECT * FROM validate_expectations('edge','{"expect_column_values_unique":{"column":"i"}}')
    UNION ALL SELECT * FROM expect_max_between('nums','n',0,9007199254740992)
    UNION ALL SELECT * FROM expect_max_between('nums','d',0,1)
    UNION ALL SELECT * FROM expect_sum_between('nums','n',0,9007199254740992)
    UNION ALL SELECT * FROM validate_expectations('nums','{
        "expect_column_max_to_be_between":{"column":"n","max":9007199254740992},
        "expect_column_min_to_be_between":{"column":"d","max":1}}')
    UNION ALL SELECT * FROM expect_stddev_between('nums','n',0,1)
    UNION ALL SELECT * FROM expect_mean_between('empt','i',0,1)
    UNION ALL SELECT * FROM expect_null_proportion_between('empt','i',0,1)
)
SELECT CASE WHEN count(*)=12 AND countif(NOT passed AND failed_count=1 AND error='')=12
    THEN 'violations passed' ELSE error('key or metric mismatch') END FROM checks;

WITH checks AS (
    SELECT * FROM expect_unique('empt','i')
    UNION ALL SELECT * FROM expect_columns_unique_together('edge','i','j')
    UNION ALL SELECT * FROM expect_min_between('nums','d',1,2)
    UNION ALL SELECT * FROM validate_expectations('nums','{
        "expect_column_max_to_be_between":{"column":"n","min":9007199254740993,"max":9007199254740993}}')
)
SELECT CASE WHEN count(*)=4 AND countif(passed AND failed_count=0 AND error='')=4
    THEN 'boundaries passed' ELSE error('valid key or boundary rejected') END FROM checks;
