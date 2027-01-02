"""The typist against a scripted XTB page: what it types, where, and what each outcome becomes.

No Firefox and no network. The credentials, the code and the tickets are synthetic.
"""

import asyncio
import unittest
from contextlib import ExitStack
from unittest.mock import patch

from fastapi.testclient import TestClient
from picsou_sidecar import KEY_HEADER
from picsou_sidecar.remote_browser import attempts as shared
from picsou_sidecar.remote_browser import rfb

import main
import remote
import signin
from test_remote import TICKET, SignInTestCase, write_session_store

APP = "https://xstation5.xtb.com/"
LOGIN, PASSWORD, CODE = "member@example.com", "S3cr3t-unique-9b1c", "123456"


def element(element_id, role="push button", name="", document=APP, **extra):
    return {"role": role, "id": element_id, "name": name, "document": document, "checked": False, "x": 1, "y": 1, **extra}


FORM = [element("login", "entry"), element("password", "password text")]
CODE_PAGE = [element("otpCode", "entry"), element("2faLoginOtpVerifyButton")]
CHOICE = [element("2faAddToTrustedButton"), element("2faOneTimeAccessButton")]
DEVICE = [element("deviceName", "entry"), element("agreement", "check box"), element("2faAddDeviceButton"),
          element("2faLoginBackToPathSelectionButton")]
ADDED = [element("2faAddToTrustedConfirmButton")]


def error(text):
    return element("", "error text", text)


class Xtb:
    """The page and the VNC client in one: a click or an Enter key moves to the page `steps` names."""

    def __init__(self, page, steps):
        self.page, self.steps = page, steps
        self.typed, self.clicked = [], []

    async def scan(self, _display):
        for index, item in enumerate(self.page):
            item["x"] = index
        return {"elements": [dict(e) for e in self.page]}

    async def connect(self, _path):
        return self

    def _go(self, event):
        step = self.steps.get(event)
        if step is not None:
            self.page = step() if callable(step) else step

    async def click(self, x, _y):
        target = self.page[x]
        self.clicked.append(target["id"] or target["name"])
        if target["role"] == "push button":
            self._go(target["id"] or target["name"])

    async def select_all(self):
        pass

    async def type_text(self, text):
        self.typed.append((self.clicked[-1], text))

    async def key_tap(self, symbol):
        assert symbol == rfb.KEY_ENTER
        self._go(self.typed[-1][1])

    async def close(self):
        pass


class TypistTest(SignInTestCase):
    async def asyncSetUp(self):
        await super().asyncSetUp()
        patches = ExitStack()
        for name in ("SCAN_POLL_SECONDS", "SETTLE_SECONDS", "FOCUS_SETTLE_SECONDS"):
            patches.enter_context(patch.object(signin, name, 0.01))
        patches.enter_context(patch.object(signin, "OUTCOME_WAIT_SECONDS", 0.5))
        patches.enter_context(patch.object(remote, "OUTCOME_POLL_SECONDS", 0.01))
        patches.enter_context(patch.object(remote, "attempts", self.attempts))
        self.addCleanup(patches.close)

    def signed_in(self):
        write_session_store(self.attempts.profile_dir("member-1"), cookies=[("CASTGT", TICKET, ".xtb.com")])
        return []

    def page(self, first, **steps):
        self.xtb = Xtb(first, steps)
        self.attempts.scan, self.attempts.connect = self.xtb.scan, self.xtb.connect
        return self.xtb

    async def initiate(self, **options):
        request = remote.InitiateRequest(profileKey="member-1", login=LOGIN, password=PASSWORD, **options)
        async with asyncio.timeout(5):
            return await remote.initiate(request)

    async def complete(self, process_id, code=CODE):
        async with asyncio.timeout(5):
            return await remote.complete(remote.CompleteRequest(processId=process_id, code=code))

    async def failure(self, call):
        with self.assertRaises(remote.HTTPException) as caught:
            await call
        return caught.exception.status_code, caught.exception.detail

    async def test_the_credentials_are_typed_after_the_firefox_notice_and_open_a_session(self):
        notice = [element("", name="Continue", document=None), *FORM]
        xtb = self.page(notice, Continue=FORM, **{PASSWORD: self.signed_in})
        answer = await self.initiate()
        self.assertFalse(answer.mfaRequired)
        self.assertIn(TICKET, answer.sessionState)
        self.assertEqual(xtb.typed, [("login", LOGIN), ("password", PASSWORD)])

    async def test_nothing_is_typed_on_another_site(self):
        with patch.object(signin, "FORM_WAIT_SECONDS", 0.05):
            for document in (None, "http://xstation5.xtb.com/", "https://xstation5.xtb.com.evil.test/"):
                self.display.stopped = 0
                xtb = self.page([dict(e, document=document) for e in FORM])
                self.assertEqual(await self.failure(self.initiate()), (503, "UPSTREAM_UNAVAILABLE"))
                self.assertEqual(xtb.typed, [])

    async def test_a_code_then_the_trusted_browser(self):
        xtb = self.page(FORM, **{
            PASSWORD: [element("", name="Démarrer")], "Démarrer": CODE_PAGE, CODE: CHOICE,
            "2faAddToTrustedButton": DEVICE, "2faAddDeviceButton": ADDED, "2faAddToTrustedConfirmButton": self.signed_in,
        })
        pending = await self.initiate(trust=True)
        self.assertEqual((pending.mfaRequired, pending.mfaType, pending.sessionState), (True, "SMS", None))
        self.assertIn(TICKET, (await self.complete(pending.processId)).sessionState)
        self.assertEqual(xtb.typed[2:], [("otpCode", CODE), ("deviceName", "Picsou")])
        self.assertIn("agreement", xtb.clicked)

    async def test_the_browser_is_not_added_unless_asked(self):
        xtb = self.page(FORM, **{PASSWORD: CODE_PAGE, CODE: CHOICE, "2faOneTimeAccessButton": self.signed_in})
        pending = await self.initiate()
        await self.complete(pending.processId)
        self.assertNotIn("2faAddToTrustedButton", xtb.clicked)

    async def test_a_browser_xtb_does_not_add_still_signs_in(self):
        xtb = self.page(FORM, **{
            PASSWORD: CODE_PAGE, CODE: CHOICE, "2faAddToTrustedButton": DEVICE,
            "2faLoginBackToPathSelectionButton": CHOICE, "2faOneTimeAccessButton": self.signed_in,
        })
        pending = await self.initiate(trust=True)
        await self.complete(pending.processId)
        self.assertEqual(xtb.clicked.count("2faAddDeviceButton"), signin.DEVICE_TRIES)

    async def test_the_ticket_waits_until_the_browser_is_added(self):
        def early():
            self.signed_in()
            return CHOICE

        xtb = self.page(FORM, **{
            PASSWORD: CODE_PAGE, CODE: early, "2faAddToTrustedButton": DEVICE, "2faAddDeviceButton": ADDED,
            "2faAddToTrustedConfirmButton": [],
        })
        pending = await self.initiate(trust=True)
        await self.complete(pending.processId)
        self.assertIn("2faAddToTrustedConfirmButton", xtb.clicked)

    async def test_a_wrong_code_can_be_typed_again(self):
        self.page(FORM, **{PASSWORD: CODE_PAGE, "000000": [*CODE_PAGE, error("Code incorrect")], CODE: self.signed_in})
        pending = await self.initiate()
        self.assertEqual(await self.failure(self.complete(pending.processId, "000000")), (401, "INVALID_OTP"))
        self.assertIn(TICKET, (await self.complete(pending.processId)).sessionState)

    async def test_what_xtb_refuses_or_leaves_unanswered(self):
        wrong = [*FORM, error("L’adresse e-mail ou le mot de passe est incorrect.")]
        for after, unattended, expected in (
            (wrong, False, (401, "INVALID_CREDENTIALS")),
            (wrong, True, (401, "INVALID_CREDENTIALS")),
            ([*FORM, error("Réessayez plus tard.")], False, (503, "UPSTREAM_UNAVAILABLE")),
            # Stored credentials are not typed again on their own after an answer nobody recognised.
            ([*FORM, error("Réessayez plus tard.")], True, (401, "SESSION_EXPIRED")),
            ([], False, (503, "UPSTREAM_UNAVAILABLE")),
            ([], True, (401, "SESSION_EXPIRED")),
            (CODE_PAGE, True, (401, "SESSION_EXPIRED")),
        ):
            with self.subTest(after=[e["id"] for e in after], unattended=unattended):
                # The previous attempt stopped the one fake display.
                self.display.stopped = 0
                self.page(FORM, **{PASSWORD: after})
                self.assertEqual(await self.failure(self.initiate(unattended=unattended)), expected)

    async def test_the_ticket_of_an_earlier_session_does_not_stop_the_typing(self):
        write_session_store(self.attempts.profile_dir("member-1"), cookies=[("CASTGT", "TGT-0-old", ".xtb.com")])
        self.refused.add("TGT-0-old")
        xtb = self.page(FORM, **{PASSWORD: self.signed_in})
        self.assertIn(TICKET, (await self.initiate(unattended=True)).sessionState)
        self.assertEqual(len(xtb.typed), 2)
        self.assertEqual(len(self.calls), 2, "a refused ticket is checked once")

    async def test_the_secrets_are_dropped_and_never_logged(self):
        with self.assertLogs(level="INFO") as logs:
            self.page(FORM, **{PASSWORD: CODE_PAGE, CODE: self.signed_in})
            pending = await self.initiate()
            typist = self.attempts.sign_ins[pending.processId]
            self.assertEqual(typist._credentials, [])
            await self.complete(pending.processId)
        for secret in (LOGIN, PASSWORD, CODE, TICKET):
            self.assertNotIn(secret, "\n".join(logs.output))
        self.assertIsNone(typist._code)

    async def test_a_code_for_an_unknown_or_finished_attempt_is_refused(self):
        self.assertEqual(await self.failure(self.complete("nope")), (410, "AUTH_ATTEMPT_EXPIRED"))
        self.page(FORM, **{PASSWORD: CODE_PAGE})
        pending = await self.initiate()
        await self.attempts.cancel(pending.processId)
        self.assertEqual(await self.failure(self.complete(pending.processId)), (410, "AUTH_ATTEMPT_EXPIRED"))


class RequestTest(unittest.TestCase):
    def test_a_control_character_or_a_malformed_code_is_refused_without_an_echo(self):
        body = {"profileKey": "member-1", "login": LOGIN, "password": f"{PASSWORD}\t"}
        with patch.dict("os.environ", {"APP_SIDECAR_API_KEY": "test-key"}), TestClient(main.app) as client:
            for path, sent in (("initiate", body), ("complete", {"processId": "p", "code": "12 34"})):
                response = client.post(f"/remote/{path}", json=sent, headers={KEY_HEADER: "test-key"})
                self.assertEqual((response.status_code, response.json()), (400, {"detail": "INVALID_DATA"}))


if __name__ == "__main__":
    unittest.main()
