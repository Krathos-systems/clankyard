# By digest: a tag can be moved to something else. For a newer one: docker buildx imagetools inspect NAME:TAG
FROM node:24-trixie-slim@sha256:fc3d17e5f2086c620cceb5410af6a7b1e44e6e3079865fbd991101784c896fe6 AS base
ENV LANG=C.UTF-8
RUN set -eux; \
    printf 'APT::Install-Recommends "false";\nAPT::Install-Suggests "false";\n' > /etc/apt/apt.conf.d/99minimal; \
    apt-get update; apt-get -y upgrade; \
    apt-get -y install bash ca-certificates curl git iproute2 jq nftables openssh-client openssl procps python3 ripgrep tini wireguard-tools; \
    apt-get clean; rm -rf /var/lib/apt/lists/*; \
    # Nothing here needs to become root.
    find / -xdev -perm /6000 -type f -exec chmod a-s {} +

FROM base AS aegis
# The script checks the signature of what it installs, and this checks the script. They change together.
ARG AEGIS_VERSION=v2.14.10 AEGIS_INSTALL=74c4b6b6e011a44e6bd7d237be6eab1cb12e3e7b189579a93301c583f25473d3
RUN set -eux; \
    curl -fsSLo /tmp/install.sh https://github.com/Krathos-systems/aegis-cli/releases/download/${AEGIS_VERSION}/install.sh; \
    echo "${AEGIS_INSTALL}  /tmp/install.sh" | sha256sum -c -; \
    HOME=/tmp/aegis AEGIS_VERSION=${AEGIS_VERSION} AEGIS_REQUIRE_SIGNATURE=1 bash /tmp/install.sh

FROM base
COPY --from=aegis --chmod=0755 /tmp/aegis/.local/bin/aegis /usr/local/bin/aegis
COPY --from=ghcr.io/krathos-systems/aegis-mcp:v0.1.0-alpha.6@sha256:18ce8c3385019625338b944d350a8795ca27e59715c3b74c8a3b3c564202aaf4 /aegis-mcp /usr/local/bin/aegis-mcp
ENV DISABLE_AUTOUPDATER=1 GROK_DISABLE_AUTOUPDATER=1 AGY_CLI_DISABLE_AUTO_UPDATE=true GIT_TERMINAL_PROMPT=0 AEGIS_NO_UPDATE_CHECK=1
# Made here because COPY --chmod=0644 would create them without the x bit.
RUN set -eux; \
    install -d /etc/claude-code /etc/codex /etc/grok /etc/github-copilot/policy.d /opt/clankyard; \
    install -d -m 0700 /run/clankyard; \
    # Only /tmp is writable when it runs.
    rm -rf /var/tmp; ln -s /tmp /var/tmp; \
    install -d -o node -g node /work /home/node/.claude; \
    aegis --version
# Root-owned, so no session can change its own rules.
COPY --chmod=0644 managed-settings.json /etc/claude-code/managed-settings.json
COPY --chmod=0644 managed-settings.json /opt/clankyard/
COPY --chmod=0644 codex-requirements.toml /etc/codex/requirements.toml
COPY --chmod=0644 grok-requirements.toml /etc/grok/requirements.toml
COPY --chmod=0644 copilot-managed-settings.json /etc/github-copilot/managed-settings.json
COPY --chmod=0644 copilot-hooks.json /etc/github-copilot/policy.d/clankyard.json
COPY --chmod=0644 launcher.mjs runner.mjs harnesses.mjs pi-extension.mjs /opt/clankyard/
# The relay reads this too, and hands its runner only to images with the same number. Raise it when the runner needs something new of the image.
ENV CLANKYARD_IMAGE=1
COPY --chmod=0755 entrypoint.sh aegis-sync.sh clankyard-notice.sh /usr/local/bin/
COPY --chmod=0755 install-harness.sh /usr/local/bin/install-harness
# None in the published image: the install script adds what its user chooses. Here for Compose, with commas.
ARG HARNESSES=""
RUN set -eu; for one in $(echo "$HARNESSES" | tr , ' '); do install-harness "$one"; done
ENV CLANKYARD_HARNESSES=$HARNESSES
LABEL org.opencontainers.image.source=https://github.com/Krathos-systems/clankyard org.opencontainers.image.licenses=AGPL-3.0-only
WORKDIR /work
ENTRYPOINT ["entrypoint.sh"]
