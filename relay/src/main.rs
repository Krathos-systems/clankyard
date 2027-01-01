//! Two servers: agents on the tunnel (:8000, known by their address) and the operator's page (:8080, behind Caddy).
mod aegis;
mod auth;
mod backup;
mod bao;
mod git;
mod markdown;
mod mcp;
mod yard;
mod servers;
mod start;
mod templates;
mod ui;
mod wg;

use std::{
	env::var,
	io::{Read, stdin},
	net::{IpAddr, SocketAddr},
	sync::{Arc, LazyLock},
	time::{Duration, Instant},
};

use anyhow::{Context, Result};
use axum::{
	Json, Router,
	body::Bytes,
	extract::{ConnectInfo, DefaultBodyLimit, FromRequest, Multipart, Request},
	http::{HeaderMap, Method, StatusCode, Uri, header},
	response::{IntoResponse, Response},
	routing::post,
};
use auth::User;
use maud::Html;
use yard::{HOLD, Person, Poll, Yard, Reported, Refused, Settings, Wait, news, refuse};
use redis::aio::{ConnectionManager, ConnectionManagerConfig};
use serde_json::json;
use tokio::{
	net::TcpListener,
	signal::unix::{SignalKind, signal},
	sync::Mutex,
	time::sleep,
};
use url::form_urlencoded;

/// For OpenBao and Aegis. No redirects: they would carry a token somewhere else.
pub fn http() -> &'static reqwest::Client {
	static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
		reqwest::Client::builder().timeout(Duration::from_secs(10)).redirect(reqwest::redirect::Policy::none()).build().expect("an HTTP client")
	});
	&CLIENT
}

struct App {
	yard: Yard,
	logins: auth::Logins,
	origin: String,
	from: Vec<IpAddr>,
	endpoints: Vec<String>,
	/// On a private network, and agents may still reach them.
	git_hosts: Vec<String>,
	/// What the install command pulls.
	image: String,
	keys: wg::Keys,
	/// What Aegis said last, and when: it can be slow, and every page of an agent shows it.
	aegis: Mutex<Option<(Instant, Arc<ui::Aegis>)>>,
	/// The same, however old, for what refreshes itself and must not wait.
	last_aegis: std::sync::Mutex<Option<Arc<ui::Aegis>>>,
}

/* The agents' side */

/// The runner that agents fetch at their start, and again when its id changes. See `client/launcher.mjs`.
static RUNNER: LazyLock<serde_json::Value> = LazyLock::new(|| {
	let (runner, harnesses) = (include_str!("../../client/runner.mjs"), include_str!("../../client/harnesses.mjs"));
	let image = include_str!("../../client/Dockerfile").lines().find_map(|l| l.strip_prefix("ENV CLANKYARD_IMAGE=")).expect("the image has a number");
	let id = &auth::digest([image, runner, harnesses].join("\0"))[..12];
	json!({ "id": id, "image": image, "files": { "runner.mjs": runner, "harnesses.mjs": harnesses } })
});

fn read<T: serde::de::DeserializeOwned>(body: serde_json::Value) -> Result<T, Refused> {
	serde_json::from_value(body).map_err(|e| Refused(format!("That is not good JSON: {e}")))
}

async fn poll(app: &App, name: &str, asked: Poll) -> Result<serde_json::Value> {
	let mut reply = app.yard.poll(name, asked).await?;
	let agent = app.yard.get(name).await?;
	// Agents that got a repository together set it up one after another. One that hears nothing waits.
	if !agent.off && git::due(&agent) {
		reply["gitId"] = agent.git_id.into();
	}
	reply["aegisKeyId"] = agent.aegis_key_id.into();
	reply["mcpId"] = agent.mcp_id.into();
	reply["wipeId"] = agent.wipe_id.into();
	reply["harness"] = agent.harness.into();
	reply["instructionsId"] = agent.instructions_id.into();
	// The runner need not wait between two questions.
	reply["holds"] = true.into();
	reply["runner"] = RUNNER["id"].clone();
	Ok(reply)
}

async fn agent_request(app: &Arc<App>, from: IpAddr, method: Method, uri: Uri, body: Bytes) -> Result<Response> {
	let sent = || serde_json::from_slice::<serde_json::Value>(&body).map_err(|e| Refused(format!("That is not good JSON: {e}")));
	let not_found = || (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))).into_response();
	let Some(name) = app.yard.by_ip(&from.to_string()).await? else {
		return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "unknown client" }))).into_response());
	};
	Ok(match (method.as_str(), uri.path()) {
		("POST", "/mcp") => {
			let request = sent()?;
			let aegis = if mcp::needs_aegis(&request) { known_aegis_or_wait(app).await? } else { Arc::default() };
			let team = match mcp::team_call(&request) {
				// On its own, so an agent that hangs up leaves no team half made.
				Some((tool, args)) => {
					let (app, name) = (app.clone(), name.clone());
					let done = tokio::spawn(async move { templates::tool(&app, &name, &tool, &args).await }).await?;
					news();
					Some(done)
				}
				None => None,
			};
			match mcp::answer(&app.yard, &aegis, &app.git_hosts, &name, &request, team).await? {
				Some(answer) => Json(answer).into_response(),
				None => StatusCode::ACCEPTED.into_response(),
			}
		}
		(_, "/mcp") => StatusCode::METHOD_NOT_ALLOWED.into_response(),
		("POST", "/poll") => {
			let mut asked = sent()?;
			// What it heard last. While that is still all there is, the answer waits, so a message reaches it at once.
			let known = asked.as_object_mut().and_then(|a| a.remove("known"));
			let asked: Poll = read(asked)?;
			let mut wait = Wait::new(&name, HOLD);
			loop {
				let reply = poll(app, &name, asked.clone()).await?;
				if known.as_ref() != Some(&reply) || !wait.again().await {
					break Json(reply).into_response();
				}
			}
		}
		("POST", "/notice") => Json(json!({ "text": app.yard.notice(&name).await? })).into_response(),
		("POST", "/done") => {
			app.yard.done(&name, read(sent()?)?).await?;
			Json(json!({})).into_response()
		}
		("POST", "/context") => {
			app.yard.report(&name, read::<Reported>(sent()?)?).await?;
			Json(json!({})).into_response()
		}
		("GET", "/runner") => Json(&*RUNNER).into_response(),
		("GET", "/servers") => Json(servers::wanted(&app.yard.get(&name).await?).await?).into_response(),
		("GET", "/git") => {
			let agent = app.yard.get(&name).await?;
			let key = git::key_for(&agent).await?;
			Json(json!({ "key": key, "name": agent.git_name, "email": agent.git_email, "repos": agent.repos, "gone": agent.gone })).into_response()
		}
		("GET", "/instructions") => Json(json!({ "text": app.yard.instructions(&name).await?.unwrap_or_default() })).into_response(),
		("GET", "/login") => {
			let agent = app.yard.get(&name).await?;
			let Some(harness) = yard::harness(&agent.harness).filter(|_| !agent.session) else { return Ok(not_found()) };
			if harness.id == yard::HARNESSES[0].id {
				refuse!("This agent is not logged in to Claude. Press Log in with Claude in its settings, under Harness and model. Or run a new install command, which asks for a login.");
			}
			let Some(login) = bao::Login::for_agent(&agent, harness.id).await? else {
				if !agent.runs_on.is_empty() {
					refuse!("{} has no login for {}, and this agent runs on their account. They can save one under Your account. Or choose the shared login in this agent's settings.", agent.runs_on, harness.name);
				}
				refuse!("There is no login for {}. An administrator can save one under Server settings, Logins. Or run a new install command with CLANKYARD_LOGIN=own in front of it.", harness.name);
			};
			Json(login.given(harness)).into_response()
		}
		("POST", "/sign-in") => {
			app.yard.sign_in_went(&name, &read(sent()?)?).await?;
			news();
			Json(json!({})).into_response()
		}
		("GET", "/aegis") => {
			let server = bao::get::<aegis::Connection>("aegis").await?.map(|a| a.server);
			let key = bao::get::<bao::AgentSecrets>(&format!("agents/{name}")).await?.and_then(|s| s.aegis_key);
			Json(json!({ "server": server, "key": key })).into_response()
		}
		_ => not_found(),
	})
}

/* The operator's side */

const PAGE_HEADERS: [(header::HeaderName, &str); 3] = [
	(header::CACHE_CONTROL, "no-store"),
	(
		header::CONTENT_SECURITY_POLICY,
		"default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; connect-src 'self'; font-src 'self'; img-src data:; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
	),
	(header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
];
fn shown(status: StatusCode, page: Html) -> Response {
	(status, PAGE_HEADERS, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], page.into_string()).into_response()
}
fn font() -> Response {
	let headers = [(header::CONTENT_TYPE, "font/woff2"), (header::CACHE_CONTROL, "private, max-age=604800")];
	(headers, include_bytes!("../assets/instrument-sans.woff2")).into_response()
}
fn go(to: &str, cookie: Option<String>) -> Response {
	let mut response = (StatusCode::SEE_OTHER, [(header::LOCATION, to), (header::CACHE_CONTROL, "no-store")]).into_response();
	response.headers_mut().extend(cookie.and_then(|c| c.parse().ok()).map(|c| (header::SET_COOKIE, c)));
	response
}
fn plain(text: String) -> Response {
	(PAGE_HEADERS, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response()
}

struct Form(Vec<(String, String)>);
impl Form {
	fn get(&self, key: &str) -> &str {
		self.0.iter().find(|(k, _)| k == key).map_or("", |(_, v)| v)
	}
	fn all(&self, key: &str) -> Vec<String> {
		self.0.iter().filter(|(k, _)| k == key).map(|(_, v)| v.clone()).collect()
	}
}

async fn connected_aegis() -> Result<aegis::Connection> {
	Ok(bao::get("aegis").await?.ok_or(Refused("Connect Aegis first.".into()))?)
}

/// The account that the relay made for this agent, with the connection to change it. None when it has none, or it is gone.
async fn own_account(agent: &yard::Agent) -> Result<Option<(aegis::Connection, i64)>> {
	if agent.aegis_own.is_empty() {
		return Ok(None);
	}
	let connection = connected_aegis().await?;
	if agent.aegis_own != connection.server {
		return Ok(None);
	}
	let id = aegis::own(agent, &connection.server, &aegis::users(&connection).await?).map(|u| u.id);
	Ok(id.map(|id| (connection, id)))
}
async fn keep_aegis_key(secrets: &str, key: &str) -> Result<()> {
	let mut kept: bao::AgentSecrets = bao::get(secrets).await?.unwrap_or_default();
	kept.aegis_key = Some(key.into());
	bao::put(secrets, &kept).await
}

const AEGIS_KEPT: Duration = Duration::from_secs(60);
async fn aegis_state(app: &App) -> Result<Arc<ui::Aegis>> {
	let mut kept = app.aegis.lock().await;
	if let Some((at, state)) = &*kept
		&& at.elapsed() < AEGIS_KEPT
	{
		return Ok(state.clone());
	}
	let state = Arc::new(ask_aegis().await?);
	*kept = Some((Instant::now(), state.clone()));
	*app.last_aegis.lock().expect("nothing panics with it") = Some(state.clone());
	Ok(state)
}
/// What Aegis said last, while it is asked again if that is long ago. Only the first time waits for the answer.
async fn known_aegis(app: &Arc<App>) -> Result<Arc<ui::Aegis>> {
	let last = app.last_aegis.lock().expect("nothing panics with it").clone();
	let Some(last) = last else { return aegis_state(app).await };
	let app = app.clone();
	tokio::spawn(async move {
		if let Err(e) = aegis_state(&app).await {
			eprintln!("Aegis: {e:#}");
		}
	});
	Ok(last)
}
async fn ask_aegis() -> Result<ui::Aegis> {
	let Some(connection) = bao::get::<aegis::Connection>("aegis").await? else {
		return Ok(ui::Aegis { server: String::new(), catalog: Err("Not connected yet.".into()), at: 0 });
	};
	let catalog = aegis::catalog(&connection).await.map_err(|e| format!("{e:#}"));
	Ok(ui::Aegis { server: connection.server, catalog, at: yard::now() })
}

async fn create(app: &App, name: &str, kind: &str) -> Result<()> {
	let (keys, psk) = (wg::new_key().await?, wg::new_psk().await?);
	let agent = app.yard.create(name, &keys.public_key, kind).await?;
	let finish = async {
		bao::put(&format!("agents/{name}"), &bao::AgentSecrets { private_key: Some(keys.private_key), psk: Some(psk.clone()), ..Default::default() }).await?;
		wg::add_peer(&keys.public_key, &agent.ip, &psk).await?;
		app.yard.invite(name).await
	};
	if let Err(e) = finish.await {
		app.yard.remove(name).await?;
		return Err(e);
	}
	Ok(())
}

/// Makes an account in Aegis for this agent, which may read there.
async fn give_account(app: &App, name: &str, role: &str, teams: &[String]) -> Result<()> {
	let yard = &app.yard;
	if own_account(&yard.get(name).await?).await?.is_some() {
		refuse!("{name} already has its own account in Aegis.");
	}
	let connection = connected_aegis().await?;
	let made = aegis::create_agent(&connection, name, role, teams).await?;
	let finish = async {
		keep_aegis_key(&format!("agents/{name}"), &made.api_key).await?;
		if let Some(access) = made.access {
			servers::give_access(yard, name, &connection.server, aegis::READS, access).await?;
			servers::switch(yard, name, &yard.get(name).await?.mcp_on).await?;
		}
		yard.set(name, &[("aegisUser", &made.id.to_string()), ("aegisKeyId", &made.api_key_id), ("aegisOwn", &connection.server)]).await
	};
	if let Err(e) = finish.await {
		// Or its name would be taken at the next try.
		aegis::delete_agent(&connection, made.id).await?;
		return Err(e);
	}
	*app.aegis.lock().await = None;
	Ok(())
}
/// With its keys, and its account in Aegis when the relay made that.
async fn delete_agent(app: &App, name: &str) -> Result<()> {
	let agent = app.yard.get(name).await?;
	wg::remove_peer(&agent.public_key).await?; // first, so a failure later leaves it cut off
	if let Some((connection, id)) = own_account(&agent).await? {
		aegis::delete_agent(&connection, id).await?;
		*app.aegis.lock().await = None;
	}
	bao::remove(&format!("agents/{name}")).await?;
	servers::forget(name).await?;
	bao::remove(&format!("tools/{name}")).await?; // tools of a gateway, given until 2026-12-28
	app.yard.remove(name).await
}

/// Does what a button asks. False when there is no such action.
async fn act(app: &App, user: &User, name: &str, action: &str, form: &Form) -> Result<bool> {
	let yard = &app.yard;
	let secrets = format!("agents/{name}");
	match action {
		// Typed in the message box, as in Claude Code.
		"send" if form.get("text").trim() == "/clear" => {
			if !user.admin {
				refuse!("Only an administrator can clear a chat.");
			}
			yard.archive(name).await?;
		}
		"archive" => yard.archive(name).await?,
		"send" => {
			let nicks = yard.nicks().await?;
			yard.send_from_person(&user.sender(), nicks.get(&user.name).unwrap_or(&user.name), name, form.get("text")).await?;
		}
		"peers" => yard.configure(name, Settings { peers: Some(form.all("peers")), ..Settings::default() }).await?,
		"link" => yard.link(name, form.get("to"), form.get("way")).await?,
		"people" => yard.configure(name, Settings { users: Some(form.all("users")), ..Settings::default() }).await?,
		"instructions" => yard.instruct(name, form.get("text")).await?,
		"describe" => yard.describe(name, form.get("group"), Some(form.get("about"))).await?,
		"group" => yard.describe(name, form.get("group"), None).await?,
		"on" | "off" => yard.turn(name, action == "on").await?,
		"stop" => yard.stop(name).await?,
		"promote" | "demote" => yard.promote(name, action == "promote").await?,
		"spare" => yard.set_spare(name, form.get("spare") == "1").await?,
		"forget" => yard.forget(name).await?,
		"reload" => {
			yard.reload(name).await?;
			look(yard, name);
		}
		"harness" => yard.set_harness(name, form.get("harness"), form.get(&format!("model-{}", form.get("harness")))).await?,
		// Only their own: nobody can put an agent on somebody else's account.
		"account" => match form.get("account") {
			"mine" => {
				let agent = yard.get(name).await?;
				if bao::Login::of(&user.name, &agent.harness).await?.is_none() {
					refuse!("You have no login of your own for {} yet. Save one under Your account first.", yard::harness(&agent.harness).map_or("this harness", |h| h.name));
				}
				yard.run_on(name, &user.name).await?;
			}
			"shared" => yard.run_on(name, "").await?,
			_ => {}
		},
		"sign-in" => yard.ask_sign_in(name, "in").await?,
		"sign-in-code" => yard.paste_sign_in(name, form.get("code")).await?,
		"sign-out" => yard.ask_sign_in(name, "out").await?,
		"fresh" => yard.set(name, &[("keeps", if form.get("fresh") == "1" { "" } else { "1" })]).await?,
		"invite" => yard.invite(name).await?,
		"clear" => yard.clear_inbox(name).await?,
		"delete-todo" => yard.delete_todo(name, form.get("id")).await?,
		"context" => {
			let agent = yard.get(name).await?;
			let user = agent.aegis_user;
			if user.is_empty() {
				refuse!("Add an Aegis key to this agent first.");
			}
			aegis::assign(&connected_aegis().await?, &user, form.get("role"), &form.all("teams")).await?;
			*app.aegis.lock().await = None;
			// Its next turn may skip the sync. A session would be interrupted, so there a person decides.
			if !agent.session {
				yard.reload(name).await?;
			}
		}
		"aegis-look" => {
			*app.aegis.lock().await = None;
			look(yard, name);
		}
		"aegis-account" => give_account(app, name, form.get("role"), &form.all("teams")).await?,
		"aegis-renew" => {
			let Some((connection, id)) = own_account(&yard.get(name).await?).await? else {
				refuse!("{name} has no account of its own in Aegis.");
			};
			let new = aegis::new_key(&connection, id).await?;
			keep_aegis_key(&secrets, &new.api_key).await?;
			yard.set(name, &[("aegisKeyId", &new.api_key_id)]).await?;
			*app.aegis.lock().await = None;
		}
		"aegis-key" => {
			if own_account(&yard.get(name).await?).await?.is_some() {
				refuse!("{name} has its own account in Aegis. Make a new key for that.");
			}
			let key = form.get("key").trim();
			let (user, key_id) = aegis::user_of_key(&connected_aegis().await?, key).await?;
			keep_aegis_key(&secrets, key).await?;
			yard.set(name, &[("aegisUser", &user.to_string()), ("aegisKeyId", &key_id), ("aegisOwn", "")]).await?;
			*app.aegis.lock().await = None;
		}
		"revoke" => delete_agent(app, name).await?,
		_ if action.starts_with("mcp") => {
			if action == "mcp-look" {
				look(yard, name);
			}
			return servers::act(yard, name, action, form).await;
		}
		_ if action.starts_with("git") => {
			let aegis = aegis_state(app).await?;
			return git::act(yard, &aegis, &app.git_hosts, name, action, form).await;
		}
		_ => return Ok(false),
	}
	Ok(true)
}

/// Does what a button of a category asks, and says what the category is called afterwards. None when there is no such action.
async fn act_on_category(app: &App, action: &str, form: &Form) -> Result<Option<String>> {
	let yard = &app.yard;
	let name = form.get("category");
	if action == "members" {
		let chosen = form.all("members");
		let new = name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
		if form.get("new") == "1" && yard.category_names().await?.iter().any(|c| c.to_lowercase() == new) {
			refuse!("There is already a category {name}.");
		}
		yard.set_members(name, &chosen).await?;
		return Ok(Some(name.split_whitespace().collect::<Vec<_>>().join(" ")));
	}
	let members = yard.members(name).await?;
	match action {
		"rename" => {
			yard.rename_category(name, form.get("to")).await?;
			return Ok(Some(form.get("to").split_whitespace().collect::<Vec<_>>().join(" ")));
		}
		"move" => yard.move_category(name, form.get("before")).await?,
		"talk" => yard.let_talk(name, form.get("talk") == "1").await?,
		"repos" => git::for_all(yard, &*known_aegis_or_wait(app).await?, &app.git_hosts, &members, form.get("repo"), form.get("give") == "1", None).await?,
		"add" => {
			let new = git::at_address(form.get("url"), &app.git_hosts)?;
			git::for_all(yard, &*known_aegis_or_wait(app).await?, &app.git_hosts, &members, &new.name, true, Some(&new)).await?;
		}
		"sync" => sync_all(yard, &members).await?,
		"on" | "off" => {
			for member in &members {
				yard.turn(member, action == "on").await?;
			}
		}
		"spare" => {
			for agent in yard.list().await?.iter().filter(|a| a.group == name && !a.session && !a.orchestrator && !a.spare) {
				yard.set_spare(&agent.name, true).await?;
			}
		}
		"release" if !templates::release(app, name).await? => return Ok(Some(String::new())),
		"release" => {}
		"delete" => {
			yard.delete_category(name).await?;
			return Ok(Some(String::new()));
		}
		_ => return Ok(None),
	}
	Ok(Some(name.into()))
}
/// Each gets its own moment: see `sync_slot`. Without Aegis there is nothing to fetch.
async fn sync_all(yard: &Yard, names: &[String]) -> Result<()> {
	for agent in yard.list().await?.iter().filter(|a| names.contains(&a.name) && !a.aegis_user.is_empty()) {
		yard.reload(&agent.name).await?;
		look(yard, &agent.name);
	}
	Ok(())
}
/// Asks what it may do in Aegis, behind the page: Aegis can be slow. An open page shows the answer at its next refresh.
fn look(yard: &Yard, name: &str) {
	let (yard, name) = (yard.clone(), name.to_string());
	tokio::spawn(async move {
		if let Err(e) = servers::look(&yard, &name).await {
			eprintln!("Access of {name} to Aegis: {e:#}");
		}
	});
}
/// What Aegis said last is good enough for the list of repositories, and does not keep a click waiting.
async fn known_aegis_or_wait(app: &App) -> Result<Arc<ui::Aegis>> {
	let last = app.last_aegis.lock().expect("nothing panics with it").clone();
	match last {
		Some(last) if last.catalog.is_ok() => Ok(last),
		_ => aegis_state(app).await,
	}
}

/// The login somebody gets with the password in this form.
fn login_entry(name: &str, form: &Form) -> Result<String> {
	tokio::task::block_in_place(|| auth::entry(name, form.get("password")))
}

/// An email address can have a +, which would be read as a space.
fn people_saved(name: &str) -> String {
	format!("/people?{}", form_urlencoded::Serializer::new(String::new()).append_pair("saved", name).finish())
}

fn is_admin(form: &Form) -> Result<bool> {
	match form.get("role") {
		"admin" => Ok(true),
		"user" => Ok(false),
		_ => refuse!("Choose a role."),
	}
}

/// What a user, who is no administrator, can ask for. A list of what is open, so whatever is added later is closed to them.
fn open_to_users(method: &Method, parts: &[&str], granted: &[String]) -> bool {
	let may_use = |name: &str| granted.iter().any(|g| g == name);
	match (method.as_str(), parts) {
		("GET", ["" | "all" | "live" | "account" | "app.js" | "font.woff2"]) | ("POST", ["account", "password" | "nick"]) => true,
		("GET", ["agents", name]) | ("POST", ["agents", name, "send" | "stop"]) => may_use(name),
		_ => false,
	}
}

/// What an address asks for besides its path.
#[derive(Default)]
struct Asked {
	before: String,
	find: String,
	/// "1" for the list of conversations in the archive, or one of them.
	archive: String,
	category: String,
}

/// None when there is no such page for this user.
async fn view_of(app: &App, user: &User, path: &str, asked: Asked) -> Result<Option<ui::View>> {
	let Asked { before, find, archive, category } = asked;
	let about = user.admin && [Some(ui::READS), Some(ui::STEPS)].contains(&ui::beyond(path));
	let name = path.strip_prefix("/agents/").filter(|_| !about);
	if name.is_none() && !about && !["/", "/all", ui::SITE, ui::MACHINES, "/category", "/new", "/template", "/install", ui::OVERVIEW, "/people", "/aegis", "/logins", "/git", "/backup", "/account"].contains(&path) {
		return Ok(None);
	}
	let mut agents = app.yard.list().await?;
	agents.retain(|a| user.admin || a.users.contains(&user.name));
	let agent = agents.iter().find(|a| Some(a.name.as_str()) == name).cloned();
	if name.is_some() && agent.is_none() {
		return Ok(None);
	}
	let code = match name {
		// Whoever runs that command takes over the agent.
		Some(name) if user.admin => app.yard.invite_of(name).await?,
		_ => None,
	};
	let installing = match name {
		Some(name) if user.admin => app.yard.installing(name).await?,
		_ => false,
	};
	let install = code.map(|code| format!("bash -c \"$(curl -fsSL {}/join/{}/{code})\"", app.origin, name.unwrap_or_default()));
	let only: Option<Vec<String>> = match name {
		Some(name) => Some(vec![name.into()]),
		None if user.admin => None,
		None => Some(agents.iter().map(|a| a.name.clone()).collect()),
	};
	let archive_of = agent.as_ref().filter(|_| !archive.is_empty());
	let chats = match archive_of {
		Some(a) => app.yard.chats(&a.name).await?,
		None => vec![],
	};
	let chat = chats.iter().find(|c| c.to == archive).cloned();
	if chat.is_none() && archive_of.is_some() && archive != "1" {
		refuse!("The archive no longer has that conversation.");
	}
	let (log, more) = match archive_of {
		// The list of conversations. A search goes through all of them.
		Some(_) if chat.is_none() && find.is_empty() => (vec![], false),
		Some(a) => app.yard.archived(&a.name, chat.as_ref(), &before, &find).await?,
		None => app.yard.recent(only.as_deref(), agent.as_ref().map_or("", |a| &a.cleared), &before, &find).await?,
	};
	let categories = if user.admin { app.yard.category_order().await? } else { Default::default() };
	let guide = if user.admin { yard::guide_step(&app.yard.guide().await?, &agents) } else { None };
	let talking = if user.admin { app.yard.talking().await? } else { Default::default() };
	// They name folders and show what is in files, as the raw errors do.
	let steps = match &agent {
		Some(a) if user.admin && !a.turn.is_empty() => app.yard.steps(&a.name, a.turn_at, None, ui::LIVE_STEPS).await?,
		_ => vec![],
	};
	let todos = match &agent {
		Some(a) => app.yard.todos(&a.name).await?,
		None => vec![],
	};
	let people: Vec<(String, bool)> = if user.admin { app.yard.people().await?.into_iter().map(|(name, p)| (name, p.admin)).collect() } else { vec![] };
	let admins: std::collections::BTreeSet<_> = app.logins.names().chain(people.iter().filter(|p| p.1).map(|p| &p.0)).collect();
	let operator = admins.first().filter(|_| user.admin && admins.len() == 1).map_or_else(String::new, |name| name.to_string());
	Ok(Some(ui::View { path: path.into(), user: user.clone(), people, nicks: app.yard.nicks().await?, operator, log, more, before, find, archive: archive_of.is_some(), chats, chat, category, categories, guide, talking, steps, todos, agents, agent, install, installing }))
}

/// The install command: GET is the script, POST registers the key that machine made. The code in the address is the login.
async fn join_request(app: &App, method: Method, path: &str, name: &str, code: &str, body: Bytes) -> Result<Response> {
	let agent = app.yard.get(name).await?;
	if method == Method::GET {
		let invited = app.yard.start(name, code).await?;
		let (mut saved, mut pi_host) = (vec![], None);
		for h in yard::with_saved_key().iter().filter(|_| !agent.session) {
			if let Some(login) = bao::Login::for_agent(&agent, h.id).await? {
				saved.push(h.id);
				pi_host = pi_host.or(login.host());
			}
		}
		return Ok(plain(start::start_script(&app.image, &agent, &format!("{}{path}", app.origin), &app.endpoints, &app.git_hosts, &pi_host.unwrap_or_default(), invited, &saved)));
	}
	if method != Method::POST {
		return Ok(StatusCode::METHOD_NOT_ALLOWED.into_response());
	}
	// The harness on the page was not among those that somebody chose there.
	if let Some(id) = body.strip_prefix(b"harness ") {
		if !app.yard.invited(name, code).await? {
			refuse!("This command was already used, or it expired.");
		}
		app.yard.set_harness(name, &String::from_utf8_lossy(id), "").await?;
		return Ok(plain(String::new()));
	}
	let public_key = String::from_utf8_lossy(&body).trim().to_string();
	if public_key == app.keys.public_key {
		refuse!("That key is already in use.");
	}
	let psk = wg::new_psk().await?;
	let before = app.yard.join(name, code, &public_key).await?;
	wg::remove_peer(&before.public_key).await?;
	let secrets = format!("agents/{name}");
	let kept: bao::AgentSecrets = bao::get(&secrets).await?.unwrap_or_default();
	bao::put(&secrets, &bao::AgentSecrets { private_key: None, psk: Some(psk.clone()), ..kept }).await?; // the relay no longer needs a private key for it
	wg::add_peer(&public_key, &agent.ip, &psk).await?; // after it is saved, or a restart would cut the agent off
	println!("{name} joined with its own key");
	Ok(plain(wg::client_config("@PRIVATE@", &agent.ip, &app.endpoints[0], &app.keys.public_key, &psk)))
}

/// Asked again at every request, so a new password, a new role or a deleted person counts at once.
async fn who_signed_in(app: &App, token: &str) -> Result<Option<User>> {
	let Some((name, mark)) = (if token.is_empty() { None } else { app.yard.signed_in(token).await? }) else { return Ok(None) };
	let person = app.yard.person(&name).await?;
	Ok(app.logins.now(&name, person.as_ref()).filter(|(_, now)| *now == mark).map(|(user, _)| user))
}

/// A file from another relay. Apart from the other forms, because it can be large: nothing is read before it is clear who sends it.
async fn import(app: &Arc<App>, from: IpAddr, headers: &HeaderMap, request: Request) -> Result<Response> {
	let header = |name| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default();
	if !app.from.contains(&from.to_canonical()) || header(header::ORIGIN) != app.origin {
		return Ok((StatusCode::FORBIDDEN, "Wrong origin").into_response());
	}
	let token = auth::token_in(header(header::COOKIE)).unwrap_or_default();
	let Some(user) = who_signed_in(app, token).await?.filter(|u| u.admin) else { return Ok(go("/login?to=/backup", None)) };
	let broken = |e: String| Refused(format!("The file did not arrive: {e}"));
	let mut form = Multipart::from_request(request, &()).await.map_err(|e| broken(e.body_text()))?;
	let (mut file, mut passphrase) = (Bytes::new(), String::new());
	while let Some(field) = form.next_field().await.map_err(|e| broken(e.body_text()))? {
		match field.name() {
			Some("file") => file = field.bytes().await.map_err(|e| broken(e.body_text()))?,
			Some("passphrase") => passphrase = field.text().await.map_err(|e| broken(e.body_text()))?,
			_ => {}
		}
	}
	let found = backup::open(&file, &passphrase)?;
	if found["clankyard"] == "setup" {
		let to = templates::import(app, found).await?;
		println!("{}: /import {to}", user.name);
		return Ok(go(&to, None));
	}
	backup::take_over(app, found).await?;
	println!("{}: /import, a whole relay. Starting again with its keys", user.name);
	tokio::spawn(async {
		sleep(Duration::from_secs(2)).await; // for the answer
		std::process::exit(0); // Docker starts it again
	});
	Ok(go("/backup?saved=all", None))
}

async fn ui_request(app: &Arc<App>, from: IpAddr, method: Method, uri: Uri, headers: &HeaderMap, body: Bytes) -> Result<Response> {
	if !app.from.contains(&from.to_canonical()) {
		return Ok(StatusCode::FORBIDDEN.into_response());
	}
	let path = uri.path();
	let parts: Vec<&str> = path.split('/').skip(1).collect();
	// These end up in a script, so nothing else may get through.
	let safe = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c));
	if let (&Method::GET, ["join", code]) = (&method, &parts[..])
		&& safe(code)
	{
		let mut agents = vec![];
		for agent in app.yard.start_all(code).await? {
			let saved = bao::Login::for_agent(&agent, &agent.harness).await?.is_some();
			agents.push((agent, saved));
		}
		return Ok(plain(start::swarm_script(&app.origin, code, &agents)));
	}
	if let ["join", name, code] = parts[..]
		&& safe(name)
		&& safe(code)
	{
		return join_request(app, method, path, name, code, body).await;
	}
	let header = |name| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default();
	let query = |key: &str| form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes()).find(|(k, _)| k == key).map(|(_, v)| v.into_owned()).unwrap_or_default();
	if method == Method::POST && header(header::ORIGIN) != app.origin {
		return Ok((StatusCode::FORBIDDEN, "Wrong origin").into_response());
	}
	let token = auth::token_in(header(header::COOKIE)).unwrap_or_default();
	let user = who_signed_in(app, token).await?;
	if path == "/login" && method == Method::POST {
		let form = Form(form_urlencoded::parse(&body).into_owned().collect());
		let (name, to) = (form.get("name").trim(), auth::safe_path(form.get("to")));
		let person = app.yard.person(name).await?;
		if app.logins.who(name, form.get("password"), person.as_ref()).await.is_none() {
			return Ok(shown(StatusCode::UNAUTHORIZED, ui::login(to, name, true)));
		}
		let Some((user, mark)) = app.logins.now(name, person.as_ref()) else { return Ok(StatusCode::UNAUTHORIZED.into_response()) };
		println!("{} logged in", user.name);
		return Ok(go(to, Some(auth::cookie(&app.yard.sign_in(&user.name, &mark).await?))));
	}
	let Some(user) = user else {
		if path == "/login" {
			return Ok(shown(StatusCode::OK, ui::login(auth::safe_path(&query("to")), "", false)));
		}
		// The login page needs it.
		if path == "/font.woff2" {
			return Ok(font());
		}
		if !header(header::ACCEPT).contains("text/html") {
			return Ok((StatusCode::UNAUTHORIZED, "You are logged out. Log in again in another tab, then try again here.").into_response());
		}
		let to = if method == Method::GET { uri.path_and_query().map_or("/", |p| p.as_str()) } else { "/" };
		return Ok(go(&format!("/login?{}", form_urlencoded::Serializer::new(String::new()).append_pair("to", to).finish()), None));
	};
	if path == "/login" {
		return Ok(go("/", None));
	}
	if path == "/logout" && method == Method::POST {
		app.yard.sign_out(token).await?;
		println!("{} logged out", user.name);
		return Ok(go("/login", Some(auth::cookie(""))));
	}
	let no_page = || shown(StatusCode::NOT_FOUND, ui::problem("This page does not exist, or it is not shared with you. An administrator can share an agent with you."));
	if !user.admin {
		let granted: Vec<String> = app.yard.list().await?.into_iter().filter(|a| a.users.contains(&user.name)).map(|a| a.name).collect();
		if !open_to_users(&method, &parts, &granted) {
			return Ok(no_page());
		}
	}

	if method == Method::POST {
		let form = Form(form_urlencoded::parse(&body).into_owned().collect());
		if let [what @ ("template" | "backup"), "export"] = parts[..] {
			let (name, file) = if what == "template" { templates::export(app, &user, &form).await? } else { (format!("relay-{}.clankyard", &yard::moment(yard::now())[..10]), backup::everything(app, backup::passphrase(&form)?).await?) };
			println!("{}: downloaded {name:?}", user.name);
			let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || "-._".contains(c) { c } else { '-' }).collect();
			let headers = [(header::CONTENT_TYPE, "application/octet-stream".into()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"clankyard-{name}\""))];
			return Ok((PAGE_HEADERS, headers, file).into_response());
		}
		let (location, what) = match parts[..] {
			["agents"] => {
				let to = templates::make_new(app, &form).await?;
				(to.clone(), format!("{path} {to}"))
			}
			["aegis"] => {
				let connection = aegis::Connection { server: aegis::check_server(form.get("server"))?, token: form.get("token").trim().into() };
				aegis::catalog(&connection).await?;
				bao::put("aegis", &connection).await?;
				*app.aegis.lock().await = None;
				("/aegis?saved=aegis".into(), path.into())
			}
			// The shared ones, and somebody's own.
			["logins", id] | ["logins", id, "remove"] | ["account", "logins", id] | ["account", "logins", id, "remove"] if yard::harness(id).is_some() => {
				let harness = yard::harness(id).expect("just found");
				let (page, person) = if parts[0] == "account" { ("/account", user.name.as_str()) } else { ("/logins", "") };
				let gone = parts.last() == Some(&"remove");
				if gone {
					bao::remove(&bao::Login::path(person, id)).await?;
				} else {
					bao::put(&bao::Login::path(person, id), &bao::Login::new(harness, |field| form.get(field).into())?).await?;
				}
				(format!("{page}?saved={id}{}", if gone { "-removed" } else { "" }), path.into())
			}
			["git"] | ["git", _] if git::share(&app.yard, parts.get(1).copied().unwrap_or_default(), &form).await? => ("/git?saved=shared".into(), path.into()),
			["account", "nick"] => {
				let nick = form.get("nick").trim();
				if app.logins.names().any(|n| *n != user.name && n.eq_ignore_ascii_case(nick)) {
					refuse!("Somebody else is called {nick}.");
				}
				app.yard.set_nick(&user.name, nick).await?;
				("/account?saved=nick".into(), path.into())
			}
			["account", "password"] => {
				if app.logins.has(&user.name) {
					refuse!("Your login is set in the relay's .env file, under UI_USERS. Change it there.");
				}
				// Asked again, for a browser that somebody left open.
				let person = app.yard.person(&user.name).await?;
				if app.logins.who(&user.name, form.get("current"), person.as_ref()).await.is_none() {
					refuse!("That is not your current password.");
				}
				app.yard.set_login(&user.name, login_entry(&user.name, &form)?).await?;
				("/login?to=/account".into(), path.into())
			}
			["people"] => {
				let name = form.get("name").trim();
				if app.logins.has(name) {
					refuse!("{name} is already an administrator, set in UI_USERS.");
				}
				let admin = is_admin(&form)?;
				app.yard.add_person(name, &Person { login: login_entry(name, &form)?, admin }).await?;
				(people_saved(name), format!("{path} {name}, {}", form.get("role")))
			}
			["people", name, "password"] => {
				app.yard.set_login(name, login_entry(name, &form)?).await?;
				(people_saved(name), path.into())
			}
			["people", name, "agents"] => {
				app.yard.share(name, &form.all("agents")).await?;
				(people_saved(name), path.into())
			}
			["people", name, "role"] => {
				let admin = is_admin(&form)?;
				app.yard.set_role(name, admin).await?;
				if !admin {
					bao::Login::forget_all_of(name).await?;
				}
				(people_saved(name), format!("{path}, {}", form.get("role")))
			}
			["people", name, "remove"] => {
				app.yard.remove_person(name).await?;
				bao::Login::forget_all_of(name).await?;
				("/people".into(), path.into())
			}
			["guide"] => {
				let step = form.get("step");
				app.yard.set_guide(step).await?;
				// The next thing to press is there.
				(if ["0", "1", "6"].contains(&step) { ui::OVERVIEW } else { "/" }.into(), format!("{path} {step}"))
			}
			["site", "sync"] => {
				let all: Vec<String> = app.yard.list().await?.into_iter().map(|a| a.name).collect();
				sync_all(&app.yard, &all).await?;
				(ui::SITE.into(), path.into())
			}
			["category", action] => {
				let Some(now) = act_on_category(app, action, &form).await? else { return Ok(StatusCode::NOT_FOUND.into_response()) };
				let to = if now.is_empty() { ui::SITE.into() } else { format!("{}&saved={action}", ui::category_path(&now)) };
				(to, format!("{path} {:?}", form.get("category")))
			}
			["template", action] => {
				let Some(to) = templates::act(app, &user, action, &form).await? else { return Ok(StatusCode::NOT_FOUND.into_response()) };
				let what = ["template", "agent", "category"].map(|f| form.get(f)).concat();
				(to.clone(), format!("{path} {what:?}, {to}"))
			}
			["agents", name, action] if act(app, &user, name, action, &form).await? => {
				let to = match action {
					"revoke" => "/".into(),
					"peers" | "people" | "describe" | "instructions" | "harness" | "account" | "sign-in" | "sign-in-code" | "sign-out" | "fresh" | "spare" | "context" | "reload" | "forget" | "clear" | "on" | "off" | "promote" | "demote" => format!("/agents/{name}?saved={action}#settings"),
					_ if ["aegis", "git", "mcp"].iter().any(|a| action.starts_with(a)) => format!("/agents/{name}?saved={action}#settings"),
					_ => format!("/agents/{name}"),
				};
				(to, path.into())
			}
			_ => return Ok(StatusCode::NOT_FOUND.into_response()),
		};
		println!("{}: {what}", user.name);
		news();
		return Ok((StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response());
	}
	if method != Method::GET {
		return Ok(StatusCode::METHOD_NOT_ALLOWED.into_response());
	}
	match parts[..] {
		["live"] => {
			return Ok(match view_of(app, &user, &query("at"), Asked::default()).await? {
				Some(view) => {
					let aegis = if ui::shows_aegis(&view) { known_aegis(app).await? } else { Arc::default() };
					shown(StatusCode::OK, ui::live(&view, &aegis))
				}
				None => StatusCode::NOT_FOUND.into_response(),
			});
		}
		["app.js"] => return Ok((PAGE_HEADERS, [(header::CONTENT_TYPE, "text/javascript")], include_str!("../assets/app.js")).into_response()),
		["font.woff2"] => return Ok(font()),
		["agents", name, "wg0.conf"] => {
			let agent = app.yard.get(name).await?;
			let Some(endpoint) = query("endpoint").parse().ok().and_then(|i: usize| app.endpoints.get(i)) else {
				return Ok(StatusCode::NOT_FOUND.into_response());
			};
			let kept: bao::AgentSecrets = bao::get(&format!("agents/{name}")).await?.unwrap_or_default();
			let Some(private_key) = kept.private_key else { refuse!("This agent made its own key, so only its machine has the config.") };
			let Some(psk) = kept.psk else { refuse!("This agent has no preshared key yet. Make a new install command for it.") };
			println!("{}: downloaded the config of {name}", user.name);
			return Ok(plain(wg::client_config(&private_key, &agent.ip, endpoint, &app.keys.public_key, &psk)));
		}
		_ => {}
	}
	let Some(view) = view_of(app, &user, path, Asked { before: query("before"), find: query("q").trim().into(), archive: query("archive"), category: query("name") }).await? else {
		return Ok(no_page());
	};
	if path == "/install" {
		let new: Vec<&String> = view.agents.iter().filter(|a| a.is_new()).map(|a| &a.name).collect();
		let asked: Vec<String> = form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes()).filter(|(k, _)| k == "agents").map(|(_, v)| v.into_owned()).collect();
		// One that was installed since is not in the next command.
		let chosen: Vec<String> = new.iter().filter(|n| asked.is_empty() || asked.contains(n)).map(|n| n.to_string()).collect();
		let code = if chosen.is_empty() { None } else { Some(app.yard.invite_all(&chosen).await?) };
		let more = ui::More { page: start::swarm_page(&view, &app.origin, &new, &chosen, code.as_deref()), ..Default::default() };
		let mut response = shown(StatusCode::OK, ui::page(&view, &app.endpoints, &Arc::default(), &more, ""));
		if code.is_some() {
			response.headers_mut().insert(header::REFRESH, start::SWARM_PAGE_S.into());
		}
		return Ok(response);
	}
	// What the script shows at once when somebody goes to another agent. The settings take longer, and come after it.
	if let (Some(agent), "messages") = (&view.agent, query("only").as_str()) {
		return Ok(shown(StatusCode::OK, ui::chat(&view, agent)));
	}
	// Aegis can be slow, so only what shows it asks. Right after a change, the answer must be new.
	let changed = path == "/aegis" || ["aegis", "context", "git"].iter().any(|a| query("saved").starts_with(a));
	let aegis = if changed { aegis_state(app).await? } else if ui::shows_aegis(&view) { known_aegis(app).await? } else { Arc::default() };
	let more = match (&view.agent, &parts[..]) {
		(Some(agent), _) if user.admin => {
			let just = query("saved");
			let reported = app.yard.reported(&agent.name).await?;
			look(&app.yard, &agent.name);
			let (servers, aegis_access) = servers::sections(agent, reported.as_ref(), &aegis, &just).await?;
			ui::More {
				git: git::section(agent, &aegis, &app.git_hosts, &just),
				servers,
				aegis_access,
				instructions: ui::own_instructions(agent, app.yard.instructions(&agent.name).await?, reported.as_ref(), &just),
				page: Html::default(),
			}
		}
		(None, ["account"]) if user.admin => {
			let mut logins = vec![];
			for harness in yard::with_saved_key() {
				logins.push((harness, bao::Login::of(&user.name, harness.id).await?));
			}
			ui::More { page: ui::own_logins(&logins, &query("saved")), ..Default::default() }
		}
		(None, ["logins" | "settings"]) => {
			let mut logins = vec![];
			for harness in yard::with_saved_key() {
				logins.push((harness, bao::Login::of("", harness.id).await?));
			}
			let page = if path == ui::OVERVIEW { ui::overview(&view, &logins, &app.yard.shared_git().await?, &aegis) } else { ui::logins(&logins, &query("saved"), &query("open")) };
			ui::More { page, ..Default::default() }
		}
		(None, ["git"]) => {
			let used = view.agents.iter().filter(|a| a.shares_key && !a.git_key.is_empty()).count();
			ui::More { page: git::shared_page(&app.yard.shared_git().await?, used, &query("saved")), ..Default::default() }
		}
		(None, ["backup"]) => {
			let empty = view.agents.is_empty() && templates::places(&app.yard).await?.is_empty();
			ui::More { page: backup::page(&query("saved"), empty), ..Default::default() }
		}
		(None, ["new"]) => ui::More { page: templates::list(&app.yard).await?, ..Default::default() },
		(None, ["template"]) => ui::More { page: templates::page(app, &view, query).await?, ..Default::default() },
		(None, ["category"]) => ui::More { page: ui::category(&view, &aegis, &app.git_hosts, &query("saved"))?, ..Default::default() },
		(None, ["agents", name, "steps"]) => {
			let agent = app.yard.get(name).await?;
			let Ok(from) = query("from").parse() else { return Ok(no_page()) };
			ui::More { page: ui::did_steps(&agent, &app.yard.steps(name, from, query("to").parse().ok(), ui::PAGE_STEPS).await?), ..Default::default() }
		}
		(None, ["agents", name, _]) => {
			let agent = app.yard.get(name).await?;
			let tools = mcp::tools(&agent).as_array().cloned().unwrap_or_default();
			ui::More { page: ui::reads(&agent, &tools, app.yard.reported(name).await?.as_ref()), ..Default::default() }
		}
		_ => Default::default(),
	};
	Ok(shown(StatusCode::OK, ui::page(&view, &app.endpoints, &aegis, &more, &query("saved"))))
}

/// Somebody's mistake is told to them. Anything else goes to the log.
fn failed(e: &anyhow::Error, browser: bool) -> Response {
	let (status, text) = if e.is::<Refused>() {
		(StatusCode::BAD_REQUEST, e.to_string())
	} else {
		eprintln!("{e:#}");
		(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on the server. Check whether it was done before you try again. An administrator can find the cause in the relay's log.".into())
	};
	if browser { shown(status, ui::problem(&text)) } else { (status, text).into_response() }
}

/* Start */

async fn valkey() -> ConnectionManager {
	let url = var("VALKEY_URL").unwrap_or("redis://valkey:6379".into());
	let config = ConnectionManagerConfig::new().set_response_timeout(Some(Duration::from_secs(10)));
	let client = redis::Client::open(url).expect("VALKEY_URL is an address");
	loop {
		match client.get_connection_manager_with_config(config.clone()).await {
			Ok(connection) => return connection,
			Err(e) => eprintln!("Waiting for Valkey: {e}"),
		}
		sleep(Duration::from_secs(5)).await;
	}
}

async fn server_keys() -> wg::Keys {
	let load = async || -> Result<wg::Keys> {
		if let Some(keys) = bao::get("server").await? {
			return Ok(keys);
		}
		let keys = wg::new_key().await?;
		bao::put("server", &keys).await?;
		Ok(keys)
	};
	loop {
		match load().await {
			Ok(keys) => return keys,
			Err(e) => eprintln!("Waiting for OpenBao (first time: run openbao/init.sh): {e:#}"),
		}
		sleep(Duration::from_secs(5)).await;
	}
}

fn need(name: &str) -> Result<String> {
	var(name).ok().filter(|v| !v.is_empty()).with_context(|| format!("{name} is not set: see .env.example"))
}
fn list(value: &str) -> Vec<String> {
	value.split(',').map(|v| v.trim().to_string()).collect()
}

#[tokio::main]
async fn main() -> Result<()> {
	let args: Vec<String> = std::env::args().skip(1).collect();
	if let [command, name] = &args[..]
		&& command == "login"
	{
		let mut password = String::new();
		stdin().read_to_string(&mut password)?;
		println!("{}", auth::entry(name, password.trim_end_matches(['\r', '\n']))?);
		return Ok(());
	}
	let logins = auth::Logins::new(&need("UI_USERS")?)?;
	let (origin, endpoints) = (need("UI_ORIGIN")?, list(&need("ENDPOINTS")?));
	let git_hosts = var("GIT_HOSTS").ok().filter(|v| !v.is_empty()).map(|v| list(&v)).unwrap_or_default();
	if let Some(bad) = git_hosts.iter().find(|h| git::check_host(h).is_none()) {
		anyhow::bail!("GIT_HOSTS has {bad:?}, which is not a name and a port, such as git.example.com:22");
	}
	let image = var("CLIENT_IMAGE").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "ghcr.io/krathos-systems/clankyard-client:latest".into());
	if !image.chars().all(|c| c.is_ascii_alphanumeric() || "._-/:@".contains(c)) {
		anyhow::bail!("CLIENT_IMAGE has {image:?}, which is not the name of an image"); // it goes into a shell script
	}
	let from = list(&need("UI_FROM")?).iter().map(|ip| ip.parse()).collect::<Result<_, _>>().context("UI_FROM holds IP addresses")?;
	let app = Arc::new(App { yard: Yard(valkey().await), logins, origin, from, endpoints, git_hosts, image, keys: server_keys().await, aegis: Mutex::default(), last_aegis: Default::default() });

	bao::Login::forget_claude(app.logins.names().chain(app.yard.people().await?.keys())).await?;
	wg::up(&app.keys.private_key).await?;
	for agent in app.yard.list().await? {
		let kept: bao::AgentSecrets = bao::get(&format!("agents/{}", agent.name)).await?.unwrap_or_default();
		match kept.psk {
			Some(psk) => wg::add_peer(&agent.public_key, &agent.ip, &psk).await?,
			None => eprintln!("{} has no preshared key, so it cannot connect until it is installed again", agent.name),
		}
		// For agents that reported before 2026-12-27, when this was not kept apart.
		if let Some(reported) = app.yard.reported(&agent.name).await? {
			app.yard.keep_checked(&agent.name, &reported).await?;
		}
	}
	let yard = app.yard.clone();
	tokio::spawn(async move {
		loop {
			if let Err(e) = yard.deliver_todos().await {
				eprintln!("Todos: {e:#}");
			}
			sleep(Duration::from_secs(3)).await;
		}
	});
	let shared = app.clone();
	let agents = Router::new().fallback(async move |ConnectInfo(from): ConnectInfo<SocketAddr>, method: Method, uri: Uri, body: Bytes| {
		agent_request(&shared, from.ip(), method, uri, body).await.unwrap_or_else(|e| failed(&e, false))
	});
	let shared = app.clone();
	let importing = async move |ConnectInfo(from): ConnectInfo<SocketAddr>, headers: HeaderMap, request: Request| {
		import(&shared, from.ip(), &headers, request).await.unwrap_or_else(|e| failed(&e, true))
	};
	let page = Router::new().route("/import", post(importing).layer(DefaultBodyLimit::max(backup::MAX_BYTES))).fallback(async move |ConnectInfo(from): ConnectInfo<SocketAddr>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
		let browser = headers.get(header::ACCEPT).is_some_and(|v| v.to_str().is_ok_and(|v| v.contains("text/html")));
		ui_request(&app, from.ip(), method, uri, &headers, body).await.unwrap_or_else(|e| failed(&e, browser))
	});
	let serve = async |address: String, router: Router| {
		let router = router.layer(DefaultBodyLimit::max(1_000_000)).into_make_service_with_connect_info::<SocketAddr>();
		anyhow::Ok(axum::serve(TcpListener::bind(address).await?, router).await?)
	};
	println!("The relay is up.");
	let mut stop = signal(SignalKind::terminate())?;
	tokio::select! {
		ended = serve(format!("{}:8000", wg::RELAY_IP), agents) => ended,
		ended = serve("0.0.0.0:8080".into(), page) => ended,
		_ = stop.recv() => Ok(()),
		_ = tokio::signal::ctrl_c() => Ok(()),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_runner_comes_with_every_file_it_needs_and_the_number_of_its_image() {
		assert!(RUNNER["image"].as_str().unwrap().parse::<u32>().is_ok() && RUNNER["id"].as_str().unwrap().len() == 12);
		let files = RUNNER["files"].as_object().unwrap();
		for text in files.values() {
			for needed in text.as_str().unwrap().split("from \"./").skip(1) {
				assert!(files.contains_key(needed.split('"').next().unwrap()), "{needed:.40}");
			}
		}
	}

	#[test]
	fn users_reach_their_agents_and_nothing_else() {
		let open = |method: Method, path: &str| open_to_users(&method, &path.split('/').skip(1).collect::<Vec<_>>(), &["mine".into()]);
		for path in ["/", "/all", "/live", "/account", "/app.js", "/font.woff2", "/agents/mine"] {
			assert!(open(Method::GET, path), "{path}");
		}
		for path in ["/site", "/site/machines", "/category", "/new", "/template", "/install", "/settings", "/aegis", "/logins", "/git", "/people", "/backup", "/agents/other", "/agents/mine/wg0.conf", "/agents/mine/context", "/agents/mine/steps", "/agents/mine/", "/agents/", "/x"] {
			assert!(!open(Method::GET, path), "{path}");
		}
		assert!(open(Method::POST, "/account/password") && open(Method::POST, "/account/nick"));
		assert!(open(Method::POST, "/agents/mine/send") && open(Method::POST, "/agents/mine/stop"));
		for path in ["/guide", "/backup/export", "/template/export", "/import", "/template/make", "/template/use", "/template/leads", "/category/spare", "/category/release", "/template/save", "/template/delete", "/site/sync", "/category/members", "/category/rename", "/category/move", "/category/talk", "/category/repos", "/category/sync", "/category/on", "/category/off", "/category/delete", "/agents/other/send", "/agents/other/stop", "/agents", "/category/add", "/aegis", "/logins/codex", "/logins/codex/remove", "/account/logins/codex", "/account/logins/codex/remove", "/git", "/git/key", "/git/remove", "/people", "/people/ana/password", "/people/ana/remove", "/people/ana/agents", "/people/ana/role"] {
			assert!(!open(Method::POST, path), "{path}");
		}
		for action in ["spare", "instructions", "git-add", "peers", "link", "promote", "demote", "people", "describe", "group", "forget", "archive", "reload", "invite", "clear", "delete-todo", "harness", "account", "sign-in", "sign-in-code", "sign-out", "fresh", "context", "aegis-key", "aegis-account", "aegis-renew", "aegis-look", "revoke", "on", "off", "git", "git-repos", "git-new-key", "git-key", "git-look", "git-off", "mcp-aegis", "mcp-remove", "mcp-key", "mcp-key-remove", "mcp-on", "mcp-look"] {
			assert!(!open(Method::POST, &format!("/agents/mine/{action}")), "{action}");
		}
	}
}
