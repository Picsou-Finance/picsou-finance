"""XTB's newer API ("ipax"), read-only: where the tax-wrapped accounts live, the French PEA first.

xStation reads those accounts over gRPC-Web, not over its data socket (protocol.py). The
messages below follow the schemas its web client embeds; only the fields Picsou uses are
decoded, by number, so a small reader is enough and no generated code is needed.

The same host takes orders and account openings. `METHODS` is the whole list of calls this
module can make, and `_call` refuses any other.
"""

import struct
from typing import Any

import httpx
from fastapi import HTTPException
from picsou_sidecar import upstream_unavailable

import session

BASE_URL = "https://ipax.xtb.com/"
PACKAGE = "pl.xtb.ipax.pub.grpc."
CREATE_TOKEN = PACKAGE + "auth.v2.AuthService/CreateAccessToken"
LIST_ACCOUNTS = PACKAGE + "retirement.retireaccount.v1.MainAccountService/GetRetirementAccounts"
BALANCE = PACKAGE + "retirement.account.retireportfolio.v1.RetirePortfolioService/GetAccountBalance"
POSITIONS = PACKAGE + "trading.portfolio.position.v2.PositionService/SubscribePositionGroups"
METHODS = (CREATE_TOKEN, LIST_ACCOUNTS, BALANCE, POSITIONS)

TIMEOUT_SECONDS = 30.0
MAX_MESSAGE_BYTES = 8 * 1024 * 1024
TRAILER_FLAG = 0x80
UNAUTHENTICATED = "16"
MALFORMED = (ValueError, IndexError, struct.error, UnicodeDecodeError)


def format_changed() -> HTTPException:
    return HTTPException(502, "UPSTREAM_FORMAT_CHANGED")


# ─── Protobuf wire format ───────────────────────────────────────────────────


def _varint(data: bytes, at: int) -> tuple[int, int]:
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 0x7F) << shift
        if byte < 0x80:
            return value, at
        shift += 7
        if shift > 63:
            raise ValueError("varint too long")


def decode(data: bytes) -> dict[int, list[Any]]:
    """Field number to its values: ints for varints, floats for doubles, bytes for the rest."""
    fields: dict[int, list[Any]] = {}
    at = 0
    while at < len(data):
        tag, at = _varint(data, at)
        kind = tag & 7
        value: Any
        if kind == 0:
            value, at = _varint(data, at)
        elif kind in (1, 5):
            size = 8 if kind == 1 else 4
            value = struct.unpack("<d" if kind == 1 else "<f", data[at:at + size])[0]
            at += size
        elif kind == 2:
            size, at = _varint(data, at)
            value = data[at:at + size]
            if len(value) != size:
                raise ValueError("truncated field")
            at += size
        else:
            raise ValueError("unknown wire type")
        fields.setdefault(tag >> 3, []).append(value)
    return fields


def signed(value: int) -> int:
    """An int32 or int64 field: negative numbers travel as their 64-bit two's complement."""
    return value - (1 << 64) if value >= 1 << 63 else value


def _encode_varint(value: int) -> bytes:
    out = bytearray()
    while value >= 0x80:
        out.append(value & 0x7F | 0x80)
        value >>= 7
    out.append(value)
    return bytes(out)


def _bytes_field(number: int, value: bytes) -> bytes:
    return _encode_varint(number << 3 | 2) + _encode_varint(len(value)) + value


# ─── Calls ──────────────────────────────────────────────────────────────────


class Client:
    """The ipax calls of one read. Tokens stay in memory and are never logged."""

    def __init__(self, transport: httpx.AsyncBaseTransport | None = None) -> None:
        self._http = httpx.AsyncClient(
            base_url=BASE_URL, timeout=httpx.Timeout(TIMEOUT_SECONDS), transport=transport,
        )

    async def __aenter__(self) -> "Client":
        return self

    async def __aexit__(self, *_: Any) -> None:
        await self._http.aclose()

    async def _call(self, method: str, message: bytes = b"", token: str | None = None) -> dict[int, list[Any]]:
        """The first message of the answer; a stream is closed after it."""
        if method not in METHODS:
            raise ValueError("not a read Picsou makes")
        headers = {
            "Content-Type": "application/grpc-web+proto",
            "Accept": "application/grpc-web+proto",
            "X-Grpc-Web": "1",
            "User-Agent": session.FIREFOX_USER_AGENT,
            "Origin": "https://xstation5.xtb.com",
            "Referer": "https://xstation5.xtb.com/",
        }
        if token:
            headers["Authorization"] = f"Bearer {token}"
        body = struct.pack(">BI", 0, len(message)) + message
        try:
            async with self._http.stream("POST", method, content=body, headers=headers) as response:
                if response.status_code in (401, 403) and token:
                    raise upstream_unavailable(response.status_code, status_code=503)
                if response.status_code != 200:
                    raise upstream_unavailable(
                        response.status_code, has_retry_after="retry-after" in response.headers, status_code=503,
                    )
                self._check_status(response.headers.get("grpc-status"))
                buffer = b""
                async for chunk in response.aiter_bytes():
                    buffer += chunk
                    if len(buffer) < 5:
                        continue
                    flag, size = struct.unpack(">BI", buffer[:5])
                    if size > MAX_MESSAGE_BYTES:
                        raise format_changed()
                    if len(buffer) < 5 + size:
                        continue
                    payload = buffer[5:5 + size]
                    if flag & TRAILER_FLAG:
                        trailers = dict(
                            line.split(":", 1) for line in payload.decode().splitlines() if ":" in line
                        )
                        self._check_status(trailers.get("grpc-status", "").strip())
                        break
                    return decode(payload)
        except httpx.HTTPError as exc:
            raise upstream_unavailable(exc, status_code=503) from exc
        except MALFORMED as exc:
            raise format_changed() from exc
        # An answer without a message: nothing to read, never "no account" or "no position".
        raise format_changed()

    @staticmethod
    def _check_status(status: str | None) -> None:
        if status in (None, "", "0"):
            return
        if status == UNAUTHENTICATED:
            raise HTTPException(401, "SESSION_EXPIRED")
        raise HTTPException(503, "UPSTREAM_UNAVAILABLE")

    async def access_token(self, ticket: str, account: tuple[int, str] | None = None) -> str:
        """A short-lived token for the person, or for one of their accounts (number, server)."""
        message = _bytes_field(1, ticket.encode())
        if account is not None:
            number, server = account
            message += _bytes_field(2, b"\x08" + _encode_varint(number) + _bytes_field(2, server.encode()))
        answer = await self._call(CREATE_TOKEN, message)
        try:
            if 1 in answer:
                return decode(answer[1][0])[1][0].decode("ascii")
            code = decode(answer[2][0]).get(1, [0])[0]
        except (*MALFORMED, KeyError) as exc:
            raise format_changed() from exc
        if code == 1:
            raise HTTPException(401, "SESSION_EXPIRED")
        if code == 3:
            raise HTTPException(503, "UPSTREAM_UNAVAILABLE")
        raise format_changed()

    async def accounts(self, token: str) -> dict[int, list[Any]]:
        return await self._call(LIST_ACCOUNTS, token=token)

    async def balance(self, token: str) -> dict[int, list[Any]]:
        return await self._call(BALANCE, token=token)

    async def positions(self, token: str) -> dict[int, list[Any]]:
        return await self._call(POSITIONS, token=token)
