"""XTB's data socket, read-only: the few reads Picsou needs, and nothing that writes.

xStation talks JSON over one websocket. Each request carries a `reqId` its answer
repeats; unsolicited updates have no known `reqId` and are ignored here. The same
socket accepts orders from xStation, so `Reader` can only build the element reads
listed in `Element`: there is no generic "send" to misuse.
"""

import asyncio
import json
from decimal import Decimal
from enum import IntEnum
from typing import Any

import websockets
from fastapi import HTTPException

SOCKET_URL = "wss://api5reala.x-station.eu/v1/xstation"
ORIGIN = "https://xstation5.xtb.com"
CONNECT_TIMEOUT_SECONDS = 20.0
ANSWER_TIMEOUT_SECONDS = 30.0
MAX_MESSAGE_BYTES = 20 * 1024 * 1024

CLIENT_INFO = {
    "appName": "xStation5",
    "appVersion": "2.94.1",
    "appBuildNumber": "0",
    "apiVersion": "2.73.0",
    "osType": 0,
    "deviceType": 1,
    "device": "Linux x86_64",
    "osVersion": "",
    "comment": "",
}


class Element(IntEnum):
    """The model elements Picsou reads (xStation's own ids)."""

    TRADE_RECORD = 1
    SYMBOL = 3
    TRADE_PROFIT = 1038
    TOTAL_BALANCE = 1043


# The key that wraps each element's value.
VALUE_KEYS = {
    Element.TRADE_RECORD: "xcfdtrade",
    Element.SYMBOL: "xcfdsymbol",
    Element.TRADE_PROFIT: "xtradeprofit",
    Element.TOTAL_BALANCE: "xtotalbalance",
}


def unavailable() -> HTTPException:
    return HTTPException(503, "UPSTREAM_UNAVAILABLE")


def format_changed() -> HTTPException:
    return HTTPException(502, "UPSTREAM_FORMAT_CHANGED")


class Reader:
    """One signed-in connection. Use `async with connect(ticket) as reader`."""

    def __init__(self, socket: Any) -> None:
        self._socket = socket
        self._sequence = 0

    async def _ask(self, name: str, payload: dict[str, Any]) -> dict[str, Any]:
        self._sequence += 1
        request_id = f"{name}_{self._sequence}"
        try:
            async with asyncio.timeout(ANSWER_TIMEOUT_SECONDS):
                await self._socket.send(json.dumps({"reqId": request_id, "command": [{"CoreAPI": payload}]}))
                while True:
                    # Amounts stay exact: a float would round them.
                    message = json.loads(await self._socket.recv(), parse_float=Decimal)
                    if isinstance(message, dict) and message.get("reqId") == request_id:
                        break
        except (TimeoutError, OSError, websockets.WebSocketException) as exc:
            raise unavailable() from exc
        except ValueError as exc:
            raise format_changed() from exc
        answers = message.get("response")
        if not isinstance(answers, list) or not answers or not isinstance(answers[0], dict):
            raise format_changed()
        return answers[0]

    async def sign_in(self, service_ticket: str) -> list[dict[str, Any]]:
        """Presents the ticket and returns XTB's account list."""
        await self._ask("registerClientInfo", {"endpoint": "", "registerClientInfo": {"clientInfo": CLIENT_INFO}})
        answer = await self._ask(
            "loginWithServiceTicket", {"endpoint": "", "logonWithServiceTicket": {"serviceTicket": service_ticket}},
        )
        result = answer.get("xloginresult")
        if result is None and "exception" in answer:
            # CAS just issued this ticket, so the member's session is alive: XTB's socket is refusing.
            raise unavailable()
        accounts = result.get("accountList") if isinstance(result, dict) else None
        if not isinstance(accounts, list):
            raise format_changed()
        return accounts

    async def read(
        self, endpoint: str, account_no: int, element: Element, keys: list[str] | None = None,
    ) -> list[dict[str, Any]]:
        """The current values of one element for one account."""
        selector: dict[str, Any] = {"eid": int(element)}
        if keys is not None:
            selector["keys"] = keys
        answer = await self._ask(f"read{int(element)}", {
            "endpoint": endpoint,
            "accountId": f"{endpoint}_{account_no}",
            "getAndSubscribeElement": selector,
        })
        if "exception" in answer:
            raise format_changed()
        container = answer.get("element")
        if not isinstance(container, dict):
            raise format_changed()
        rows = container.get("elements")
        # xStation itself reads an absent list as "no data".
        if rows is None:
            return []
        if not isinstance(rows, list):
            raise format_changed()
        values = []
        for row in rows:
            value = row.get("value") if isinstance(row, dict) else None
            item = value.get(VALUE_KEYS[element]) if isinstance(value, dict) else None
            if not isinstance(item, dict):
                raise format_changed()
            values.append(item)
        return values


class connect:
    """Opens the socket; closes it however the read ends."""

    def __init__(self, url: str = SOCKET_URL) -> None:
        self._url = url
        self._socket: Any = None

    async def __aenter__(self) -> Reader:
        try:
            self._socket = await websockets.connect(
                self._url, origin=ORIGIN, max_size=MAX_MESSAGE_BYTES, open_timeout=CONNECT_TIMEOUT_SECONDS,
            )
        except (TimeoutError, OSError, websockets.WebSocketException) as exc:
            raise unavailable() from exc
        return Reader(self._socket)

    async def __aexit__(self, *_: Any) -> None:
        await self._socket.close()
