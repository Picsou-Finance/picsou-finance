"""The PEA over gRPC-Web, against a local fake. Every account, name and amount is synthetic."""

import struct
import unittest
from decimal import Decimal

import httpx
from fastapi import HTTPException

import ipax
import pea

TICKET = "TGT-1-synthetic"
OWNER = (1001, "XS-real1")


def message(*fields):
    """Encodes (number, value) pairs: int, float, str, or bytes for a nested message."""
    out = b""
    for number, value in fields:
        if isinstance(value, float):
            out += ipax._encode_varint(number << 3 | 1) + struct.pack("<d", value)
        elif isinstance(value, int):
            out += ipax._encode_varint(number << 3) + ipax._encode_varint(value % (1 << 64))
        else:
            out += ipax._bytes_field(number, value.encode() if isinstance(value, str) else value)
    return out


def frame(payload, flag=0):
    return struct.pack(">BI", flag, len(payload)) + payload


def position(symbol="AAA.FR", value=2502, cost=2100, volume=(20, 1), name="Example fund", key=2):
    instrument = message((1, message((1, symbol), (2, symbol), (3, name))))
    totals = message((1, message((1, volume[0]), (2, volume[1]))), (2, value), (8, cost))
    return message((1, message((1, message((1, 7))))), (key, message((1, instrument), (3, totals))))


def pea_rows(total=12502, market=2502, positions=None, currency="EUR", kind=4):
    rows = [position()] if positions is None else positions
    return {
        "kind": kind,
        "balance": message((1, total), (3, market), (4, total - market), (6, currency)),
        "positions": message((1, message((1, 1), *((2, row) for row in rows)))),
    }


class FakeIpax(httpx.AsyncBaseTransport):
    """Answers by account: a token names the account it was made for."""

    def __init__(self, peas, override=None):
        self.peas, self.override, self.calls = peas, override or {}, []

    async def handle_async_request(self, request):
        method = request.url.path.lstrip("/")
        body = (await request.aread())[5:]
        token = request.headers.get("authorization", "").removeprefix("Bearer ")
        self.calls.append((method, token))
        if method in self.override:
            answer = self.override[method]
            return answer if isinstance(answer, httpx.Response) else httpx.Response(200, content=answer)
        if method == ipax.CREATE_TOKEN:
            number = ipax.decode(ipax.decode(body)[2][0])[1][0]
            payload = message((1, message((1, f"token-{number}"))))
        elif method == ipax.LIST_ACCOUNTS:
            payload = message(*(
                (1, message((1, rows["kind"]), (2, 1), (3, message((1, number), (2, "XS-real1")))))
                for number, rows in self.peas.items()
            ), (1, message((1, 3), (2, 2))))
        else:
            rows = self.peas[int(token.removeprefix("token-"))]
            payload = rows["balance" if method == ipax.BALANCE else "positions"]
        return httpx.Response(200, content=frame(payload) + frame(b"grpc-status: 0\r\n", 0x80))


class PeaTest(unittest.IsolatedAsyncioTestCase):
    async def read(self, peas, override=None, owners=(OWNER,)):
        self.fake = FakeIpax(peas, override)
        async with ipax.Client(self.fake) as client:
            return await pea.read_accounts(client, TICKET, list(owners))

    async def assert_error(self, expected, peas, override=None):
        with self.assertRaises(HTTPException) as caught:
            await self.read(peas, override)
        self.assertEqual((caught.exception.status_code, caught.exception.detail), expected)

    async def test_a_pea_is_read_with_its_own_token_in_its_own_currency(self):
        account, = await self.read({2001: pea_rows()})
        row, = account.pop("positions")
        self.assertEqual(account, {
            "externalId": "xtb_2001", "kind": "PEA", "currency": "EUR", "totalValue": Decimal("125.02"),
            "cash": Decimal(100), "leveragedPositions": 0, "snapshotComplete": True,
        })
        self.assertEqual(row, {
            "symbol": "AAA.FR", "name": "Example fund", "currency": "EUR", "quantity": Decimal(2),
            "averageOpenPrice": Decimal("10.5"), "price": Decimal("12.51"), "marketValue": Decimal("25.02"),
        })
        self.assertEqual(self.fake.calls, [
            (ipax.CREATE_TOKEN, ""), (ipax.LIST_ACCOUNTS, "token-1001"),
            (ipax.CREATE_TOKEN, ""), (ipax.BALANCE, "token-2001"), (ipax.POSITIONS, "token-2001"),
        ])

    async def test_a_pea_seen_from_two_trading_accounts_is_read_once(self):
        self.assertEqual(len(await self.read({2001: pea_rows()}, owners=(OWNER, (1002, "XS-real1")))), 1)

    async def test_no_pea_or_another_wrapper_is_no_account(self):
        self.assertEqual(await self.read({}), [])
        self.assertEqual(await self.read({2001: pea_rows(kind=1)}), [])

    async def test_a_pea_without_shares_is_all_cash_and_its_positions_are_not_asked_for(self):
        account, = await self.read({2001: pea_rows(total=500, market=0, positions=[])})
        self.assertEqual((account["cash"], account["positions"]), (Decimal(5), []))
        self.assertNotIn(ipax.POSITIONS, [method for method, _ in self.fake.calls])

    async def test_positions_that_do_not_add_up_are_refused(self):
        await self.assert_error((502, "PORTFOLIO_INCOMPLETE"), {2001: pea_rows(total=90000, market=80000)})

    async def test_what_picsou_does_not_understand_is_refused(self):
        for label, rows in (
            ("a CFD in a PEA", pea_rows(positions=[position(key=3)])),
            ("no quantity", pea_rows(positions=[position(volume=(0, 0))])),
            ("no symbol", pea_rows(positions=[position(symbol="")])),
            ("no currency", pea_rows(currency="")),
        ):
            with self.subTest(label):
                await self.assert_error((502, "UPSTREAM_FORMAT_CHANGED"), {2001: rows})

    async def test_errors_ask_for_a_login_only_when_xtb_refuses_the_session(self):
        for label, override, expected in (
            ("refused ticket", {ipax.CREATE_TOKEN: frame(message((2, message((1, 1)))))}, (401, "SESSION_EXPIRED")),
            ("too many tokens", {ipax.CREATE_TOKEN: frame(message((2, message((1, 3)))))}, (503, "UPSTREAM_UNAVAILABLE")),
            ("unauthenticated", {ipax.LIST_ACCOUNTS: frame(b"grpc-status: 16\r\n", 0x80)}, (401, "SESSION_EXPIRED")),
            ("unavailable", {ipax.LIST_ACCOUNTS: frame(b"grpc-status: 14\r\n", 0x80)}, (503, "UPSTREAM_UNAVAILABLE")),
            ("bot filter", {ipax.LIST_ACCOUNTS: httpx.Response(403)}, (503, "UPSTREAM_UNAVAILABLE")),
            ("empty stream", {ipax.BALANCE: b""}, (502, "UPSTREAM_FORMAT_CHANGED")),
            ("a web page", {ipax.BALANCE: b"<html>hello</html>"}, (502, "UPSTREAM_FORMAT_CHANGED")),
        ):
            with self.subTest(label):
                await self.assert_error(expected, {2001: pea_rows()}, override)

    async def test_only_the_listed_reads_can_be_called(self):
        self.assertEqual([method.rsplit("/", 1)[1] for method in ipax.METHODS],
                         ["CreateAccessToken", "GetRetirementAccounts", "GetAccountBalance", "SubscribePositionGroups"])
        async with ipax.Client(FakeIpax({})) as client:
            with self.assertRaises(ValueError):
                await client._call(ipax.PACKAGE + "order.v1.OrderService/Anything")


class WireTest(unittest.TestCase):
    def test_negative_numbers_and_doubles_survive(self):
        fields = ipax.decode(message((1, -250), (2, 1.5), (3, "é")))
        self.assertEqual((ipax.signed(fields[1][0]), fields[2][0], fields[3][0].decode()), (-250, 1.5, "é"))

    def test_truncated_input_is_an_error(self):
        for raw in (b"\x0a\x05ab", b"\x08\x80", b"\x09\x00", b"\x08" + b"\xff" * 11):
            with self.subTest(raw=raw), self.assertRaises(ipax.MALFORMED):
                ipax.decode(raw)


if __name__ == "__main__":
    unittest.main()
