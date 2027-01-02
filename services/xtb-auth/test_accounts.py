"""The reads over XTB's data socket, against a local fake. Every account, name and amount is synthetic.

Field names come from xStation's own web client; no value here was ever received from XTB.
"""

import json
import os
import unittest
from contextlib import asynccontextmanager
from decimal import Decimal
from unittest.mock import patch

from fastapi.testclient import TestClient
from picsou_sidecar import KEY_HEADER

import ipax
import main
import portfolio
import protocol
import session
from test_pea import FakeIpax, pea_rows

TRADES, SYMBOLS, PROFITS, BALANCE = 1, 3, 1038, 1043


def account(no=1001, currency="EUR", kind="CFD", server="XS-real1", **extra):
    return {"wtAccountId": {"accountNo": str(no), "endpointID": "meta1"}, "endpointType": {"name": kind},
            "currency": currency, "serverCode": server, **extra}


def trade(position=1, symbol="AAA.FR", quote=7, asset=9, volume="2", price="10.5", record=0, side=0):
    return {"positionId": position, "symbol": symbol, "idQuote": quote, "assetClass": asset, "recordType": record,
            "side": side, "volume": Decimal(volume), "openPrice": Decimal(price)}


def profit(position=1, value="25.02", price="12.51"):
    return {"idPosition": position, "marketValue": Decimal(value), "profitCalcPrice": Decimal(price)}


def symbol(name="AAA.FR", quote=7, asset=9, currency="EUR", description="Example fund"):
    return {"name": name, "quoteId": quote, "idAssetClass": asset, "currencyProfit": currency, "description": description}


class FakeSocket:
    """Answers like XTB: an unrelated push first, then the row lists by account and element id."""

    def __init__(self, accounts, rows):
        self.accounts, self.rows = accounts, rows
        self.sent, self.queue = [], []

    async def send(self, raw):
        message = json.loads(raw)
        payload = message["command"][0]["CoreAPI"]
        self.sent.append(payload)
        if "registerClientInfo" in payload:
            answer = {"clientInfoResponse": {}}
        elif "logonWithServiceTicket" in payload:
            answer = {"xloginresult": {"accountList": self.accounts}} if self.accounts is not None else {"exception": {"message": "no"}}
        else:
            eid = payload["getAndSubscribeElement"]["eid"]
            answers = self.rows[payload["accountId"]].get(eid, [])
            # A list of lists is a sequence of answers to the same read, the last one repeating.
            if answers and isinstance(answers[0], list):
                answers = answers.pop(0) if len(answers) > 1 else answers[0]
            key = protocol.VALUE_KEYS[eid]
            answer = {"element": {"elements": [{"value": {key: row}} for row in answers]}}
        self.queue += [{"status": 1, "events": []}, {"reqId": message["reqId"], "response": [answer]}]

    async def recv(self):
        return json.dumps(self.queue.pop(0), default=float)


class AccountsTest(unittest.TestCase):
    def setUp(self):
        self.socket = None
        self.peas = {}
        for target in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": "test-key"}),
            patch.object(portfolio, "FIGURES_POLL_SECONDS", 0.001),
            patch.object(portfolio, "FIGURES_TIMEOUT_SECONDS", 0.05),
        ):
            target.start()
            self.addCleanup(target.stop)

    def read(self, accounts, rows):
        self.socket = FakeSocket(accounts, rows)

        @asynccontextmanager
        async def connect():
            yield protocol.Reader(self.socket)

        async def service_ticket(_ticket):
            return "ST-1-synthetic"

        with (
            patch.object(main, "connect", connect),
            patch.object(main, "open_ipax", lambda: ipax.Client(FakeIpax(self.peas))),
            patch.object(session, "service_ticket", service_ticket),
            TestClient(main.app) as client,
        ):
            return client.post("/accounts", json={"sessionState": session.serialize("TGT-1-synthetic")},
                               headers={KEY_HEADER: "test-key"})

    def assert_error(self, response, status, detail):
        self.assertEqual((response.status_code, response.json()), (status, {"detail": detail}))

    def test_cash_is_what_remains_of_the_account_value_once_the_shares_are_out(self):
        response = self.read([account()], {"meta1_1001": {
            TRADES: [trade()], PROFITS: [profit()], SYMBOLS: [symbol()], BALANCE: [{"totalEquity": Decimal("125.02")}],
        }})
        self.assertEqual(response.status_code, 200, response.text)
        body, = response.json()
        position, = body.pop("positions")
        self.assertEqual(Decimal(body.pop("cash")), Decimal("100"))
        self.assertEqual(Decimal(body.pop("totalValue")), Decimal("125.02"))
        self.assertEqual(body, {"externalId": "xtb_1001", "kind": "TRADING", "currency": "EUR", "leveragedPositions": 0, "snapshotComplete": True})
        self.assertEqual((position["symbol"], position["name"], position["currency"]), ("AAA.FR", "Example fund", "EUR"))
        self.assertEqual([Decimal(position[k]) for k in ("quantity", "averageOpenPrice", "price", "marketValue")],
                         [Decimal(v) for v in ("2", "10.5", "12.51", "25.02")])

    def test_purchases_of_one_share_are_one_holding_at_their_average_price(self):
        response = self.read([account()], {"meta1_1001": {
            TRADES: [trade(1, volume="1", price="10"), trade(2, volume="3", price="20")],
            PROFITS: [profit(1, "30", "30"), profit(2, "90", "30")], SYMBOLS: [symbol()], BALANCE: [{"totalEquity": 120}],
        }})
        position, = response.json()[0]["positions"]
        self.assertEqual([Decimal(position[k]) for k in ("quantity", "averageOpenPrice", "marketValue")], [4, Decimal("17.5"), 120])
        self.assertEqual(self.socket.sent[-1]["getAndSubscribeElement"], {"eid": SYMBOLS, "keys": ["9_AAA.FR_7"]})

    def test_pending_orders_are_not_holdings_and_cfds_are_only_counted(self):
        response = self.read([account()], {"meta1_1001": {
            TRADES: [trade(1, record=1), trade(2, symbol="EURUSD", asset=1, side=1)], BALANCE: [{"totalEquity": 50}],
        }})
        body, = response.json()
        self.assertEqual((body["positions"], body["leveragedPositions"], Decimal(body["cash"])), ([], 1, 50))

    def test_every_real_trading_account_is_read_with_its_own_currency(self):
        response = self.read(
            [account(), account(1002, "USD"), account(1003, server="XS-demo"), account(1004, kind="BackOffice"), account(1005, isArchived=True)],
            {"meta1_1001": {BALANCE: [{"totalEquity": 1}]}, "meta1_1002": {BALANCE: [{"totalEquity": 2}]}},
        )
        self.assertEqual([(a["externalId"], a["currency"]) for a in response.json()], [("xtb_1001", "EUR"), ("xtb_1002", "USD")])

    def test_a_pea_comes_after_the_trading_account_that_owns_it(self):
        self.peas = {2001: pea_rows()}
        response = self.read([account()], {"meta1_1001": {BALANCE: [{"totalEquity": 0}]}})
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual([(a["externalId"], a["kind"]) for a in response.json()], [("xtb_1001", "TRADING"), ("xtb_2001", "PEA")])

    def test_figures_that_come_late_are_waited_for(self):
        response = self.read([account()], {"meta1_1001": {
            TRADES: [trade()], PROFITS: [[], [{"idPosition": 1}], [profit()]], SYMBOLS: [symbol()],
            BALANCE: [[], [{"totalEquity": 30}]],
        }})
        self.assertEqual(response.status_code, 200, response.text)

    def test_a_missing_figure_fails_the_whole_read_rather_than_count_zero(self):
        complete = {TRADES: [trade()], PROFITS: [profit()], SYMBOLS: [symbol()], BALANCE: [{"totalEquity": 30}]}
        for missing in (PROFITS, SYMBOLS, BALANCE):
            with self.subTest(missing=missing):
                rows = {eid: value for eid, value in complete.items() if eid != missing}
                self.assert_error(self.read([account()], {"meta1_1001": rows}), 502, "PORTFOLIO_INCOMPLETE")

    def test_shares_xtb_values_but_does_not_list_are_not_imported_as_cash(self):
        for key in ("stockValue", "cashStockValue"):
            with self.subTest(key):
                rows = {BALANCE: [{"totalEquity": 30, "stockValue": 0, "cashStockValue": 0, key: 20}]}
                self.assert_error(self.read([account()], {"meta1_1001": rows}), 502, "PORTFOLIO_INCOMPLETE")

    def test_what_picsou_does_not_understand_is_refused(self):
        def rows(**changes):
            return {TRADES: [{**trade(), **changes}], PROFITS: [profit()], SYMBOLS: [symbol()], BALANCE: [{"totalEquity": 30}]}
        for label, accounts, data in (
            ("no account", [], {}),
            ("a sold share", [account()], rows(side=1)),
            ("an unknown record", [account()], rows(recordType=2)),
            ("no quantity", [account()], rows(volume=0)),
            ("no price", [account()], rows(openPrice=None)),
            ("no total", [account()], {BALANCE: [{"equity": 3}]}),
        ):
            with self.subTest(label):
                self.assert_error(self.read(accounts, {"meta1_1001": data}), 502, "UPSTREAM_FORMAT_CHANGED")

    def test_a_socket_that_refuses_the_ticket_does_not_ask_for_a_new_login(self):
        self.assert_error(self.read(None, {}), 503, "UPSTREAM_UNAVAILABLE")

    def test_only_reads_are_ever_sent(self):
        self.read([account()], {"meta1_1001": {
            TRADES: [trade()], PROFITS: [profit()], SYMBOLS: [symbol()], BALANCE: [{"totalEquity": 30}],
        }})
        commands = {key for payload in self.socket.sent for key in payload if key not in ("endpoint", "accountId")}
        self.assertEqual(commands, {"registerClientInfo", "logonWithServiceTicket", "getAndSubscribeElement"})

    def test_the_log_names_the_fields_and_never_a_value(self):
        with self.assertLogs("xtb-auth", "INFO") as logs:
            self.read([account()], {"meta1_1001": {
                TRADES: [trade()], PROFITS: [profit()], SYMBOLS: [symbol()], BALANCE: [{"totalEquity": Decimal("125.02")}],
            }})
        text = "\n".join(logs.output)
        self.assertIn("totalEquity:Decimal", text)
        for secret in ("125.02", "25.02", "AAA.FR", "1001", "TGT-", "ST-"):
            self.assertNotIn(secret, text)


if __name__ == "__main__":
    unittest.main()
