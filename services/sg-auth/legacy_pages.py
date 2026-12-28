"""The older Sogecap supports page that replaces the JSON interface for contracts it refuses.

The page script only copies cell texts; every decision is taken (and tested) in Python.
"""

import hashlib
import re
import unicodedata
from decimal import Decimal

from accounts_parser import FormatChanged, Position, lines_close, number

SUPPORTS_JS = r"""() => {
  const text = e => (e ? e.textContent : '').replace(/\s+/g, ' ').trim();
  const table = document.querySelector('table.net2g_asv_tableau');
  if (!table) return null;
  const pages = document.querySelector('[id="a9_asv_nbPages"], [name$="nbPages"]');
  return {
    pages: pages ? pages.value : '',
    headers: [...table.querySelectorAll('tr.net2g_asv_tableau_entete > td')].map(text),
    rows: [...table.querySelectorAll('tr[class*="net2g_asv_tableau_ligne_"]')].map(row => {
      const cells = [...row.children].filter(c => c.tagName === 'TD');
      const first = cells[0];
      const name = first && first.querySelector('a span, span');
      const own = name ? [...name.childNodes].filter(n => n.nodeType === 3).map(n => n.textContent).join(' ') : '';
      const link = first && first.querySelector('a[href]');
      return { name: own.replace(/\s+/g, ' ').trim(), details: text(first),
               link: link ? link.getAttribute('href') : '', cells: cells.slice(1).map(text) };
    }),
  };
}"""

ISIN = re.compile(r"(?<![A-Z0-9])[A-Z]{2}[A-Z0-9]{9}\d(?![A-Z0-9])")
MAX_FALLBACK_CODE_LEN = 22


def _plain(text: str) -> str:
    folded = unicodedata.normalize("NFKD", text)
    return "".join(c for c in folded if not unicodedata.combining(c)).lower()


def _columns(headers: list[str], wanted: dict[str, str]) -> dict[str, int]:
    found = {}
    for key, prefix in wanted.items():
        hits = [i for i, h in enumerate(headers) if _plain(h).startswith(prefix)]
        if len(hits) != 1:
            raise FormatChanged(f"missing column: {key}")
        found[key] = hits[0]
    return found


def isin_in(*texts: str) -> str | None:
    """The one valid ISIN (check digit included) the texts carry, else None."""
    found = {m for t in texts for m in ISIN.findall(t) if _isin_valid(m)}
    return found.pop() if len(found) == 1 else None


def _isin_valid(code: str) -> bool:
    digits = "".join(str(int(c, 36)) for c in code)
    total = 0
    for i, c in enumerate(reversed(digits)):
        n = int(c) * (2 if i % 2 else 1)
        total += n // 10 + n % 10
    return total % 10 == 0


def _fallback_code(name: str) -> str:
    slug = "".join(c for c in _plain(name) if c.isalnum()).upper()
    if not slug:
        raise FormatChanged("support without identifier")
    if len(slug) <= MAX_FALLBACK_CODE_LEN:
        return slug
    digest = hashlib.sha256(slug.encode("ascii")).hexdigest()[:7].upper()
    return f"{slug[:MAX_FALLBACK_CODE_LEN - 7]}{digest}"


def _is_blank_cell(text: str) -> bool:
    return not text.strip("-–— \u00a0\u202f")


def parse_supports(table, balance: Decimal) -> list[Position]:
    if not isinstance(table, dict):
        raise FormatChanged("no supports table")
    rows = table.get("rows")
    if not isinstance(rows, list):
        raise FormatChanged("no supports table")
    if str(table.get("pages", "")).strip() not in ("", "0", "1"):
        raise FormatChanged("supports spread over several pages")
    if not rows:
        if balance > 0:
            raise FormatChanged("no supports table")
        return []
    # The name column's cells are read apart, so the others shift by one.
    headers = table.get("headers")
    if not isinstance(headers, list):
        raise FormatChanged("missing support headers")
    at = _columns(headers, {"quantity": "nombre", "price": "valeur", "value": "capital"})
    positions: list[Position] = []
    for row in rows:
        if not isinstance(row, dict):
            raise FormatChanged("unrecognised support line")
        cells = row.get("cells")
        name = str(row.get("name") or "").strip()
        if not isinstance(cells, list) or len(cells) != len(headers) - 1 or not name:
            raise FormatChanged("unrecognised support line")

        def amount(text: str) -> Decimal:
            return number(str(text).replace("EUR", ""))

        value = amount(cells[at["value"] - 1])
        if value < 0:
            raise FormatChanged("negative support value")
        raw_quantity = str(cells[at["quantity"] - 1])
        raw_price = str(cells[at["price"] - 1])
        qty_blank = _is_blank_cell(raw_quantity)
        price_blank = _is_blank_cell(raw_price)
        if qty_blank != price_blank:
            raise FormatChanged("incomplete support units or price")
        if qty_blank and price_blank:
            if value == 0:
                continue
            # A euro fund has neither units nor a unit value: it is held in 1-euro units.
            euro_fund = True
            quantity = value
            price = Decimal(1)
        else:
            euro_fund = False
            quantity = amount(raw_quantity)
            price = amount(raw_price)
            if quantity < 0 or price < 0:
                raise FormatChanged("negative support quantity or price")
            if quantity == 0:
                if value == 0:
                    continue
                raise FormatChanged("zero quantity for non-zero support")
            if value > 0 and price == 0:
                raise FormatChanged("zero price for non-zero support")
        code = isin_in(str(row.get("details") or ""), str(row.get("link") or "")) or _fallback_code(name)
        positions.append(Position(code, name, quantity, price, value, None, None, euro_fund))
    if balance > 0 and not positions:
        raise FormatChanged("missing supports")
    if len({p.code for p in positions}) != len(positions):
        raise FormatChanged("repeated supports")
    if not lines_close(sum((p.value for p in positions), Decimal(0)), balance, len(positions)):
        raise FormatChanged("the supports do not add up to the account")
    return positions
