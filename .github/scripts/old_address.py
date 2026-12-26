"""Copies the published images and the Helm chart to the address they had before the repository moved.

A GHCR package stays with the account that published it when its repository is transferred, so every
install made before the move still pulls from there
(docs/decisions/2026-12-26-images-at-the-old-address.md).

  old_address.py NEW_OWNER OLD_OWNER REPOSITORY
      for example: old_address.py ghcr.io/picsou-finance ghcr.io/cloeille picsou-finance

Run it in a checkout with the full history. It takes the tags of the app one at a time and copies each
one for every image of its release, or for none: the app and its connectors must run the same version. It
copies only what differs, so running it again is safe and finishes a copy that stopped half way. It
never deletes a tag. Both addresses are read without signing in, as a user reads them: a package left
private at either one fails here. Writing uses `skopeo login`.
"""

from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import re
import subprocess
import sys

from sidecars import publish_matrix

# What no install outside `main` names: a commit's images, the layer caches (several GB) and the
# chart's pre-releases of `main`. Everything else is a release, a channel, or a release line.
NOT_COPIED = re.compile(r"^sha-|^buildcache-|-main\.")
VERSION = re.compile(r"\d+\.\d+\.\d+(-.+)?")
CONNECTOR = re.compile(r"services/([^/]+)/Dockerfile:ARG SIDECAR_BASE=picsou-sidecar-(\w+)")
ANONYMOUS = ("--no-creds", "--retry-times=3")


def run(*command):
    return subprocess.run(command, check=True, capture_output=True).stdout


def digest(reference):
    # --raw: the digest of the multi-platform index, and the only form that also reads a Helm chart.
    return hashlib.sha256(run("skopeo", "inspect", "--raw", *ANONYMOUS, f"docker://{reference}")).hexdigest()


def tags(package):
    listed = json.loads(run("skopeo", "list-tags", *ANONYMOUS, f"docker://{package}"))["Tags"]
    return [tag for tag in listed if not NOT_COPIED.search(tag)]


def images(app, tag):
    """The images published with this tag of the app, from the commit it was built from.

    Not from the checkout: `main` may have dropped a connector since, or have one with no image yet.
    """
    config = json.loads(run("skopeo", "inspect", "--config", *ANONYMOUS, f"docker://{app}:{tag}"))
    commit = config["config"]["Labels"]["org.opencontainers.image.revision"]
    found = run("git", "grep", "-E", "^ARG SIDECAR_BASE=", commit, "--", "services/*-auth/Dockerfile").decode()
    connectors = [{"service": service, "base": base} for service, base in CONNECTOR.findall(found)]
    return [entry["image"] for entry in publish_matrix(app, connectors)] + [
        f"{app}/sidecar-{base}" for base in sorted({connector["base"] for connector in connectors})]


def attempt(problem, action, *args):
    """The action's result, or None once its failure is reported."""
    try:
        return action(*args)
    except subprocess.CalledProcessError as error:
        reason = " ".join(error.stderr.decode(errors="replace").split())[-600:]
        print(f"::error::{problem} {reason}\n", end="")  # one write: several threads print
        return None


def write(source, target, expected):
    """Copies one tag of one package if it differs: "copied", "up to date", or None after a failure."""
    try:
        if digest(target) == expected:
            return "up to date"
    except subprocess.CalledProcessError:
        pass  # Not there yet, or private: the copy, or the check that follows it, says which.
    # --all takes every platform. --preserve-digests fails rather than rewrite a manifest: an install
    # that pins a digest must find the same one at both addresses.
    if attempt(f"{target} is not up to date:", run, "skopeo", "copy", "--all", "--preserve-digests",
               "--src-no-creds", "--retry-times=3", f"docker://{source}", f"docker://{target}") is None:
        return None
    # The account that wrote it can read it even when no one else can.
    if attempt(f"{target} is copied, but cannot be pulled. Is it public?", digest, target) is None:
        return None
    return "copied"


def main(new_owner, old_owner, repository):
    app, chart = f"{new_owner}/{repository}", f"{new_owner}/charts/picsou"
    unreadable = "cannot be pulled. Is it published and public?"
    done = {}

    def copy(tag, source, packages):
        """Copies `source` of every package as `tag`, or of none if one of them cannot be pulled."""
        digests = list(pool.map(lambda package: attempt(
            f"{tag} is not copied: {package}:{source} {unreadable}", digest, f"{package}:{source}"), packages))
        if None in digests:
            return False
        results = list(pool.map(lambda package, expected: write(
            f"{package}:{source}", f"{old_owner}{package.removeprefix(new_owner)}:{tag}", expected), packages, digests))
        print(f"{packages[0]}:{tag}: {results.count('copied')} of {len(packages)} packages copied")
        return None not in results

    with ThreadPoolExecutor(max_workers=8) as pool:
        app_tags = attempt(f"{app} {unreadable}", tags, app)
        if app_tags is None:
            return 1
        manifests = dict(zip(app_tags, pool.map(
            lambda tag: attempt(f"{app}:{tag} {unreadable}", digest, f"{app}:{tag}"), app_tags)))
        versions = {manifest: tag for tag, manifest in manifests.items() if manifest and VERSION.fullmatch(tag)}
        for tag, manifest in manifests.items():
            packages = manifest and attempt(f"{tag} is not copied: its list of images is unknown.", images, app, tag)
            # `latest` is copied from the version it names. An image that failed to build in a release
            # keeps the `latest` of the one before, and would be copied beside the newer app.
            done[tag] = bool(packages) and copy(tag, versions.get(manifest, tag), packages)

        chart_tags = attempt(f"{chart} {unreadable}", tags, chart)
        if chart_tags is None:
            return 1
        # The chart names the images of the new address, at both addresses: it was packaged for them. An
        # upgrade must not reach a cluster before it can pull every one of them.
        charts = []
        for tag in chart_tags:
            if not done.get(tag):
                print(f"::error::{chart}:{tag} is not copied: it waits for the images of {tag}")
            charts.append(bool(done.get(tag)) and copy(tag, tag, [chart]))
    return 0 if all(done.values()) and all(charts) else 1


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    sys.exit(main(*sys.argv[1:]))
