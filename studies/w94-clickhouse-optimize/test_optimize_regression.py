"""Negative controls for the ClickHouse OPTIMIZE TABLE regression."""

from __future__ import annotations

import unittest

import optimize_regression


class OptimizeRegressionTests(unittest.TestCase):
    def test_fixed_dialect_matches_yaml_and_stock_does_not_parse(self) -> None:
        self.assertEqual(optimize_regression.main([]), 0)

    def test_missing_fix_fails_the_fixture(self) -> None:
        # The same SQL is unparsable on the stock dialect. Exit 1 is required.
        self.assertEqual(optimize_regression.main(["--disable-fix"]), 1)

    def test_select_is_not_reported_as_the_defect(self) -> None:
        # SELECT 1 parses on the stock dialect, so the unparsable control must trip.
        self.assertEqual(optimize_regression.main(["--swap-clean"]), 1)


if __name__ == "__main__":
    unittest.main()
