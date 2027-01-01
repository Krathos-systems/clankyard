#!/bin/bash
# 🤖 Puts several ClankYard agents on this machine with one command. Each runs its own install script, and so makes its own key.
set -euo pipefail
origin=@ORIGIN@ code=@CODE@
# NAME:HARNESS:HOW. "claude" asks for one login for all of these, "quiet" asks nothing, "ask" needs somebody for each.
agents=(@AGENTS@)

if [ -t 1 ]; then green=$'\e[38;5;84m' red=$'\e[38;5;203m' dim=$'\e[2m' bold=$'\e[1m' off=$'\e[0m'; else green='' red='' dim='' bold='' off=''; fi
say() { printf '   %s\n' "$1"; }
tmp=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$tmp"' EXIT
trap 'exit 130' INT TERM
if [ ${#agents[@]} = 0 ]; then
	printf '\n   💥 %sThere is nobody left to install with this command, or it expired.%s\n' "$bold$red" "$off"
	say "Make a new one: $origin/install"
	exit 1
fi

# The same for all of them. A shared folder is for one project, so nobody gets this one by accident.
export CLANKYARD_SHARE=${CLANKYARD_SHARE:-none}
token=${CLAUDE_CODE_OAUTH_TOKEN:-} extra=${CLANKYARD_HARNESSES:-} login=${CLANKYARD_LOGIN:-}
# start NAME HARNESS: the script of that agent, with its own harness and those that somebody named.
start() {
	curl -fsS "$origin/join/$1/$code" -o "$tmp/$1.sh" || return 1
	CLANKYARD_HARNESSES="$2${extra:+,$extra}" CLANKYARD_LOGIN=$login CLAUDE_CODE_OAUTH_TOKEN=$token bash "$tmp/$1.sh"
}
quiet() {
	if start "$1" "$2" >"$tmp/$1.log" 2>&1 </dev/null; then
		say "✅ $1 is in the yard"
	else
		echo "$1" >>"$tmp/failed"
		say "💥 $1: $({ grep -A3 💥 "$tmp/$1.log" || tail -3 "$tmp/$1.log"; } | tr -s ' \n' ' ' | cut -c1-400)"
	fi
}

printf '\n   🤖 %s%s agents%s are coming to this machine: %s\n' "$bold" "${#agents[@]}" "$off" "$(printf '%s\n' "${agents[@]%%:*}" | paste -sd, | sed 's/,/, /g')"
say "${dim}The first one fetches the image and asks what there is to ask. Then the others come together.${off}"
IFS=: read -r name harness how <<<"${agents[0]}"
start "$name" "$harness" || { say "Nobody else was started. Run the same command again when that is solved, within an hour."; exit 1; }
if [ "$how" = claude ] && [ -z "$token" ]; then
	# From the container that just started, on this machine. ClankYard never sees it.
	token=$(docker inspect -f '{{range .Config.Env}}{{println .}}{{end}}' "clankyard-$name" | sed -n 's/^CLAUDE_CODE_OAUTH_TOKEN=//p')
fi
own=$login
[ "$how" != claude ] || login= # it asked already

asks=()
[ ${#agents[@]} = 1 ] || printf '\n   🚀 %sThe others, together%s\n' "$bold" "$off"
for agent in "${agents[@]:1}"; do
	IFS=: read -r name harness how <<<"$agent"
	if [ "$how" = ask ] || { [ "$how" = claude ] && [ -z "$token" ]; } || { [ "$how" = quiet ] && [ "$own" = own ]; }; then
		asks+=("$agent")
		continue
	fi
	while [ "$(jobs -rp | wc -l)" -ge 8 ]; do sleep 0.2; done # a big swarm would choke a small machine
	quiet "$name" "$harness" &
done
wait
login=$own
for agent in ${asks[@]+"${asks[@]}"}; do
	IFS=: read -r name harness how <<<"$agent"
	printf '\n   👉 %s%s%s needs a login of its own.\n' "$bold" "$name" "$off"
	start "$name" "$harness" || echo "$name" >>"$tmp/failed"
done

if [ -s "$tmp/failed" ]; then
	printf '\n   💥 %sNot in the yard: %s%s\n' "$bold$red" "$(paste -sd' ' "$tmp/failed")" "$off"
	say "Run the same command again within an hour. It goes on with these only."
	exit 1
fi
printf '\n   🎉 %sEverybody is IN THE YARD!%s 🤖✨\n\n' "$bold$green" "$off"
