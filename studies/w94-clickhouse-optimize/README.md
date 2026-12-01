# ClickHouse OPTIMIZE TABLE parser regression

This study adds a grammar segment to an in-process copy of SQLFluff's ClickHouse dialect. The pinned stock parser leaves the synthetic fixture unparsable. With the added segment, the Python parser produces three `optimize_table_statement` nodes and matches the checked-in YAML parse tree and its hash.

The fixture covers `FINAL`, `ON CLUSTER`, `PARTITION ID` and `DEDUPLICATE BY`. The tests parse SQL locally and make no database connections. The grammar slice omits `FORCE` and `DRY RUN`.

## Run the regression

Use Python 3.10 or newer. From the root of the study branch, create an isolated environment and activate it.

```sh
python -m venv .venv
```

Run `source .venv/bin/activate` in a POSIX shell or `.\.venv\Scripts\Activate.ps1` in PowerShell. Install SQLFluff from this branch's source tree, then run the study tests.

```sh
python -m pip install .
cd studies/w94-clickhouse-optimize
python -B -m unittest -v
```

The source tree is based on [SQLFluff commit 97551769341f0425a31b72703ad7ce3267b3dd4b](https://github.com/sqlfluff/sqlfluff/commit/97551769341f0425a31b72703ad7ce3267b3dd4b). That commit reports version 4.4.0, and the registry release of the same version has different source. The runner checks both the installed version and the pinned ClickHouse dialect digest.

The three checks cover the fixed parse tree, the fixture with the grammar addition disabled, and a stock-valid `SELECT 1` substituted for the regression input. The last two controls require the runner to return status 1.

## Attribution

The study was originally recorded on 30 October 2026. SQLFluff and the reused fixture-header text retain the upstream copyright and [MIT notice](../../LICENSE.md). That notice covers the upstream material. The SQL syntax follows the [ClickHouse OPTIMIZE reference](https://clickhouse.com/docs/reference/statements/optimize).
