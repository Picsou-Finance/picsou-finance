"""The XTB session: the CAS ticket the member's Firefox holds, and what it buys.

xStation keeps one "ticket granting ticket" (TGT) in an HttpOnly cookie of `.xtb.com`.
The web app trades it for a single-use service ticket, which opens the data socket
(protocol.py). The TGT also authorises trading in XTB's own app: it is a secret,
encrypted by the backend at rest, and this sidecar holds no order code at all.

`sessionState` is `{"tgt": str}`. Neither ticket is ever logged.
"""

import json
import re
from typing import Any

import httpx
from fastapi import HTTPException
from picsou_sidecar import upstream_unavailable

CAS_URL = "https://xstation.xtb.com/signon/"
SERVICE_TICKET_PATH = "v2/serviceTicket"
# The service name xStation asks a ticket for before it opens its data socket.
SOCKET_SERVICE = "xapi5"
# The cookie the server sets, then the one older xStation builds wrote themselves.
TICKET_COOKIES = ("CASTGT", "CASTGC")
# A ticket goes into a Cookie header: nothing that could end the value or the line.
TICKET_RE = re.compile(r"TGT-[A-Za-z0-9._~+/=-]{1,2000}")
SERVICE_TICKET_RE = re.compile(r"ST-[A-Za-z0-9._~+/=-]{1,2000}")
EXPIRED_ERRORS = ("INVALID_TICKET", "AUTHENTICATION_EXCEPTION")
# A Firefox user agent, like the browser the member signed in with.
FIREFOX_USER_AGENT = "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0"
REQUEST_TIMEOUT_SECONDS = 30.0


def ticket_from_cookies(cookies: list[dict[str, Any]]) -> str | None:
    """The TGT among the profile's `*.xtb.com` cookies, or None while nobody is signed in."""
    for name in TICKET_COOKIES:
        for cookie in cookies:
            value = cookie.get("value")
            if cookie.get("name") == name and isinstance(value, str) and TICKET_RE.fullmatch(value):
                return value
    return None


def serialize(ticket: str) -> str:
    return json.dumps({"tgt": ticket}, separators=(",", ":"))


def restore(state: str) -> str:
    try:
        ticket = json.loads(state)["tgt"]
    except (ValueError, TypeError, KeyError) as exc:
        raise HTTPException(400, "INVALID_DATA") from exc
    if not isinstance(ticket, str) or not TICKET_RE.fullmatch(ticket):
        raise HTTPException(400, "INVALID_DATA")
    return ticket


def _error_code(response: httpx.Response) -> str | None:
    try:
        body = response.json()
    except ValueError:
        return None
    code = body.get("error") if isinstance(body, dict) else None
    return code if isinstance(code, str) else None


async def service_ticket(ticket: str, transport: httpx.AsyncBaseTransport | None = None) -> str:
    """A single-use ticket for the data socket. 401 SESSION_EXPIRED once XTB no longer knows the TGT."""
    async with httpx.AsyncClient(
        base_url=CAS_URL, timeout=httpx.Timeout(REQUEST_TIMEOUT_SECONDS), transport=transport,
    ) as client:
        try:
            response = await client.post(
                SERVICE_TICKET_PATH,
                json={"tgt": ticket, "service": SOCKET_SERVICE},
                headers={
                    "Accept": "*/*",
                    "Time-Zone": "+0000",
                    "User-Agent": FIREFOX_USER_AGENT,
                    "Origin": "https://xstation5.xtb.com",
                    "Referer": "https://xstation5.xtb.com/",
                    "Cookie": "; ".join(f"{name}={ticket}" for name in TICKET_COOKIES),
                },
            )
        except httpx.HTTPError as exc:
            raise upstream_unavailable(exc, status_code=503) from exc
    # XTB answers 404, not only 401, for a ticket it dropped (expiry, sign-out elsewhere).
    if response.status_code in (401, 404) or _error_code(response) in EXPIRED_ERRORS:
        raise HTTPException(401, "SESSION_EXPIRED")
    # XTB answers 201 when it issues a ticket.
    if response.status_code not in (200, 201):
        # 403 is XTB's bot filter, not a verdict on the session: the member must not sign in again for it.
        raise upstream_unavailable(
            response.status_code, has_retry_after="retry-after" in response.headers, status_code=503,
        )
    try:
        value = response.json()["serviceTicket"]
    except (ValueError, TypeError, KeyError) as exc:
        raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED") from exc
    if not isinstance(value, str) or not SERVICE_TICKET_RE.fullmatch(value):
        raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
    return value
