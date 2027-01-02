"""XTB's sign-in: `/initiate` and `/complete`, run in a plain Firefox no one sees.

The attempts, the display, the profile readers and the routes are shared
(picsou_sidecar.remote_browser). What is XTB's lives here: the page to open, the cookie
that tells a login is done, and the proof that the ticket in it works. signin.py types what
the member gave Picsou.

xStation is a single page: its address does not change once the member is signed in.
The ticket cookie does appear then, so it is the signal, and until it exists the shared
watcher is told there is no page yet.

Credentials, codes, cookie values and tickets are never logged.
"""

import asyncio
import unicodedata
from typing import Any
from urllib.parse import urlsplit

import httpx
from fastapi import APIRouter, HTTPException
from picsou_sidecar.remote_browser import a11y, attempts as shared, firefox_profile, rfb
from picsou_sidecar.remote_browser.models import PROFILE_KEY_PATTERN
from picsou_sidecar.remote_browser.routes import make_router
from pydantic import BaseModel, ConfigDict, Field, field_validator

import session
import signin

START_URL = "https://xstation5.xtb.com/"
XTB_DOMAIN = "xtb.com"
# A desktop-sized page: no one watches it.
VIEWPORT = (1280, 900)
OUTCOME_POLL_SECONDS = 0.25
FAILURE_STATUS = {
    "INVALID_CREDENTIALS": 401, "SESSION_EXPIRED": 401, "AUTH_ATTEMPT_EXPIRED": 410,
    "UPSTREAM_FORMAT_CHANGED": 502, "UPSTREAM_UNAVAILABLE": 503,
}


class InitiateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    profileKey: str = Field(pattern=PROFILE_KEY_PATTERN)
    login: str = Field(min_length=1, max_length=100)
    password: str = Field(min_length=1, max_length=200)
    # Add this Firefox to the member's trusted browsers, so that a later sign-in needs no code.
    trust: bool = False
    # A sign-in with stored credentials: it gives up where a code is asked.
    unattended: bool = False

    @field_validator("login", "password")
    @classmethod
    def _typeable(cls, value: str) -> str:
        # A tab, newline or other control character would be typed as a key press, not as text.
        if any(unicodedata.category(char) == "Cc" for char in value):
            raise ValueError("control character")
        return value


class InitiateResponse(BaseModel):
    processId: str | None = None
    mfaRequired: bool
    mfaType: str | None = None
    sessionState: str | None = None


class CompleteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    processId: str = Field(min_length=1, max_length=100)
    code: str = Field(pattern=r"^[0-9]{4,8}$")


class CompleteResponse(BaseModel):
    sessionState: str


def is_app_url(url: str | None) -> bool:
    if not url:
        return False
    parts = urlsplit(url)
    return parts.scheme == "https" and (parts.hostname or "").lower() == signin.APP_HOST


def xtb_cookies(profile_dir: str) -> list[dict[str, Any]]:
    """The `*.xtb.com` cookies of the profile; the session store wins over the database."""
    stored = firefox_profile.read_session_store(profile_dir)
    return firefox_profile.merge_cookies(
        XTB_DOMAIN,
        firefox_profile.sqlite_cookies(profile_dir),
        firefox_profile.session_store_cookies(stored) if stored else [],
    )


class Attempts(shared.Attempts):
    def __init__(self) -> None:
        super().__init__(shared.Bank(
            log_name="xtb-auth",
            label="XTB",
            profiles_env="XTB_PROFILES_DIR",
            profiles_default="/data/profiles",
            socket_prefix="xtb-vnc-",
            start_url=lambda: START_URL,
            is_signed_in=is_app_url,
            cookies=xtb_cookies,
            complete=self._complete,
        ))
        # Tests replace it; None is the real network.
        self.transport: httpx.AsyncBaseTransport | None = None
        # As above: the accessibility reader and the VNC connection.
        self.scan = a11y.scan
        self.connect = rfb.connect
        self.sign_ins: dict[str, signin.SignIn] = {}

    async def sign_in(self, req: InitiateRequest) -> str:
        """Starts Firefox and types the credentials into it. Returns the attempt's id."""
        typist = signin.SignIn(req.login, req.password, trust=req.trust, unattended=req.unattended)

        def companion(attempt: shared.Attempt) -> Any:
            self.sign_ins = {key: value for key, value in self.sign_ins.items() if key in self.items}
            self.sign_ins[attempt.process_id] = typist

            async def end(status: str, error_code: str) -> None:
                await self._end(attempt, status, error_code)

            # Through FETCHING too: the ticket of an earlier session is checked while the form is typed.
            def typing() -> bool:
                return attempt.live and attempt.stopping is None

            return typist.run(attempt.display, typing, end, self.scan, self.connect)

        attempt = await self.start(req.profileKey, *VIEWPORT, accessible=True, kind="sign-in", companion=companion)
        return attempt.process_id

    async def outcome(self, process_id: str) -> str | None:
        """The session once signed in, or None when XTB wants a code. A failed sign-in is raised."""
        while True:
            body = await self.status(process_id)
            typist = self.sign_ins.get(process_id)
            if body is None or typist is None or body["status"] == shared.CANCELLED:
                raise HTTPException(410, "AUTH_ATTEMPT_EXPIRED")
            if body["status"] == shared.DONE:
                return body["sessionState"]
            if body["status"] == shared.FAILED:
                code = body["errorCode"]
                raise HTTPException(FAILURE_STATUS.get(code, 500), code)
            if typist.wants_code:
                return None
            await asyncio.sleep(OUTCOME_POLL_SECONDS)

    @staticmethod
    def _current_url(profile_dir: str, newer_than: float) -> str | None:
        """The open page, once this Firefox holds a ticket: before that the member is still typing."""
        stored = firefox_profile.read_session_store(profile_dir, newer_than)
        if not stored or session.ticket_from_cookies(xtb_cookies(profile_dir)) is None:
            return None
        return firefox_profile.selected_tab_url(stored)

    async def _complete(self, attempt: shared.Attempt, cookies: list[dict[str, Any]]) -> shared.Completion:
        """Done with the sessionState when XTB trades the ticket for a service ticket, else Retry."""
        ticket = session.ticket_from_cookies(cookies)
        typist = self.sign_ins.get(attempt.process_id)
        if ticket is None or (typist is not None and (typist.trusting or typist.refused_ticket == ticket)):
            return shared.Retry()
        try:
            await session.service_ticket(ticket, self.transport)
        except HTTPException as exc:
            # A ticket left by an earlier login is refused: the one that replaces it is the member's.
            if typist is not None and exc.status_code == 401:
                typist.refused_ticket = ticket
            self.log.info("XTB remote login ticket check failed status=%s", exc.status_code)
            return shared.Failed("UPSTREAM_FORMAT_CHANGED") if exc.status_code == 502 else shared.Retry()
        return shared.Done({"sessionState": session.serialize(ticket)})


attempts = Attempts()
router: APIRouter = make_router(attempts)


@router.post("/initiate", response_model=InitiateResponse, response_model_exclude_none=True)
async def initiate(req: InitiateRequest) -> InitiateResponse:
    process_id = await attempts.sign_in(req)
    state = await attempts.outcome(process_id)
    if state is None:
        return InitiateResponse(processId=process_id, mfaRequired=True, mfaType="SMS")
    return InitiateResponse(mfaRequired=False, sessionState=state)


@router.post("/complete", response_model=CompleteResponse)
async def complete(req: CompleteRequest) -> CompleteResponse:
    typist = attempts.sign_ins.get(req.processId)
    attempt = attempts.items.get(req.processId)
    if typist is None or attempt is None or not attempt.live or not typist.wants_code:
        raise HTTPException(410, "AUTH_ATTEMPT_EXPIRED")
    typist.give_code(req.code)
    state = await attempts.outcome(req.processId)
    if state is None:
        # The attempt stays open: the member can type the code again.
        raise HTTPException(401, "INVALID_OTP")
    return CompleteResponse(sessionState=state)
