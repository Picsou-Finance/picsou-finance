"""The XTB app keeps the shared sidecar-key contract."""

import os
import unittest
from unittest.mock import patch

from fastapi.testclient import TestClient

from picsou_sidecar import KEY_HEADER, contract

import main


class SidecarAuthTest(contract.SidecarAuthContract):
    app = main.app


class InvalidBodyTest(unittest.TestCase):
    def test_an_invalid_body_or_session_uses_the_fixed_validation_envelope(self):
        with (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": "test-key"}),
            TestClient(main.app) as client,
        ):
            for state in ({}, "not json", "[]", '{"tgt": 1}', '{"tgt": "TGT-1; other=2"}', '{"tgt": "TGT-1\\r\\nX: y"}'):
                with self.subTest(state=state):
                    response = client.post("/accounts", json={"sessionState": state}, headers={KEY_HEADER: "test-key"})
                    self.assertEqual(response.status_code, 400)
                    self.assertEqual(response.json(), {"detail": "INVALID_DATA"})


if __name__ == "__main__":
    unittest.main()
