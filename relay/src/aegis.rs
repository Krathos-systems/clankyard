//! Makes accounts for agents in Aegis and assigns roles and teams. Aegis holds the content; the containers fetch it themselves with the aegis CLI.
use std::collections::BTreeSet;

use anyhow::Result;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::yard::{Agent, refuse};

#[derive(Serialize, Deserialize)]
pub struct Connection {
	pub server: String,
	pub token: String,
}

#[derive(Deserialize)]
pub struct User {
	pub id: i64,
	pub name: String,
	pub api_key_id: Option<String>,
	#[serde(default)]
	pub scopes: Vec<Scope>,
	pub provisioning_mode: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Scope {
	pub r#type: String,
	pub value: String,
}

/// A repository. Only `clone_url` still has its user, port and capitals.
#[derive(Deserialize)]
pub struct Remote {
	pub remote_url: String,
	pub clone_url: Option<String>,
}

/// The choices on the page, and what everybody has now.
pub struct Catalog {
	pub roles: BTreeSet<String>,
	pub teams: BTreeSet<String>,
	pub users: Vec<User>,
	/// Apart, because a token may assign people and still not see these.
	pub repos: Result<Vec<Remote>, String>,
}

async fn call(aegis: &Connection, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
	let mut request = crate::http().request(method, format!("{}/api{path}", aegis.server)).bearer_auth(&aegis.token);
	if let Some(body) = body {
		request = request.json(&body);
	}
	let response = match request.send().await {
		Ok(response) => response,
		Err(e) => {
			eprintln!("Aegis: {e:#}");
			refuse!("Aegis did not answer at {}. Check the address.", aegis.server);
		}
	};
	let status = response.status();
	if !status.is_success() {
		let answer: Value = response.json().await.unwrap_or_default();
		let why = answer["error"].as_str().unwrap_or("no reason given");
		if [401, 403].contains(&status.as_u16()) {
			refuse!("Aegis refused the API token ({}: {why}). It needs one that may assign people.", status.as_u16());
		}
		refuse!("Aegis answered {}: {why}", status.as_u16());
	}
	if status == StatusCode::NO_CONTENT {
		return Ok(Value::Null);
	}
	Ok(response.json().await?)
}

pub fn check_server(server: &str) -> Result<String> {
	match Url::parse(server) {
		Ok(url) if url.scheme() == "https" => Ok(url.origin().ascii_serialization()),
		_ => refuse!("The Aegis address starts with https://."),
	}
}

fn names(files: &[String], kind: &str) -> BTreeSet<String> {
	files.iter().filter_map(|f| f.strip_prefix(kind)?.strip_prefix('/')?.split_once('/')).map(|(name, _)| name.into()).filter(|n: &String| !n.is_empty()).collect()
}

pub async fn users(aegis: &Connection) -> Result<Vec<User>> {
	Ok(serde_json::from_value(call(aegis, Method::GET, "/users", None).await?)?)
}

pub async fn catalog(aegis: &Connection) -> Result<Catalog> {
	let repos = async { Ok(call(aegis, Method::GET, "/repos", None).await.and_then(|r| Ok(serde_json::from_value(r)?)).map_err(|e| format!("{e:#}"))) };
	let (files, users, repos) = tokio::try_join!(call(aegis, Method::GET, "/content/files", None), users(aegis), repos)?;
	let files: Vec<String> = serde_json::from_value(files)?;
	Ok(Catalog { roles: names(&files, "roles"), teams: names(&files, "teams"), users, repos })
}

/// The user a key belongs to, and the key's public id. The key carries that id, so nobody can link an agent to the wrong person.
pub async fn user_of_key(aegis: &Connection, key: &str) -> Result<(i64, String)> {
	let id = key.strip_prefix("aeg_").and_then(|rest| rest.split_once('_')).filter(|(id, secret)| {
		id.len() == 8
			&& id.chars().all(|c| matches!(c, 'a'..='z' | '2'..='7'))
			&& secret.len() == 43
			&& secret.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
	});
	let Some((id, _)) = id else { refuse!("That is not an Aegis API key.") };
	match users(aegis).await?.into_iter().find(|u| u.api_key_id.as_deref() == Some(id)) {
		Some(user) => Ok((user.id, id.into())),
		None => refuse!("No user in this Aegis has that key."),
	}
}

fn scopes(role: &str, teams: &[String]) -> Result<Vec<Scope>> {
	if teams.is_empty() {
		refuse!("Aegis needs at least one team.");
	}
	let mut scopes: Vec<_> = teams.iter().map(|t| Scope { r#type: "team".into(), value: t.clone() }).collect();
	if !role.is_empty() {
		scopes.push(Scope { r#type: "role".into(), value: role.into() });
	}
	Ok(scopes)
}

pub async fn assign(aegis: &Connection, user: &str, role: &str, teams: &[String]) -> Result<()> {
	let scopes = scopes(role, teams)?;
	let user: i64 = user.parse()?;
	call(aegis, Method::PATCH, &format!("/users/{user}/scopes"), Some(json!({ "scopes": scopes }))).await.map(drop)
}

/// The account that was made for this agent here, if Aegis still has it. Another Aegis can use the same id for somebody else.
pub fn own<'a>(agent: &Agent, server: &str, users: &'a [User]) -> Option<&'a User> {
	users.iter().find(|u| !server.is_empty() && agent.aegis_own == server && u.id.to_string() == agent.aegis_user)
}

/// A key as Aegis gives it, once.
#[derive(Deserialize)]
pub struct NewKey {
	pub id: i64,
	pub api_key: String,
	pub api_key_id: String,
	/// Only a new account comes with one.
	#[serde(flatten)]
	pub access: Option<NewToken>,
}
#[derive(Deserialize)]
pub struct NewToken {
	pub token: String,
	pub token_expires_at: String,
}

/// What an agent may do in Aegis until somebody chooses otherwise.
pub const READS: &str = "collaborator";
pub async fn create_agent(aegis: &Connection, name: &str, role: &str, teams: &[String]) -> Result<NewKey> {
	if role.is_empty() {
		refuse!("Choose a role.");
	}
	let body = json!({ "name": name, "scopes": scopes(role, teams)?, "level": READS });
	Ok(serde_json::from_value(call(aegis, Method::POST, "/agents", Some(body)).await?)?)
}
/// The old key works for one more hour, so a sync that is running does not fail.
pub async fn new_key(aegis: &Connection, id: i64) -> Result<NewKey> {
	Ok(serde_json::from_value(call(aegis, Method::POST, &format!("/agents/{id}/key"), Some(json!({ "grace_hours": 1 }))).await?)?)
}
/// Ends the token that the agent had.
pub async fn new_token(aegis: &Connection, id: i64, level: &str) -> Result<NewToken> {
	if !["collaborator", "editor"].contains(&level) {
		refuse!("Choose whether it can read or edit.");
	}
	Ok(serde_json::from_value(call(aegis, Method::POST, &format!("/agents/{id}/token"), Some(json!({ "level": level }))).await?)?)
}
/// Aegis has no call that only ends a token. A new one ends the old one, and nobody gets to see this one.
pub async fn end_token(aegis: &Connection, id: i64) -> Result<()> {
	call(aegis, Method::POST, &format!("/agents/{id}/token"), Some(json!({ "level": "collaborator", "days": 1 }))).await.map(drop)
}
/// What the owner of this token may do there now: somebody can change that in Aegis itself. "none" without a level, `ENDED` when the token is refused.
pub async fn level(server: &str, token: &str) -> Result<String> {
	let response = crate::http().get(format!("{server}/api/admin/me")).bearer_auth(token).send().await?;
	if response.status() == StatusCode::UNAUTHORIZED {
		return Ok(ENDED.into());
	}
	let me: Value = response.error_for_status()?.json().await?;
	Ok(me["level"].as_str().unwrap_or("none").into())
}
pub const ENDED: &str = "ended";
pub async fn delete_agent(aegis: &Connection, id: i64) -> Result<()> {
	call(aegis, Method::DELETE, &format!("/agents/{id}"), None).await.map(drop)
}

#[cfg(test)]
mod tests {
	use std::sync::{Arc, Mutex};

	use axum::{Json, Router, http::HeaderMap, routing};

	use super::*;

	async fn fake() -> (Connection, Arc<Mutex<Value>>) {
		let patched = Arc::new(Mutex::new(Value::Null));
		let (saved, made, token) = (patched.clone(), patched.clone(), patched.clone());
		let users = |headers: HeaderMap| async move {
			if headers["authorization"] != "Bearer good" {
				return (axum::http::StatusCode::UNAUTHORIZED, Json(json!({ "error": "bad token" })));
			}
			(axum::http::StatusCode::OK, Json(json!([{ "id": 7, "name": "clankyard-a", "api_key_id": "abcdefg2", "scopes": [{ "type": "team", "value": "core" }] }])))
		};
		let files = ["global/claude/CLAUDE.md", "roles/dev/claude/CLAUDE.md", "roles/ops/x.md", "teams/core/claude/CLAUDE.md", "repos/r/roles/not-this/x.md"];
		let app = Router::new()
			.route("/api/users", routing::get(users))
			.route("/api/content/files", routing::get(move || async move { Json(files) }))
			.route("/api/agents", routing::post(move |Json(body): Json<Value>| async move { *made.lock().unwrap() = body; (axum::http::StatusCode::CREATED, Json(json!({ "id": 9, "api_key": "k1", "api_key_id": "i1", "token": "aegt_n", "token_expires_at": "2027-03-28T10:00:00Z" }))) }))
			.route("/api/admin/me", routing::get(|headers: HeaderMap| async move {
				match headers["authorization"].to_str().unwrap() {
					"Bearer aegt_x" => (axum::http::StatusCode::OK, Json(json!({ "level": "reader" }))),
					"Bearer aegt_none" => (axum::http::StatusCode::OK, Json(json!({ "level": null }))),
					"Bearer aegt_broken" => (axum::http::StatusCode::BAD_GATEWAY, Json(json!({}))),
					_ => (axum::http::StatusCode::UNAUTHORIZED, Json(json!({ "error": "not valid" }))),
				}
			}))
			.route("/api/agents/9/key", routing::post(|Json(body): Json<Value>| async move { Json(json!({ "id": 9, "api_key": "k2", "api_key_id": body["grace_hours"].to_string() })) }))
			.route("/api/agents/9/token", routing::post(move |Json(body): Json<Value>| async move { *token.lock().unwrap() = body; Json(json!({ "token": "aegt_x", "token_expires_at": "2027-03-28T10:00:00Z" })) }))
			.route("/api/agents/9", routing::delete(|| async { axum::http::StatusCode::NO_CONTENT }))
			.route("/api/users/7/scopes", routing::patch(move |Json(body): Json<Value>| async move { *saved.lock().unwrap() = body; Json(json!({})) }));
		let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
		let server = format!("http://{}", listener.local_addr().unwrap());
		tokio::spawn(async { axum::serve(listener, app).await });
		(Connection { server, token: "good".into() }, patched)
	}
	fn text<T>(result: Result<T>) -> String {
		result.err().expect("a refusal").to_string()
	}

	#[tokio::test]
	async fn roles_and_teams_come_from_the_content_tree() {
		let (aegis, _) = fake().await;
		let c = catalog(&aegis).await.unwrap();
		// This one has no list of repositories, and the rest must go on.
		assert!(c.repos.is_err());
		assert_eq!((c.roles.into_iter().collect::<Vec<_>>(), c.teams.into_iter().collect::<Vec<_>>()), (vec!["dev".into(), "ops".into()], vec!["core".to_string()]));
	}

	#[tokio::test]
	async fn a_key_finds_its_own_user_and_nobody_elses() {
		let (aegis, _) = fake().await;
		let key = |id| format!("aeg_{id}_{}", "x".repeat(43));
		assert_eq!(user_of_key(&aegis, &key("abcdefg2")).await.unwrap(), (7, "abcdefg2".into()));
		assert!(text(user_of_key(&aegis, &key("zzzzzzzz")).await).contains("No user"));
		assert!(text(user_of_key(&aegis, "nonsense").await).contains("not an Aegis API key"));
	}

	#[tokio::test]
	async fn assigning_replaces_role_and_teams_and_needs_a_team() {
		let (aegis, patched) = fake().await;
		assign(&aegis, "7", "ops", &["core".into()]).await.unwrap();
		assert_eq!(*patched.lock().unwrap(), json!({ "scopes": [{ "type": "team", "value": "core" }, { "type": "role", "value": "ops" }] }));
		assert!(text(assign(&aegis, "7", "ops", &[]).await).contains("at least one team"));
	}

	#[tokio::test]
	async fn an_agent_gets_an_account_with_a_key_and_a_token() {
		let (aegis, sent) = fake().await;
		let teams = ["core".to_string()];
		assert!(text(create_agent(&aegis, "a", "", &teams).await).contains("role"));
		assert!(text(create_agent(&aegis, "a", "ops", &[]).await).contains("team"));
		assert!(sent.lock().unwrap().is_null());
		let made = create_agent(&aegis, "a", "ops", &teams).await.unwrap();
		assert_eq!((made.id, made.api_key.as_str(), made.api_key_id.as_str()), (9, "k1", "i1"));
		assert_eq!(*sent.lock().unwrap(), json!({ "name": "a", "scopes": [{ "type": "team", "value": "core" }, { "type": "role", "value": "ops" }], "level": "collaborator" }));
		assert_eq!(made.access.unwrap().token, "aegt_n");
		let key = new_key(&aegis, 9).await.unwrap();
		assert_eq!((key.api_key.as_str(), key.api_key_id.as_str()), ("k2", "1"));

		assert!(text(new_token(&aegis, 9, "administrator").await).contains("read or edit"));
		assert_eq!(new_token(&aegis, 9, "editor").await.unwrap().token_expires_at, "2027-03-28T10:00:00Z");
		assert_eq!(*sent.lock().unwrap(), json!({ "level": "editor" }));
		end_token(&aegis, 9).await.unwrap();
		assert_eq!(*sent.lock().unwrap(), json!({ "level": "collaborator", "days": 1 }));
		delete_agent(&aegis, 9).await.unwrap(); // an empty answer
	}

	#[tokio::test]
	async fn a_level_is_what_aegis_says_now() {
		let (aegis, _) = fake().await;
		for (token, now) in [("aegt_x", "reader"), ("aegt_none", "none"), ("aegt_old", ENDED)] {
			assert_eq!(level(&aegis.server, token).await.unwrap(), now);
		}
		assert!(level(&aegis.server, "aegt_broken").await.is_err(), "that says nothing about the level");
	}

	#[tokio::test]
	async fn an_account_is_its_own_only_in_the_aegis_that_made_it() {
		let (aegis, _) = fake().await;
		let users = users(&aegis).await.unwrap();
		let agent = |own: &str, user: &str| Agent { aegis_own: own.into(), aegis_user: user.into(), ..Agent::default() };
		assert!(own(&agent("https://a", "7"), "https://a", &users).is_some());
		assert!(own(&agent("https://a", "7"), "https://b", &users).is_none(), "another Aegis");
		assert!(own(&agent("https://a", "8"), "https://a", &users).is_none(), "deleted there");
		assert!(own(&agent("", "7"), "", &users).is_none(), "a pasted key");
	}

	#[tokio::test]
	async fn a_refusal_says_why_and_the_address_must_be_https() {
		let (mut aegis, _) = fake().await;
		aegis.token = "bad".into();
		assert!(text(catalog(&aegis).await).contains("401: bad token"));
		assert!(text(check_server("http://x")).contains("https"));
		assert_eq!(check_server("https://x.example/admin").unwrap(), "https://x.example");
	}
}
