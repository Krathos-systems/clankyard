#!/bin/bash
# Gives every repository cloned under a folder its context from Aegis. The harness runs this before each prompt and after
# each shell command, so a fresh clone has it at once. `now` skips the wait between two syncs of the same repository.
# Prints one line for each repository that failed.
throttle=(--throttle=5m)
[ "${1:-}" != now ] || throttle=()
root=${AEGIS_SYNC_ROOT:-/work}
# A harness can have a home or a folder of its own (harnesses.mjs). Aegis works with the real ones.
export HOME=${CLANKYARD_HOME:-$HOME}
unset CODEX_HOME COPILOT_HOME GROK_HOME PI_CODING_AGENT_DIR

[ -e "$HOME/.config/aegis.json" ] || exit 0 # not linked to Aegis
exec 9>"$HOME/.aegis-sync.lock"
flock -w 60 9 || exit 0

# project is the owner's real folder on this machine: Aegis writes nothing there.
find "$root" -maxdepth 5 \( -path "$root/project" -o -name node_modules \) -prune -o -name .git -prune -print0 2>/dev/null |
	while IFS= read -r -d '' git; do
		cd "$(dirname "$git")" || continue
		# Aegis remembers when it last synced a path, also when another clone was there before. Our own mark is gone with the old one.
		seen=$(git rev-parse --absolute-git-dir 2>/dev/null)/clankyard-synced
		wait=("${throttle[@]}")
		[ -e "$seen" ] || wait=()
		said=$(aegis sync --force "${wait[@]}" </dev/null 2>&1) || printf '%s: %s\n' "$PWD" "$(tail -c 300 <<<"$said" | tr '\n' ' ')"
		: 2>/dev/null >"$seen"
		# A sync leaves the repository's own CLAUDE.md alone and names `aegis init`, which takes it over. Not where Aegis does not
		# know the repository: it would put only a notice in its place.
		if grep -q 'aegis init' <<<"$said" && ! grep -q 'not registered with Aegis' <<<"$said"; then
			said=$(aegis init --force </dev/null 2>&1) || printf '%s: %s\n' "$PWD" "$(tail -c 300 <<<"$said" | tr '\n' ' ')"
		fi
	done
exit 0
