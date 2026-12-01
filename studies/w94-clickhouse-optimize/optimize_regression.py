"""ClickHouse OPTIMIZE TABLE regression for pinned SQLFluff.

The pinned clickhouse dialect has no grammar for OPTIMIZE TABLE, so the
statements in fixtures/clickhouse_optimize_table.sql are unparsable. This
module copies that dialect with the public copy_as/add/replace API and adds
the statement. The YAML fixture is the parse tree from the real Python
parser, in the same shape as test/fixtures/dialects/*/*.yml.
"""

from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

import sqlfluff
import sqlfluff.dialects as dialects
import yaml
from sqlfluff.core import FluffConfig
from sqlfluff.core.dialects import dialect_selector, load_raw_dialect
from sqlfluff.core.parser import (
    BaseSegment,
    Delimited,
    Matchable,
    OneOf,
    Parser,
    Ref,
    Sequence,
)
from sqlfluff.core.parser.lexer import PyLexer

ROOT = Path(__file__).resolve().parent
SQL_PATH = ROOT / "fixtures" / "clickhouse_optimize_table.sql"
YAML_PATH = ROOT / "fixtures" / "clickhouse_optimize_table.yml"
PINNED_SHA = "97551769341f0425a31b72703ad7ce3267b3dd4b"
PINNED_DIALECT_SHA256 = "e820dd54d3fc890a3958018c7c786cb74bb0e81c87de2f538c8b53fded601623"
CLEAN_SQL = "SELECT 1\n"
YAML_HEADER = (
    "# YML test files are auto-generated from SQL files and should not be "
    "edited by\n"
    '# hand. To help enforce this, the "hash" field in the file must match '
    "a hash\n"
    "# computed by SQLFluff when running the tests. Please run\n"
    "# `python test/generate_parse_fixture_yml.py`  to generate them after "
    "adding or\n"
    "# altering SQL files.\n"
)


def _norm(text: str) -> str:
    return text.replace("\r\n", "\n")


def installed_dialect_path() -> Path:
    return Path(dialects.__file__).resolve().parent / "dialect_clickhouse.py"


def prove_library() -> dict[str, str]:
    """The parser under test is the pinned install, which lacks this statement."""
    if sqlfluff.__version__ != "4.4.0":
        raise SystemExit(f"sqlfluff {sqlfluff.__version__} != 4.4.0")
    installed = installed_dialect_path()
    installed_text = _norm(installed.read_text(encoding="utf-8"))
    digest = hashlib.sha256(installed_text.encode("utf-8")).hexdigest()
    if digest != PINNED_DIALECT_SHA256:
        raise SystemExit(f"installed ClickHouse dialect differs from SQLFluff {PINNED_SHA}")
    return {
        "version": sqlfluff.__version__,
        "dialect_file": str(installed),
        "dialect_sha256": digest,
    }


def stock_dialect():
    return dialect_selector("clickhouse")


def fixed_dialect():
    """Return an expanded copy of clickhouse that can parse OPTIMIZE TABLE."""
    derived = load_raw_dialect("clickhouse").copy_as("clickhouse_optimize")
    stock_statement = derived.get_segment("StatementSegment")

    class OptimizeTableStatementSegment(BaseSegment):
        """ClickHouse OPTIMIZE TABLE, minus DRY RUN and FORCE.

        https://clickhouse.com/docs/sql-reference/statements/optimize
        DRY and RUN are not keywords on this pin. FORCE is inherited from
        the ANSI unreserved keywords, and this slice still does not match it.
        FINAL, PARTITION, and DEDUPLICATE already are keywords.
        """

        type = "optimize_table_statement"
        match_grammar: Matchable = Sequence(
            "OPTIMIZE",
            "TABLE",
            Ref("TableReferenceSegment"),
            Ref("OnClusterClauseSegment", optional=True),
            Sequence(
                "PARTITION",
                Ref("PartitionExpressionGrammar"),
                optional=True,
            ),
            Ref.keyword("FINAL", optional=True),
            Sequence(
                "DEDUPLICATE",
                Sequence(
                    "BY",
                    OneOf(
                        Ref("StarSegment"),
                        Delimited(Ref("ColumnReferenceSegment")),
                    ),
                    optional=True,
                ),
                optional=True,
            ),
        )

    class StatementSegment(stock_statement):  # type: ignore[misc, valid-type]
        match_grammar = stock_statement.match_grammar.copy(
            insert=[Ref("OptimizeTableStatementSegment")]
        )

    derived.add(OptimizeTableStatementSegment=OptimizeTableStatementSegment)
    derived.replace(StatementSegment=StatementSegment)
    return derived.expand()


def _config(dialect_obj):
    config = FluffConfig(
        configs={"core": {"dialect": "clickhouse", "templater": "raw"}},
        ignore_local_config=True,
    )
    config._configs["core"]["dialect_obj"] = dialect_obj
    return config


def parse_sql(sql: str, dialect_obj):
    config = _config(dialect_obj)
    tokens, lex_errors = PyLexer(config=config).lex(sql)
    if lex_errors:
        raise RuntimeError(f"lex errors: {lex_errors}")
    tree = Parser(config=config).parse(tokens)
    if tree is None:
        raise RuntimeError("parser returned no tree")
    return tree


def record_of(tree) -> dict:
    record = tree.as_record(code_only=True, show_raw=True)
    if not record:
        raise RuntimeError("parser returned an empty record")
    return record


def tree_hash(record: dict) -> str:
    dumped = yaml.dump(
        record,
        default_flow_style=False,
        sort_keys=False,
        allow_unicode=True,
    )
    return hashlib.blake2s(dumped.encode("utf-8")).hexdigest()


def load_fixture() -> tuple[str, dict]:
    loaded = yaml.safe_load(YAML_PATH.read_text(encoding="utf-8"))
    stored = loaded.pop("_hash")
    return stored, loaded


def write_fixture(record: dict) -> None:
    payload = {"_hash": tree_hash(record), **record}
    body = yaml.dump(
        payload,
        default_flow_style=False,
        sort_keys=False,
        allow_unicode=True,
    )
    YAML_PATH.write_text(YAML_HEADER + body, encoding="utf-8", newline="\n")


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    disable_fix = "--disable-fix" in args
    swap_clean = "--swap-clean" in args
    write_yaml = "--write-yaml" in args
    library = prove_library()
    sql = CLEAN_SQL if swap_clean else SQL_PATH.read_text(encoding="utf-8")
    stock = parse_sql(sql, stock_dialect())
    chosen = stock_dialect() if disable_fix else fixed_dialect()
    fixed = stock if disable_fix else parse_sql(sql, chosen)
    stock_broken = "unparsable" in stock.type_set()
    fixed_broken = "unparsable" in fixed.type_set()
    if write_yaml:
        if disable_fix or swap_clean or fixed_broken:
            raise SystemExit("refusing to write a fixture that is not a clean parse")
        write_fixture(record_of(fixed))
    report = {
        "library": library["dialect_sha256"],
        "pin": PINNED_SHA,
        "stock_unparsable": stock_broken,
        "fixed_unparsable": fixed_broken,
    }
    if swap_clean:
        # A statement the stock dialect already parses must not count as the defect.
        report["control"] = "swap-clean"
        print(json.dumps(report, sort_keys=True))
        return 1 if not stock_broken else 0
    if disable_fix:
        report["control"] = "disable-fix"
        print(json.dumps(report, sort_keys=True))
        return 1 if stock_broken else 0
    stored_hash, stored_record = load_fixture()
    record = record_of(fixed)
    match = (
        not fixed_broken
        and record == stored_record
        and tree_hash(record) == stored_hash
    )
    report["fixture_match"] = match
    report["optimize_segments"] = len(
        list(fixed.recursive_crawl("optimize_table_statement"))
    )
    print(json.dumps(report, sort_keys=True))
    if not stock_broken or not match or report["optimize_segments"] != 3:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
