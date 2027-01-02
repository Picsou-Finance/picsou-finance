"""The PEA: XTB keeps it apart from the trading account that owns it, on its newer API (ipax.py).

A PEA is found through a trading account, then read with a token of its own. Amounts are
in hundredths of the account's currency. Each position is valued by XTB in that same
currency, so prices here are derived from those values and need no exchange rate.
"""

import logging
from decimal import Decimal
from typing import Any

from fastapi import HTTPException

import ipax
from ipax import decode, format_changed, signed

log = logging.getLogger("xtb-auth")

# xStation's RetireAccountType. The other wrappers (IKE, IKZE, ISA) are not read: nobody has checked them.
TYPE_PEA = 4
# Prices move between the two reads: how far the positions may be from the balance's market value.
DRIFT_RATIO = Decimal("0.02")
DRIFT_FLOOR = Decimal(5)


def one(fields: dict[int, list[Any]], number: int, kind: type, default: Any = None) -> Any:
    """A single field of the expected type. Protobuf leaves zeros out, hence `default`."""
    value = fields.get(number, [default])[-1]
    if not isinstance(value, kind):
        raise format_changed()
    return value


def child(fields: dict[int, list[Any]], number: int) -> dict[int, list[Any]]:
    return decode(one(fields, number, bytes))


def amount(fields: dict[int, list[Any]], number: int) -> Decimal:
    return Decimal(signed(one(fields, number, int, 0))) / 100


def text(fields: dict[int, list[Any]], number: int) -> str:
    return one(fields, number, bytes, b"").decode().strip()


def references(listed: dict[int, list[Any]]) -> list[tuple[int, str]]:
    """The (number, server) of each PEA of the list. An entry without one is an offer to open it."""
    found = []
    for raw in listed.get(1, []):
        entry = decode(raw)
        kind = one(entry, 1, int, 0)
        if 3 not in entry:
            continue
        if kind != TYPE_PEA:
            log.info("XTB tax-wrapped account not read type=%d", kind)
            continue
        details = child(entry, 3)
        number, server = one(details, 1, int, 0), text(details, 2)
        if number <= 0 or not server:
            raise format_changed()
        found.append((number, server))
    return found


def parse_positions(answer: dict[int, list[Any]], currency: str) -> list[dict[str, Any]]:
    if 1 not in answer:
        raise HTTPException(503, "UPSTREAM_UNAVAILABLE")
    positions = []
    for raw in child(answer, 1).get(2, []):
        group = decode(raw)
        # A PEA holds shares and funds outright; a CFD, an option or a coin here is a reading error.
        if 2 not in group:
            raise format_changed()
        cash_group = child(group, 2)
        instrument, totals = child(child(cash_group, 1), 1), child(cash_group, 3)
        volume = child(totals, 1)
        scale = one(volume, 2, int, 0)
        if not 0 <= scale <= 18:
            raise format_changed()
        quantity = Decimal(signed(one(volume, 1, int, 0))).scaleb(-scale)
        symbol = text(instrument, 1)
        if quantity <= 0 or not symbol:
            raise format_changed()
        market_value, cost = amount(totals, 2), amount(totals, 8)
        positions.append({
            "symbol": symbol[:100],
            "name": (text(instrument, 3) or text(instrument, 2) or symbol)[:200],
            "currency": currency,
            "quantity": quantity,
            "averageOpenPrice": cost / quantity,
            "price": market_value / quantity,
            "marketValue": market_value,
        })
    return positions


async def read_account(client: ipax.Client, ticket: str, reference: tuple[int, str]) -> dict[str, Any]:
    token = await client.access_token(ticket, reference)
    balance = await client.balance(token)
    total, market_value = amount(balance, 1), amount(balance, 3)
    currency = text(balance, 6)
    if len(currency) != 3 or not currency.isalpha():
        raise format_changed()
    # XTB may never answer for an account without positions, and there is nothing to ask then.
    positions = parse_positions(await client.positions(token), currency) if market_value else []
    drift = abs(sum((p["marketValue"] for p in positions), Decimal(0)) - market_value)
    if drift > max(DRIFT_FLOOR, abs(market_value) * DRIFT_RATIO):
        raise HTTPException(502, "PORTFOLIO_INCOMPLETE")
    log.info("XTB PEA read positions=%d", len(positions))
    return {
        "externalId": f"xtb_{reference[0]}",
        "kind": "PEA",
        "currency": currency,
        "totalValue": total,
        "cash": total - market_value,
        "positions": positions,
        "leveragedPositions": 0,
        "snapshotComplete": True,
    }


async def read_accounts(client: ipax.Client, ticket: str, owners: list[tuple[int, str]]) -> list[dict[str, Any]]:
    """Every PEA of the member's trading accounts, or an error: a partial answer would look like a closed account."""
    try:
        found: list[tuple[int, str]] = []
        for owner in owners:
            for reference in references(await client.accounts(await client.access_token(ticket, owner))):
                if reference not in found:
                    found.append(reference)
        return [await read_account(client, ticket, reference) for reference in found]
    except ipax.MALFORMED as exc:
        raise format_changed() from exc
