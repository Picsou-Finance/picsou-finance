# ADR: Releases are also copied to the images' old address

> Date: 2026-12-26
> Status: ✅ Active

## Context

The repository moved from the `Cloeille` account to the `Picsou-Finance` organization on 2026-12-26. GitHub
redirects the web pages, the API and git, so the desktop updater and the update notice keep working. It does
not redirect GHCR: a package belongs to the account that published it, stays there when the repository is
transferred, and the repository's workflows
[lose access to it](https://docs.github.com/en/packages/learn-github-packages/about-permissions-for-github-packages#about-repository-transfers).

`docker.yml` names the images after the repository, so it now publishes `ghcr.io/picsou-finance/…`. Every
Compose file and Helm release installed before the move names `ghcr.io/cloeille/…`. Without a copy, those
installs would stay on 1.3.17 with no error: `docker compose pull` succeeds and finds nothing new.

## Decision

1. **`ghcr.io/picsou-finance/…` is the address the project publishes to.** CI builds, tests and pushes there
   with its own `GITHUB_TOKEN`, as before the move. Nothing in that path knows about the old address.
2. **`old-address.yml` copies to `ghcr.io/cloeille/…`** after the CI run of a version tag, after each
   **Publish nightly**, and by hand. `old_address.py` compares the two addresses and copies the tags that
   differ, for the app, the demo, every connector, the shared bases and the Helm chart. It deletes nothing.
3. **It copies what an install names**: versions, release lines, `latest`, `stable` and `nightly`. The
   `sha-<short>` images, the layer caches and the chart's pre-releases of `main` stay at the new address.
4. **Writing uses the `OLD_GHCR_TOKEN` secret**, a classic token of the account that owns the old packages, with
   the `write:packages` scope alone. A missing or expired token fails the run and names what is out of date.
5. **The chart is copied last, and only when every image was.** It names the images of the new address.

## Alternatives considered

### Push both names from `docker.yml`

- **Pros**: both addresses move in the same minute, with no second workflow.
- **Cons**: an expired token for the old address would fail the release at the new one. Every build job would
  hold that token beside the build scripts it runs.

### Give the repository access to each old package

- **Pros**: no personal token.
- **Cons**: a setting to repeat by hand on about 25 packages, and again on each new connector. GitHub does not
  document it for a repository of another owner.

### Ask every install to change its address

- **Pros**: nothing to maintain.
- **Cons**: the installs that do not read the release notes stop receiving fixes, security ones included, and
  nothing tells them.

### Copy from the workflow run's own list of tags

- **Pros**: no comparison between the two addresses.
- **Cons**: a copy that failed would stay incomplete until someone rebuilt its list. Comparing makes any later
  run finish the work of the ones that failed.

## Reasoning

The old address must never be able to block or alter a release. A separate workflow that reads what is already
public gives that, and reading without signing in also proves that a user can pull the new packages.

## Trade-offs accepted

- The old address follows a few minutes after the new one, once the whole run has ended. A tag's CI run also builds the
  desktop apps, so those minutes include them.
- One personal token has to be renewed when it expires.
- `sha-<short>` images and the chart's `--devel` channel no longer move at the old address.

## Consequences

- A new package is private until its owner makes it public, once at each address
  ([how to check](../features/docker-deployment.md#two-addresses-since-the-move)).
- The Compose files, the chart's defaults and the documentation still name the old address. They change once a
  release exists at the new one.
- Retiring the old address is deleting `old-address.yml`, `old_address.py` and `test_old_address.py`, then the
  secret. The maintainers decide when.
- `.github/tests/test_old_address.py` runs the script against a fake registry and checks which runs start it.
