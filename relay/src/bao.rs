//! Secrets in OpenBao, under radio/, the name from before ClankYard: the WireGuard private and preshared keys, the Aegis token, the SSH key and the login for each harness that agents share, and each agent's Aegis and SSH key.
use std::{collections::BTreeMap, env::var};

use anyhow::{Result, ensure};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
	auth::digest,
	yard::{Agent, HARNESSES, Harness},
};

/// What the relay keeps for one agent. A machine that made its own key has none here.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentSecrets {
	#[serde(skip_serializing_if = "Option::is_none")]
	pub private_key: Option<String>,
	/// The tunnel's preshared key. Without one an agent cannot connect: it joined before 2026-12-30.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub psk: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub aegis_key: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub ssh_key: Option<String>,
	/// What MCP files may refer to, by name.
	#[serde(skip_serializing_if = "BTreeMap::is_empty")]
	pub mcp_keys: BTreeMap<String, String>,
}

/// What agents sign in to a harness with. Pi takes a provider with its key, or the address of a server with models.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Login {
	/// Can only be empty for a server of one's own.
	pub token: String,
	/// When it was saved.
	pub at: i64,
	#[serde(skip_serializing_if = "String::is_empty")]
	pub provider: String,
	#[serde(skip_serializing_if = "String::is_empty")]
	pub url: String,
	#[serde(skip_serializing_if = "String::is_empty")]
	pub model: String,
}
impl Login {
	/// `person` is a login name, or "" for the one that agents share. Hashed, because a name can be "..".
	/// The one of Claude is where it was until 2026-12-30, to delete it.
	pub fn path(person: &str, harness: &str) -> String {
		if !person.is_empty() {
			format!("people/{}/{harness}", digest(person))
		} else if harness == HARNESSES[0].id {
			"claude".into()
		} else {
			format!("logins/{harness}")
		}
	}
	pub async fn of(person: &str, harness: &str) -> Result<Option<Self>> {
		get(&Self::path(person, harness)).await
	}
	/// Never the shared one in place of a person's that is missing: that would be on somebody else's account.
	pub async fn for_agent(agent: &Agent, harness: &str) -> Result<Option<Self>> {
		Self::of(&agent.runs_on, harness).await
	}
	/// shortcut: deletes what an older relay kept, at every start. It can go when no relay from before 2026-12-31 is left.
	pub async fn forget_claude(people: impl Iterator<Item = &String>) -> Result<()> {
		let claude = HARNESSES[0].id;
		remove(&Self::path("", claude)).await?;
		for person in people {
			remove(&Self::path(person, claude)).await?;
		}
		Ok(())
	}
	pub async fn forget_all_of(person: &str) -> Result<()> {
		for h in &HARNESSES {
			remove(&Self::path(person, h.id)).await?;
		}
		Ok(())
	}

	pub fn new(harness: &Harness, field: impl Fn(&str) -> String) -> Result<Self> {
		// A terminal can break it over two lines, so spaces inside do not count.
		let token: String = field("token").split_whitespace().collect();
		// Pi would run one that begins with "!" as a command.
		if !token.chars().all(|c| c.is_ascii_alphanumeric() || "_-.:/+=~".contains(c)) {
			crate::refuse!("That is not a key: it has characters that no key has.");
		}
		let mut login = Self { token, at: crate::yard::now(), ..Self::default() };
		match harness.id {
			"claude-code" => crate::refuse!("ClankYard keeps no Claude logins. Log in for each agent, in its settings."),
			"copilot" if !["github_pat_", "gho_", "ghu_"].iter().any(|p| login.token.starts_with(p)) => {
				crate::refuse!("Copilot does not take that token. Make a fine-grained one, which starts with github_pat_, for your own account and with the permission Copilot Requests.")
			}
			"pi" => {
				(login.provider, login.url, login.model) = (field("provider").trim().into(), field("url").trim().trim_end_matches('/').into(), field("model").trim().into());
				if login.model.is_empty() || login.model.starts_with('-') || login.model.contains(char::is_whitespace) {
					crate::refuse!("Fill in the name of the model, as the provider or server writes it.");
				}
				if login.provider.is_empty() == login.url.is_empty() {
					crate::refuse!("Fill in a provider, or the address of your own server. Not both.");
				}
				if !login.url.is_empty() && login.host().is_none() {
					crate::refuse!("That is no address of a server with models. It looks like http://192.168.1.20:11434/v1");
				}
				if !login.provider.is_empty() && (login.token.is_empty() || !login.provider.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || login.provider.starts_with('-')) {
					crate::refuse!("A provider needs its name as Pi writes it, such as anthropic or openrouter, and a key.");
				}
			}
			_ if login.token.is_empty() => crate::refuse!("Paste a key."),
			_ => {}
		}
		Ok(login)
	}

	/// The server with models, with its port. The container's firewall lets it through.
	pub fn host(&self) -> Option<String> {
		let url = url::Url::parse(&self.url).ok().filter(|u| ["http", "https"].contains(&u.scheme()) && u.username().is_empty() && u.password().is_none())?;
		let host = format!("{}:{}", url.host_str()?, url.port_or_known_default()?);
		crate::git::check_host(&host).is_some().then_some(host)
	}

	/// The way the runner wants it.
	pub fn given(&self, harness: &Harness) -> Value {
		if harness.key.is_empty() {
			json!({ "server": { "provider": self.provider, "url": self.url, "key": self.token, "model": self.model } })
		} else {
			json!({ "env": { harness.key: self.token } })
		}
	}
}

async fn call(method: Method, path: &str, body: Option<&Value>, token: &str) -> Result<Option<Value>> {
	let address = var("BAO_ADDR").unwrap_or("http://openbao:8200".into());
	let mut request = crate::http().request(method.clone(), format!("{address}/v1/{path}")).header("X-Vault-Token", token);
	if let Some(body) = body {
		request = request.json(body);
	}
	let response = request.send().await?;
	let status = response.status();
	if [StatusCode::NOT_FOUND, StatusCode::NO_CONTENT].contains(&status) {
		return Ok(None);
	}
	ensure!(status.is_success(), "OpenBao answered {status} to {method} {path}");
	Ok(Some(response.json().await?))
}

/// A login per call: these are rare, and it leaves no token to renew.
async fn secret(method: Method, path: &str, body: Option<Value>) -> Result<Option<Value>> {
	let role = tokio::fs::read(var("APPROLE_FILE").unwrap_or("/run/secrets/approle".into())).await?;
	let login = call(Method::POST, "auth/approle/login", Some(&serde_json::from_slice(&role)?), "").await?.unwrap_or_default();
	let token = login["auth"]["client_token"].as_str().unwrap_or_default();
	call(method, &format!("radio/{path}"), body.as_ref(), token).await
}

pub async fn get<T: DeserializeOwned>(path: &str) -> Result<Option<T>> {
	let found = secret(Method::GET, &format!("data/{path}"), None).await?.map(|mut v| v["data"]["data"].take());
	Ok(found.filter(|v| !v.is_null()).map(serde_json::from_value).transpose()?)
}
pub async fn put(path: &str, data: &impl Serialize) -> Result<()> {
	let saved = secret(Method::POST, &format!("data/{path}"), Some(json!({ "data": data }))).await?;
	ensure!(saved.is_some(), "OpenBao did not save {path}");
	Ok(())
}
/// Every version, not only the latest.
pub async fn remove(path: &str) -> Result<()> {
	secret(Method::DELETE, &format!("metadata/{path}"), None).await.map(drop)
}

#[cfg(test)]
mod tests {
	use super::Login;
	use crate::yard::{HARNESSES, harness};

	fn login(id: &str, fields: &[(&str, &str)]) -> Option<Login> {
		Login::new(harness(id).unwrap(), |name| fields.iter().find(|(f, _)| *f == name).map_or(String::new(), |(_, v)| v.to_string())).ok()
	}

	#[test]
	fn no_claude_login_is_kept() {
		assert!(login("claude-code", &[("token", &format!("sk-ant-oat01-{}", "aB3_-".repeat(19)))]).is_none());
	}

	#[test]
	fn everybody_has_a_place_of_their_own() {
		let place = Login::path("..", "codex");
		assert!(place.starts_with("people/") && !place.contains("..") && place.ends_with("/codex"));
		assert_ne!(place, Login::path(".", "codex"));
		assert_eq!([Login::path("", "claude-code"), Login::path("", "codex")], ["claude", "logins/codex"]);
	}

	#[test]
	fn a_key_is_plain_and_of_a_kind_that_works() {
		assert!(login("copilot", &[("token", "github_pat_1")]).is_some() && login("copilot", &[("token", "ghp_1")]).is_none());
		for h in &HARNESSES {
			assert!(login(h.id, &[("token", "")]).is_none(), "{}", h.id);
			assert!(login(h.id, &[("token", "!rm"), ("provider", "openai"), ("model", "m")]).is_none(), "{}", h.id);
		}
		assert_eq!(login("codex", &[("token", "sk-1")]).unwrap().given(harness("codex").unwrap())["env"]["CODEX_API_KEY"], "sk-1");
	}

	#[test]
	fn pi_takes_a_provider_or_a_server_and_only_that_server_is_opened() {
		let server = |url: &str| login("pi", &[("url", url), ("model", "qwen3:14b")]).and_then(|l| l.host());
		assert_eq!(server("http://192.168.1.20:11434/v1/").as_deref(), Some("192.168.1.20:11434"));
		assert_eq!(server("https://models.example/v1").as_deref(), Some("models.example:443"));
		for bad in ["", "ftp://h/", "http://a:b@h/", "http://[::1]:1/", "192.168.1.20:11434", "http://"] {
			assert_eq!(server(bad), None, "{bad}");
		}
		assert!(login("pi", &[("provider", "openrouter"), ("token", "k"), ("model", "a/b")]).unwrap().host().is_none());
		assert!(login("pi", &[("provider", "openrouter"), ("model", "a/b")]).is_none(), "no key");
		assert!(login("pi", &[("provider", "x"), ("token", "k"), ("url", "http://h:1"), ("model", "m")]).is_none(), "both");
		assert!(login("pi", &[("url", "http://h:1"), ("model", "--x")]).is_none());
	}
}
