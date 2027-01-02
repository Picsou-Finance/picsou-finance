"""Signs in on XTB's own page: types the e-mail, the password and the one-time code a member gave Picsou.

As AMEX's relogin (amex-auth/relogin.py), into a plain Firefox: keys and clicks go through its VNC
display, positions come from its accessibility tree, and no automation protocol is attached.
Nothing here ends a login that worked: the ticket cookie does (remote.py).

The credentials and the code live only in a `SignIn` and are dropped once typed. Nothing here logs
them, a field's value or a page's text.
"""

import asyncio
import logging
import time
from collections import Counter
from typing import Any, Awaitable, Callable
from urllib.parse import urlsplit

from picsou_sidecar.remote_browser import rfb

log = logging.getLogger("xtb-auth")

APP_HOST = "xstation5.xtb.com"
LOGIN_FIELD, PASSWORD_FIELD, CODE_FIELD = "login", "password", "otpCode"
# Firefox's own terms of use on a new profile. They cover the page.
FIREFOX_CONTINUE = frozenset({"Continue", "Continuer"})
# The step before the code, whose button has no id. The profile asks for French pages.
START_BUTTONS = frozenset({"Démarrer", "Begin", "Start"})
TRUST_BUTTON, ONE_TIME_BUTTON = "2faAddToTrustedButton", "2faOneTimeAccessButton"
DEVICE_FIELD, ADD_DEVICE_BUTTON = "deviceName", "2faAddDeviceButton"
BACK_BUTTON = "2faLoginBackToPathSelectionButton"
# What comes after the choice above: the browser was added, or the member's list is full.
NEXT_BUTTONS = ("2faAddToTrustedConfirmButton", "2faFullListOneTimeAccessButton")
# The name the member finds in XTB's list of trusted browsers.
DEVICE_NAME = "Picsou"
# XTB says the e-mail or the password is "incorrect" in French and in English alike.
WRONG_CREDENTIALS = "incorrect"

FORM_WAIT_SECONDS = 60.0
OUTCOME_WAIT_SECONDS = 60.0
SCAN_POLL_SECONDS = 1.0
SETTLE_SECONDS = 1.5
FOCUS_SETTLE_SECONDS = 0.4
DEVICE_TRIES = 2
# An error text or a finished step must be seen twice in a row: one transient node decides nothing.
CONFIRMATIONS = 2

SESSION_EXPIRED, INVALID_CREDENTIALS, UPSTREAM_UNAVAILABLE, INTERNAL_ERROR = (
    "SESSION_EXPIRED", "INVALID_CREDENTIALS", "UPSTREAM_UNAVAILABLE", "INTERNAL_ERROR",
)

_clock = time.monotonic

Element = dict[str, Any]
Scan = Callable[[Any], Awaitable[dict[str, Any]]]
Connect = Callable[[str], Awaitable[Any]]
End = Callable[[str, str], Awaitable[None]]


def on_xtb(element: Element) -> bool:
    """The element belongs to XTB's page over https: nothing is ever typed anywhere else."""
    try:
        parts = urlsplit(element.get("document") or "")
    except ValueError:
        return False
    return parts.scheme == "https" and (parts.hostname or "").lower() == APP_HOST


class Page:
    """XTB's part of one accessibility snapshot."""

    def __init__(self, snapshot: dict[str, Any]) -> None:
        everything = [e for e in snapshot.get("elements", []) if isinstance(e, dict)]
        self.elements = [e for e in everything if on_xtb(e)]
        self.by_id = {e["id"]: e for e in self.elements if e.get("id")}
        self.firefox_continue = next(
            (e for e in everything if not on_xtb(e) and e.get("role") == "push button" and e.get("name") in FIREFOX_CONTINUE),
            None,
        )

    def named(self, names: frozenset[str]) -> Element | None:
        return next((e for e in self.elements if e.get("role") == "push button" and e.get("name") in names), None)

    @property
    def form(self) -> tuple[Element, Element] | None:
        login, password = self.by_id.get(LOGIN_FIELD), self.by_id.get(PASSWORD_FIELD)
        return (login, password) if login and password else None

    @property
    def code_field(self) -> Element | None:
        """The code's field, by its id or as the only field of a page that is neither the form nor the browser's name."""
        if self.form or DEVICE_FIELD in self.by_id:
            return None
        entries = [e for e in self.elements if e.get("role") == "entry"]
        return self.by_id.get(CODE_FIELD) or (entries[0] if len(entries) == 1 else None)

    @property
    def errors(self) -> list[str]:
        return [str(e.get("name", "")) for e in self.elements if e.get("role") == "error text" and e.get("name")]

    @property
    def second_factor(self) -> bool:
        return self.code_field is not None or any(i.startswith("2fa") for i in self.by_id)


class SignIn:
    """One sign-in. The routes read `wants_code` and `code_refused`, and answer with `give_code`.

    `trust` adds this Firefox to the member's trusted browsers at XTB, which then asks for no code.
    `unattended`: nobody is there to give a code, and an outcome nobody recognised must not be tried again.
    """

    def __init__(self, login: str, password: str, *, trust: bool, unattended: bool) -> None:
        self._credentials = [login, password]
        self._code: str | None = None
        self._code_sent = False
        self._trust = trust
        self._unattended = unattended
        self.wants_code = False
        self.code_refused = False
        # XTB may issue the ticket before it recorded the browser: closing Firefox then would lose the trust.
        self.trusting = False
        self.refused_ticket: str | None = None

    def give_code(self, code: str) -> None:
        self._code, self.wants_code, self.code_refused = code, False, False

    async def run(self, display: Any, alive: Callable[[], bool], end: End, scan: Scan, connect: Connect) -> None:
        submitted = False
        try:
            client = await connect(display.socket_path)
            try:
                form = await self._wait_for_form(display, alive, scan, client)
                if form is None:
                    if alive():
                        await end("FAILED", UPSTREAM_UNAVAILABLE)
                    return
                login, password = self._credentials
                self._credentials.clear()
                await self._type(client, form[0], login)
                await self._type(client, form[1], password)
                del login, password
                submitted = True
                await client.key_tap(rfb.KEY_ENTER)
                log.info("XTB sign-in typed the credentials")
                await self._follow(display, alive, end, scan, client)
            finally:
                self._credentials.clear()
                await client.close()
        except asyncio.CancelledError:
            raise
        except (OSError, EOFError, asyncio.TimeoutError, rfb.RfbError) as exc:
            log.warning("XTB sign-in could not drive the browser error_type=%s", type(exc).__name__)
            if alive():
                await end("FAILED", self._unknown(submitted, UPSTREAM_UNAVAILABLE))
        except Exception as exc:
            log.error("XTB sign-in failed error_type=%s", type(exc).__name__)
            if alive():
                await end("FAILED", self._unknown(submitted, INTERNAL_ERROR))

    def _unknown(self, submitted: bool, code: str) -> str:
        """Stored credentials that may have been refused are not typed again before the member signs in."""
        return SESSION_EXPIRED if submitted and self._unattended else code

    @staticmethod
    async def _type(client: Any, field: Element, text: str) -> None:
        await client.click(field["x"], field["y"])
        await asyncio.sleep(FOCUS_SETTLE_SECONDS)
        await client.select_all()
        await client.type_text(text)

    async def _wait_for_form(
        self, display: Any, alive: Callable[[], bool], scan: Scan, client: Any,
    ) -> tuple[Element, Element] | None:
        deadline = _clock() + FORM_WAIT_SECONDS
        while alive() and _clock() < deadline:
            page = Page(await scan(display))
            modal = page.firefox_continue
            if modal is not None:
                # Again until it goes: a click on a notice still being drawn is lost.
                await client.click(modal["x"], modal["y"])
                await asyncio.sleep(SETTLE_SECONDS)
                continue
            if page.form:
                return page.form
            await asyncio.sleep(SCAN_POLL_SECONDS)
        return None

    async def _follow(self, display: Any, alive: Callable[[], bool], end: End, scan: Scan, client: Any) -> None:
        """Goes through XTB's steps until the ticket ends the attempt, XTB refuses, or nothing moves any more."""
        deadline = _clock() + OUTCOME_WAIT_SECONDS
        errors = gone = 0
        clicks: Counter[str] = Counter()
        while alive():
            await asyncio.sleep(SCAN_POLL_SECONDS)
            page = Page(await scan(display))
            if not alive():
                return
            errors = errors + 1 if page.errors else 0
            gone = 0 if page.second_factor else gone + 1
            if gone >= CONFIRMATIONS:
                self.trusting = False
            field = page.code_field
            if field is not None:
                if self._unattended:
                    await end("FAILED", SESSION_EXPIRED)
                    return
                if self._code is not None:
                    code, self._code = self._code, None
                    await self._type(client, field, code)
                    await client.key_tap(rfb.KEY_ENTER)
                    log.info("XTB sign-in typed the code")
                    self._code_sent, self.trusting = True, self._trust
                    errors, deadline = 0, _clock() + OUTCOME_WAIT_SECONDS
                    await asyncio.sleep(SETTLE_SECONDS)
                    continue
                if not self._code_sent or errors >= CONFIRMATIONS:
                    self.code_refused = self._code_sent
                    self.wants_code = True
                if self.wants_code:
                    # The member is reading their phone: only the attempt's own lifetime counts.
                    deadline = _clock() + OUTCOME_WAIT_SECONDS
                    continue
            elif await self._next_step(client, page, clicks):
                deadline = _clock() + OUTCOME_WAIT_SECONDS if clicks.total() < 12 else deadline
                await asyncio.sleep(SETTLE_SECONDS)
                continue
            elif page.form and errors >= CONFIRMATIONS:
                wrong = any(WRONG_CREDENTIALS in text.lower() for text in page.errors)
                await end("FAILED", INVALID_CREDENTIALS if wrong else self._unknown(True, UPSTREAM_UNAVAILABLE))
                return
            if _clock() >= deadline:
                # The ids are the site's own markup: they say which step was not understood.
                log.warning("XTB sign-in stopped on an unknown step ids=%s", sorted(page.by_id)[:20])
                await end("FAILED", self._unknown(True, UPSTREAM_UNAVAILABLE))
                return

    async def _next_step(self, client: Any, page: Page, clicks: Counter[str]) -> bool:
        """Clicks what the current second-factor step asks for; False when the page asks for nothing."""

        async def click(key: str, element: Element) -> bool:
            clicks[key] += 1
            log.info("XTB sign-in step=%s", key)
            await client.click(element["x"], element["y"])
            return True

        ids = page.by_id
        for button in NEXT_BUTTONS:
            if button in ids:
                self.trusting = False
                return await click(button, ids[button])
        if DEVICE_FIELD in ids and ADD_DEVICE_BUTTON in ids:
            if clicks[ADD_DEVICE_BUTTON] >= DEVICE_TRIES and BACK_BUTTON in ids:
                # XTB does not take this browser: sign in without adding it.
                self._trust = self.trusting = False
                return await click(BACK_BUTTON, ids[BACK_BUTTON])
            await self._type(client, ids[DEVICE_FIELD], DEVICE_NAME)
            box = next((e for e in page.elements if e.get("role") == "check box"), None)
            if box is not None and not box.get("checked"):
                await client.click(box["x"], box["y"])
                await asyncio.sleep(FOCUS_SETTLE_SECONDS)
            return await click(ADD_DEVICE_BUTTON, ids[ADD_DEVICE_BUTTON])
        choice = TRUST_BUTTON if self._trust else ONE_TIME_BUTTON
        if choice in ids:
            return await click(choice, ids[choice])
        start = page.named(START_BUTTONS)
        return start is not None and not page.form and await click("start", start)
