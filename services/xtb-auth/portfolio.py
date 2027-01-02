"""From xStation's rows to accounts: cash and share holdings, each account in its own currency.

XTB reports the value of a whole account (`totalEquity`) and the market value of each
position. Cash is what remains once the shares are taken out, so the account always adds
up to the figure xStation shows. Leveraged positions (CFDs) are not holdings: their
notional is not money the member has. Their running profit or loss is already in
`totalEquity`, hence in that remainder.
"""

import asyncio
import logging
from decimal import Decimal, InvalidOperation
from typing import Any

from fastapi import HTTPException

from protocol import Element, Reader, format_changed

log = logging.getLogger("xtb-auth")

# xStation's own ids. An open position; a pending order shares the same list and is not one.
RECORD_OPEN = 0
RECORD_PENDING = 1
SIDE_BUY = 0
# Shares and ETFs held outright (STC) or through XTB's older share class (STK).
SHARE_CLASSES = (9, 6)
# The endpoint type of a trading account; the others are XTB's back-office records.
TRADING_ENDPOINT = "CFD"

# The first answer can come before XTB has computed the figures: ask again for a while.
FIGURES_TIMEOUT_SECONDS = 15.0
FIGURES_POLL_SECONDS = 0.5


def number(row: dict[str, Any], key: str) -> Decimal:
    value = row.get(key)
    if value is None or isinstance(value, bool):
        raise format_changed()
    try:
        parsed = Decimal(str(value))
    except InvalidOperation as exc:
        raise format_changed() from exc
    if not parsed.is_finite():
        raise format_changed()
    return parsed


def whole(row: dict[str, Any], key: str) -> int:
    """An id or a code. XTB sends some as numbers and some as strings of digits."""
    value = row.get(key)
    if isinstance(value, str) and value.isascii() and value.isdigit():
        return int(value)
    if not isinstance(value, int) or isinstance(value, bool):
        raise format_changed()
    return value


def text(row: dict[str, Any], key: str) -> str:
    value = row.get(key)
    if not isinstance(value, str) or not value.strip():
        raise format_changed()
    return value.strip()


def currency(value: Any) -> str:
    if not isinstance(value, str) or len(value) != 3 or not value.isascii() or not value.isalpha():
        raise format_changed()
    # Not upper-cased: "GBp" (pence) is not "GBP", and the backend knows the difference.
    return value


def shape(rows: list[dict[str, Any]]) -> str:
    """Field names and types of the first row, never a value: what a format report needs."""
    if not rows:
        return "none"
    return ",".join(f"{key}:{type(value).__name__}" for key, value in sorted(rows[0].items()))


def trading_accounts(account_list: list[Any]) -> list[dict[str, Any]]:
    """The live, real trading accounts of the sign-in answer."""
    accounts = []
    for entry in account_list:
        if not isinstance(entry, dict):
            raise format_changed()
        identity, kind = entry.get("wtAccountId"), entry.get("endpointType")
        if not isinstance(identity, dict) or not isinstance(kind, dict):
            raise format_changed()
        server = entry.get("serverCode")
        # xStation's own rule for a demo account: a server that is not called "real".
        demo = isinstance(server, str) and ("real" not in server.lower() or "demo" in server.lower())
        if kind.get("name") != TRADING_ENDPOINT or entry.get("isArchived") is True or demo:
            continue
        accounts.append({
            "accountNo": whole(identity, "accountNo"),
            "endpoint": text(identity, "endpointID"),
            "server": text(entry, "serverCode"),
            "currency": currency(entry.get("currency")),
        })
    return accounts


def symbol_key(trade: dict[str, Any]) -> str:
    return f"{trade.get('assetClass')}_{trade.get('symbol')}_{trade.get('idQuote')}"


def open_shares(trades: list[dict[str, Any]]) -> tuple[list[dict[str, Any]], int]:
    """The open share positions, and how many leveraged ones were left out."""
    shares, leveraged = [], 0
    for trade in trades:
        record = whole(trade, "recordType")
        if record == RECORD_PENDING:
            continue
        if record != RECORD_OPEN:
            raise format_changed()
        if whole(trade, "assetClass") not in SHARE_CLASSES:
            leveraged += 1
            continue
        # Shares held outright cannot be sold short: anything else is a reading error.
        if whole(trade, "side") != SIDE_BUY:
            raise format_changed()
        shares.append(trade)
    return shares, leveraged


async def _until_ready(read) -> Any:
    deadline = asyncio.get_running_loop().time() + FIGURES_TIMEOUT_SECONDS
    while (figures := await read()) is None:
        if asyncio.get_running_loop().time() >= deadline:
            raise HTTPException(502, "PORTFOLIO_INCOMPLETE")
        await asyncio.sleep(FIGURES_POLL_SECONDS)
    return figures


async def read_account(reader: Reader, account: dict[str, Any]) -> dict[str, Any]:
    endpoint, account_no = account["endpoint"], account["accountNo"]
    trades = await reader.read(endpoint, account_no, Element.TRADE_RECORD)
    shares, leveraged = open_shares(trades)

    async def profits() -> dict[Any, dict[str, Any]] | None:
        rows = await reader.read(endpoint, account_no, Element.TRADE_PROFIT)
        by_position = {whole(row, "idPosition"): row for row in rows}
        wanted = [by_position.get(whole(trade, "positionId")) for trade in shares]
        return by_position if all(row and row.get("marketValue") is not None for row in wanted) else None

    async def balance() -> list[dict[str, Any]] | None:
        return await reader.read(endpoint, account_no, Element.TOTAL_BALANCE) or None

    valued = await _until_ready(profits) if shares else {}
    totals = await _until_ready(balance)

    keys = sorted({symbol_key(trade) for trade in shares})
    symbols = {}
    for row in await reader.read(endpoint, account_no, Element.SYMBOL, keys) if keys else []:
        symbols[f"{row.get('idAssetClass')}_{row.get('name')}_{row.get('quoteId')}"] = row

    log.info(
        "XTB account read trades=%d shares=%d leveraged=%d trade=[%s] profit=[%s] balance=[%s] symbol=[%s]",
        len(trades), len(shares), leveraged, shape(trades), shape(list(valued.values())), shape(totals),
        shape(list(symbols.values())),
    )

    # XTB values shares it did not list: without this, they would be imported as cash.
    if not shares and any(number(totals[0], key) != 0 for key in ("stockValue", "cashStockValue") if key in totals[0]):
        raise HTTPException(502, "PORTFOLIO_INCOMPLETE")

    # Several purchases of one share are one holding.
    holdings: dict[str, dict[str, Any]] = {}
    for trade in shares:
        key, profit = symbol_key(trade), valued[whole(trade, "positionId")]
        symbol = symbols.get(key)
        if symbol is None:
            raise HTTPException(502, "PORTFOLIO_INCOMPLETE")
        quantity = number(trade, "volume")
        if quantity <= 0:
            raise format_changed()
        holding = holdings.setdefault(key, {
            "symbol": text(trade, "symbol"),
            "name": (symbol.get("description") or symbol.get("displayName") or trade["symbol"])[:200],
            "currency": currency(symbol.get("currencyProfit") or symbol.get("currency")),
            "quantity": Decimal(0), "cost": Decimal(0), "marketValue": Decimal(0),
            "price": number(profit, "profitCalcPrice"),
        })
        holding["quantity"] += quantity
        holding["cost"] += quantity * number(trade, "openPrice")
        holding["marketValue"] += number(profit, "marketValue")

    positions = []
    for holding in holdings.values():
        cost = holding.pop("cost")
        positions.append({**holding, "averageOpenPrice": cost / holding["quantity"]})
    total = number(totals[0], "totalEquity")
    return {
        "externalId": f"xtb_{account_no}",
        "kind": "TRADING",
        "currency": account["currency"],
        "totalValue": total,
        "cash": total - sum((p["marketValue"] for p in positions), Decimal(0)),
        "positions": positions,
        "leveragedPositions": leveraged,
        "snapshotComplete": True,
    }


async def read_accounts(
    reader: Reader, account_list: list[Any],
) -> tuple[list[dict[str, Any]], list[tuple[int, str]]]:
    """Every trading account and its (number, server), or an error: a partial answer would look like closed accounts."""
    accounts = trading_accounts(account_list)
    if not accounts:
        log.warning("XTB sign-in listed no trading account entries=%d", len(account_list))
        raise format_changed()
    owners = [(account["accountNo"], account["server"]) for account in accounts]
    return [await read_account(reader, account) for account in accounts], owners
