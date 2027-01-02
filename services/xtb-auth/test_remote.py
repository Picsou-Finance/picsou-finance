"""XTB's wiring of the shared remote-browser login: the ticket cookie, and the check that proves it.

The attempt lifecycle and the display are tested in services/base. No real Firefox starts here,
and every ticket is synthetic.
"""

import asyncio
import json
import os
import tempfile
import unittest
from unittest.mock import patch

import httpx
from fastapi import HTTPException
from picsou_sidecar.remote_browser import attempts as shared
from picsou_sidecar.remote_browser import firefox_profile as fp

import remote
import session

APP = "https://xstation5.xtb.com/"
TICKET = "TGT-1-synthetic"


def write_session_store(profile, url=APP, cookies=()):
    """A session store as Firefox writes it: one LZ4 block of literals is enough for the reader."""
    data = json.dumps({
        "selectedWindow": 1,
        "windows": [{"selected": 1, "tabs": [{"index": 1, "entries": [{"url": url}]}]}],
        "cookies": [{"name": n, "value": v, "host": h, "path": "/", "secure": True, "httponly": True} for n, v, h in cookies],
    }).encode()
    token = bytearray([min(len(data), 15) << 4])
    if len(data) >= 15:
        rest = len(data) - 15
        token += b"\xff" * (rest // 255) + bytes([rest % 255])
    path = os.path.join(profile, fp.SESSION_RELATIVE_PATH)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as handle:
        handle.write(fp.MOZLZ4_MAGIC + len(data).to_bytes(4, "little") + bytes(token) + data)


class FakeDisplay:
    socket_path = "/nonexistent/vnc.sock"
    stopped = 0

    def alive(self):
        return not self.stopped

    async def stop(self):
        self.stopped += 1


def cas(status=201, body=None, calls=None, refused=()):
    def handler(request):
        if calls is not None:
            calls.append(request)
        if json.loads(request.content)["tgt"] in refused:
            return httpx.Response(404, json={})
        return httpx.Response(status, json={"serviceTicket": "ST-1-synthetic"} if body is None else body)
    return httpx.MockTransport(handler)


class ServiceTicketTest(unittest.IsolatedAsyncioTestCase):
    async def test_the_ticket_buys_a_service_ticket_for_the_data_socket(self):
        calls = []
        self.assertEqual(await session.service_ticket(TICKET, cas(calls=calls)), "ST-1-synthetic")
        self.assertEqual(str(calls[0].url), "https://xstation.xtb.com/signon/v2/serviceTicket")
        self.assertEqual(json.loads(calls[0].content), {"tgt": TICKET, "service": "xapi5"})
        self.assertEqual(calls[0].headers["cookie"], f"CASTGT={TICKET}; CASTGC={TICKET}")

    async def test_only_a_dropped_ticket_asks_the_member_to_sign_in_again(self):
        for status, body, expected in (
            (401, {}, (401, "SESSION_EXPIRED")),
            (404, {}, (401, "SESSION_EXPIRED")),
            (400, {"error": "INVALID_TICKET"}, (401, "SESSION_EXPIRED")),
            (403, {}, (503, "UPSTREAM_UNAVAILABLE")),
            (429, {}, (503, "UPSTREAM_UNAVAILABLE")),
            (500, {}, (503, "UPSTREAM_UNAVAILABLE")),
            (200, {}, (502, "UPSTREAM_FORMAT_CHANGED")),
            (200, {"serviceTicket": "<html>"}, (502, "UPSTREAM_FORMAT_CHANGED")),
        ):
            with self.subTest(status=status, body=body), self.assertRaises(HTTPException) as caught:
                await session.service_ticket(TICKET, cas(status, body))
            self.assertEqual((caught.exception.status_code, caught.exception.detail), expected)


class TicketCookieTest(unittest.TestCase):
    def test_only_a_well_formed_ticket_of_an_xtb_host_counts(self):
        for name, value, host, expected in (
            ("CASTGT", TICKET, ".xtb.com", TICKET),
            ("CASTGC", TICKET, "xstation.xtb.com", TICKET),
            ("CASTGT", "", ".xtb.com", None),
            ("CASTGT", "TGT-1; x=y", ".xtb.com", None),
            ("hasTgt", "true", ".xtb.com", None),
            ("CASTGT", TICKET, "xtb.com.evil.test", None),
        ):
            with self.subTest(name=name, value=value, host=host), tempfile.TemporaryDirectory() as profile:
                write_session_store(profile, cookies=[(name, value, host)])
                self.assertEqual(session.ticket_from_cookies(remote.xtb_cookies(profile)), expected)


class SignInTestCase(unittest.IsolatedAsyncioTestCase):
    """XTB's attempts over a fake display and a fake ticket service that refuses the tickets in `refused`."""

    async def asyncSetUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        for target in (
            patch.dict(os.environ, {"XTB_PROFILES_DIR": root.name}),
            patch.object(shared, "POLL_SECONDS", 0.01),
            patch.object(shared, "FETCH_RETRY_SECONDS", 0.02),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.display = FakeDisplay()

        async def launcher(*_args, **_kwargs):
            return self.display

        self.calls, self.refused = [], set()
        self.attempts = remote.Attempts()
        self.attempts.launcher = launcher
        self.attempts.transport = cas(calls=self.calls, refused=self.refused)
        self.addAsyncCleanup(self.attempts.close_all)


class LoginTest(SignInTestCase):
    async def asyncSetUp(self):
        await super().asyncSetUp()
        self.attempt = await self.attempts.start("member-1", 412, 860)
        self.profile = self.attempts.profile_dir("member-1")

    async def until(self, wanted):
        async with asyncio.timeout(3):
            while (body := await self.attempts.status(self.attempt.process_id))["status"] != wanted:
                await asyncio.sleep(0.01)
        return body

    async def test_the_open_page_alone_is_not_a_login(self):
        write_session_store(self.profile)
        await asyncio.sleep(0.1)
        self.assertEqual(await self.attempts.status(self.attempt.process_id), {"status": "WAITING_LOGIN"})
        self.assertEqual(self.calls, [])

    async def test_the_ticket_cookie_ends_the_login_and_becomes_the_session(self):
        write_session_store(self.profile, cookies=[("CASTGT", TICKET, ".xtb.com")])
        body = await self.until("DONE")
        self.assertEqual(json.loads(body["sessionState"]), {"tgt": TICKET})
        self.assertEqual(session.restore(body["sessionState"]), TICKET)
        self.assertEqual(self.display.stopped, 1)

    async def test_a_ticket_of_an_earlier_login_waits_for_the_new_one(self):
        self.attempts.transport = cas(404, {}, self.calls)
        write_session_store(self.profile, cookies=[("CASTGT", "TGT-0-old", ".xtb.com")])
        async with asyncio.timeout(3):
            while len(self.calls) < 2:
                await asyncio.sleep(0.01)
        self.assertEqual(self.display.stopped, 0)
        self.attempts.transport = cas()
        write_session_store(self.profile, cookies=[("CASTGT", TICKET, ".xtb.com")])
        self.assertEqual(json.loads((await self.until("DONE"))["sessionState"]), {"tgt": TICKET})

    async def test_an_answer_xtb_never_gave_before_ends_the_attempt(self):
        self.attempts.transport = cas(200, {})
        write_session_store(self.profile, cookies=[("CASTGT", TICKET, ".xtb.com")])
        self.assertEqual((await self.until("FAILED"))["errorCode"], "UPSTREAM_FORMAT_CHANGED")


if __name__ == "__main__":
    unittest.main()
