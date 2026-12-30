#!/bin/bash
# Sets up the relay and starts it. For this computer only: ./setup.sh   For a server, by its domain: ./setup.sh clankyard.example.com
# Everything it chooses is in .env afterwards.
set -euo pipefail
cd "$(dirname "$0")"
umask 077
die() { echo "$1" >&2; exit 1; }

domain=${1:-}
[ ! -e .env ] || die "Already set up: .env exists. Start it with: docker compose up -d"
[[ -z $domain || $domain =~ ^[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$ ]] || die "Give only the domain, such as clankyard.example.com"
for tool in docker python3 openssl curl; do command -v "$tool" >/dev/null || die "$tool is not installed."; done
docker compose version >/dev/null 2>&1 || die "Docker Compose is not installed."
docker info >/dev/null 2>&1 || die "Docker is not running, or needs root."

if [ -n "$domain" ]; then
	origin=https://$domain endpoint=$domain:51821 wg_bind=0.0.0.0
else
	# Docker's own address on this machine: an agent's container cannot reach 127.0.0.1 here, and nobody else can reach this one.
	wg_bind=$(docker network inspect bridge -f '{{(index .IPAM.Config 0).Gateway}}')
	origin=http://localhost:8080 endpoint=$wg_bind:51821
fi

read -rp "Your login name or email address: " name
[[ $name =~ ^[A-Za-z0-9_@.+-]+$ ]] || die "Use only letters, digits and _ - @ . +"
read -rsp "A password, at least 12 characters: " password; echo
[ ${#password} -ge 12 ] || die "That is shorter than 12 characters."

# Compose wants every setting, also before they are known.
early() { UI_USERS=- UI_ORIGIN=- UI_FROM=- UI_BIND=127.0.0.1 ENDPOINTS=- "$@"; }
early docker compose build relay
[ -s secrets/approle ] || early ./openbao/init.sh
login=$(printf %s "$password" | early docker compose run --rm --no-deps -T relay clankyard-relay login "$name")
# A browser or proxy on this machine reaches the relay from the gateway of its network, which exists now.
network=$(early docker compose config --format json | python3 -c 'import json,sys; print(json.load(sys.stdin)["networks"]["default"]["name"])')
gateway=$(docker network inspect "$network" -f '{{(index .IPAM.Config 0).Gateway}}')

sed -e "s|^UI_USERS=.*|UI_USERS=$login|" -e "s|^UI_ORIGIN=.*|UI_ORIGIN=$origin|" -e "s|^UI_FROM=.*|UI_FROM=$gateway|" \
	-e "s|^ENDPOINTS=.*|ENDPOINTS=$endpoint|" -e "s|^WG_BIND=.*|WG_BIND=$wg_bind|" .env.example > .env
docker compose up -d

for _ in {1..30}; do
	code=$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:8080/login) || true
	[ "$code" != 200 ] || break
	sleep 1
done
[ "$code" = 200 ] || die "The page does not answer as it should ($code). See: docker compose logs relay"

echo
echo "ClankYard runs. Log in at $origin as $name."
[ -z "$domain" ] || echo "First open UDP port 51821, and let a reverse proxy with HTTPS on this server send $domain to 127.0.0.1:8080. README.md has an example."
echo "Move secrets/recovery-key to a password manager."
