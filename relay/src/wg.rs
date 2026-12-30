//! The relay's end of the tunnel. A client is one key tied to one address, and can reach port 8000 here and nothing else.
use std::process::Stdio;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tokio::{io::AsyncWriteExt, process::Command};

pub const RELAY_IP: &str = "10.77.0.1";
const PORT: &str = "51821";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Keys {
	pub private_key: String,
	pub public_key: String,
}

pub async fn run(cmd: &str, args: &[&str], input: &str) -> Result<String> {
	let mut child = Command::new(cmd).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context(cmd.to_string())?;
	let mut stdin = child.stdin.take().context("no stdin")?;
	let write = async move {
		let _ = stdin.write_all(input.as_bytes()).await; // it ended without reading: the exit code tells whether that was fine
	};
	let ((), out) = tokio::join!(write, child.wait_with_output());
	let out = out?;
	ensure!(out.status.success(), "{cmd} {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim());
	Ok(String::from_utf8(out.stdout)?.trim().into())
}

pub async fn new_key() -> Result<Keys> {
	let private_key = run("wg", &["genkey"], "").await?;
	Ok(Keys { public_key: run("wg", &["pubkey"], &private_key).await?, private_key })
}

pub async fn new_psk() -> Result<String> {
	run("wg", &["genpsk"], "").await
}

fn firewall() -> String {
	format!(
		r#"
table inet clankyard
delete table inet clankyard
table inet clankyard {{
	chain input {{
		type filter hook input priority 0; policy drop;
		iifname "lo" accept
		ct state established,related accept
		iifname "wg0" tcp dport 8000 accept
		iifname "wg0" drop
		ip daddr {RELAY_IP} drop
		udp dport {PORT} accept
		tcp dport 8080 accept
	}}
	chain forward {{
		type filter hook forward priority 0; policy drop;
	}}
}}
"#
	)
}

pub async fn up(private_key: &str) -> Result<()> {
	run("nft", &["-f", "-"], &firewall()).await?; // before the interface exists, so there is no open moment
	run("ip", &["link", "add", "wg0", "type", "wireguard"], "").await?;
	run("wg", &["set", "wg0", "listen-port", PORT, "private-key", "/dev/stdin"], private_key).await?;
	run("ip", &["addr", "add", &format!("{RELAY_IP}/24"), "dev", "wg0"], "").await?;
	// It may run inside another tunnel: 1280 fits everywhere.
	run("ip", &["link", "set", "wg0", "mtu", "1280", "up"], "").await.map(drop)
}

pub async fn add_peer(public_key: &str, ip: &str, psk: &str) -> Result<()> {
	run("wg", &["set", "wg0", "peer", public_key, "preshared-key", "/dev/stdin", "allowed-ips", &format!("{ip}/32")], psk).await.map(drop)
}
pub async fn remove_peer(public_key: &str) -> Result<()> {
	run("wg", &["set", "wg0", "peer", public_key, "remove"], "").await.map(drop)
}

pub fn client_config(private_key: &str, ip: &str, endpoint: &str, server_public_key: &str, psk: &str) -> String {
	format!(
		"[Interface]
PrivateKey = {private_key}
Address = {ip}/32
MTU = 1280

[Peer]
PublicKey = {server_public_key}
PresharedKey = {psk}
Endpoint = {endpoint}
AllowedIPs = {RELAY_IP}/32
PersistentKeepalive = 25
"
	)
}

#[cfg(test)]
mod tests {
	use super::run;

	#[tokio::test]
	async fn a_command_that_ends_without_reading_its_input_is_fine() {
		let long = "x".repeat(1_000_000);
		for _ in 0..20 {
			run("true", &[], &long).await.unwrap();
		}
		assert_eq!(run("cat", &[], &long).await.unwrap(), long);
		assert!(run("false", &[], "").await.is_err());
	}
}
