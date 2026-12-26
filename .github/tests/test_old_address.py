"""The copy of the published images to the address they had before the repository moved."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import yaml

import test_sidecar_workflows as workflows

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / ".github/scripts/old_address.py"
WORKFLOW = ROOT / ".github/workflows/old-address.yml"
NEW, OLD = "ghcr.io/new-owner", "ghcr.io/old-owner"

# A registry in a JSON file, {package: {tag: manifest}}, behind the four skopeo commands in use.
SKOPEO = '''#!{python}
import fcntl, json, os, sys
args = sys.argv[1:]
with open(os.environ["REGISTRY_FILE"], "r+") as file:
    fcntl.flock(file, fcntl.LOCK_EX)  # packages are copied in parallel
    state = json.load(file)
    state["calls"].append(args)
    names = [a.removeprefix("docker://") for a in args if a.startswith("docker://")]
    answer = None
    if args[0] == "list-tags":
        if names[0] in state["packages"]:
            answer = json.dumps({{"Tags": list(state["packages"][names[0]])}})
    elif args[0] == "inspect":
        package, tag = names[0].rsplit(":", 1)
        answer = state["packages"].get(package, {{}}).get(tag)
    elif args[0] == "copy":
        (source, tag), (target, target_tag) = (name.rsplit(":", 1) for name in names)
        if target not in state["read_only"]:
            state["packages"].setdefault(target, {{}})[target_tag] = state["packages"][source][tag]
            answer = ""
    file.seek(0); file.truncate(); json.dump(state, file)
if answer is None:
    sys.exit("denied")
print(answer, end="")
'''


def published():
    """Every package docker.yml publishes, from the matrix it builds; the chart is last."""
    images = json.loads(workflows._sidecars("--publish", env={"GITHUB_REPOSITORY": f"{NEW}/app"}))
    return [*(entry["image"] for entry in images),
            *(f"{NEW}/app/sidecar-{base}" for base in ("camoufox", "chromium", "python")), f"{NEW}/charts/picsou"]


def old(package):
    return package.replace(NEW, OLD)


class OldAddressTest(unittest.TestCase):
    def setUp(self):
        self.packages = {package: {"1.4.0": "release 1.4.0", "latest": "release 1.4.0"} for package in published()}
        self.read_only = []

    def run_copy(self):
        """Runs the script on the registry, keeps what it leaves there; returns (result, skopeo calls)."""
        with tempfile.TemporaryDirectory() as directory:
            registry, skopeo = Path(directory) / "registry.json", Path(directory) / "skopeo"
            registry.write_text(json.dumps({"packages": self.packages, "read_only": self.read_only, "calls": []}))
            skopeo.write_text(SKOPEO.format(python=sys.executable))
            skopeo.chmod(0o755)
            result = subprocess.run(
                [sys.executable, str(SCRIPT), NEW, OLD, "app"], capture_output=True, text=True,
                env={**os.environ, "PATH": f"{directory}{os.pathsep}{os.environ['PATH']}",
                     "REGISTRY_FILE": str(registry)})
            state = json.loads(registry.read_text())
            self.packages = state["packages"]
            return result, state["calls"]

    def test_every_published_package_reaches_the_old_address(self):
        result, _ = self.run_copy()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        for package in published():
            with self.subTest(package=package):
                self.assertEqual(self.packages[old(package)], self.packages[package])

    def test_only_what_an_install_names_is_copied(self):
        app = f"{NEW}/app"
        self.packages[app] |= {tag: tag for tag in (
            "1.4", "1", "stable", "nightly", "1.5.0-rc.1", "sha-0123456", "buildcache-app-amd64")}
        self.packages[f"{NEW}/charts/picsou"]["1.4.1-main.20261226000000.g0123456"] = "main"
        self.assertEqual(self.run_copy()[0].returncode, 0)
        self.assertEqual(set(self.packages[old(app)]),
                         {"1.4.0", "1.4", "1", "latest", "stable", "nightly", "1.5.0-rc.1"})
        self.assertEqual(set(self.packages[f"{OLD}/charts/picsou"]), {"1.4.0", "latest"})

    def test_a_second_run_copies_only_what_moved_and_keeps_older_versions(self):
        app = f"{NEW}/app"
        self.packages[old(app)] = {"1.3.0": "release 1.3.0", "latest": "release 1.3.0"}
        self.run_copy()
        self.assertEqual(self.packages[old(app)],
                         {"1.3.0": "release 1.3.0", "1.4.0": "release 1.4.0", "latest": "release 1.4.0"})
        self.packages[app] |= {"1.4.1": "release 1.4.1", "latest": "release 1.4.1"}
        result, calls = self.run_copy()
        self.assertEqual(result.returncode, 0, result.stdout)
        copied = [call[-1] for call in calls if call[0] == "copy"]
        self.assertEqual(sorted(copied), [f"docker://{old(app)}:1.4.1", f"docker://{old(app)}:latest"])

    def test_one_failing_image_fails_the_run_and_holds_back_only_the_chart(self):
        missing, refused = f"{NEW}/app/amex-auth", f"{NEW}/app/tr-auth"
        del self.packages[missing]
        self.read_only = [old(refused)]
        result, _ = self.run_copy()
        self.assertEqual(result.returncode, 1)
        errors = [line for line in result.stdout.splitlines() if line.startswith("::error::")]
        self.assertEqual(len(errors), 3, result.stdout)
        self.assertIn(f"Is {missing} published and public?", errors[0])
        self.assertIn(f"{old(refused)} is not up to date: skopeo copy failed. denied", errors[1])
        self.assertIn(f"{OLD}/charts/picsou", errors[2])
        self.assertEqual({package for package in published() if old(package) not in self.packages},
                         {missing, refused, f"{NEW}/charts/picsou"})

    def test_a_copy_keeps_every_platform_and_the_digest_and_reads_the_new_address_as_a_user_would(self):
        _, calls = self.run_copy()
        for call in calls:
            with self.subTest(call=call):
                if call[0] == "copy":
                    self.assertLessEqual({"--all", "--preserve-digests", "--src-no-creds"}, set(call))
                elif NEW in call[-1]:
                    self.assertIn("--no-creds", call)


class OldAddressWorkflowTest(unittest.TestCase):
    def setUp(self):
        self.workflow = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))
        self.job = self.workflow["jobs"]["copy"]

    def runs(self, run=None, repository="Picsou-Finance/picsou-finance", event="workflow_run"):
        return bool(workflows._eval_gha_expr(self.job["if"], {"github": {
            "repository": repository, "event_name": event, "event": {"workflow_run": run or {}}}}))

    def test_it_follows_releases_and_nightlies_only(self):
        def ci(event, ref):
            return {"path": ".github/workflows/ci.yml", "event": event, "head_branch": ref}

        nightly = {"path": ".github/workflows/nightly.yml", "event": "workflow_dispatch", "head_branch": "main"}
        for run, expected in ((ci("push", "1.4.0"), True), (ci("push", "v1.4.0"), True), (nightly, True),
                              (ci("push", "main"), False), (ci("push", "release/1.4"), False),
                              (ci("schedule", "main"), False),
                              # A fork names its branch as it likes: the event decides, not the name.
                              (ci("pull_request", "1.4.0"), False)):
            with self.subTest(run=run):
                self.assertIs(self.runs(run), expected)
                self.assertFalse(self.runs(run, repository="someone/picsou-finance"))
        self.assertTrue(self.runs(event="workflow_dispatch"))
        self.assertFalse(self.runs(event="workflow_dispatch", repository="someone/picsou-finance"))

    def test_the_workflows_it_follows_exist_under_these_names(self):
        # `workflow_run` matches the display name: renaming one of them would silently stop the copy.
        followed = self.workflow.get("on", self.workflow.get(True))["workflow_run"]["workflows"]
        self.assertEqual(followed, [workflows._load(path)["name"] for path in (
            workflows.CI_WORKFLOW, workflows.NIGHTLY_WORKFLOW)])

    def test_a_skipped_run_never_replaces_a_waiting_copy(self):
        # A workflow-level group is entered before the job's `if`, by every CI run that ends.
        self.assertNotIn("concurrency", self.workflow)
        self.assertEqual(self.job["concurrency"], {"group": "old-address", "cancel-in-progress": False})

    def test_the_token_never_meets_code_from_another_branch(self):
        checkout = next(step for step in self.job["steps"] if step.get("uses", "").startswith("actions/checkout@"))
        self.assertNotIn("ref", checkout["with"])
        self.assertNotIn("repository", checkout["with"])

    def test_signing_in_needs_the_secret_and_keeps_it_off_the_command_line(self):
        step = next(step for step in self.job["steps"] if "TOKEN" in step.get("env", {}))
        self.assertEqual(step["env"], {"TOKEN": "${{ secrets.OLD_GHCR_TOKEN }}"})
        with tempfile.TemporaryDirectory() as directory:
            log, skopeo = Path(directory) / "log", Path(directory) / "skopeo"
            skopeo.write_text(f'#!/bin/sh\necho "$*" >> "{log}"\necho "stdin $(cat)" >> "{log}"\n')
            skopeo.chmod(0o755)
            for token, expected in (("", 1), ("fake-token", 0)):
                with self.subTest(token=token):
                    result = subprocess.run(
                        ["bash", "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", step["run"]],
                        env={"PATH": f"{directory}{os.pathsep}{os.environ['PATH']}", "TOKEN": token,
                             **self.job["env"]}, capture_output=True, text=True)
                    self.assertEqual(result.returncode, expected, result.stderr)
                    if not token:
                        self.assertIn("::error::The OLD_GHCR_TOKEN secret is missing", result.stdout)
                        self.assertFalse(log.exists())
            self.assertEqual(log.read_text().splitlines(), [
                "login ghcr.io --username cloeille --password-stdin", "stdin fake-token"])


if __name__ == "__main__":
    unittest.main()
