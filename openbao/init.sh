#!/bin/bash
# Run once, before the first `docker compose up`. Makes the unseal key, sets OpenBao up, and gives the relay a login
# that reaches only radio/. The root token is revoked; the recovery key is written to secrets/recovery-key.
set -euo pipefail
cd "$(dirname "$0")/.."
[ ! -e secrets/approle ] || { echo "Already set up: secrets/approle exists." >&2; exit 1; }

mkdir -p secrets && chmod 700 secrets
[ -s secrets/unseal-key ] || openssl rand -out secrets/unseal-key 32
touch secrets/approle        # Compose needs the file to exist
trap '[ -s secrets/approle ] || rm -f secrets/approle' EXIT
chmod 644 secrets/unseal-key secrets/approle # the containers' users read them; the folder is closed to everybody else

docker compose up -d openbao
bao() { docker compose exec -T -e BAO_ADDR=http://127.0.0.1:8200 -e BAO_TOKEN="${token:-}" openbao bao "$@"; }
for _ in {1..30}; do
  code=0; bao status >/dev/null 2>&1 || code=$?
  [ "$code" = 2 ] && break   # 2: running, not initialised
  sleep 1
done
[ "$code" = 2 ] || { echo "OpenBao is not waiting to be set up (status $code). See: docker compose logs openbao" >&2; exit 1; }

init=$(bao operator init -recovery-shares=1 -recovery-threshold=1 -format=json)
(umask 077; python3 -c 'import json,sys; print(json.load(sys.stdin)["recovery_keys_b64"][0])' <<< "$init" > secrets/recovery-key)
token=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["root_token"])' <<< "$init")
for _ in {1..30}; do bao status >/dev/null 2>&1 && break; sleep 1; done

bao secrets enable -path=radio -version=2 kv
# Keep no replaced secrets. The store can need a moment before it takes this.
tries=0
until bao write radio/config max_versions=1; do [ $((++tries)) -lt 10 ] || exit 1; sleep 1; done
bao auth enable approle
bao policy write radio - < openbao/policy.hcl
bao write auth/approle/role/relay token_policies=radio token_ttl=5m token_max_ttl=5m
role=$(bao read -field=role_id auth/approle/role/relay/role-id)
secret=$(bao write -f -field=secret_id auth/approle/role/relay/secret-id)
printf '{"role_id":"%s","secret_id":"%s"}\n' "$role" "$secret" > secrets/approle
bao token revoke -self
echo "Done. Put secrets/recovery-key in a password manager, then delete the file."
