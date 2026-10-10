# duckdb-dq — Claude Code Plugin

Two skills that give your AI assistant verified knowledge of the
[duckdb_dq](https://github.com/alitrack/duckdb_dq) data-quality extension:
the full `expect_*` assertion surface with JSON rule sets, and the
profiling / suggestion / persisted-report workflow.

## Install

```text
/plugin marketplace add alitrack/duckdb_dq
/plugin install duckdb-dq@duckdb-dq
```

For development against this repo: `claude --plugin-dir ./plugins/duckdb-dq`.

## Skills

| Skill | Covers |
|---|---|
| `duckdb-dq-assertions` | expect_* table functions, JSON batch rule sets, gotchas |
| `duckdb-dq-reports` | profile_table, dq_suggest, dq_run/dq_reports, dq_dashboard, dq_federated |

## Prerequisite

```sql
INSTALL dq FROM community;
LOAD dq;
```

MIT, alitrack. Skills live in [`plugins/duckdb-dq/skills/`](plugins/duckdb-dq/skills/)
and are kept in sync with the extension README at each release.
