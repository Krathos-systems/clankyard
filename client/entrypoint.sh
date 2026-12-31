#!/bin/bash
# As root: the egress firewall and the tunnel. Then all of it becomes `node`, without a single capability: no process of root is left.
set -euo pipefail
umask 077

# In memory. Whatever the mode of a config that is mounted in it, only root gets into this folder.
chmod 0700 /run/clankyard
conf=/run/clankyard/wg0.conf
# The install script passes the config in the environment. Taken out of it here, so the agent cannot read the key.
passed=${CLANKYARD_CONF:+yes}
[ -z "$passed" ] || base64 -d <<<"$CLANKYARD_CONF" > "$conf"
unset CLANKYARD_CONF
[ -r "$conf" ] || { echo "No tunnel config. Download wg0.conf from ClankYard's page and mount it: see compose.yaml" >&2; exit 1; }
if [ "${CLANKYARD_KIND:-}" = remote ]; then
	# Remote Control needs the login in the home folder, and this token would win over it.
	unset CLAUDE_CODE_OAUTH_TOKEN
	# This folder is in memory for a session, so it begins empty: the rest of the system is read-only.
	install -m 0644 /opt/clankyard/managed-settings.json /etc/claude-code/managed-settings.json
	# `claude remote-control` takes no --mcp-config. Claude starts the servers in this file and no others.
	echo '{"mcpServers":{"clankyard":{"type":"http","url":"http://10.77.0.1:8000/mcp"}}}' > /etc/claude-code/managed-mcp.json
	# The runner adds the servers chosen on the page. The agent could too, but it can start any program anyway.
	# By mode, because root has no CHOWN here.
	chmod 0666 /etc/claude-code/managed-mcp.json
fi

endpoint=$(sed -n 's/^Endpoint *= *//p' "$conf")
host=${endpoint%:*} port=${endpoint##*:}
ip=$(getent ahostsv4 "$host" | awk 'NR==1 {print $1}')
[ -n "$ip" ] || { echo "Cannot resolve $host" >&2; exit 1; }

# Git servers on a private network, and the model server of Pi, as host:port with commas. The operator of the relay names them.
git_hosts='' git_wanted=${CLANKYARD_GIT_HOSTS:-}
for server in ${git_wanted//,/ }; do
	found=$(getent ahostsv4 "${server%:*}" | awk '{print $1}' | sort -u) || true
	[ -n "$found" ] || echo "Cannot resolve ${server%:*}, so the agent cannot reach it" >&2
	for one in $found; do git_hosts+="ip daddr $one tcp dport ${server##*:} accept; "; done
done

# This machine's own addresses. A public one would lead to its services from behind the firewall of whoever hosts it.
own=''
for one in ${CLANKYARD_HOST_IPS:-}; do
	[[ $one =~ ^[0-9.]+$ ]] || { echo "Not an address: $one" >&2; exit 1; }
	own+="ip daddr $one drop; "
done
unset CLANKYARD_HOST_IPS

# The internet and the relay, but nobody's home network. Its own table: Docker keeps its DNS rules in another.
nft -f - <<NFT
table inet clankyard
delete table inet clankyard
table inet clankyard {
	chain output {
		type filter hook output priority 0; policy accept;
		oifname "lo" accept
		ip daddr $ip udp dport $port accept
		oifname "wg0" ip daddr 10.77.0.1 tcp dport 8000 accept
		meta l4proto { tcp, udp } th dport 53 accept
		$git_hosts
		$own
		ip daddr { 10.0.0.0/8, 100.64.0.0/10, 169.254.0.0/16, 172.16.0.0/12, 192.0.0.0/24, 192.168.0.0/16, 198.18.0.0/15 } drop
		meta nfproto ipv6 drop
	}
	chain input {
		type filter hook input priority 0; policy drop;
		iifname "lo" accept
		ct state established,related accept
	}
}
NFT

mkdir /run/clankyard/up
sed "s/^Endpoint *=.*/Endpoint = $ip:$port/" "$conf" > /run/clankyard/up/wg0.conf
wg-quick up /run/clankyard/up/wg0.conf
# The kernel has the key now. A mounted config stays, behind the closed folder.
rm -r /run/clankyard/up
[ -z "$passed" ] || rm "$conf"

umask 022
export HOME=/home/node
exec setpriv --reuid=node --regid=node --init-groups --inh-caps=-all --bounding-set=-all --no-new-privs tini -- node /opt/clankyard/launcher.mjs
