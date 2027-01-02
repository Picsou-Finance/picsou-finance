"""Reads every account of a signed-in session into the shape the backend imports.

If a life-insurance contract's valuation page is temporarily unavailable (for example during a
Sogecap maintenance window), that account is still returned with its balance from the account
list and ``snapshotComplete: False`` so the backend preserves existing holdings and cost basis
and still syncs the other accounts. Products Picsou does not import in this slice are listed
apart.
"""

import logging
from decimal import Decimal

try:
    from playwright.async_api import Error as PlaywrightError
except ImportError:  # pragma: no cover
    class PlaywrightError(Exception):
        pass

import accounts_parser as ap
import legacy_pages as lp
from client import BankError, ContractNotOnline, SessionExpired

log = logging.getLogger("sg-auth")


MAX_NAME_LENGTH = 100
REPRESENTATION_SUFFIX = " (représentation)"


def _position(p: ap.Position) -> dict:
    return {
        "code": p.code,
        "label": p.name,
        "quantity": str(p.quantity),
        "unitPrice": str(p.price),
        "value": str(p.value),
        "pnl": None if p.gain is None else str(p.gain),
        "euroFund": p.euro_fund,
    }


async def _life(session, account: ap.Account) -> tuple[list[ap.Position], Decimal | None]:
    """The supports and, when the bank states it, the contract's own gain."""
    try:
        contract = ap.parse_life_contract(*await session.life_contract(account.technical_id))
    except ContractNotOnline:
        table = await session.older_supports(account.prestation_id)
        return lp.parse_supports(table, account.balance), None
    if not ap.lines_close(contract.value, account.balance, max(1, len(contract.positions))):
        raise ap.FormatChanged("the contract and the account list disagree")
    return contract.positions, contract.gain


async def read(session) -> dict:
    accounts, unsupported = [], []
    for account in ap.parse_accounts(await session.accounts()):
        external_id = "sg_" + account.number
        if account.kind is None:
            unsupported.append({"externalId": external_id, "familyCode": account.product[:60]})
            continue
        if account.represented:
            prefix = account.label[: MAX_NAME_LENGTH - len(REPRESENTATION_SUFFIX)].rstrip()
            name = f"{prefix}{REPRESENTATION_SUFFIX}"
        else:
            name = account.label[:MAX_NAME_LENGTH]
        positions = gain = None
        snapshot_complete = True
        if account.kind == "ASSURANCE_VIE":
            try:
                lines, gain = await _life(session, account)
                positions = [_position(p) for p in lines]
            except SessionExpired:
                raise
            except (ap.FormatChanged, BankError, PlaywrightError, TimeoutError) as exc:
                reason = str(exc) if isinstance(exc, (ap.FormatChanged, BankError)) else type(exc).__name__
                log.warning(
                    "SG life supports unavailable reason=%s error_type=%s",
                    reason,
                    type(exc).__name__,
                )
                snapshot_complete = False
        accounts.append({
            "externalId": external_id,
            "kind": account.kind,
            "name": name,
            "balance": str(account.balance),
            "currency": account.currency,
            "iban": account.iban,
            "gain": None if gain is None else str(gain),
            "positions": positions,
            "snapshotComplete": snapshot_complete,
        })
    if not accounts:
        raise ap.FormatChanged("no account Picsou can import")
    log.info("SG snapshot accounts=%d unsupported=%d", len(accounts), len(unsupported))
    return {"accounts": accounts, "unsupported": unsupported}
