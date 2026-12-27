"""Compile in one database and execute only native SQL in a different database."""
import json
from pathlib import Path
import sys

import duckdb

with duckdb.connect(config={"allow_unsigned_extensions": "true"}) as builder:
    path = str(Path(sys.argv[1]).resolve()).replace("'", "''")
    builder.execute(f"LOAD '{path}'")
    assert builder.execute("SELECT dq_disconnect()").fetchone() == (True,)
    assert builder.execute("SELECT dq_compile(NULL::VARCHAR)").fetchone() == (None,)

    def sql(rule, **fields):
        spec = json.dumps(dict(rule=rule, **fields))
        result = builder.execute("SELECT dq_compile(?)", [spec]).fetchone()
        assert result is not None
        return result[0]

    unique = sql('unique', column='id')
    pair = sql('pair', column='id', other='j')
    required = sql('not_null', column='id')
    allowed = sql('accepted_values', column='a"b', values=["O'Brien", r"a\b"])
    bounded = sql('range', column='n', min='9007199254740993', max='9007199254740993.01')
    minimum = sql('row_count', min='1')
    rows = builder.execute("""SELECT dq_compile(CASE WHEN i%2=0 THEN
        '{"rule":"unique","column":"id"}' ELSE '{"rule":"not_null","column":"id"}' END)
        FROM range(5000) t(i) ORDER BY i""").fetchall()
    assert rows == [(unique,), (required,)] * 2500
    for bad in ['{}', '{', '{"rule":"unique","column":"a","column":"b"}',
                '{"rule":"unique","column":"x","expr":"y"}']:
        try:
            builder.execute('SELECT dq_compile(?)', [bad]).fetchall()
        except duckdb.Error as err:
            assert 'dq_compile' in str(err)
        else:
            raise AssertionError(bad)

with duckdb.connect() as db:
    def check(query, expected):
        got = db.execute(query).fetchall()
        assert got == expected, (query, got)

    db.execute('CREATE TABLE candidate AS SELECT i id FROM range(4) t(i)')
    check(unique, [])
    check('WITH candidate AS (SELECT NULL id) ' + unique, [])
    check('WITH candidate AS (SELECT 1 id WHERE false) ' + required, [])
    cte = 'WITH candidate AS MATERIALIZED (SELECT 102 id FROM range(4)) '
    check(cte + unique, [(102,)] * 4)
    try:
        db.execute(cte + f"""SELECT * FROM candidate OFFSET (SELECT
            IF(count(*)=0,0,error('blocked')) FROM ({unique}) v)""").fetchall()
    except duckdb.Error as err:
        assert 'blocked' in str(err)
    else:
        raise AssertionError('wrong batch passed')
    db.execute('BEGIN')
    db.execute('INSERT INTO candidate VALUES (0)')
    check(unique, [(0,), (0,)])
    db.execute('ROLLBACK')
    check(unique, [])
    db.execute('CREATE TEMP TABLE candidate(id INTEGER, j INTEGER)')
    check(minimum, [(0,)])
    db.execute('INSERT INTO candidate VALUES (1,1),(1,2),(NULL,0)')
    check(minimum, [])
    check(pair, [])
    check(required, [(None, 0)])
    check(f'SELECT count(*) FROM ({unique})', [(2,)])
    db.execute('INSERT INTO candidate VALUES (NULL,0)')
    check(pair, [(None, 0)] * 2)
    check('WITH candidate AS (SELECT * FROM (VALUES (NULL),(9007199254740992),'
          '(9007199254740993.01),(9007199254740994)) t(n)) SELECT count(*) FROM (' + bounded + ')', [(2,)])
    check(r'''WITH candidate AS (SELECT * FROM (VALUES ('O''Brien'),('a\b'),('X')) t("a""b")) ''' + allowed, [('X',)])
print('compile and native execution passed', duckdb.__version__)
