//! The setup of an agent, or of a category with all its agents. It is copied to new agents right away, or kept as a template for later.
//! It has the keys that stand on the relay, but never a login in a container, a tunnel key or an account in Aegis: a copy gets its own.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use maud::{Html, html};
use serde::{Deserialize, Serialize};

use crate::{
	App, Form,
	auth::User,
	bao, git, servers,
	start::swarm_path,
	ui::{Aegis, MANY, REPO, ROLE, TEAM, View, how_many, key_owner, scopes, tag, titled},
	yard::{Agent, HARNESSES, Repo, Settings, Yard, harness, now, one_line, refuse},
};

/// In Valkey, by name. Their keys are in OpenBao, under `templates/<id>`.
const TEMPLATES: &str = "templates";
const MAX_NAME: usize = 40;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
	id: String,
	/// It was a category. Otherwise it is one agent.
	team: bool,
	category: String,
	/// Everybody in it may message each other.
	talks: bool,
	agents: Vec<Member>,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Member {
	name: String,
	session: bool,
	orchestrator: bool,
	about: String,
	harness: String,
	model: String,
	keeps: bool,
	/// Only for a copy that this person makes of an agent on their own logins. Nobody else may choose so.
	#[serde(skip)]
	runs_on: String,
	/// None when nobody wrote any here, or when Aegis does.
	instructions: Option<String>,
	/// Also agents outside this setup, which a copy may then message too.
	peers: Vec<String>,
	/// In Aegis. No role means no account there.
	role: String,
	teams: Vec<String>,
	/// Empty when it uses what is shared.
	git_key: String,
	git_name: String,
	git_email: String,
	repos: Vec<Repo>,
	mcp_on: Vec<String>,
}
/// By the name of the agent in the setup. Only its git key and the keys for its MCP files.
type Keys = BTreeMap<String, bao::AgentSecrets>;

fn member(agent: &Agent, instructions: Option<String>, aegis: &Aegis, user: &User) -> Result<Member> {
	let (mut role, mut teams) = (String::new(), vec![]);
	if !agent.aegis_user.is_empty() && !aegis.server.is_empty() {
		let Ok(catalog) = &aegis.catalog else { refuse!("Aegis does not answer, so the role and teams of {} are not known. Try again later.", agent.name) };
		if let Some(owner) = key_owner(agent, catalog) {
			(role, teams) = (scopes(owner, "role").into_iter().next().unwrap_or_default(), scopes(owner, "team"));
		}
	}
	let own = |text: &str, shared: bool| if shared { String::new() } else { text.to_string() };
	Ok(Member {
		name: agent.name.clone(),
		session: agent.session,
		orchestrator: agent.orchestrator,
		about: agent.about.clone(),
		harness: agent.harness.clone(),
		model: agent.model.clone(),
		keeps: agent.keeps,
		runs_on: if agent.runs_on == user.name { user.name.clone() } else { String::new() },
		instructions: instructions.filter(|_| agent.aegis_user.is_empty()),
		peers: if agent.talks { agent.peers.clone() } else { vec![] },
		role,
		teams,
		git_key: own(&agent.git_key, agent.shares_key),
		git_name: own(&agent.git_name, agent.shares_name),
		git_email: own(&agent.git_email, agent.shares_name),
		repos: agent.repos.clone(),
		mcp_on: agent.mcp_on.clone(),
	})
}

async fn kept(yard: &Yard, name: &str) -> Result<Option<Setup>> {
	let found: Option<String> = redis::AsyncCommands::hget(&mut yard.0.clone(), TEMPLATES, name).await?;
	Ok(found.map(|s| serde_json::from_str(&s)).transpose()?)
}
async fn names(yard: &Yard) -> Result<BTreeSet<String>> {
	Ok(redis::AsyncCommands::hkeys(&mut yard.0.clone(), TEMPLATES).await?)
}

/// What `template`, `agent` or `category` names, with its keys.
async fn find(app: &App, user: &User, field: impl Fn(&str) -> String) -> Result<(Setup, Keys)> {
	let (template, agent, category) = (field("template"), field("agent"), field("category"));
	if !template.is_empty() {
		let Some(setup) = kept(&app.yard, &template).await? else { refuse!("There is no template {template}.") };
		let keys = bao::get(&format!("templates/{}", setup.id)).await?.unwrap_or_default();
		return Ok((setup, keys));
	}
	let team = agent.is_empty();
	let members = if team { app.yard.members(&category).await? } else { vec![agent] };
	if members.is_empty() {
		refuse!("There are no agents in {category} to copy.");
	}
	let aegis = crate::aegis_state(app).await?;
	let (mut setup, mut keys) = (Setup { team, category, ..Default::default() }, Keys::new());
	for name in members {
		let agent = app.yard.get(&name).await?;
		if !team {
			setup.category = agent.group.clone();
		}
		setup.agents.push(member(&agent, app.yard.instructions(&name).await?, &aegis, user)?);
		let has: bao::AgentSecrets = bao::get(&format!("agents/{name}")).await?.unwrap_or_default();
		keys.insert(name, bao::AgentSecrets { ssh_key: has.ssh_key, mcp_keys: has.mcp_keys, ..Default::default() });
	}
	setup.talks = team && app.yard.talking().await?.contains(&setup.category);
	Ok((setup, keys))
}

/// A name that nobody has, and that is taken from here on.
fn free(name: &str, taken: &mut BTreeSet<String>) -> String {
	let other = |n: usize| {
		let end = format!("-{n}");
		format!("{}{end}", &name[..name.len().min(31 - end.len())])
	};
	let new = if taken.contains(name) { (2..).map(other).find(|n| !taken.contains(n)).expect("there are more numbers than agents") } else { name.into() };
	taken.insert(new.clone());
	new
}
/// Whom a copy may message: the copies of those in the setup, and the same others.
fn peers_of(member: &Member, names: &BTreeMap<String, String>) -> Vec<String> {
	member.peers.iter().map(|p| names.get(p).unwrap_or(p).clone()).collect()
}

/// Makes what the form of a new agent asks: one or more without any setup.
pub async fn make_new(app: &App, form: &Form) -> Result<String> {
	let new = Member { name: form.get("name").trim().into(), session: form.get("kind") == "remote", harness: HARNESSES[0].id.into(), ..Default::default() };
	if !["", "remote"].contains(&form.get("kind")) {
		refuse!("Choose an agent or a session.");
	}
	let setup = Setup { agents: vec![new], ..Default::default() };
	build(app, form, &setup, &Keys::new(), &[form.get("name").trim().into()]).await
}
/// Makes the copies that a form asks for.
async fn make(app: &App, user: &User, form: &Form) -> Result<String> {
	let (setup, keys) = find(app, user, |f| form.get(f).into()).await?;
	let names: Vec<String> = setup.agents.iter().map(|m| form.get(&format!("name-{}", m.name)).trim().into()).collect();
	build(app, form, &setup, &keys, &names).await
}
/// Makes the new agents, all or none, and says which page shows them. `names` are for the agents of the setup, in their order.
async fn build(app: &App, form: &Form, setup: &Setup, keys: &Keys, names: &[String]) -> Result<String> {
	let yard = &app.yard;
	let category = one_line(form.get("into"));
	let new = !yard.category_names().await?.iter().any(|c| c.to_lowercase() == category.to_lowercase());
	if setup.team && (category.is_empty() || !new) {
		refuse!("Choose a name for the new category that no other one has.");
	}
	for name in names {
		yard.check_new(name).await?;
	}
	if names.iter().collect::<BTreeSet<_>>().len() < names.len() {
		refuse!("Give every agent a name of its own.");
	}
	let copies: BTreeMap<String, String> = setup.agents.iter().map(|m| m.name.clone()).zip(names.iter().cloned()).collect();
	let mut all: Vec<(&Member, String)> = setup.agents.iter().zip(names.iter().cloned()).collect();
	if !setup.team && !form.get("many").is_empty() {
		let Some(many) = form.get("many").trim().parse().ok().filter(|n| (1..=MANY).contains(n)) else { refuse!("Choose 1 to {MANY} agents at once.") };
		let mut taken: BTreeSet<String> = yard.list().await?.into_iter().map(|a| a.name).chain(names.iter().cloned()).collect();
		while all.len() < many {
			all.push((&setup.agents[0], free(&names[0], &mut taken)));
		}
	}
	let mut made = vec![];
	let work = async {
		for (m, name) in &all {
			crate::create(app, name, if m.session { "remote" } else { "" }).await?;
			made.push(name);
			fill(app, name, &category, m, keys.get(&m.name)).await?;
		}
		for (m, name) in &all {
			yard.configure(name, Settings { peers: Some(peers_of(m, &copies)), ..Settings::default() }).await?;
		}
		if setup.talks { yard.let_talk(&category, true).await } else { Ok(()) }
	};
	if let Err(e) = work.await {
		for name in made {
			if let Err(e) = crate::delete_agent(app, name).await {
				eprintln!("{name}, which could not be finished, is still there: {e:#}");
			}
		}
		if new && !category.is_empty() {
			yard.delete_category(&category).await.ok(); // it may not have been made yet
		}
		return Err(e);
	}
	Ok(if all.len() > 1 { swarm_path(all.iter().map(|(_, name)| name)) } else { format!("/agents/{}", all[0].1) })
}
async fn fill(app: &App, name: &str, category: &str, m: &Member, keys: Option<&bao::AgentSecrets>) -> Result<()> {
	let yard = &app.yard;
	if let Some(keys) = keys {
		let path = format!("agents/{name}");
		let own: bao::AgentSecrets = bao::get(&path).await?.unwrap_or_default();
		bao::put(&path, &bao::AgentSecrets { ssh_key: keys.ssh_key.clone(), mcp_keys: keys.mcp_keys.clone(), ..own }).await?;
	}
	yard.describe(name, category, Some(&m.about)).await?;
	if !m.session {
		yard.set_harness(name, &m.harness, &m.model).await?;
		yard.run_on(name, &m.runs_on).await?;
	}
	yard.set(name, &[("keeps", if m.keeps { "1" } else { "" })]).await?;
	let mut agent = yard.get(name).await?;
	if !m.git_key.is_empty() {
		(agent.git_key, agent.shares_key) = (m.git_key.clone(), false);
	}
	if !m.git_name.is_empty() {
		(agent.git_name, agent.git_email, agent.shares_name) = (m.git_name.clone(), m.git_email.clone(), false);
	}
	if git::not_ready(&agent).is_empty() {
		agent.repos = m.repos.clone();
	}
	agent.git_id = now().to_string();
	yard.set_git(&agent).await?;
	servers::switch(yard, name, &m.mcp_on).await?;
	if let Some(text) = &m.instructions {
		yard.instruct(name, text).await?;
	}
	if !m.role.is_empty() && bao::get::<crate::aegis::Connection>("aegis").await?.is_some() {
		crate::give_account(app, name, &m.role, &m.teams).await?;
	}
	if m.orchestrator { yard.promote(name, true).await } else { Ok(()) }
}

/// Does what a button asks, and says which page comes next. None when there is no such action.
pub async fn act(app: &App, user: &User, action: &str, form: &Form) -> Result<Option<String>> {
	let mut db = app.yard.0.clone();
	match action {
		"make" => return make(app, user, form).await.map(Some),
		"save" => {
			let name = one_line(form.get("as"));
			if name.is_empty() || name.chars().count() > MAX_NAME {
				refuse!("The name of a template is 1 to {MAX_NAME} characters.");
			}
			let taken = || crate::yard::Refused(format!("There is already a template {name}. Delete that one first, or choose another name."));
			if names(&app.yard).await?.iter().any(|n| n.to_lowercase() == name.to_lowercase()) {
				return Err(taken().into());
			}
			let (mut setup, keys) = find(app, user, |f| form.get(f).into()).await?;
			setup.id = uuid::Uuid::new_v4().to_string();
			let path = format!("templates/{}", setup.id);
			bao::put(&path, &keys).await?;
			if !redis::AsyncCommands::hset_nx::<_, _, _, bool>(&mut db, TEMPLATES, &name, serde_json::to_string(&setup)?).await? {
				bao::remove(&path).await?;
				return Err(taken().into());
			}
			Ok(Some(path_of("template", &name)))
		}
		"delete" => {
			let name = form.get("template");
			let Some(setup) = kept(&app.yard, name).await? else { refuse!("There is no template {name}.") };
			bao::remove(&format!("templates/{}", setup.id)).await?; // first, so no key stays behind
			redis::AsyncCommands::hdel::<_, _, ()>(&mut db, TEMPLATES, name).await?;
			Ok(Some("/new".into()))
		}
		_ => Ok(None),
	}
}

/// A new agent gets this name. Templates that name an older one outside their own agents must not let copies message it.
pub async fn forget_name(yard: &Yard, agent: &str) -> Result<()> {
	for name in names(yard).await? {
		let Some(mut setup) = kept(yard, &name).await? else { continue };
		if setup.agents.iter().any(|m| m.name == agent) || !setup.agents.iter().any(|m| m.peers.iter().any(|p| p == agent)) {
			continue;
		}
		setup.agents.iter_mut().for_each(|m| m.peers.retain(|p| p != agent));
		redis::AsyncCommands::hset::<_, _, _, ()>(&mut yard.0.clone(), TEMPLATES, &name, serde_json::to_string(&setup)?).await?;
	}
	Ok(())
}

pub fn path_of(kind: &str, name: &str) -> String {
	format!("/template?{}", url::form_urlencoded::Serializer::new(String::new()).append_pair(kind, name).finish())
}

/// For the page of a new agent.
pub async fn list(yard: &Yard) -> Result<Html> {
	let names = names(yard).await?;
	Ok(html! {
		section.part #templates {
			h3 { "From a template" }
			@if names.is_empty() { p { "None yet. Save an agent or a whole category as one: the button is in its settings." } }
			@else { div.stack { @for name in &names { a.button href=(path_of("template", name)) { (name) } } } }
		}
	})
}

pub async fn page(app: &App, view: &View, field: impl Fn(&str) -> String) -> Result<Html> {
	let (setup, keys) = find(app, &view.user, &field).await?;
	let source = ["template", "agent", "category"].map(|f| (f, field(f))).into_iter().find(|(_, name)| !name.is_empty()).unwrap_or_default();
	let shared = app.yard.shared_git().await?;
	let connected = bao::get::<crate::aegis::Connection>("aegis").await?.is_some();
	Ok(show(view, &source, &setup, &keys, (!shared.key.is_empty(), !shared.name.is_empty()), connected))
}
/// `shared` is whether there is a shared git key, and a shared name for commits.
fn show(view: &View, (kind, name): &(&str, String), setup: &Setup, keys: &Keys, shared: (bool, bool), connected: bool) -> Html {
	let saved = *kind == "template";
	let hidden = html! { input type="hidden" name=(kind) value=(name); };
	let mut taken: BTreeSet<String> = view.agents.iter().map(|a| a.name.clone()).collect();
	let has = |c: &str| view.categories.iter().any(|o| o.to_lowercase() == c.to_lowercase());
	let into = if setup.team && has(&setup.category) {
		let base: String = setup.category.chars().take(MAX_NAME - 4).collect();
		(2..).map(|n| format!("{base} {n}")).find(|c| !has(c)).expect("there are more numbers than categories")
	} else {
		setup.category.clone()
	};
	titled(&if saved { name.clone() } else { format!("Copy {name}") }, html! {
		div.page {
			form method="post" action="/template/make" {
				(hidden)
				@if setup.team { label { "Name of the new category" input name="into" required maxlength="40" value=(into) autocomplete="off"; } }
				@for m in &setup.agents {
					section.part.box {
						label { @if setup.team { "New agent like " (m.name) } @else { "Name of the new agent" }
							input name={ "name-" (m.name) } required pattern="[a-z][a-z0-9\\-]{0,30}" value=(free(&m.name, &mut taken)) autocapitalize="none" autocomplete="off" spellcheck="false"; }
						(what(m, keys.get(&m.name), shared, connected))
					}
				}
				@if !setup.team {
					(how_many())
					label { "Category" input name="into" value=(into) maxlength="40" list="categories" autocomplete="off" placeholder="None"; }
					datalist #categories { @for c in &view.categories { option value=(c) {} } }
				}
				button.solid { @if setup.agents.len() == 1 { @if setup.team { "Create agent" } @else { "Create" } } @else { "Create " (setup.agents.len()) " agents" } }
			}
			p { "Then you install them with one command. Agents on Claude Code ask for a Claude login there. Who may use it, its messages and its conversation are not copied." }
			@if saved {
				form.apart method="post" action="/template/delete" data-confirm={ "Delete the template " (name) " and the keys in it? Agents made from it stay." } { (hidden) button.danger { "Delete this template" } }
			} @else {
				form.apart method="post" action="/template/save" {
					(hidden)
					label { "Or keep it as a template" input name="as" required maxlength=(MAX_NAME) value=(name) autocomplete="off"; }
					p { "As it is now, with its keys. Later changes to " (name) " do not change the template." }
					button { "Save as template" }
				}
			}
		}
	})
}
/// What a copy gets. Keys by name only.
fn what(m: &Member, keys: Option<&bao::AgentSecrets>, shared: (bool, bool), connected: bool) -> Html {
	let runs = harness(&m.harness).map_or("", |h| h.name);
	let model = harness(&m.harness).and_then(|h| h.models.iter().find(|(id, _)| !id.is_empty() && *id == m.model)).map(|(_, name)| *name);
	let git = (!m.git_key.is_empty() || shared.0) && (!m.git_name.is_empty() || shared.1);
	let names: Vec<&str> = keys.into_iter().flat_map(|k| k.ssh_key.iter().map(|_| "its git key").chain(k.mcp_keys.keys().map(String::as_str))).collect();
	let row = |label: &str, value: Html| html! { div { dt { (label) } dd { (value) } } };
	html! {
		dl {
			(row("Kind", html! { @if m.session { "Session" } @else { (runs) @if let Some(model) = model { " · " (model) } } @if m.orchestrator { ", orchestrator" } }))
			@if !m.about.is_empty() { (row("Description", html! { (m.about) })) }
			@if m.instructions.as_ref().is_some_and(|t| !t.is_empty()) { (row("Instructions", html! { "As written on its page" })) }
			@if !m.role.is_empty() { (row("Aegis", html! { @if connected { (tag(ROLE, &m.role)) @for t in &m.teams { (tag(TEAM, t)) } " A new account, which can read" } @else { "Left out: Aegis is not connected" } })) }
			@if !m.repos.is_empty() { (row("Repositories", html! { @if git { @for r in &m.repos { (tag(REPO, &r.name)) } } @else { "Left out: there is no git key or name for commits" } })) }
			@if !m.mcp_on.is_empty() { (row("MCP servers on", html! { (m.mcp_on.join(", ")) })) }
			@if !m.peers.is_empty() { (row("Can message", html! { (m.peers.join(", ")) })) }
			@if !names.is_empty() { (row("Keys", html! { (names.join(", ")) })) }
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn aegis(server: &str, catalog: Result<crate::aegis::Catalog, String>) -> Aegis {
		Aegis { at: 0, server: server.into(), catalog }
	}

	#[test]
	fn a_new_name_is_free_and_short_enough() {
		let mut taken = ["scout", "scout-2"].map(String::from).into();
		assert_eq!(free("scout", &mut taken), "scout-3");
		assert_eq!(free("scout", &mut taken), "scout-4");
		let long = "a".repeat(31);
		assert_eq!(free(&long, &mut taken), long);
		assert_eq!(free(&long, &mut taken), format!("{}-2", "a".repeat(29)));
	}

	#[test]
	fn copies_message_each_other_and_not_the_originals() {
		let lead = Member { peers: vec!["worker".into(), "outside".into()], ..Default::default() };
		assert_eq!(peers_of(&lead, &[("worker".into(), "worker-2".into())].into()), ["worker-2", "outside"]);
	}

	#[test]
	fn a_setup_leaves_out_what_is_shared_or_of_somebody_else() {
		let agent = Agent { name: "a".into(), runs_on: "ana".into(), git_key: "shared".into(), shares_key: true, git_name: "Own".into(), peers: vec!["old".into()], ..Default::default() };
		let none = aegis("", Err(String::new()));
		let of = |user: &str| member(&agent, Some("Be kind".into()), &none, &User { name: user.into(), admin: true }).unwrap();
		let m = of("bo");
		assert!(m.runs_on.is_empty() && m.git_key.is_empty() && m.peers.is_empty());
		assert_eq!((m.git_name.as_str(), m.instructions.as_deref()), ("Own", Some("Be kind")));
		assert_eq!(of("ana").runs_on, "ana");
		assert!(!serde_json::to_string(&Setup { agents: vec![of("ana")], ..Default::default() }).unwrap().contains("ana"));
	}

	#[test]
	fn nothing_is_copied_when_the_role_is_not_known() {
		let agent = Agent { name: "a".into(), aegis_user: "7".into(), ..Default::default() };
		assert!(member(&agent, None, &aegis("https://aegis", Err("down".into())), &User::default()).is_err());
	}

	#[test]
	fn the_page_names_keys_and_never_shows_them() {
		let setup = Setup { agents: vec![Member { name: "a".into(), harness: "codex".into(), ..Default::default() }], ..Default::default() };
		let keys = [("a".to_string(), bao::AgentSecrets { ssh_key: Some("PRIVATE".into()), mcp_keys: [("FORGE_TOKEN".into(), "hush".into())].into(), ..Default::default() })].into();
		let view = View { agents: vec![Agent { name: "a".into(), ..Default::default() }], ..Default::default() };
		let html = show(&view, &("agent", "a".into()), &setup, &keys, (false, false), false).into_string();
		assert!(html.contains("its git key, FORGE_TOKEN") && html.contains("value=\"a-2\""));
		assert!(!html.contains("PRIVATE") && !html.contains("hush"));
	}
}
