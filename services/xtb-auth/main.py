"""Read-only XTB sidecar: sign-in, then accounts over xStation's data socket.

XTB closed its public API on 14 March 2025. What remains is the protocol of its own web
app, xStation 5. The member's e-mail, password and one-time code are typed into its sign-in
page, in a plain Firefox (remote.py, signin.py). The ticket that login leaves
(session.py) opens the socket xStation reads its figures from (protocol.py), and
portfolio.py turns them into accounts. A PEA is not on that socket: pea.py reads it from
XTB's newer API (ipax.py) with the same ticket.

Credentials, tickets, account numbers and amounts are never logged.
"""

from decimal import Decimal
from typing import Literal

from fastapi import HTTPException
from picsou_sidecar import configure_logging, create_app
from picsou_sidecar.remote_browser import hardening
from pydantic import BaseModel, ConfigDict, Field, ValidationError

import ipax
import pea
import portfolio
import protocol
import remote
import session

log = configure_logging("xtb-auth")

hardening.make_undumpable()
app = create_app(
    request_log=(log, "XTB"),
    background=remote.attempts,
    validation_detail="INVALID_DATA",
)
app.include_router(remote.router)


class AccountsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str = Field(min_length=2, max_length=10_000)


class PositionPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    symbol: str = Field(min_length=1, max_length=100)
    name: str = Field(min_length=1, max_length=200)
    # The currency of `price` and `averageOpenPrice`.
    currency: str
    quantity: Decimal
    averageOpenPrice: Decimal
    price: Decimal
    # In the currency of the account.
    marketValue: Decimal


class AccountPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    externalId: str = Field(min_length=1, max_length=100)
    kind: Literal["TRADING", "PEA"]
    currency: str
    totalValue: Decimal
    cash: Decimal
    positions: list[PositionPayload]
    # CFDs left out of `positions`; their profit or loss is in `cash`.
    leveragedPositions: int
    snapshotComplete: Literal[True]


# Tests replace it.
connect = protocol.connect
open_ipax = ipax.Client


@app.post("/accounts", response_model=list[AccountPayload])
async def accounts(req: AccountsRequest) -> list[AccountPayload]:
    ticket = session.restore(req.sessionState)
    try:
        service_ticket = await session.service_ticket(ticket)
        async with connect() as reader:
            account_list = await reader.sign_in(service_ticket)
            data, owners = await portfolio.read_accounts(reader, account_list)
        async with open_ipax() as client:
            data += await pea.read_accounts(client, ticket, owners)
        return [AccountPayload.model_validate(account) for account in data]
    except ValidationError as exc:
        raise HTTPException(502, "INVALID_DATA") from exc
    except HTTPException:
        raise
    except Exception as exc:
        log.error("Unexpected XTB accounts failure error_type=%s", type(exc).__name__)
        raise HTTPException(500, "INTERNAL_ERROR") from exc
