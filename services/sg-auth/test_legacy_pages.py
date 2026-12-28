"""Synthetic tables only: no value here comes from a real account."""

import unittest
from decimal import Decimal

import legacy_pages as lp
from accounts_parser import FormatChanged

SUPPORT_HEADERS = ["Support", "Nombre d'UC/parts", "Valeur de l'UC/part*", "Capital"]
ISIN = "FR0000120271"


def supports(*rows, pages="1"):
    return {
        "pages": pages,
        "headers": SUPPORT_HEADERS,
        "rows": [{"name": n, "details": d, "link": "", "cells": c} for n, d, c in rows],
    }


EURO = ("FONDS TEST EUROS", "FONDS EN EUROS", ["", "", "+ 100,00 EUR"])
EURO_DASH = ("FONDS TEST EUROS", "FONDS EN EUROS", ["-", "-", "100,00 EUR"])
UNIT = ("UC TEST", "Code ISIN : " + ISIN, ["2,5", "40,00 EUR", "100,00 EUR"])


class Supports(unittest.TestCase):
    def test_euro_fund_and_unit_linked_support(self):
        got = lp.parse_supports(supports(EURO, UNIT), Decimal("200"))
        self.assertEqual(len(got), 2)
        euro, unit = got
        self.assertTrue(euro.euro_fund)
        self.assertEqual((euro.code, euro.quantity, euro.price, euro.value),
                         ("FONDSTESTEUROS", Decimal("100"), Decimal(1), Decimal("100")))
        self.assertFalse(unit.euro_fund)
        self.assertEqual((unit.code, unit.quantity, unit.price, unit.value),
                         (ISIN, Decimal("2.5"), Decimal("40"), Decimal("100")))

    def test_dash_cells_parse_as_euro_fund_in_one_euro_units(self):
        got = lp.parse_supports(supports(EURO_DASH), Decimal("100"))
        self.assertEqual(len(got), 1)
        self.assertTrue(got[0].euro_fund)
        self.assertEqual((got[0].quantity, got[0].price), (Decimal("100"), Decimal(1)))

    def test_long_names_with_shared_prefix_get_distinct_codes(self):
        row_a = ("FONDS EUROS SECURITE PATRIMOINE ALPHA", "FONDS", ["-", "-", "60,00 EUR"])
        row_b = ("FONDS EUROS SECURITE PATRIMOINE BETA", "FONDS", ["-", "-", "40,00 EUR"])
        got = lp.parse_supports(supports(row_a, row_b), Decimal("100"))
        self.assertEqual(len({p.code for p in got}), 2)
        self.assertTrue(all(len(p.code) <= lp.MAX_FALLBACK_CODE_LEN for p in got))

    def test_empty_table_on_zero_balance_is_allowed(self):
        self.assertEqual(lp.parse_supports(supports(), Decimal("0")), [])

    def test_refusals(self):
        half_missing_qty = ("UC HALF", "Code ISIN : " + ISIN, ["-", "40,00 EUR", "100,00 EUR"])
        half_missing_price = ("UC HALF", "Code ISIN : " + ISIN, ["2,5", "-", "100,00 EUR"])
        for table, balance in (
            (None, 0),
            (supports(), 100),
            (supports(EURO), 200),
            (supports(EURO, pages="2"), 100),
            (supports(EURO, EURO), 200),
            (supports(half_missing_qty), 100),
            (supports(half_missing_price), 100),
        ):
            with self.assertRaises(FormatChanged):
                lp.parse_supports(table, Decimal(balance))


if __name__ == "__main__":
    unittest.main()
