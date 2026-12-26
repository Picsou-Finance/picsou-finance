"""Copies the published images and the Helm chart to the address they had before the repository moved.

A GHCR package stays with the account that published it when its repository is transferred, so every
install made before the move still pulls from there
(docs/decisions/2026-12-26-images-at-the-old-address.md).

  old_address.py NEW_OWNER OLD_OWNER REPOSITORY
      for example: old_address.py ghcr.io/picsou-finance ghcr.io/cloeille picsou-finance

It compares the two addresses and copies what differs, so running it again is safe and finishes a copy
that stopped half way. It never deletes a tag. The new address is read without signing in: a package
left private there fails here before a user meets it. Writing uses `skopeo login`.
"""

from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import re
import subprocess
import sys

from sidecars import inventory, publish_matrix

# What no install outside `main` names: a commit's images, the layer caches (several GB) and the
# chart's pre-releases of `main`. Everything else is a release, a channel, or a release line.
NOT_COPIED = re.compile(r"^sha-|^buildcache-|-main\.")


def packages(owner, repository):
    """Every package that docker.yml publishes, in an order that does not depend on the owner."""
    root = f"{owner}/{repository}"
    bases = sorted({sidecar["base"] for sidecar in inventory()})
    return [
        *(entry["image"] for entry in publish_matrix(root)),
        *(f"{root}/sidecar-{base}" for base in bases),
        f"{owner}/charts/picsou",
    ]


def skopeo(*args):
    return subprocess.run(["skopeo", *args], check=True, capture_output=True).stdout


def digest(reference, *options):
    # --raw: the digest of the multi-platform index, and the only form that also reads a Helm chart.
    return hashlib.sha256(skopeo("inspect", "--raw", *options, f"docker://{reference}")).hexdigest()


def old_digest(reference):
    try:
        return digest(reference)
    except subprocess.CalledProcessError:
        return None  # Not there yet, or unreadable: the copy then succeeds or reports the reason.


def copy(new, old):
    """Copies the tags of one package that differ; returns their names."""
    listed = json.loads(skopeo("list-tags", "--no-creds", "--retry-times=3", f"docker://{new}"))["Tags"]
    copied = []
    for tag in listed:
        if NOT_COPIED.search(tag):
            continue
        if digest(f"{new}:{tag}", "--no-creds", "--retry-times=3") == old_digest(f"{old}:{tag}"):
            continue
        # --all takes every platform. --preserve-digests fails rather than rewrite a manifest: an
        # install that pins a digest must find the same one at both addresses.
        skopeo("copy", "--all", "--preserve-digests", "--src-no-creds", "--retry-times=3",
               f"docker://{new}:{tag}", f"docker://{old}:{tag}")
        copied.append(tag)
    return copied


def report(new, old, copied):
    """Prints what happened to one package; `copied` returns its tags. False when it failed."""
    try:
        print(f"{old}: {', '.join(copied()) or 'up to date'}")
        return True
    except subprocess.CalledProcessError as error:
        reason = " ".join(error.stderr.decode(errors="replace").split())[-600:]
        hint = f" Is {new} published and public?" if error.cmd[1] == "list-tags" else ""
        print(f"::error::{old} is not up to date: skopeo {error.cmd[1]} failed.{hint} {reason}")
        return False


def main(new_owner, old_owner, repository):
    *images, chart = zip(packages(new_owner, repository), packages(old_owner, repository))
    with ThreadPoolExecutor(max_workers=8) as pool:
        jobs = [(new, old, pool.submit(copy, new, old)) for new, old in images]
        # A list, not a generator: one package that fails must not keep the others from the installs
        # that wait for them.
        done = [report(new, old, job.result) for new, old, job in jobs]
    # The chart names the images of the new address, at both addresses: it was packaged for them. An
    # upgrade must not reach a cluster before it can pull every one of them.
    if not all(done):
        print(f"::error::{chart[1]} waits for the images above")
        return 1
    return 0 if report(*chart, lambda: copy(*chart)) else 1


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    sys.exit(main(*sys.argv[1:]))
