//! Git for agents: an SSH key for each or one they share, and the repositories it works in, added by their address or chosen from those that Aegis has.
//!
//! The agent gets the key, so the key is what limits it: the chosen repositories are cloned, and named in its rules.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use maud::{Html, html};
use tokio::{fs, io::AsyncWriteExt, sync::Mutex};
use url::Url;
use uuid::Uuid;

use crate::{
	Form,
	aegis::Remote,
	bao,
	yard::{Agent, Gone, Yard, Repo, SharedGit, now, refuse, sync_slot},
	ui::{Aegis, REPO, at_once, chips, copy_button, did, fact, fold, live_part, on_agent, post, server_settings},
	wg::run,
};

/// A host with the port of its SSH server. `GIT_HOSTS` is a list of these.
pub fn check_host(host: &str) -> Option<(&str, u16)> {
	let (name, port) = host.split_once(':')?;
	Some((name, port.parse().ok().filter(|p| *p > 0)?)).filter(|(name, _)| plain(name))
}

/// Safe in a script, an address and a folder's name, and no option for a command.
fn plain(text: &str) -> bool {
	!text.is_empty() && !text.starts_with('-') && ![".", ".."].contains(&text) && text.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// Where to clone a repository from over SSH, or None when Aegis has it in a form that cannot be used.
fn over_ssh(remote: &Remote, hosts: &[String]) -> Option<Repo> {
	let raw = remote.clone_url.as_deref().filter(|u| !u.is_empty()).unwrap_or(&remote.remote_url).trim();
	let (user, host, port, path) = if raw.contains("://") {
		let url = Url::parse(raw).ok()?;
		let ssh = url.scheme() == "ssh";
		let user = if ssh && !url.username().is_empty() { url.username() } else { "git" };
		(user.to_string(), url.host_str()?.to_string(), url.port().filter(|_| ssh), url.path().to_string())
	} else {
		// git@host:owner/repo, or host/owner/repo as Aegis itself writes it.
		let (user, rest) = raw.split_once('@').unwrap_or(("git", raw));
		let (host, path) = rest.split_once([':', '/'])?;
		(user.into(), host.into(), None, path.into())
	};
	let path = path.trim_matches('/');
	let path = path.strip_suffix(".git").unwrap_or(path);
	// /work/project is the shared folder.
	let good = plain(&user) && plain(&host) && path.split('/').all(plain) && !path.starts_with('.') && path.split('/').next() != Some("project");
	if !good {
		println!("left out the repository {raw:?}: no usable address");
		return None;
	}
	let port = port.or_else(|| hosts.iter().filter_map(|h| check_host(h)).find(|(name, _)| name.eq_ignore_ascii_case(&host)).map(|(_, port)| port));
	let port = port.filter(|p| *p != 22).map(|p| format!(":{p}")).unwrap_or_default();
	Some(Repo { name: format!("{host}/{path}"), url: format!("ssh://{user}@{host}{port}/{path}.git"), path: path.into() })
}

/// The repository at an address that somebody typed.
pub fn at_address(address: &str, hosts: &[String]) -> Result<Repo> {
	let Some(repo) = over_ssh(&Remote { remote_url: address.into(), clone_url: None }, hosts) else {
		refuse!("That is no address of a repository. It looks like git@github.com:owner/repo.git or https://github.com/owner/repo");
	};
	Ok(repo)
}

/// By name: what Aegis has, and what these agents have already.
pub fn known(agents: &[Agent], aegis: &Aegis, hosts: &[String]) -> BTreeMap<String, Repo> {
	let listed = aegis.catalog.as_ref().ok().and_then(|c| c.repos.as_ref().ok()).into_iter().flatten().filter_map(|r| over_ssh(r, hosts));
	agents.iter().flat_map(|a| &a.repos).cloned().chain(listed).map(|r| (r.name.clone(), r)).collect()
}
fn choices(agent: &Agent, aegis: &Aegis, hosts: &[String]) -> BTreeMap<String, Repo> {
	known(std::slice::from_ref(agent), aegis, hosts)
}

/// Gives the agent exactly these, at this moment. Its container removes the clones of what it no longer has. Not for when it loses its key: then clones stay.
fn replace(agent: &mut Agent, repos: Vec<Repo>, at: String) {
	for old in std::mem::replace(&mut agent.repos, repos) {
		agent.gone.retain(|g| g.path != old.path);
		agent.gone.push(Gone { path: old.path, at: at.clone() });
	}
	agent.gone.retain(|g| !agent.repos.iter().any(|r| r.path.eq_ignore_ascii_case(&g.path)));
	agent.git_id = at;
}
/// These, out of `all`. Refuses one that is not in there, and two in one folder.
fn chosen(mut all: BTreeMap<String, Repo>, names: &[String]) -> Result<Vec<Repo>> {
	if let Some(unknown) = names.iter().find(|r| !all.contains_key(*r)) {
		refuse!("There is no repository {unknown} to choose. Add it by its address.");
	}
	let repos: Vec<_> = names.iter().filter_map(|r| all.remove(r)).collect();
	let mut folders = BTreeSet::new();
	if let Some(twice) = repos.iter().find(|r| !folders.insert(r.path.to_lowercase())) {
		refuse!("Two of these would both go in the folder {}. Choose one.", twice.path);
	}
	Ok(repos)
}
/// For an orchestrator: only what Aegis or an agent has, never a new address.
pub async fn choose(yard: &Yard, aegis: &Aegis, hosts: &[String], name: &str, names: &[String]) -> Result<()> {
	let _one = ONE.lock().await;
	let mut agent = yard.get(name).await?;
	let why = not_ready(&agent);
	if !names.is_empty() && !why.is_empty() {
		refuse!("{name} has {why}, so it can have no repositories. An administrator sets that up.");
	}
	let all = known(&yard.list().await?, aegis, hosts);
	if let Some(unknown) = names.iter().find(|r| !all.contains_key(*r)) {
		refuse!("{unknown} is not one of `known_repositories`. An administrator can add it by its address.");
	}
	replace(&mut agent, chosen(all, names)?, sync_slot().to_string());
	yard.set_git(&agent).await
}

/// Runs in a folder in memory that is gone afterwards: `ssh-keygen` only works with files.
async fn with_folder<T>(work: impl AsyncFnOnce(&str) -> Result<T>) -> Result<T> {
	let folder = format!("/dev/shm/clankyard-{}", Uuid::new_v4());
	fs::DirBuilder::new().mode(0o700).create(&folder).await?;
	let result = work(&format!("{folder}/key")).await;
	fs::remove_dir_all(&folder).await?;
	result
}
async fn new_key() -> Result<String> {
	with_folder(async |file| {
		run("ssh-keygen", &["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", file], "").await?;
		Ok(fs::read_to_string(file).await?)
	})
	.await
}
/// The public half, without the comment. Refuses what is no private key, and one with a passphrase, which an agent cannot type.
pub async fn public_half(key: &str) -> Result<String> {
	with_folder(async |file| {
		fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file).await?.write_all(key.as_bytes()).await?;
		match run("ssh-keygen", &["-y", "-P", "", "-f", file], "").await {
			Ok(public) => Ok(public.split(' ').take(2).collect::<Vec<_>>().join(" ")),
			Err(e) => {
				eprintln!("A key was refused: {e:#}");
				refuse!("That is not a private SSH key, or it has a passphrase. Paste the whole file, with its first and last line.")
			}
		}
	})
	.await
}

/// The key somebody pasted, or a new one, with its public half.
async fn key_of(pasted: &str) -> Result<(String, String)> {
	// Browsers send line breaks as \r\n, and the file must end with one.
	let key = if pasted.trim().is_empty() { new_key().await? } else { format!("{}\n", pasted.replace("\r\n", "\n").trim()) };
	let public = public_half(&key).await?;
	Ok((key, public))
}
/// The name and email for commits.
pub fn identity(form: &Form) -> Result<(String, String)> {
	let one_line = |field| form.get(field).split_whitespace().collect::<Vec<_>>().join(" ");
	let (n, e) = (one_line("name"), one_line("email"));
	if n.is_empty() || !e.contains('@') || n.len() + e.len() > 200 || [&n, &e].iter().any(|t| t.contains(['<', '>'])) {
		refuse!("Commits need a name and an email address.");
	}
	Ok((n, e))
}

/// Where OpenBao has the shared key.
const SHARED: &str = "git";
/// The private key for its container. The shared one only when it has a repository: an agent without has no use for it, and could read it.
pub async fn key_for(agent: &Agent) -> Result<Option<String>> {
	if agent.shares_key && agent.repos.is_empty() {
		return Ok(None);
	}
	let path = if agent.shares_key { SHARED.into() } else { format!("agents/{}", agent.name) };
	Ok(bao::get::<bao::AgentSecrets>(&path).await?.and_then(|s| s.ssh_key))
}

/// Does what a button on the page of the shared git settings asks: "" saves the name, and a key when there is none yet. False when there is no such action.
pub async fn share(yard: &Yard, action: &str, form: &Form) -> Result<bool> {
	let _one = ONE.lock().await;
	let mut git = yard.shared_git().await?;
	let agents = yard.list().await?;
	match action {
		"" | "key" => {
			if action.is_empty() {
				(git.name, git.email) = identity(form)?;
			} else if git.name.is_empty() {
				refuse!("Save a name and email for commits first.");
			}
			if action == "key" || git.key.is_empty() {
				let (key, public) = key_of(form.get("key")).await?;
				bao::put(SHARED, &bao::AgentSecrets { ssh_key: Some(key), ..Default::default() }).await?;
				git.key = format!("{public} clankyard-shared");
			}
		}
		"remove" => {
			bao::remove(SHARED).await?;
			git = SharedGit::default();
		}
		_ => return Ok(false),
	}
	yard.share_git(&git).await?;
	for mut agent in agents.into_iter().filter(|a| (a.shares_key || a.shares_name) && !a.repos.is_empty()) {
		if action == "remove" {
			if agent.shares_key {
				agent.repos.clear();
			}
			// One with a key of its own goes on, so it keeps the name.
			agent.shares_name = agent.shares_key;
		}
		agent.git_id = sync_slot().to_string();
		yard.set_git(&agent).await?;
	}
	Ok(true)
}

/// Every change writes the agent's whole list, so one at a time, or two quick clicks would undo each other.
static ONE: Mutex<()> = Mutex::const_new(());

/// The container sets git up when this moment has come. See `poll` in main.rs.
pub fn due(agent: &Agent) -> bool {
	agent.git_id.parse().is_ok_and(|at: i64| at <= now()) || agent.git_id.is_empty()
}

/// Why an agent can be given no repositories, or "".
pub fn not_ready(agent: &Agent) -> &'static str {
	if agent.git_key.is_empty() { "no key" } else if agent.git_name.is_empty() { "no name for commits" } else { "" }
}
fn has(agent: &Agent, repo: &str) -> bool {
	agent.repos.iter().any(|r| r.name == repo)
}

/// Every repository that these agents have or can get, with how many have it.
pub fn shared(agents: &[&Agent], aegis: &Aegis, hosts: &[String]) -> BTreeMap<String, usize> {
	let all = agents.iter().flat_map(|a| choices(a, aegis, hosts).into_keys());
	all.map(|name| (name.clone(), agents.iter().filter(|a| has(a, &name)).count())).collect()
}

/// Gives one repository to all of these agents, or takes it from them. Their other repositories stay. They set it up one after
/// another, because each then syncs with Aegis. `new` is one that was added by its address.
pub async fn for_all(yard: &Yard, aegis: &Aegis, hosts: &[String], agents: &[String], repo: &str, give: bool, new: Option<&Repo>) -> Result<()> {
	let _one = ONE.lock().await;
	let (mut found, mut failed) = (false, vec![]);
	for name in agents {
		let mut agent = yard.get(name).await?;
		if has(&agent, repo) == give || (give && !not_ready(&agent).is_empty()) {
			found = true;
			continue;
		}
		if give {
			let Some(new) = new.cloned().or_else(|| choices(&agent, aegis, hosts).remove(repo)) else { continue };
			found = true;
			if agent.repos.iter().any(|r| r.path.eq_ignore_ascii_case(&new.path)) {
				failed.push(format!("{name} already has another one in the folder {}.", new.path));
				continue;
			}
			let repos = agent.repos.iter().cloned().chain([new]).collect();
			replace(&mut agent, repos, sync_slot().to_string());
		} else {
			found = true;
			let repos = agent.repos.iter().filter(|r| r.name != repo).cloned().collect();
			replace(&mut agent, repos, sync_slot().to_string());
		}
		match yard.set_git(&agent).await {
			Err(e) if e.is::<crate::yard::Refused>() => failed.push(format!("{name}: {e}")),
			done => done?,
		}
	}
	if !found {
		refuse!("There is no repository {repo} to choose. Add it by its address.");
	}
	if !failed.is_empty() {
		refuse!("Not for everybody. {}", failed.join(" "));
	}
	Ok(())
}

/// Does what a button in this section asks. False when there is no such action.
pub async fn act(yard: &Yard, aegis: &Aegis, hosts: &[String], name: &str, action: &str, form: &Form) -> Result<bool> {
	let _one = ONE.lock().await;
	let mut agent = yard.get(name).await?;
	let secrets = format!("agents/{name}");
	if agent.git_key.is_empty() && !["git-new-key", "git-key"].contains(&action) {
		refuse!("Give this agent a key first.");
	}
	match action {
		"git-new-key" | "git-key" => {
			if action == "git-key" && form.get("key").trim().is_empty() {
				refuse!("Paste a key.");
			}
			let (key, public) = key_of(if action == "git-key" { form.get("key") } else { "" }).await?;
			let mut kept: bao::AgentSecrets = bao::get(&secrets).await?.unwrap_or_default();
			kept.ssh_key = Some(key);
			bao::put(&secrets, &kept).await?;
			(agent.git_key, agent.shares_key) = (format!("{public} clankyard-{name}"), false);
		}
		"git" => {
			(agent.git_name, agent.git_email) = identity(form)?;
			agent.shares_name = false;
		}
		"git-repos" | "git-add" => {
			if agent.git_name.is_empty() {
				refuse!("Save a name and email for its commits first.");
			}
			let mut all = choices(&agent, aegis, hosts);
			let mut names = form.all("repos");
			if action == "git-add" {
				let new = at_address(form.get("url"), hosts)?;
				names = agent.repos.iter().map(|r| r.name.clone()).filter(|n| *n != new.name).chain([new.name.clone()]).collect();
				all.insert(new.name.clone(), new);
			}
			replace(&mut agent, chosen(all, &names)?, now().to_string());
		}
		"git-look" => {}
		"git-off" => {
			let mut kept: bao::AgentSecrets = bao::get(&secrets).await?.unwrap_or_default();
			kept.ssh_key = None;
			bao::put(&secrets, &kept).await?;
			agent.git_key.clear();
			// With a shared key it goes on with that one.
			if yard.shared_git().await?.key.is_empty() {
				agent.repos.clear();
			}
		}
		_ => return Ok(false),
	}
	// Any other number makes the container set everything up again.
	agent.git_id = now().to_string();
	yard.set_git(&agent).await?;
	Ok(true)
}

pub fn add_field() -> Html {
	html! { label { "Add a repository by its address" input name="url" required autocomplete="off" autocapitalize="none" spellcheck="false" placeholder="git@github.com:owner/repo.git"; } }
}
pub fn value(agent: &Agent) -> Html {
	live_part("git", &agent.name, html! {
		@if !agent.git.is_empty() { span.error { "Problem" } }
		@else if agent.git_key.is_empty() { "No key" }
		@else { @match agent.repos.len() { 0 => "No repositories", 1 => "1 repository", n => { (n) " repositories" } } }
	})
}
pub fn why(agent: &Agent) -> Html {
	live_part("git-why", &agent.name, html! { @if !agent.git.is_empty() { p.error.said { (agent.git) } } })
}

fn name_and_email(name: &str, email: &str) -> Html {
	html! {
		label { "Name" input name="name" required value=(name) autocomplete="off"; }
		label { "Email" input name="email" type="email" required value=(email) autocomplete="off"; }
	}
}

/// `used` is how many agents have no key of their own.
pub fn shared_page(git: &SharedGit, used: usize, just: &str) -> Html {
	let paste = |required| html! { label { "Private SSH key, without a passphrase" textarea name="key" rows="4" required[required] autocomplete="off" spellcheck="false" placeholder="-----BEGIN OPENSSH PRIVATE KEY-----" {} } };
	let sure = "Use a new key? Every agent that uses this identity loses what the old key opens.";
	server_settings("/git", html! {
		div.page {
			p { "Agents clone, commit and push with this. One that needs another identity gets it in its own settings." }
			section.part.box #git-identity {
				h3 { "Git identity" (did(just, "shared", "Saved")) }
				@if git.key.is_empty() {
					form method="post" action="/git" {
						(name_and_email("", ""))
						details.more { summary { "Use my own key" } (paste(false)) }
						p { "Without one, ClankYard makes a new key." }
						button.solid { "Save" }
					}
				} @else {
					(fact("Name", &git.name)) (fact("Email", &git.email)) (fact("Key", "Saved"))
					div.key { code { (git.key) } (copy_button(&git.key, "Copy the public key")) }
					p { "Add this public key to an account on your git server. Agents reach every repository that it opens." }
					p { @match used { 0 => "No agent uses it yet.", 1 => "1 agent uses it.", n => { (n) " agents use it." } } }
					(fold("Change name or email", html! {}, false, html! { form method="post" action="/git" { (name_and_email(&git.name, &git.email)) button { "Save" } } }))
					(fold("New key", html! {}, false, html! {
						form method="post" action="/git/key" data-confirm=(sure) { button { "Make a new key" } }
						details.more { summary { "Use my own key" } form method="post" action="/git/key" data-confirm=(sure) { (paste(true)) button { "Use this key" } } }
					}))
					(fold("Remove", html! {}, false, html! {
						form method="post" action="/git/remove" data-confirm="Remove the shared key? Agents that use it lose their repositories here. Clones stay." {
							p { "Agents that use it lose their repositories here. Clones stay. Also remove the key on the git server." }
							button.danger.edged { "Remove the key" }
						}
					}))
				}
			}
		}
	})
}

pub fn section(agent: &Agent, aegis: &Aegis, hosts: &[String], just: &str) -> Html {
	let keyed = !agent.git_key.is_empty();
	let named = !agent.git_name.is_empty();
	let own = keyed && !agent.shares_key;
	let replace = |what: &str| own.then(|| format!("{what} The agent loses the key it has now, and what that opens."));
	let keys = html! {
		(post(agent, "git-new-key", "", replace("Make a new key?"), html! { "Make a new key" }))
		details.more { summary { "Use my own key" }
			form method="post" action=(on_agent(agent, "git-key")) data-confirm=[replace("Replace the key?")] {
				label { "Private SSH key, without a passphrase" textarea name="key" rows="4" required autocomplete="off" spellcheck="false" placeholder="-----BEGIN OPENSSH PRIVATE KEY-----" {} }
				button { "Use this key" }
			}
		}
	};
	html! {
		(did(just, "git-off", "Key removed"))
		@if !keyed {
			p { "Lets this agent clone, commit and push over SSH." }
			(keys)
		} @else {
			(why(agent))
			@if !agent.git.is_empty() { (post(agent, "git-look", "", None, html! { "Try again now" })) }
			(did(just, "git-look", "Asked"))
			@if !named { p { "Fill in a name and email for its commits, then choose repositories." } }
			@if named {
				(fold("Repositories", value(agent), ["git-repos", "git-add"].contains(&just), html! {
					(at_once(&on_agent(agent, "git-repos"), "", just, html! {
						@if let Ok(catalog) = &aegis.catalog && let Err(why) = &catalog.repos { p.error { "Aegis gives no list. " (why) } }
						(chips("repos", choices(agent, aegis, hosts).keys(), &agent.repos.iter().map(|r| r.name.clone()).collect::<Vec<_>>(), REPO))
					}))
					form method="post" action=(on_agent(agent, "git-add")) { (add_field()) div.save { button { "Add" } (did(just, "git-add", "Added")) } }
					p { "Chosen ones are cloned in /work. Taking one away removes its clone, unless that has work that is not pushed." @if agent.session { " A change counts in new conversations." } }
				}))
			}
			(fold("Name on commits", html! { @if named { (agent.git_name) } @else { "Not set" } }, !named || just == "git", at_once(&on_agent(agent, "git"), "", just, html! {
				(name_and_email(&agent.git_name, &agent.git_email))
				@if agent.shares_name { p { "This is the " a href="/git" { "shared name" } ". What you fill in here counts for this agent only." } }
			})))
			@if agent.shares_key { (fold("Key", html! { "Shared" }, just == "git-off", html! {
				p { "It uses the " a href="/git" { "shared key" } ", and gets it with its first repository. A key of its own goes before that." }
				div.stack { (keys) }
			})) } @else { (fold("Key", html! { "Its own" }, ["git-new-key", "git-key"].contains(&just), html! {
				(did(just, "git-new-key", "Key made")) (did(just, "git-key", "Key saved"))
				p { "Add this public key on the git server: as a deploy key with write access on each repository, or on an account. GitHub takes a deploy key on one repository only." }
				div.key { code { (agent.git_key) } (copy_button(&agent.git_key, "Copy the public key")) }
				p { b { "The key is the limit." } " The agent can read it, and reaches everything it opens, also what is not chosen here." }
				div.stack {
					(keys)
					(post(agent, "git-off", "danger", Some(format!("Remove the key of {}? It goes on with the shared key if there is one, and can otherwise no longer reach its repositories. Clones stay. Also remove the key on the git server.", agent.name)), html! { "Remove the key" }))
				}
			})) }
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::{aegis::Catalog, yard::Refused};

	fn remote(remote_url: &str, clone_url: &str) -> Remote {
		Remote { remote_url: remote_url.into(), clone_url: Some(clone_url.into()).filter(|u: &String| !u.is_empty()) }
	}

	#[test]
	fn every_form_of_a_remote_becomes_one_ssh_address() {
		let hosts = ["git.example.com:2222".to_string()];
		let url = |clone_url: &str| over_ssh(&remote("git.example.com/acme/app", clone_url), &hosts).map(|r| r.url);
		for same in ["", "https://git.example.com/acme/app.git", "git@git.example.com:acme/app.git", "ssh://git@git.example.com:2222/acme/app.git", "ssh://git@git.example.com/acme/app"] {
			assert_eq!(url(same).as_deref(), Some("ssh://git@git.example.com:2222/acme/app.git"), "{same}");
		}
		assert_eq!(url("https://github.com/Acme/.github").as_deref(), Some("ssh://git@github.com/Acme/.github.git"));
		assert_eq!(url("ssh://me@h:7/a/b/c.git").as_deref(), Some("ssh://me@h:7/a/b/c.git"));
		for bad in ["ext::sh -c x", "ssh://-oProxyCommand=x/a/b", "git@h:../../etc", "git@h:a/../b", "git@h:a/b;c", "git@h:project/x", "git@h:.claude/x", "git@h:a/-x", "git@h:", "file:///etc/x", "ssh://a%20b@h/c"] {
			assert_eq!(url(bad), None, "{bad}");
		}
	}

	#[test]
	fn a_repository_needs_no_aegis() {
		let repo = at_address(" https://github.com/acme/app ", &[]).unwrap();
		assert_eq!((repo.name.as_str(), repo.url.as_str(), repo.path.as_str()), ("github.com/acme/app", "ssh://git@github.com/acme/app.git", "acme/app"));
		for bad in ["", "acme", "file:///etc/x", "git@h:../x"] {
			assert!(at_address(bad, &[]).unwrap_err().is::<Refused>(), "{bad}");
		}
		let agent = Agent { name: "a".into(), git_key: "k".into(), git_name: "A".into(), repos: vec![repo], ..Agent::default() };
		let page = section(&agent, &Aegis::default(), &[], "").into_string();
		assert!(page.contains("/git-add") && page.contains("value=\"github.com/acme/app\"") && !page.contains("Aegis"));
	}

	#[test]
	fn a_category_sees_how_many_have_a_repository() {
		let app = Repo { name: "h/acme/app".into(), url: "ssh://git@h/acme/app.git".into(), path: "acme/app".into() };
		let (with, without) = (Agent { repos: vec![app], ..Agent::default() }, Agent::default());
		let catalog = Catalog { roles: BTreeSet::new(), teams: BTreeSet::new(), users: vec![], repos: Ok(vec![remote("h/acme/site", "")]) };
		let all = shared(&[&with, &without], &Aegis { at: 0, server: "s".into(), catalog: Ok(catalog) }, &[]);
		assert_eq!(all, [("h/acme/app".to_string(), 1), ("h/acme/site".to_string(), 0)].into());
		assert!(due(&Agent::default()) && due(&Agent { git_id: "5".into(), ..Agent::default() }));
		assert!(!due(&Agent { git_id: (now() + 60_000).to_string(), ..Agent::default() }));
	}

	#[test]
	fn a_host_has_a_name_and_a_port() {
		assert_eq!(check_host("git.example.com:2222"), Some(("git.example.com", 2222)));
		for bad in ["", "h", "h:", "h:0", "h:99999", "h;x:1", "$(x):1", "-h:1", "h:1:2"] {
			assert_eq!(check_host(bad), None, "{bad}");
		}
	}

	#[tokio::test]
	async fn a_key_is_made_and_a_bad_one_is_refused() {
		let key = new_key().await.unwrap();
		let public = public_half(&key).await.unwrap();
		assert!(key.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----") && public.starts_with("ssh-ed25519 AAAA") && !public.contains('\n'));
		let locked = with_folder(async |file| {
			run("ssh-keygen", &["-q", "-t", "ed25519", "-N", "secret", "-f", file], "").await?;
			Ok(fs::read_to_string(file).await?)
		});
		for bad in [locked.await.unwrap(), public, "nonsense\n".into()] {
			assert!(public_half(&bad).await.unwrap_err().is::<Refused>());
		}
	}

	#[test]
	fn the_page_offers_what_aegis_has_and_keeps_what_was_chosen() {
		let old = Repo { name: "h/old/<b>".into(), url: "ssh://git@h/old/x.git".into(), path: "old/x".into() };
		let agent = Agent { name: "a".into(), git_key: "ssh-ed25519 AAAA clankyard-a".into(), git: "<i>denied".into(), git_name: "A".into(), repos: vec![old], ..Agent::default() };
		let catalog = |repos| Catalog { roles: BTreeSet::new(), teams: BTreeSet::new(), users: vec![], repos };
		let shown = |agent: &Agent, repos| section(agent, &Aegis { at: 0, server: "s".into(), catalog: Ok(catalog(repos)) }, &[], "").into_string();
		let page = shown(&agent, Ok(vec![remote("h/acme/app", "")]));
		assert!(page.contains("value=\"h/acme/app\" title=\"h/acme/app\">") && page.contains("value=\"h/old/&lt;b&gt;\" title=\"h/old/&lt;b&gt;\" checked") && page.contains("&lt;i&gt;denied"));
		assert!(shown(&agent, Err("403".into())).contains("Aegis gives no list. 403"));
		let nameless = shown(&Agent { git_name: String::new(), ..agent.clone() }, Ok(vec![]));
		assert!(nameless.contains("/git\"") && !nameless.contains("/git-repos"));
		let without = shown(&Agent { name: "a".into(), ..Agent::default() }, Ok(vec![]));
		assert!(without.contains("/git-new-key") && !without.contains("/git\""));
		let sharing = shown(&Agent { shares_key: true, shares_name: true, ..agent }, Ok(vec![]));
		assert!(sharing.contains("/git-new-key") && sharing.contains("/git-repos") && !sharing.contains("/git-off") && !sharing.contains("ssh-ed25519"));
	}
}
