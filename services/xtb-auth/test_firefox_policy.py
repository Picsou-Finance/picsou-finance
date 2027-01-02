"""The Firefox policy file and the Dockerfile lines that make it binding for the `xtb` user."""

import json
import re
import unittest
from pathlib import Path
from urllib.parse import urlparse

from remote import START_URL

HERE = Path(__file__).parent


def _matches(pattern: str, url: str) -> bool:
    """The `https://*.host/*` subset of Firefox match patterns: `*.host` is the host and its subdomains."""
    scheme, _, rest = pattern.partition("://")
    host = rest.split("/", 1)[0]
    parsed = urlparse(url)
    hostname = parsed.hostname or ""
    if parsed.scheme != scheme:
        return False
    return hostname == host[2:] or hostname.endswith(host[1:]) if host.startswith("*.") else hostname == host


class FirefoxPolicyTest(unittest.TestCase):
    def setUp(self):
        self.policies = json.loads((HERE / "firefox-policies.json").read_text(encoding="utf-8"))["policies"]
        self.dockerfile = (HERE / "Dockerfile").read_text(encoding="utf-8")

    def test_the_doors_to_another_profile_are_closed(self):
        for name in ("DisableDeveloperTools", "BlockAboutConfig", "BlockAboutProfiles", "BlockAboutAddons", "DisableProfileImport"):
            with self.subTest(policy=name):
                self.assertIs(self.policies[name], True)
        for name in ("PasswordManagerEnabled", "AllowFileSelectionDialogs"):
            with self.subTest(policy=name):
                self.assertIs(self.policies[name], False)

    def test_websites_are_an_allow_list_of_the_xtb_domains(self):
        site_filter = self.policies["WebsiteFilter"]
        self.assertEqual(site_filter["Block"], ["<all_urls>"])
        for url, allowed in (
            (START_URL, True),
            ("https://xcontainer.xtb.com/", True),
            ("file:///etc/passwd", False),
            ("http://10.0.0.1/", False),
            ("https://example.com/", False),
            ("https://xtb.com.evil.test/", False),
            ("https://notxtb.com/", False),
        ):
            with self.subTest(url=url):
                self.assertIs(any(_matches(pattern, url) for pattern in site_filter["Exceptions"]), allowed)

    def test_the_dockerfile_installs_the_policy_root_owned_readable_and_not_writable(self):
        copy = re.search(r"^COPY --chown=root:root --chmod=(\d+) firefox-policies\.json /etc/firefox/policies/policies\.json$", self.dockerfile, re.M)
        assert copy is not None, "the Dockerfile does not install firefox-policies.json"
        self.assertEqual(int(copy[1], 8) & 0o022, 0, "group or others can write the policy file")
        self.assertLess(copy.start(), self.dockerfile.index("USER xtb"), "the copy must run as root")
        made = re.search(r"^RUN install -d -m (\d+) .*/etc/firefox/policies\b", self.dockerfile, re.M)
        assert made is not None, "the policies directory is not created explicitly"
        self.assertEqual(int(made[1], 8) & 0o055, 0o055, "the directory is not readable and traversable by others")
        self.assertLess(made.start(), copy.start())


class WiringTest(unittest.TestCase):
    def test_the_process_is_hardened_before_it_serves_and_every_module_is_shipped(self):
        source = (HERE / "main.py").read_text(encoding="utf-8")
        self.assertLess(source.index("hardening.make_undumpable()"), source.index("app = create_app("))
        dockerfile = (HERE / "Dockerfile").read_text(encoding="utf-8")
        shipped = re.search(r"^COPY --chown=xtb:xtb (.+) \./$", dockerfile, re.M)
        assert shipped is not None
        modules = {path.name for path in HERE.glob("*.py") if not path.name.startswith("test_")}
        self.assertEqual(set(shipped[1].split()), modules)


if __name__ == "__main__":
    unittest.main()
