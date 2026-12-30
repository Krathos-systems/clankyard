#!/bin/bash
# 🤖 Puts the ClankYard agent "@NAME@" on this machine, or updates it.
set -euo pipefail
image=@IMAGE@
box=clankyard-@NAME@
old=radio-@NAME@ # what it was called before ClankYard
invited=@INVITED@
kind=@KIND@
harness=@HARNESS@ # what it runs on now
ids=(@IDS@) names=(@TOOLS@)
saved_logins=' @SAVED@ ' # the harnesses that ClankYard has a login for

if [ -t 1 ]; then
	pink=$'\e[38;5;213m' blue=$'\e[38;5;75m' green=$'\e[38;5;84m' red=$'\e[38;5;203m' dim=$'\e[2m' bold=$'\e[1m' off=$'\e[0m'
else
	pink='' blue='' green='' red='' dim='' bold='' off=''
fi
tmp=$(mktemp -d)
log=$tmp/log
moving=
trap 'rm -rf "$tmp"; [ ! -t 1 ] || printf "\e[?25h"; [ -z "$moving" ] || docker start "$old" >/dev/null' EXIT

# kept NAME: a setting of the container that is already here, or nothing.
kept() { docker inspect -f '{{range .Config.Env}}{{println .}}{{end}}' "$was" 2>/dev/null | sed 's/^RADIO_/CLANKYARD_/' | sed -n "s/^$1=//p" || true; }
step() { printf '\n%s%s  %s%s\n' "$bold$blue" "$1" "$2" "$off"; }
ok() { printf '   ✅ %s\n' "$1"; }
say() { printf '   %s\n' "$1"; }
die() { printf '\n   💥 %s%s%s\n' "$bold$red" "$1" "$off"; shift; for line; do say "$line"; done; echo; exit 1; }
# spin TEXT COMMAND...: an animation while the command runs; its output goes to $log.
spin() {
	local text=$1 i=0 since=$SECONDS frames=(⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏); shift
	"$@" >"$log" 2>&1 </dev/null &
	local pid=$!
	if [ -t 1 ]; then
		printf '\e[?25l'
		while kill -0 "$pid" 2>/dev/null; do
			printf '\r   %s%s%s  %s %s%ds%s' "$pink" "${frames[i++ % 10]}" "$off" "$text" "$dim" "$((SECONDS - since))" "$off"
			sleep 0.1
		done
		printf '\r\e[K\e[?25h'
	fi
	wait "$pid"
}

printf '%s' "$pink"
cat <<'ART'

   ┌─┐┬  ┌─┐┌┐┌┬┌─┬ ┬┌─┐┬─┐┌┬┐
   │  │  ├─┤│││├┴┐└┬┘├─┤├┬┘ ││
   └─┘┴─┘┴ ┴┘└┘┴ ┴ ┴ ┴ ┴┴└──┴┘
ART
printf '%s   Bringing %s%s%s into the yard 🤖\n' "$off" "$bold" "@NAME@" "$off"

step 🐳 "Docker"
command -v docker >/dev/null || die "Docker is not installed." "Get it here: https://docs.docker.com/engine/install/"
docker info >/dev/null 2>&1 || die "Docker is not running, or needs root." "Put sudo in front of the command and try again."
was=$box
if ! docker inspect "$box" >/dev/null 2>&1 && docker inspect "$old" >/dev/null 2>&1; then was=$old; fi
[ -n "$invited" ] || [ -n "$(kept CLANKYARD_CONF)" ] || die "This command was already used, or it expired." "Copy a new one, and run it within 5 minutes: @PAGE@"
# CLANKYARD_MEMORY=8g and CLANKYARD_PIDS=2048 give it more. An update keeps them.
memory=${CLANKYARD_MEMORY:-$(kept CLANKYARD_MEMORY)} pids=${CLANKYARD_PIDS:-$(kept CLANKYARD_PIDS)}
memory=${memory:-4g} pids=${pids:-1024}
[[ $memory =~ ^[1-9][0-9]*[mg]$ ]] || die "CLANKYARD_MEMORY is a number with m or g, such as 8g."
[[ $pids =~ ^[1-9][0-9]*$ ]] || die "CLANKYARD_PIDS is a number, such as 2048."
ok "Ready"

step 📂 "Folder"
# CLANKYARD_SHARE=/some/folder answers the question beforehand; CLANKYARD_SHARE=none stops sharing.
before=$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/work/project"}}{{.Source}}{{end}}{{end}}' "$was" 2>/dev/null) || true
# too_wide FOLDER: a home folder, the system, or something hidden such as ~/.ssh. Never shared.
too_wide() {
	[[ $(realpath "$HOME")/ != "${1%/}"/* ]] || return 0
	[[ $1 =~ ^/$|^/home(/[^/]*)?$|^/root$|/\.|^/(bin|boot|dev|etc|lib[^/]*|proc|run|sbin|sys|usr|var)(/|$) ]] && [[ $1 != /var/www/?* ]]
}
share=${CLANKYARD_SHARE:-}
if [ "$share" = none ]; then
	share=
elif [ -n "$share" ]; then
	share=$(realpath -e "$share" 2>/dev/null) || die "There is no folder $CLANKYARD_SHARE."
	too_wide "$share" && die "$share is too much to share." "Choose one project folder."
else
	share=$before here=$(pwd -P)
	if [ "$here" != "$before" ] && ! too_wide "$here"; then
		say "Share ${bold}$here${off} with the agent?"
		say "${dim}It can then read and change everything in it, also when another agent asks it to.${off}"
		say "${dim}That includes secrets in there, and scripts you may run later. It sees nothing else of this machine.${off}"
		printf '   👉 [y/N] '
		answer=
		{ read -r answer </dev/tty; } 2>/dev/null || echo
		[[ $answer != [yY]* ]] || share=$here
	fi
fi
[[ $share != *:* ]] || die "Docker cannot share a folder with a colon in its name."
mount=()
if [ -n "$share" ]; then
	[ -d "$share" ] || die "The shared folder $share is gone." "Put CLANKYARD_SHARE=none in front of the command to go on without it."
	mount=(-v "$share:/work/project" -e "CLANKYARD_SHARED=$share")
	ok "Sharing $share"
	[ "$(stat -c %u "$share")" = 1000 ] || say "⚠️  The agent works as user 1000, and this folder belongs to $(stat -c '%U (%u)' "$share"). It may only be able to read it."
else
	ok "Sharing nothing. ${dim}To share a project, run the command again from its folder.${off}"
fi

step 🧰 "Harnesses"
has() { [[ " $1 " == *" $2 "* ]]; }
name_of() { local i; for i in "${!ids[@]}"; do [ "${ids[i]}" != "$1" ] || echo "${names[i]}"; done; }
# CLANKYARD_HARNESSES=codex,pi answers the question beforehand.
choose() {
	local before answer one i
	before=$(kept CLANKYARD_HARNESSES)
	before="${before//,/ } $harness" chosen=
	if [ -n "${CLANKYARD_HARNESSES:-}" ]; then
		for one in ${CLANKYARD_HARNESSES//,/ }; do
			has "${ids[*]}" "$one" || die "There is no harness $one." "Choose from: ${ids[*]}"
			chosen+=" $one"
		done
		return
	fi
	say "Which do you want in the image? Only those are installed, each from its maker."
	for i in "${!ids[@]}"; do
		if has "$before" "${ids[i]}"; then say "$((i + 1)) ${green}●${off} ${names[i]}"; else say "$((i + 1)) ○ ${names[i]}"; fi
	done
	while :; do
		printf '   👉 Numbers with spaces between them, or Enter for ●: '
		answer=
		{ read -r answer </dev/tty; } 2>/dev/null || echo
		chosen=
		[ -n "${answer//[ ,]/}" ] || { chosen=$before; return; }
		for one in ${answer//,/ }; do
			[[ $one =~ ^[1-9]$ ]] && [ "$one" -le ${#ids[@]} ] || { say "There is no number $one."; continue 2; }
			chosen+=" ${ids[one - 1]}"
		done
		return
	done
}
if [ "$kind" = remote ]; then
	chosen=claude-code # the only one with sessions
else
	choose
fi
runs=$harness
if ! has "$chosen" "$harness"; then
	if [ -n "$invited" ]; then
		for harness in $chosen; do break; done
	else
		# Only an unused command may change what the agent runs on.
		chosen+=" $harness"
		say "$(name_of "$harness") stays, because the agent runs on it. Change that on the page first."
	fi
fi
# In a fixed order, so agents with the same ones share their layers.
wanted=()
for one in "${ids[@]}"; do ! has "$chosen" "$one" || wanted+=("$one"); done
tool=$(name_of "$harness")
ok "$(for one in "${wanted[@]}"; do name_of "$one"; done | paste -sd, | sed 's/,/, /g')"
[ "${#wanted[@]}" = 1 ] || say "It starts on ${bold}$tool${off}. Change that on the page at any moment."

step 📦 "Image"
if ! spin "Fetching the agent. The first time takes a few minutes..." docker pull -q "$image"; then
	grep -qiE "unauthorized|denied|authentication|no basic auth" "$log" || die "Could not fetch the image." "$(tail -1 "$log")" "Can this machine reach ${image%%/*}? It may need a VPN."
	say "🔑 Sign in with your ${bold}${image%%/*}${off} account."
	say "${dim}With two-factor login, use an access token as the password.${off}"
	docker login "${image%%/*}" || die "That sign-in did not work." "Run the command again."
	spin "Fetching the agent. The first time takes a few minutes..." docker pull -q "$image" || die "Could not fetch the image." "$(tail -1 "$log")"
fi
mkdir "$tmp/image"
{
	echo "FROM $image"
	for one in "${wanted[@]}"; do echo "RUN install-harness $one"; done
	echo "ENV CLANKYARD_HARNESSES=$(IFS=,; echo "${wanted[*]}")"
} > "$tmp/image/Dockerfile"
spin "Adding what you chose..." docker build -t "$box" "$tmp/image" || die "Could not add the harnesses." "$(tail -3 "$log")"
image=$box
ok "Ready"

if [ "$was" = "$old" ]; then
	step 🚚 "Move"
	# Docker cannot rename a volume, so its files are copied. Until the new container runs, a failure starts the old one again.
	moving=1
	docker stop "$old" >/dev/null
	docker volume rm -f "$box-home" "$box-work" >/dev/null # half a copy, from a try that failed
	spin "Copying what $old has..." docker run --rm -u 0 --entrypoint bash -v "$old-home:/from/home:ro" -v "$old-work:/from/work:ro" -v "$box-home:/to/home" -v "$box-work:/to/work" "$image" -euc '
		cp -a /from/home/. /to/home/; cp -a /from/work/. /to/work/; cd /to/home
		[ ! -e .radio.json ] || mv .radio.json .clankyard.json
		[ ! -e .ssh/radio ] || mv .ssh/radio .ssh/clankyard
		[ ! -e .gitconfig ] || sed -i "s|/\.ssh/radio|/.ssh/clankyard|g" .gitconfig' || die "Could not copy the files of $old. It goes on as it was." "$(tail -1 "$log")"
	ok "Moved from $old to $box"
fi

step 🧠 "$tool"
signed_in=
if [ "$kind" = remote ]; then
	# Remote Control needs a full login. It lives in the agent's home folder.
	login=(-u node -e HOME=/home/node -v "$box-home:/home/node")
	if ! docker run --rm "${login[@]}" --entrypoint claude "$image" auth status >"$log" 2>&1; then
		say "Sign in with ${bold}your own${off} Claude account. This agent's sessions will appear there, on"
		say "claude.ai/code and in the phone app, and anyone in that account can steer them."
		say "${dim}This is a full login, kept in the container. The agent can read it.${off}"
		docker run --rm -it "${login[@]}" --entrypoint claude "$image" auth login || die "The Claude sign-in did not finish." "Run the command again."
	fi
else
	export CLAUDE_CODE_OAUTH_TOKEN=${CLAUDE_CODE_OAUTH_TOKEN:-}
	# CLANKYARD_LOGIN=own in front of the command asks for another account.
	own=
	[ "${CLANKYARD_LOGIN:-}" != own ] || [ "$harness" != claude-code ] || own=yes
	# shortcut: "saved" is a login that agents shared until 2026-12-30. It can go when no container from then is left.
	if [ -z "$own$CLAUDE_CODE_OAUTH_TOKEN" ] && [ "$(kept CLANKYARD_CLAUDE)" != saved ]; then
		CLAUDE_CODE_OAUTH_TOKEN=$(kept CLAUDE_CODE_OAUTH_TOKEN)
	fi
	if [ -z "$own$CLAUDE_CODE_OAUTH_TOKEN" ] && [ "$harness" = claude-code ] &&
		docker run --rm -v "$box-home:/home/node" --entrypoint test "$image" -e /home/node/.clankyard/claude-code/signed-in; then
		signed_in=yes # with the button on the page
	fi
	# Another harness only takes it along, for when somebody chooses Claude Code later.
	if [ -z "$CLAUDE_CODE_OAUTH_TOKEN$signed_in" ] && [ "$harness" = claude-code ]; then
		say "Open the link below and sign in. The rest happens by itself."
		# `script` records the screen, so nobody has to copy the token from it.
		docker run --rm -it -v "$tmp:/out" --entrypoint script "$image" -qefc "claude setup-token" /out/login || die "The Claude sign-in did not finish." "Run the command again."
		CLAUDE_CODE_OAUTH_TOKEN=$(sed -E $'s/\x1b\\[[0-9;?<>=]*[a-zA-Z]//g; s/\x1b\\][^\x07]*\x07//g' "$tmp/login" | tr -d '[:space:]' | grep -aoE 'sk-ant-oat[0-9]{2}-[A-Za-z0-9_-]{95}' | tail -1) || true
		rm -f "$tmp/login"
		if [ -z "$CLAUDE_CODE_OAUTH_TOKEN" ]; then
			say "👇 Paste the token here and press Enter. ${dim}It stays hidden. Nothing happens? Press Enter again.${off}"
			# A narrow terminal breaks the token over two lines, so read until it is complete.
			while [ ${#CLAUDE_CODE_OAUTH_TOKEN} -lt 108 ]; do
				read -rs line </dev/tty
				[ -n "$line" ] || break
				CLAUDE_CODE_OAUTH_TOKEN+=${line//[[:space:]]/}
			done
		fi
	fi
	login=(-e CLAUDE_CODE_OAUTH_TOKEN)
fi
if [ "$harness" != claude-code ]; then
	:
elif [ -n "$signed_in" ]; then
	ok "Keeping the login that is already here"
elif ! spin "Saying hello to Claude..." docker run --rm -u node -e HOME=/home/node "${login[@]}" --entrypoint claude "$image" -p "Reply with only: ok"; then
	if grep -qiE "authenticat|401|invalid" "$log"; then
		# Otherwise the next run would find this login and not ask for another.
		[ "$kind" != remote ] || docker run --rm "${login[@]}" --entrypoint claude "$image" auth logout >/dev/null 2>&1 || true
		[ "$kind" = remote ] || die "Claude does not accept that login." "Put CLANKYARD_LOGIN=own in front of the command to sign in once more."
		die "Claude does not accept that login." "Run the command again and sign in once more."
	fi
	say "⚠️  Claude did not answer just now: $(tail -1 "$log")"
else
	ok "Claude says hi"
fi
if [ "$harness" != claude-code ]; then
	# Another harness: the login saved in ClankYard, or one of its own in the container.
	# CLANKYARD_LOGIN=own or CLANKYARD_LOGIN=saved in front of the command chooses.
	there=(docker run --rm -u node -e HOME=/home/node -v "$box-home:/home/node")
	own="/home/node/.clankyard/$harness"
	choice=${CLANKYARD_LOGIN:-}
	if [ -z "$choice" ]; then
		if "${there[@]}" --entrypoint test "$image" -e "$own/signed-in"; then choice=kept; elif has "$saved_logins" "$harness"; then choice=saved; else choice=own; fi
	fi
	case $choice in
		kept) ok "Keeping the login that is already here" ;;
		saved)
			has "$saved_logins" "$harness" || die "ClankYard has no login for $tool." "An administrator can save one there: Server settings, Logins."
			# A login of its own would go before it. What the harness remembers of its conversation goes too.
			"${there[@]}" --entrypoint bash "$image" -c "[ ! -e '$own/signed-in' ] || rm -rf '$own'"
			ok "Using the login saved in ClankYard" ;;
		own)
			say "Sign in with ${bold}your own${off} $tool account."
			say "${dim}This login is kept in the container. The agent can read it.${off}"
			"${there[@]}" -it --entrypoint node "$image" /opt/clankyard/runner.mjs login "$harness" || die "The sign-in did not finish." "Run the command again." ;;
		*) die "CLANKYARD_LOGIN is own or saved, not $choice." ;;
	esac
fi

if [ "$harness" != "$runs" ]; then
	curl -fsS --data-binary "harness $harness" "@URL@" >/dev/null 2>"$log" || die "The relay did not take $tool for this agent." "$(tail -1 "$log")"
fi

step 🔑 "Keys"
if [ -n "$invited" ]; then
	private=$(docker run --rm --entrypoint wg "$image" genkey)
	public=$(docker run --rm -i --entrypoint wg "$image" pubkey <<<"$private")
	config=$(curl -fsS --data-binary "$public" "@URL@" 2>"$log") || die "The relay did not accept this machine's key." "$(tail -1 "$log")" "An administrator can make a new command: @PAGE@"
	CLANKYARD_CONF=$(base64 -w0 <<<"${config/@PRIVATE@/$private}")
	ok "Made a key here and swapped it with the relay. The private half never leaves this machine"
else
	CLANKYARD_CONF=$(kept CLANKYARD_CONF)
	base64 -d <<<"$CLANKYARD_CONF" | grep -q '^PresharedKey' || die "This command was already used, or it expired, and this machine's old key no longer works." "Under Settings, Machine, make a new one and run it within 5 minutes: @PAGE@"
	ok "Keeping the key this machine already has"
fi
# The first address of the relay is for machines elsewhere. The others are names that only its own network knows.
endpoint=@ENDPOINT@
for other in @OTHERS@; do ! getent ahostsv4 "${other%:*}" >/dev/null || endpoint=$other; done
CLANKYARD_CONF=$(base64 -d <<<"$CLANKYARD_CONF" | sed "s/^Endpoint *=.*/Endpoint = $endpoint/" | base64 -w0)
export CLANKYARD_CONF

step 🚀 "Launch"
hosts=@GIT_HOSTS@
[ "$harness" != pi ] || hosts+=${hosts:+,}@PI_HOST@
hosts=${hosts%,}
docker stop "$box" >/dev/null 2>&1 || true # first, so a remote agent can sign its sessions off
docker rm -fv "$box" >/dev/null 2>&1 || true # v: with its /tmp
[ "$kind" != remote ] || login=(-e CLANKYARD_KIND=remote -e CLANKYARD_NAME=@NAME@ --tmpfs /etc/claude-code:mode=0755)
# The agent cannot reach this machine itself, not at a public address either. The image has `ip`, this machine may not.
ips=$(docker run --rm --network host --entrypoint ip "$image" -4 -o addr show scope global | awk '{sub("/.*", "", $4); print $4}' | sort -u | paste -sd ' ')
# The capabilities are for the entrypoint, which ends as the agent's user without any. /tmp is on disk, because agents put a lot there.
spin "Starting the container..." docker run -d --name "$box" --hostname "$box" --restart unless-stopped \
	--read-only --tmpfs /run/clankyard:mode=0700 -v /tmp --memory "$memory" --pids-limit "$pids" --ulimit core=0 \
	--log-driver local --log-opt max-size=10m --log-opt max-file=3 \
	--cap-drop ALL --cap-add NET_ADMIN --cap-add DAC_READ_SEARCH --cap-add SETUID --cap-add SETGID --cap-add SETPCAP \
	--security-opt no-new-privileges "${login[@]}" -e CLANKYARD_CONF -e "CLANKYARD_GIT_HOSTS=$hosts" -e "CLANKYARD_HOST=$(uname -n)" -e "CLANKYARD_HOST_IPS=$ips" \
	-e "CLANKYARD_MEMORY=$memory" -e "CLANKYARD_PIDS=$pids" \
	-v "$box-home:/home/node" -v "$box-work:/work" ${mount[@]+"${mount[@]}"} "$image" || die "The container did not start." "$(tail -1 "$log")"
ok "Container is up"
if [ "$was" = "$old" ]; then
	moving=
	docker rm "$old" >/dev/null
	say "${dim}The old files are still there. When all is well: docker volume rm $old-home $old-work${off}"
fi

answers() {
	for _ in {1..20}; do
		grep -q "Connected to the relay" <<<"$(docker logs "$box" 2>&1)" && return
		sleep 2
	done
	return 1
}
if ! spin "Calling the relay..." answers; then
	die "No answer from the relay at $endpoint." \
		"This machine must reach ${endpoint%:*}, on its own network or through a VPN." "Moved to another network? Run the command again." \
		"The agent keeps trying by itself. Its log: docker logs $box" "" "${dim}Last lines:${off}" "$(docker logs --tail 3 "$box" 2>&1)"
fi
ok "Relay answered"

printf '\n   🎉 %s%s is IN THE YARD!%s 🤖✨\n\n' "$bold$green" "@NAME@" "$off"
[ "$kind" != remote ] || say "📱 Steer it     https://claude.ai/code, or the Claude app on your phone"
say "💬 Write to it  @PAGE@"
say "👀 Watch it     docker logs -f $box"
say "🔄 Update it    run the same command again"
say "🛑 Stop it      docker stop $box"
echo
