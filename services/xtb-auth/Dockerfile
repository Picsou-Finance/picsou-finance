ARG SIDECAR_BASE=picsou-sidecar-python
FROM ${SIDECAR_BASE}

# A plain Firefox on a VNC display, as for AMEX and Revolut
# (docs/decisions/2026-11-26-amex-remote-browser-login.md).
# Xvnc is the display and the VNC server in one process. No Xvfb, no Camoufox, no automation driver.
# dbus, at-spi2-core and python3-gi (Debian's /usr/bin/python3) read field positions from Firefox's
# accessibility tree, like a screen reader; the sign-in is typed over VNC.
# Mozilla's own Firefox release, not Debian's ESR; its signing key is checked against
# Mozilla's published fingerprint before use.
ARG MOZILLA_KEY_FINGERPRINT=35BAA0B33E9EB396F59CA838C0BA5CE6DC6315A3
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates wget gnupg \
    && install -d -m 0755 /etc/apt/keyrings \
    && wget -qO /etc/apt/keyrings/packages.mozilla.org.asc https://packages.mozilla.org/apt/repo-signing-key.gpg \
    && gpg --show-keys --with-colons /etc/apt/keyrings/packages.mozilla.org.asc \
        | grep -q "^fpr:::::::::${MOZILLA_KEY_FINGERPRINT}:" \
    && echo "deb [signed-by=/etc/apt/keyrings/packages.mozilla.org.asc] https://packages.mozilla.org/apt mozilla main" \
        > /etc/apt/sources.list.d/mozilla.list \
    && printf 'Package: *\nPin: origin packages.mozilla.org\nPin-Priority: 1000\n' > /etc/apt/preferences.d/mozilla \
    && apt-get update && apt-get install -y --no-install-recommends \
        firefox tigervnc-standalone-server matchbox-window-manager fonts-dejavu fonts-liberation \
        dbus at-spi2-core python3-gi gir1.2-atspi-2.0 \
    && apt-get purge -y gnupg wget && apt-get autoremove -y \
    && apt-get clean && rm -rf /var/lib/apt/lists/*

# Root-owned and read-only for the `xtb` user that runs Firefox: all profiles share that UID, so
# a member who reached DevTools, about:config or file:// could read another member's cookies.
# The directory is made first: `COPY --chmod` would give a directory it creates the file's mode (no x bit),
# and the `xtb` user could then not read the policy at all.
RUN install -d -m 0755 -o root -g root /etc/firefox /etc/firefox/policies
COPY --chown=root:root --chmod=0644 firefox-policies.json /etc/firefox/policies/policies.json

COPY requirements.txt /tmp/requirements.txt
RUN pip install --no-cache-dir -r /tmp/requirements.txt && rm /tmp/requirements.txt

WORKDIR /app

# The profiles hold XTB's trusted-device cookies between logins: mount a volume on /data.
RUN groupadd -r xtb && useradd -r -g xtb -m -d /home/xtb xtb \
    && mkdir -p /data/profiles \
    && chown -R xtb:xtb /app /data /home/xtb
USER xtb

COPY --chown=xtb:xtb main.py remote.py signin.py session.py protocol.py portfolio.py ipax.py pea.py ./

ENV XTB_PROFILES_DIR=/data/profiles
VOLUME /data
EXPOSE 8001
CMD ["uvicorn", "main:app", "--host", "0.0.0.0", "--port", "8001"]
