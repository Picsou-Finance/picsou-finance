"""Synthetic answers only: no value here comes from a real account."""

import unittest
from decimal import Decimal

import accounts_parser as ap


def ok(data):
    return {"commun": {"statut": "OK"}, "donnees": data}


def item(
    number="000 1",
    product="COMPTE_COURANT",
    life=False,
    role="TITULAIRE",
    closed=False,
    iban=None,
):
    entry = {
        "numeroCompteFormate": number,
        "labelToDisplay": "Compte test",
        "produit": product,
        "assuranceVie": life,
        "groupeRoleDTO": role,
        "ferme": closed,
        "idTechnique": "t-" + number,
        "id": "p-" + number,
        "soldes": {"soldeActuel": Decimal("10.50"), "devise": "EUR"},
    }
    if iban is not None:
        entry["iban"] = iban
    return entry


def listing(*items):
    return ok({"syntheseParGroupeProduit": [{"prestations": list(items)}]})


def support(code, value, quantity="2", price="50"):
    return {
        "codePlacement": code,
        "libelleSupport": "Support " + code,
        "montantDetenu": value,
        "nombrePart": None if quantity is None else Decimal(quantity),
        "coursDuPlacement": price,
    }


def contract(total, *supports):
    return ok({
        "mntNonFormatter": Decimal(total),
        "montantTotalVersementTTC": Decimal("900"),
        "montantTotalRachatTTC": Decimal("0"),
        "actifs": [{"supportList": list(supports)}],
    })


def performance(*lines):
    return ok({
        "montantPlusMoinsValue": Decimal("100"),
        "listePerformancePlacements": [
            {"codePlacement": c, "prixDeRevient": Decimal(p), "montantPlusMoinsValue": Decimal(g)}
            for c, p, g in lines
        ],
    })


class Accounts(unittest.TestCase):
    def test_kinds_roles_unsupported_and_closed_accounts(self):
        got = ap.parse_accounts(listing(
            item("000 1", iban="FR76 3000 3012 3400 0501 2345 699"),
            item("2", "LIVRETA"),
            item("3", "LDD", role="REPRESENTATION"),
            item("4", "LEP"),
            item("5", "ASSURANCE_VIE_X", life=True),
            item("6", "COMPTE_TITRE_GENERAL"),
            item("7", "NEW_THING"),
            item("8", closed=True),
        ))
        self.assertEqual([a.number for a in got], ["0001", "2", "3", "4", "5", "6", "7"])
        self.assertEqual(
            [a.kind for a in got],
            ["CHECKING", "LIVRET_A", "LDDS", None, "ASSURANCE_VIE", None, None],
        )
        self.assertEqual(
            [a.represented for a in got],
            [False, False, True, False, False, False, False],
        )
        self.assertEqual(got[0].iban, "FR7630003012340005012345699")
        self.assertIsNone(got[1].iban)

    def test_refusals(self):
        null_number = dict(item("1"), numeroCompteFormate=None)
        str_ferme = dict(item("1"), ferme="false")
        str_life = dict(item("1"), assuranceVie="false")
        malformed_group = ok({
            "syntheseParGroupeProduit": [
                {"prestations": [item("1")]},
                {"prestations": {}},
            ]
        })
        for document in (
            {"commun": {"statut": "NOK"}},
            listing(),
            listing({"ferme": False}),
            listing(null_number),
            listing(str_ferme),
            listing(str_life),
            malformed_group,
            None,
        ):
            with self.assertRaises(ap.FormatChanged):
                ap.parse_accounts(document)


class Life(unittest.TestCase):
    def test_unit_cost_total_cost_and_disagreement(self):
        got = ap.parse_life_contract(
            contract(
                "1000",
                support("A", "400,00"),
                support("B", "400,00"),
                support("C", "200,00"),
            ),
            performance(("A", "150", "100"), ("B", "300", "100"), ("C", "7", "100")),
        )
        self.assertEqual([p.cost for p in got.positions], [Decimal("300"), Decimal("300"), None])
        self.assertEqual([p.gain for p in got.positions], [Decimal("100"), Decimal("100"), None])
        self.assertEqual([p.euro_fund for p in got.positions], [False, False, False])

    def test_french_numbers(self):
        self.assertEqual(ap.number("1\u202f234,56"), Decimal("1234.56"))
        for bad in ("", "abc", None, True, "NaN"):
            with self.assertRaises(ap.FormatChanged):
                ap.number(bad)

    def test_euro_fund_without_units_is_held_in_one_euro_units(self):
        parsed = ap.parse_life_contract(
            contract(
                "1100",
                support("EURO", "1000", quantity="0", price=None),
                support("UC", "100"),
            ),
            performance(),
        )
        euro, unit = parsed.positions
        self.assertTrue(euro.euro_fund)
        self.assertEqual((euro.quantity, euro.price, euro.value), (Decimal("1000"), Decimal(1), Decimal("1000")))
        self.assertFalse(unit.euro_fund)
        self.assertEqual((unit.quantity, unit.price, unit.value), (Decimal("2"), Decimal("50"), Decimal("100")))

    def test_zero_balance_empty_contract_is_allowed(self):
        parsed = ap.parse_life_contract(contract("0"), performance())
        self.assertEqual(parsed.positions, [])
        self.assertEqual(parsed.value, Decimal("0"))

    def test_refusals(self):
        for bad_contract in (
            contract("999", support("A", "400,00")),
            contract("100"),
            contract("100", support("A", "100", quantity="0", price="50")),
            contract("100", support("A", "100", quantity="2", price=None)),
            contract("100", support("A", "100", quantity="2", price="0")),
            contract("100", support("A", "-100", quantity="2", price="50")),
            contract("200", support("A", "100"), support("A", "100")),
        ):
            with self.assertRaises(ap.FormatChanged):
                ap.parse_life_contract(bad_contract, performance())


if __name__ == "__main__":
    unittest.main()
