#!/bin/bash
# Run once on a relay that was set up before 2026-12-30, in place of the setting that init.sh now makes: OpenBao keeps one version of
# each secret, and drops the older ones it still has. Asks for the recovery key. OpenBao restarts twice; agents stay connected.
set -euo pipefail
cd "$(dirname "$0")/.."
config=openbao/config.hcl
before=$(cat "$config")
bao() { docker compose exec -T -e BAO_ADDR=http://127.0.0.1:8200 -e BAO_TOKEN="${token:-}" openbao bao "$@"; }
restart() {
  docker compose restart openbao
  for _ in {1..30}; do ! bao status >/dev/null 2>&1 || return 0; sleep 1; done
  echo "OpenBao does not answer. See: docker compose logs openbao" >&2; return 1
}
end() {
  [ -z "${token:-}" ] || bao token revoke -self || echo "The root token was not revoked." >&2
  printf '%s\n' "$before" > "$config"
  restart
}
field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1"; }
# The body on stdin, so the key is not in the list of processes.
ask() { docker compose exec -T openbao sh -c 'wget -qO- --header "Content-Type: application/json" --post-file /dev/stdin "http://127.0.0.1:8200/v1/sys/generate-root/$1"' - "$1"; }

read -rsp "Recovery key: " key; echo
trap end EXIT
# Only so can a recovery key make a root token when there is no other token.
sed 's/^  tls_disable.*/&\n  disable_unauthed_generate_root_endpoints = false/' <<<"$before" > "$config"
restart
begun=$(ask attempt <<<'{}')
made=$(ask update <<<"{\"key\":\"$key\",\"nonce\":\"$(field nonce <<<"$begun")\"}") || { echo "OpenBao did not take that key." >&2; exit 1; }
# `bao operator generate-root -decode` asks an endpoint that needs a token already.
token=$(printf '%s\n' "$(field encoded_token <<<"$made")" "$(field otp <<<"$begun")" | python3 -c '
import base64
sealed, otp = base64.b64decode(input() + "=="), input().encode()
print(bytes(a ^ b for a, b in zip(sealed, otp, strict=True)).decode())')

bao write radio/config max_versions=1
# all FOLDER: the path of every secret in it.
all() {
  local names one
  names=$(bao kv list -format=json "$1" | python3 -c 'import json,sys; print("\n".join(json.load(sys.stdin)))')
  for one in $names; do case $one in */) all "$1$one" ;; *) echo "$1$one" ;; esac; done
}
paths=$(all radio/)
for path in $paths; do
  # A secret that is written drops its older versions.
  data=$(bao kv get -format=json "$path" | python3 -c 'import json,sys; print(json.dumps(json.load(sys.stdin)["data"]["data"]))')
  [ "$data" != null ] || continue
  bao kv put "$path" - <<<"$data" >/dev/null
  echo "$path"
done
echo "Done."
