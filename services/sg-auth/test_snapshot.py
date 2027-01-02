"""Synthetic snapshot and Sogecap fallback tests: no value here comes from a real account."""

import asyncio
import unittest
from decimal import Decimal
from unittest.mock import AsyncMock, patch

import client
import snapshot
from test_accounts_parser import contract, item, listing, performance, support
from test_legacy_pages import EURO, UNIT, supports


class FakeSession:
    def __init__(self, accounts_doc, *, life_result=None, life_error=None, older_result=None, older_error=None):
        self._accounts_doc = accounts_doc
        self._life_result = life_result
        self._life_error = life_error
        self._older_result = older_result
        self._older_error = older_error

    async def accounts(self):
        return self._accounts_doc

    async def life_contract(self, _technical_id):
        if self._life_error is not None:
            raise self._life_error
        return self._life_result

    async def older_supports(self, _prestation_id):
        if self._older_error is not None:
            raise self._older_error
        return self._older_result


class SnapshotLifeTest(unittest.TestCase):
    def _accounts_doc(self, life_balance="200.00"):
        checking = item("000 1", "COMPTE_COURANT")
        life = item("000 2", "ASSURANCE_VIE_X", life=True)
        life["soldes"]["soldeActuel"] = Decimal(life_balance)
        return listing(checking, life)

    def test_json_life_contract_returns_euro_fund_and_uc_positions(self):
        session = FakeSession(
            self._accounts_doc("1100.00"),
            life_result=(
                contract(
                    "1100.00",
                    support("EURO", "1000.00", quantity="0", price=None),
                    support("UC", "100.00", quantity="2", price="50"),
                ),
                performance(("UC", "40", "20")),
            ),
        )
        got = asyncio.run(snapshot.read(session))
        self.assertEqual([a["kind"] for a in got["accounts"]], ["CHECKING", "ASSURANCE_VIE"])
        life = got["accounts"][1]
        self.assertTrue(life["snapshotComplete"])
        self.assertEqual(life["gain"], "100")
        self.assertEqual(len(life["positions"]), 2)
        self.assertTrue(life["positions"][0]["euroFund"])
        self.assertEqual(life["positions"][0]["unitPrice"], "1")
        self.assertFalse(life["positions"][1]["euroFund"])

    def test_contract_not_online_falls_back_to_older_supports_table(self):
        session = FakeSession(
            self._accounts_doc("200.00"),
            life_error=client.ContractNotOnline("unavailable"),
            older_result=supports(EURO, UNIT),
        )
        got = asyncio.run(snapshot.read(session))
        life = got["accounts"][1]
        self.assertTrue(life["snapshotComplete"])
        self.assertIsNone(life["gain"])
        self.assertEqual(len(life["positions"]), 2)
        self.assertTrue(life["positions"][0]["euroFund"])

    def test_unavailable_supports_degrades_to_balance_only_without_blocking_other_accounts(self):
        session = FakeSession(
            self._accounts_doc("200.00"),
            life_error=client.ContractNotOnline("unavailable"),
            older_result=None,
        )
        got = asyncio.run(snapshot.read(session))
        self.assertEqual(len(got["accounts"]), 2)
        self.assertTrue(got["accounts"][0]["snapshotComplete"])
        life = got["accounts"][1]
        self.assertFalse(life["snapshotComplete"])
        self.assertIsNone(life["positions"])
        self.assertIsNone(life["gain"])
        self.assertEqual(life["balance"], "200.00")

    def test_session_expired_during_life_fetch_is_not_swallowed(self):
        session = FakeSession(
            self._accounts_doc("200.00"),
            life_error=client.SessionExpired("HTTP 401"),
        )
        with self.assertRaises(client.SessionExpired):
            asyncio.run(snapshot.read(session))

    def test_hanging_tab_close_is_bounded_and_does_not_abort_older_supports(self):
        class HangingTab:
            async def goto(self, _url, **_kwargs):
                return None

            async def wait_for_load_state(self, _state, **_kwargs):
                return None

            async def evaluate(self, _script):
                return supports(EURO, UNIT)

            async def close(self):
                await asyncio.sleep(60)

        class FakeContext:
            def __init__(self):
                self.new_page = AsyncMock(return_value=HangingTab())

        class FakePage:
            def __init__(self):
                self.context = FakeContext()

        sg_session = client.SgSession(FakePage())
        with patch.object(client, "TAB_CLOSE_TIMEOUT", 0.05):
            got = asyncio.run(sg_session.older_supports("p-1"))
        self.assertEqual(got, supports(EURO, UNIT))


if __name__ == "__main__":
    unittest.main()
