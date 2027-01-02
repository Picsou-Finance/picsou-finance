"""Turns Société Générale's JSON account list and life-insurance answers into typed records.

Anything that does not look as expected raises: a partial read must never replace a good one.
"""

from dataclasses import dataclass
from decimal import Decimal, InvalidOperation

# The bank's own product codes imported in this slice (alongside life insurance via
# `assuranceVie`). LEP and securities accounts remain listed as unsupported until verified.
PRODUCTS = {
    "COMPTE_COURANT": "CHECKING",
    "LIVRETA": "LIVRET_A",
    "LDD": "LDDS",
}
# Accounts the member reaches as someone else's legal representative: imported, and flagged.
REPRESENTATION = "REPRESENTATION"
TOLERANCE_FLOOR = Decimal("0.05")
TOLERANCE_PER_LINE = Decimal("0.01")


class FormatChanged(Exception):
    """The bank answered something this parser does not understand."""


@dataclass(frozen=True)
class Account:
    number: str
    label: str
    product: str
    kind: str | None
    balance: Decimal
    currency: str
    represented: bool
    technical_id: str
    prestation_id: str
    iban: str | None = None


@dataclass(frozen=True)
class Position:
    code: str
    name: str
    quantity: Decimal
    price: Decimal
    value: Decimal
    cost: Decimal | None
    gain: Decimal | None
    euro_fund: bool = False


@dataclass(frozen=True)
class LifeContract:
    value: Decimal
    paid_in: Decimal | None
    withdrawn: Decimal | None
    gain: Decimal | None
    positions: list[Position]


def lines_close(actual: Decimal, expected: Decimal, count: int) -> bool:
    """Whether `count` lines rounded to the cent add up to `expected`."""
    tolerance = max(TOLERANCE_FLOOR, TOLERANCE_PER_LINE * max(count, 0))
    return abs(actual - expected) <= tolerance


def answer(document) -> dict:
    """The data of a successful answer."""
    try:
        status = str(document["commun"]["statut"]).lower()
        data = document["donnees"] if status == "ok" else None
    except (KeyError, TypeError):
        raise FormatChanged("unrecognised answer") from None
    if not isinstance(data, dict):
        raise FormatChanged("the bank did not answer with data")
    return data


def number(value) -> Decimal:
    """A JSON number, or the bank's French text form ("1 234,56")."""
    if isinstance(value, bool) or value is None:
        raise FormatChanged("missing number")
    text = str(value)
    if isinstance(value, str):
        text = "".join(c for c in text if not c.isspace() and c not in "€%")
        text = text.replace(",", ".")
    try:
        parsed = Decimal(text)
    except InvalidOperation:
        raise FormatChanged("unreadable number") from None
    if not parsed.is_finite():
        raise FormatChanged("unreadable number")
    return parsed


def _optional_iban(item: dict) -> str | None:
    raw = item.get("iban")
    if not isinstance(raw, str):
        return None
    cleaned = "".join(raw.split()).upper()
    return cleaned or None


def _required_str(item: dict, key: str) -> str:
    value = item[key]
    if not isinstance(value, str):
        raise FormatChanged(f"invalid {key}")
    return value


def _required_bool(item: dict, key: str) -> bool:
    value = item[key]
    if not isinstance(value, bool):
        raise FormatChanged(f"invalid {key}")
    return value


def parse_accounts(document) -> list[Account]:
    data = answer(document)
    accounts: dict[str, Account] = {}
    try:
        groups = data["syntheseParGroupeProduit"]
        if not isinstance(groups, list):
            raise FormatChanged("syntheseParGroupeProduit is not a list")
        for group in groups:
            if not isinstance(group, dict):
                raise FormatChanged("account group is not an object")
            prestations = group["prestations"]
            if not isinstance(prestations, list):
                raise FormatChanged("prestations is not a list")
            for item in prestations:
                if not isinstance(item, dict):
                    raise FormatChanged("account entry is not an object")
                if _required_bool(item, "ferme"):
                    continue
                product = _required_str(item, "produit")
                kind = "ASSURANCE_VIE" if _required_bool(item, "assuranceVie") else PRODUCTS.get(product)
                account = Account(
                    number="".join(_required_str(item, "numeroCompteFormate").split()),
                    label=_required_str(item, "labelToDisplay").strip(),
                    product=product,
                    kind=kind,
                    balance=number(item["soldes"]["soldeActuel"]),
                    currency=_required_str(item["soldes"], "devise"),
                    represented=item["groupeRoleDTO"] == REPRESENTATION,
                    technical_id=_required_str(item, "idTechnique"),
                    prestation_id=_required_str(item, "id"),
                    iban=_optional_iban(item),
                )
                if not account.number or not account.technical_id:
                    raise FormatChanged("account without identifier")
                if account.number in accounts and accounts[account.number] != account:
                    raise FormatChanged("two different accounts share a number")
                accounts[account.number] = account
    except (KeyError, TypeError):
        raise FormatChanged("unrecognised account list") from None
    if not accounts:
        raise FormatChanged("empty account list")
    return list(accounts.values())


def cost_of(raw: Decimal, quantity: Decimal, value: Decimal, gain: Decimal) -> Decimal | None:
    """`prixDeRevient` is read as a unit price or as the line's total, whichever agrees with
    the bank's own gain. Neither agreeing means no cost rather than a wrong one."""
    expected = value - gain
    slack = max(TOLERANCE_PER_LINE, abs(expected) * Decimal("0.005"))
    for total in (raw * quantity, raw):
        if abs(total - expected) <= slack:
            return expected
    return None


def parse_life_contract(contract_document, performance_document) -> LifeContract:
    contract = answer(contract_document)
    performance = answer(performance_document)
    try:
        perf_list = performance["listePerformancePlacements"]
        if not isinstance(perf_list, list):
            raise FormatChanged("listePerformancePlacements is not a list")
        gains: dict[str, dict] = {}
        for entry in perf_list:
            if not isinstance(entry, dict):
                raise FormatChanged("performance entry is not an object")
            code = _required_str(entry, "codePlacement").strip()
            if code:
                gains[code] = entry
        pockets = contract["actifs"]
        if not isinstance(pockets, list):
            raise FormatChanged("actifs is not a list")
        positions: list[Position] = []
        for pocket in pockets:
            if not isinstance(pocket, dict):
                raise FormatChanged("pocket is not an object")
            supports = pocket["supportList"]
            if not isinstance(supports, list):
                raise FormatChanged("supportList is not a list")
            for support in supports:
                if not isinstance(support, dict):
                    raise FormatChanged("support is not an object")
                code = _required_str(support, "codePlacement").strip()
                name = _required_str(support, "libelleSupport").strip()
                if not code or not name:
                    raise FormatChanged("support without identifier or name")
                value = number(support["montantDetenu"])
                if value < 0:
                    raise FormatChanged("negative support value")
                raw_quantity = support.get("nombrePart")
                raw_price = support.get("coursDuPlacement")
                quantity = Decimal(0) if raw_quantity is None else number(raw_quantity)
                if quantity < 0:
                    raise FormatChanged("negative support quantity")
                if quantity == 0:
                    if value == 0:
                        continue
                    # Money without units (a euro fund): held in 1-euro units.
                    # Reject a non-zero unit price alongside a missing/zero quantity.
                    if raw_price is not None and number(raw_price) != 0:
                        raise FormatChanged("missing quantity for priced support")
                    euro_fund = True
                    quantity = value
                    price = Decimal(1)
                else:
                    euro_fund = False
                    price = number(raw_price)
                    if price < 0 or (value > 0 and price == 0):
                        raise FormatChanged("invalid support price")
                perf = gains.get(code)
                cost = gain = None
                if perf is not None:
                    reported = number(perf["montantPlusMoinsValue"])
                    cost = cost_of(number(perf["prixDeRevient"]), quantity, value, reported)
                    gain = reported if cost is not None else None
                positions.append(Position(
                    code=code,
                    name=name,
                    quantity=quantity,
                    price=price,
                    value=value,
                    cost=cost,
                    gain=gain,
                    euro_fund=euro_fund,
                ))
        total = number(contract["mntNonFormatter"])
        if total < 0:
            raise FormatChanged("negative contract total")
        paid_in = contract.get("montantTotalVersementTTC")
        withdrawn = contract.get("montantTotalRachatTTC")
        overall = performance.get("montantPlusMoinsValue")
    except (KeyError, TypeError):
        raise FormatChanged("unrecognised life-insurance contract") from None
    if total > 0 and not positions:
        raise FormatChanged("missing supports")
    if len({p.code for p in positions}) != len(positions):
        raise FormatChanged("repeated supports")
    if not lines_close(sum((p.value for p in positions), Decimal(0)), total, len(positions)):
        raise FormatChanged("the supports do not add up to the contract")
    return LifeContract(
        value=total,
        paid_in=None if paid_in is None else number(paid_in),
        withdrawn=None if withdrawn is None else number(withdrawn),
        gain=None if overall is None else number(overall),
        positions=positions,
    )
