//! MCP servers that run in an agent's own container. Aegis or a repository brings them, and each is switched on here. Two more kinds are kept in
//! OpenBao: Aegis itself, with a token that the relay made, and what was added here until 2026-12-28, which can only be removed.
//! An MCP file can refer to a key as `${NAME}`. Those are kept with the agent's other secrets, and the runner fills them in.
//!
//! The container gets their keys, so the agent can read them.
use std::collections::BTreeMap;

use anyhow::Result;
use maud::{Html, html};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
	Form, aegis, bao,
	yard::{Agent, Yard, Reported, now, refuse},
	own_account,
	ui::{Aegis, TEAM, at_once, choice, did, fold, live_part, on_agent, post, saved, tag},
};

/// Kept in OpenBao, under `servers/<agent>`.
#[derive(Default, Serialize, Deserialize)]
struct Servers(BTreeMap<String, Server>);

#[derive(Clone, Serialize, Deserialize)]
struct Server {
	/// A web address, or a command for a shell.
	run: String,
	/// Headers for an address, variables for a command.
	keys: BTreeMap<String, String>,
	/// For Aegis with a token that the relay made: what it may do, and when it ends.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	token: Option<(String, String)>,
}
impl Server {
	/// The way Claude Code wants it.
	fn config(&self) -> Value {
		if is_address(&self.run) {
			json!({ "type": "http", "url": self.run, "headers": self.keys })
		} else {
			json!({ "command": "bash", "args": ["-c", format!("exec {}", self.run)], "env": self.keys })
		}
	}
}

const MAX_KEYS: usize = 50;
/// The name and value of a key for MCP files, or why not.
pub fn key(name: &str, value: &str) -> Result<(String, String)> {
	let (name, value) = (name.trim(), value.trim());
	if name.len() > 64 || name.starts_with(|c: char| c.is_ascii_digit()) || name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
		refuse!("The name of a key has only letters, digits and _, such as GITHUB_TOKEN.");
	}
	// A harness would fill in a reference once more, and Pi runs what begins with "!" as a command.
	if value.is_empty() || value.len() > 4096 || value.contains(char::is_control) || value.contains("${") || value.starts_with('!') {
		refuse!("That value cannot be used: it must be one line of at most 4,096 bytes, without ${{ in it and without ! at the start.");
	}
	Ok((name.into(), value.into()))
}
async fn secrets(agent: &str) -> Result<bao::AgentSecrets> {
	Ok(bao::get(&format!("agents/{agent}")).await?.unwrap_or_default())
}

pub fn path(agent: &str) -> String {
	format!("servers/{agent}")
}
async fn load(agent: &str) -> Result<Servers> {
	Ok(bao::get(&path(agent)).await?.unwrap_or_default())
}
pub async fn forget(agent: &str) -> Result<()> {
	bao::remove(&path(agent)).await
}

/// What the container asks for: the servers added here, which ones of Aegis and its repositories it may start, and the keys for those.
pub async fn wanted(agent: &Agent) -> Result<Value> {
	let own: BTreeMap<_, _> = load(&agent.name).await?.0.iter().map(|(name, s)| (name.clone(), s.config())).collect();
	Ok(json!({ "id": agent.mcp_id, "own": own, "on": agent.mcp_on, "keys": secrets(&agent.name).await?.mcp_keys }))
}

fn is_address(run: &str) -> bool {
	run.starts_with("http://") || run.starts_with("https://")
}

/// Does what a button in this section asks. False when there is no such action.
pub async fn act(yard: &Yard, name: &str, action: &str, form: &Form) -> Result<bool> {
	let mut agent = yard.get(name).await?;
	match action {
		"mcp-aegis" => {
			let Some((aegis, id)) = own_account(&agent).await? else {
				refuse!("{name} has no account of its own in Aegis.");
			};
			let level = form.get("level");
			let made = aegis::new_token(&aegis, id, level).await?;
			give_access(yard, name, &aegis.server, level, made).await?;
		}
		"mcp-remove" => {
			let mut servers = load(name).await?;
			let gone = servers.0.remove(form.get("name"));
			// The agent could have kept its token.
			if gone.is_some_and(|s| s.token.is_some())
				&& let Some((aegis, id)) = own_account(&agent).await?
			{
				aegis::end_token(&aegis, id).await?;
			}
			bao::put(&path(name), &servers).await?;
			if form.get("name") == "aegis" {
				yard.set(name, &[("accessLevel", "")]).await?;
			}
		}
		"mcp-key" => {
			let (key, value) = key(form.get("name"), form.get("value"))?;
			let mut kept = secrets(name).await?;
			kept.mcp_keys.insert(key, value);
			if kept.mcp_keys.len() > MAX_KEYS {
				refuse!("An agent has at most {MAX_KEYS} keys.");
			}
			bao::put(&format!("agents/{name}"), &kept).await?;
		}
		"mcp-key-remove" => {
			let mut kept = secrets(name).await?;
			kept.mcp_keys.remove(form.get("name"));
			bao::put(&format!("agents/{name}"), &kept).await?;
		}
		"mcp-on" => agent.mcp_on = form.all("on"),
		"mcp-look" => {}
		_ => return Ok(false),
	}
	switch(yard, name, &agent.mcp_on).await?;
	Ok(true)
}
/// Keeps a new token for Aegis. `switch` makes the container fetch it.
pub async fn give_access(yard: &Yard, name: &str, server: &str, level: &str, made: aegis::NewToken) -> Result<()> {
	let mut servers = load(name).await?;
	let keys = [("AEGIS_SERVER".into(), server.into()), ("AEGIS_TOKEN".into(), made.token)].into();
	servers.0.insert("aegis".into(), Server { run: "aegis-mcp".into(), keys, token: Some((level.into(), made.token_expires_at)) });
	bao::put(&path(name), &servers).await?;
	yard.set(name, &[("accessLevel", level)]).await
}
/// Asks Aegis what this agent may do there now, for the page.
pub async fn look(yard: &Yard, name: &str) -> Result<()> {
	let access = async || anyhow::Ok(load(name).await?.0.remove("aegis").filter(|s| s.token.is_some()).map(|s| s.keys));
	let Some(keys) = access().await? else { return Ok(()) };
	let (Some(server), Some(token)) = (keys.get("AEGIS_SERVER"), keys.get("AEGIS_TOKEN")) else { return Ok(()) };
	let level = aegis::level(server, token).await?;
	// Not about a token that was replaced or ended meanwhile.
	if access().await?.as_ref() == Some(&keys) && yard.get(name).await?.access_level != level {
		yard.set(name, &[("accessLevel", &level)]).await?;
	}
	Ok(())
}
/// Exactly these of the delivered servers may run. Any other number makes the container fetch the list again.
pub async fn switch(yard: &Yard, name: &str, on: &[String]) -> Result<()> {
	yard.set(name, &[("mcpOn", &serde_json::to_string(on)?), ("mcpId", &now().to_string())]).await
}

/// Its servers, and its access to Aegis, which stands elsewhere on the page.
pub async fn sections(agent: &Agent, reported: Option<&Reported>, aegis: &Aegis, just: &str) -> Result<(Html, Html)> {
	let servers = load(&agent.name).await?;
	let keys: Vec<_> = secrets(&agent.name).await?.mcp_keys.into_keys().collect();
	Ok((html! { (show(agent, &servers, reported, just)) (keys_of(agent, &keys, just)) }, access(agent, &servers, aegis, just)))
}

/// How the servers of this agent do, or None while its container has not checked the newest list.
pub fn checked(agent: &Agent) -> Option<&BTreeMap<String, String>> {
	(agent.mcp.0 == agent.mcp_id).then_some(&agent.mcp.1)
}
const UNCHECKED: [&str; 2] = ["Not checked: offline", "Checking…"];
fn state(agent: &Agent, name: &str, on: bool) -> Html {
	live_part("mcp-state", &format!("{}/{name}", agent.name), html! {
		@if on {
			@match checked(agent).and_then(|all| all.get(name)) {
				None => span.checking { (UNCHECKED[usize::from(agent.online)]) },
				Some(why) if why.is_empty() => span.works { "Works" },
				Some(why) => span.error { (why) },
			}
		}
	})
}
/// Not shown. When it differs from what is on the page, the script fetches the list of servers again.
pub fn names(agent: &Agent) -> Html {
	html! { span data-servers=(agent.name) hidden { (agent.mcp_names) } }
}
/// Every state that is known, for a page that shows it already.
pub fn states(agent: &Agent) -> Html {
	html! { @for name in checked(agent).into_iter().flat_map(BTreeMap::keys) { (state(agent, name, true)) } }
}

fn may(level: &str) -> &str {
	match level {
		"editor" | "administrator" => "Can edit",
		"reader" => "Reader in Aegis",
		_ => "Can read",
	}
}
/// What Aegis said last, or nothing before that.
pub fn access_now(agent: &Agent) -> Html {
	html! { @if !agent.access_level.is_empty() { (access_value(agent, &agent.access_level)) } }
}
fn access_value(agent: &Agent, level: &str) -> Html {
	live_part("access", &agent.name, html! {
		@match level {
			"" | "none" => "None",
			aegis::ENDED => span.error { "Ended in Aegis" },
			level => (tag(TEAM, may(level))),
		}
	})
}

fn remove(agent: &Agent, name: &str, label: &str, confirm: String) -> Html {
	html! {
		form method="post" action=(on_agent(agent, "mcp-remove")) data-confirm=(confirm) {
			input type="hidden" name="name" value=(name);
			button aria-label={ (label) " " (name) } { (label) }
		}
	}
}

fn show(agent: &Agent, servers: &Servers, reported: Option<&Reported>, just: &str) -> Html {
	let old: Vec<_> = servers.0.iter().filter(|(_, s)| s.token.is_none()).collect();
	// One kept here goes before one with the same name from elsewhere.
	let delivered: Vec<_> = reported.iter().flat_map(|r| &r.servers).filter(|s| !servers.0.contains_key(&s.name)).collect();
	html! {
		(names(agent))
		@if delivered.is_empty() { p { "No servers yet. They come from the MCP file of a repository this agent has, or from Aegis." } }
		@else {
			(at_once(&on_agent(agent, "mcp-on"), "From its repositories and Aegis", just, html! {
				div.rows {
					@for s in &delivered {
						@let on = agent.mcp_on.contains(&s.name);
						label { span { b { (s.name) } (state(agent, &s.name, on)) code { (s.what) } } input.switch type="checkbox" name="on" value=(s.name) checked[on]; }
					}
				}
			}))
			p { "It uses their tools without asking, also for everybody who may message it. New ones start off." @if agent.session { " A change counts in new conversations." } }
		}
		@if !old.is_empty() {
			ul.servers {
				@for (name, s) in &old {
					li {
						div { b { (name) } (state(agent, name, true)) code { (s.run) } @if !s.keys.is_empty() { span { "With " (s.keys.keys().cloned().collect::<Vec<_>>().join(", ")) } } }
						(remove(agent, name, "Remove", format!("Remove {name}? It was added here, and the relay forgets its keys.")))
					}
				}
			}
			p { "Added here until 2026-12-28. They keep running until you remove them." }
		}
		(did(just, "mcp-remove", "Removed"))
		@if !delivered.is_empty() || !old.is_empty() { div.stack { (post(agent, "mcp-look", "", None, html! { "Check again" })) (did(just, "mcp-look", "Asked")) } }
	}
}

/// Only their names: a value never comes back to the page.
fn keys_of(agent: &Agent, keys: &[String], just: &str) -> Html {
	fold("Keys", html! { @if keys.is_empty() { "None" } @else { (keys.join(", ")) } }, just.starts_with("mcp-key"), html! {
		p { "An MCP file can ask for one as " code { "${NAME}" } ", so the key itself stays out of the repository." }
		@if !keys.is_empty() {
			ul.servers {
				@for name in keys {
					li {
						div { b { (name) } }
						form method="post" action=(on_agent(agent, "mcp-key-remove")) data-confirm={ "Remove " (name) "? Servers that ask for it stop working." } {
							input type="hidden" name="name" value=(name);
							button aria-label={ "Remove " (name) } { "Remove" }
						}
					}
				}
			}
		}
		form method="post" action=(on_agent(agent, "mcp-key")) {
			label { "Name" input name="name" required maxlength="64" pattern="[A-Za-z_][A-Za-z0-9_]*" autocomplete="off" spellcheck="false" placeholder="GITHUB_TOKEN"; }
			label { "Value" input type="password" name="value" required maxlength="4096" autocomplete="off"; }
			button { "Save key" }
		}
		(saved(just, "mcp-key")) (did(just, "mcp-key-remove", "Removed"))
		p { "The same name again replaces it. The agent can read its keys, and every server that is on can ask for each of them. So whoever can push to a repository with such a server can get them too." }
	})
}

fn access(agent: &Agent, servers: &Servers, aegis: &Aegis, just: &str) -> Html {
	let own = aegis.catalog.as_ref().is_ok_and(|c| aegis::own(agent, &aegis.server, &c.users).is_some());
	let access = servers.0.get("aegis").and_then(|s| s.token.as_ref());
	html! {
		@if own || access.is_some() {
			@let level = match access {
				Some((given, _)) if agent.access_level.is_empty() => given,
				Some(_) => &agent.access_level,
				None => "",
			};
			(fold("Access to Aegis", access_value(agent, level), just == "mcp-aegis", html! {
				@if let Some((_, ends)) = access { p { "Until " b { (ends.split('T').next().unwrap_or_default()) } ". " (state(agent, "aegis", true)) } }
				form method="post" action=(on_agent(agent, "mcp-aegis")) {
					fieldset { legend { "What it may do in Aegis" } (choice("level", &["collaborator", "editor"], if may(level) == "Can edit" { "editor" } else { aegis::READS }, TEAM, may)) }
					p { "With " b { "Can edit" } ", whoever may message this agent can have it change everybody's instructions. Aegis records what it does under its own name. Access lasts 90 days at most." }
					button { @if access.is_some() { "Replace access" } @else { "Give access" } }
				}
				@if access.is_some() { (remove(agent, "aegis", "End access", format!("End the access of {} to Aegis?", agent.name))) }
				(did(just, "mcp-aegis", "Access given"))
			}))
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::yard::Delivered;

	fn server(run: &str, key: &str, value: &str) -> Server {
		Server { run: run.into(), keys: [(key.to_string(), value.to_string())].into(), token: None }
	}

	#[test]
	fn what_was_added_before_still_runs() {
		assert_eq!(server("https://mcp.example.com/x", "X-Org", "1").config(), json!({ "type": "http", "url": "https://mcp.example.com/x", "headers": { "X-Org": "1" } }));
		assert_eq!(server("npx -y 'a b'", "KEY", "a=b").config(), json!({ "command": "bash", "args": ["-c", "exec npx -y 'a b'"], "env": { "KEY": "a=b" } }));
	}

	#[test]
	fn the_page_names_the_keys_and_never_shows_them() {
		let servers = Servers([("mine".to_string(), server("run <b>", "KEY", "s3cret"))].into());
		let mut agent = Agent { name: "a".into(), online: true, mcp_id: "2".into(), mcp: ("2".into(), [("mine".to_string(), String::new()), ("given".into(), "answered <401>".into())].into()), mcp_on: vec!["given".into()], ..Agent::default() };
		let delivered = |name: &str| Delivered { name: name.into(), what: "npx <i>".into() };
		let reported = Reported { servers: vec![delivered("given"), delivered("off"), delivered("mine")], ..Reported::default() };
		let page = |agent: &Agent| show(agent, &servers, Some(&reported), "").into_string();
		let now = page(&agent);
		for part in ["With KEY", "run &lt;b&gt;", "npx &lt;i&gt;", "Works", "answered &lt;401&gt;", "value=\"given\" checked", "value=\"off\">", "/mcp-remove"] {
			assert!(now.contains(part), "{part}");
		}
		assert!(!now.contains("s3cret") && !now.contains("value=\"mine\" checked"));
		// What was checked before the last change says nothing.
		agent.mcp.0 = "1".into();
		assert!(page(&agent).contains("Checking…") && !page(&agent).contains("answered"));
	}

	#[test]
	fn a_key_for_an_mcp_file_has_a_plain_name_and_never_shows() {
		assert_eq!(key(" GITHUB_TOKEN ", " a$&\"b ").unwrap(), ("GITHUB_TOKEN".into(), "a$&\"b".into()));
		for (name, value) in [("", "x"), ("1A", "x"), ("A-B", "x"), ("A}", "x"), ("É", "x"), (&*"A".repeat(65), "x"), ("A", " "), ("A", "a\nb"), ("A", "a${B}"), ("A", "!ls"), ("A", &*"x".repeat(4097))] {
			assert!(key(name, value).is_err(), "{name} {value}");
		}
		let kept = bao::AgentSecrets { mcp_keys: [("KEY".to_string(), "s3cret".to_string())].into(), ..Default::default() };
		assert_eq!(serde_json::to_value(&kept).unwrap(), json!({ "mcpKeys": { "KEY": "s3cret" } }));
		assert_eq!(serde_json::to_value(bao::AgentSecrets::default()).unwrap(), json!({}));
		let page = keys_of(&Agent { name: "a".into(), ..Agent::default() }, &kept.mcp_keys.into_keys().collect::<Vec<_>>(), "").into_string();
		assert!(page.contains("Remove KEY") && page.contains("/agents/a/mcp-key\"") && page.contains("${NAME}") && !page.contains("at-once"));
	}

	#[test]
	fn an_agent_with_its_own_account_chooses_what_it_may_do_there() {
		let old: Server = serde_json::from_value(json!({ "run": "aegis-mcp", "keys": {} })).unwrap();
		assert!(old.token.is_none(), "stored before there were such tokens");
		let user = aegis::User { id: 7, name: "a".into(), api_key_id: None, scopes: vec![], provisioning_mode: None };
		let catalog = aegis::Catalog { roles: Default::default(), teams: Default::default(), users: vec![user], repos: Ok(vec![]) };
		let aegis = Aegis { at: 0, server: "https://aegis.example".into(), catalog: Ok(catalog) };
		let mut agent = Agent { name: "a".into(), aegis_user: "7".into(), aegis_own: aegis.server.clone(), ..Agent::default() };
		let page = |agent: &Agent, servers| access(agent, &servers, &aegis, "").into_string();
		let own = page(&agent, Servers::default());
		assert!(own.contains("value=\"collaborator\" required checked") && own.contains("value=\"editor\"") && own.contains("Give access"));
		let given = Server { token: Some(("editor".into(), "2027-03-28T10:00:00Z".into())), ..server("aegis-mcp", "AEGIS_TOKEN", "aegt_s3cret") };
		let given = || Servers([("aegis".to_string(), given.clone())].into());
		let has = page(&agent, given());
		assert!(has.contains("value=\"editor\" required checked") && has.contains("2027-03-28") && has.contains("End access") && !has.contains("s3cret"));
		// Changed in Aegis itself.
		for (now, shown) in [("reader", "Reader in Aegis"), ("none", "None"), (aegis::ENDED, "Ended in Aegis")] {
			agent.access_level = now.into();
			let has = page(&agent, given());
			assert!(has.contains(shown) && has.contains("value=\"collaborator\" required checked"), "{now}");
			assert!(has.contains(&access_now(&agent).into_string()), "an open page shows it too");
		}
		agent.access_level.clear();
		assert!(access_now(&agent).into_string().is_empty());
		agent.aegis_own.clear();
		assert!(!page(&agent, Servers::default()).contains("Access to Aegis"));
	}
}
