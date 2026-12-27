"""Exercise independent catalogs in one process. Run with the built dq extension path."""
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory

import duckdb

extension = str(Path(sys.argv[1]).resolve()).replace("'", "''")


def database(size):
    con = duckdb.connect(config={"allow_unsigned_extensions": "true", "threads": 2})
    con.execute(f"LOAD '{extension}'")
    con.execute(f"CREATE TABLE sample_rows AS SELECT * FROM range({size})")
    return con


def check(con, size):
    with con.cursor() as cursor:
        result = cursor.execute(
            "SELECT passed, row_count FROM expect_row_count_to_equal('sample_rows', ?)", [size]
        ).fetchall()
        assert result == [(True, size)], (result, size)


with database(2) as first:
    check(first, 2)
    with database(5) as second:
        check(first, 2)
        check(second, 5)
        with ThreadPoolExecutor(max_workers=4) as pool:
            jobs = [pool.submit(check, con, n) for _ in range(10)
                    for con, n in [(first, 2), (second, 5)]]
            for job in jobs:
                job.result()
        for con, n in [(first, 2), (second, 5)]:
            rules = '{"expect_table_row_count_to_equal":{"value":%d}}' % n
            messages = con.execute(
                "SELECT dq_run('run' || i, 'sample_rows', ?) FROM range(3) t(i)", [rules]
            ).fetchall()
            assert len(messages) == 3 and all('1/1 passed' in row[0] for row in messages), messages
            assert con.execute('SELECT count(*) FROM dq_reports WHERE passed').fetchone() == (3,)
        for con in (first, second):
            assert con.execute('SELECT count(*) FROM dq_reports()').fetchone() == (3,)
        assert second.execute('SELECT dq_disconnect()').fetchone() == (True,)
        assert second.execute('SELECT dq_disconnect()').fetchone() == (True,)
        result = second.execute("SELECT passed,error FROM expect_not_null('sample_rows','range')").fetchone()
        assert not result[0] and 'disconnected' in result[1], result
    check(first, 2)
    assert first.execute('SELECT dq_disconnect()').fetchone() == (True,)
print('PASS database isolation, concurrent cursors and per-row reports')

# A database file must be releasable before the process exits.
with TemporaryDirectory() as directory:
    path = Path(directory) / 'dq.db'
    con = duckdb.connect(str(path), config={'allow_unsigned_extensions': 'true'})
    con.execute(f"LOAD '{extension}'")
    assert con.execute('SELECT dq_disconnect()').fetchone() == (True,)
    con.close()
    handles = Path('/proc/self/fd')
    if handles.is_dir():
        assert not any(fd.resolve() == path.resolve() for fd in handles.iterdir())
print('PASS explicit database release')
