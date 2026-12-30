#!/bin/bash
# Puts one harness in the image, from its maker and in a version that was tested here. The published image has none:
# whoever installs an agent chooses them, so we hand out nobody's program.
set -euo pipefail
npm_has() { npm install -g --no-fund --no-audit "$@"; npm cache clean --force; rm -rf /root/.npm; }
fetch() { curl -fsSL --retry 3 -o "$tmp/file" "$1"; echo "$2  $tmp/file" | sha256sum -c --quiet -; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# Some write in the home folder when they start.
export HOME=$tmp
case ${1:-} in
	claude-code) npm_has --allow-scripts=@anthropic-ai/claude-code @anthropic-ai/claude-code@2.1.358; claude --version ;;
	codex) npm_has @openai/codex@0.180.0; codex --version ;;
	copilot) npm_has @github/copilot@1.0.129; copilot --version ;;
	pi) npm_has @earendil-works/pi-coding-agent@1.12.0; pi --version ;;
	cursor) # Grok Build, by its id in Aegis
		fetch https://x.ai/cli/unified/agent-host-2.0.31-linux-x86_64.gz 0b2d1ba5a220a35127350f7127b7f7b46ce1e9b34e3f9bf8932956eba63bc86b
		gunzip < "$tmp/file" > /usr/local/bin/grok
		chmod 0755 /usr/local/bin/grok
		grok --version ;;
	antigravity)
		fetch https://github.com/google-antigravity/antigravity-cli/releases/download/1.6.5/agy_cli_linux_x64.tar.gz 308f1921e3148e6bd0a3414c033b2e131eca530016c633bb3a0283c7c2d5130b
		tar xzOf "$tmp/file" antigravity > /usr/local/bin/agy
		chmod 0755 /usr/local/bin/agy
		agy --version ;;
	*) echo "There is no harness ${1:-}" >&2; exit 1 ;;
esac
