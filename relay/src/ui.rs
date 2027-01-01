//! The operator's page. `maud` escapes everything that is put in, also what agents wrote.
use std::collections::{BTreeMap, BTreeSet};

use chrono::DateTime;
use maud::{DOCTYPE, Html, html};
use url::form_urlencoded;

use crate::{
	aegis::{self, Catalog},
	auth::User,
	bao::Login,
	markdown::rich,
	git,
	yard::{Agent, Chat, GUIDE_STEPS, HARNESSES, Harness, Logged, Reported, SharedGit, Step, Todo, harness, is_person, may_send, person_of, refuse, system},
	servers,
};

/// What the page at `path` shows.
#[derive(Default)]
pub struct View {
	pub path: String,
	pub user: User,
	/// Everybody added on the page, and whether they are an administrator. Only administrators get this.
	pub people: Vec<(String, bool)>,
	/// What people want to be called, by login name.
	pub nicks: BTreeMap<String, String>,
	/// The login name of the administrator when there is only one, or "". Only administrators get this.
	pub operator: String,
	pub agents: Vec<Agent>,
	pub agent: Option<Agent>,
	pub install: Option<String>,
	/// Somebody started that command, and it is not finished.
	pub installing: bool,
	/// The newest first.
	pub log: Vec<Logged>,
	/// There are older ones.
	pub more: bool,
	/// Older messages than this one, and only those with this text. Both can be "".
	pub before: String,
	pub find: String,
	/// The messages are those that were cleared from this agent's page.
	pub archive: bool,
	/// Every conversation in there, and the one that is open.
	pub chats: Vec<Chat>,
	pub chat: Option<Chat>,
	/// The category that is asked for, or "" for a new one.
	pub category: String,
	/// Every category in its order, also those without agents. Only administrators get this.
	pub categories: Vec<String>,
	/// The step of the setup guide. Only administrators get this.
	pub guide: Option<usize>,
	/// The categories whose agents may all message each other. Only administrators get this.
	pub talking: BTreeSet<String>,
	/// What the running turn did last. Only administrators get this.
	pub steps: Vec<Step>,
	/// What waits for later, for this agent or from it.
	pub todos: Vec<Todo>,
}
impl View {
	/// It shows what was, so it does not refresh itself.
	fn is_history(&self) -> bool {
		self.archive || !self.before.is_empty() || !self.find.is_empty()
	}
}

pub struct Aegis {
	/// When Aegis said this.
	pub at: i64,
	pub server: String,
	pub catalog: Result<Catalog, String>,
}
/// For pages that do not show it.
impl Default for Aegis {
	fn default() -> Self {
		Self { at: 0, server: String::new(), catalog: Err(String::new()) }
	}
}

/// The parts of an agent's settings that other files make, or a page of its own.
#[derive(Default)]
pub struct More {
	pub git: Html,
	pub servers: Html,
	pub aegis_access: Html,
	pub instructions: Html,
	pub page: Html,
}

/// The two kinds of agent. In the data, a session is `remote`.
const SESSION: (&str, &str) = ("Session", "A person works with it in the Claude app. Messages wait until it reads them.");
const AGENT: (&str, &str) = ("Agent", "Starts working by itself on every message.");
fn kind(a: &Agent) -> (&'static str, &'static str) {
	if a.session { SESSION } else { AGENT }
}

const CROWN: &str = "M4 18h16M4 15l-1-9 5 4 4-6 4 6 5-4-1 9z";
const PLUS: &str = "M12 5v14M5 12h14";
const SEND: &str = "M12 19V5M6 11l6-6 6 6";
const BACK: &str = "M15 5l-7 7 7 7";
const CHECK: &str = "M5 12.5l4.5 4.5L19 7.5";
const NEXT: &str = "M9 6l6 6-6 6";
const CLOSE: &str = "M6 6l12 12M18 6L6 18";
const SYNC: &str = "M4 11a8 8 0 0 1 14-4l2 2M20 4v5h-5M20 13a8 8 0 0 1-14 4l-2-2M4 20v-5h5";
const SETTINGS: &str = "M4 7h9M19 7h1M4 17h1M11 17h9M16 4.5v5M8 14.5v5";
const SERVERS: &str = "M4 5h16v6H4zM4 13h16v6H4zM8 8h.01M8 16h.01";
const POWER: &str = "M12 4v8M7 7a7 7 0 1 0 10 0";
const PEOPLE: &str = "M9 11a3.5 3.5 0 1 0 0-7a3.5 3.5 0 0 0 0 7zM3 20a6 6 0 0 1 12 0M16 4.5a3.5 3.5 0 0 1 0 6M18 14.5a6 6 0 0 1 3 5.5";
const SHIELD: &str = "M12 3l7 3v5c0 5-3 8-7 10c-4-2-7-5-7-10V6z";
const BRANCH: &str = "M7 4v16M7 14c6 0 10-2 10-7M17 7a1.5 1.5 0 1 0 0-3a1.5 1.5 0 0 0 0 3";
const PLAY: &str = "M4 5h16v14H4zM8 10l3 2-3 2M13 14h3";
const BIN: &str = "M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13";
const PHONE: &str = "M9 3h6a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM11 18h2";
const FIND: &str = "M11 5a6 6 0 1 0 0 12a6 6 0 0 0 0-12zM15.5 15.5L20 20";
const CLEAR: &str = "M8 19l-4-4L14 5l6 6-8 8zM9 10l6 6M8 19h12";
const ARCHIVE: &str = "M4 5h16v4H4zM6 9v10h12V9M10 13h4";
const COPY: &str = "M9 9h10v11H9zM5 15V4h10";
const ALL: &str = "M4 5h16v11H9l-5 4z";
const SPARK: &str = "M12 4v5M12 15v5M4 12h5M15 12h5M7 7l2.5 2.5M14.5 14.5L17 17M17 7l-2.5 2.5M9.5 14.5L7 17";
const THOUGHT: &str = "M9 18h6M10 21h4M12 3a6 6 0 0 0-3.5 10.9V15h7v-1.1A6 6 0 0 0 12 3z";
const FILE: &str = "M7 3h7l4 4v14H7zM14 3v4h4";
const PEN: &str = "M5 19l1-4L16 5l3 3L9 18z";
const RETURN: &str = "M9 7l-5 5 5 5M4 12h11a5 5 0 0 0 5-5";
const TOOL: &str = "M14 6a4 4 0 0 1 5-1l-3 3 1 2 3-1a4 4 0 0 1-6 4l-7 7-3-3 7-7a4 4 0 0 1 3-4z";
const WARN: &str = "M12 4l9 16H3zM12 10v4M12 17h.01";
const CLOCK: &str = "M12 4a8 8 0 1 0 0 16a8 8 0 0 0 0-16zM12 8v4l3 2";
const CRANE: &str = "M7 21V4M3 8h18M7 4l12 4M17 8v5M15 13h4v3h-4zM4 21h6";
const LOGOUT: &str = "M10 4H5v16h5M14 8l4 4-4 4M18 12H9";
const KEYS: &str = "M3 6h18v12H3zM7 10h.01M11 10h.01M15 10h.01M18 10h.01M8 14h8";
const MINUS: &str = "M8 11h6M11 5a6 6 0 1 0 0 12a6 6 0 0 0 0-12zM15.5 15.5L20 20";
const ZOOM: &str = "M8 11h6M11 8v6M11 5a6 6 0 1 0 0 12a6 6 0 0 0 0-12zM15.5 15.5L20 20";
const FIT: &str = "M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5";
const TIDY: &str = "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z";
fn icon(path: &str) -> Html {
	html! { svg viewBox="0 0 24 24" aria-hidden="true" { path d=(path); } }
}

/// None of them looks like a state: green, amber and red.
const COLOURS: [&str; 8] = ["#7fb2f0", "#a99bf5", "#d79af0", "#f29ac4", "#6fd0dc", "#d8c9a8", "#9db4c8", "#c3b0a0"];
/// A small mirrored pixel figure, always the same for the same name.
fn glyph(name: &str) -> Html {
	let (cells, colour) = figure(name);
	html! { svg.glyph viewBox="0 0 5 5" aria-hidden="true" style={ "color:" (colour) } { path d=(cells); } }
}
/// The one of ClankYard itself, in the colour of an agent that works.
fn favicon() -> String {
	let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 5 5'><path fill='#f6b44b' shape-rendering='crispEdges' d='{}'/></svg>", figure(BRAND).0);
	format!("data:image/svg+xml,{}", svg.replace('#', "%23").replace('<', "%3C").replace('>', "%3E"))
}
const BRAND: &str = "clankyard";
fn figure(name: &str) -> (String, &'static str) {
	let hash = name.bytes().fold(2_166_136_261_u32, |h, c| (h ^ u32::from(c)).wrapping_mul(16_777_619));
	let hash = (hash ^ (hash >> 15)).wrapping_mul(2_246_822_507);
	let mut cells = String::new();
	for (x, y) in (0..25_u32).map(|i| (i % 5, i / 5)) {
		// The middle column is always filled, so no figure is empty.
		if x == 2 || (hash >> (y * 2 + x.min(4 - x))) & 1 == 1 {
			cells += &format!("M{x} {y}h1v1h-1z");
		}
	}
	(cells, COLOURS[(hash >> 29) as usize])
}

/// A moment. The script makes it local, and says it as a "clock" time or how long "ago" it was: the HTML itself must not
/// change while nothing happens, or the page would draw everything again every minute.
fn when(ms: i64, how: &str) -> Html {
	let at = DateTime::from_timestamp_millis(ms).unwrap_or_default();
	html! { time datetime=(at.to_rfc3339()) data-as=(how) { (at.format("%-d %b %H:%M UTC")) } }
}


/// The colour of the dot, its name, and what the agent is doing. What is wrong with it is told apart from this.
fn state(a: &Agent) -> (&'static str, &'static str, Html) {
	if a.off {
		return ("off", "Off", html! { @if a.online && !a.turn.is_empty() { "Stopping" } @else { "Turned off" } });
	}
	if !a.online {
		return ("off", "Offline", html! { @if a.last_seen > 0 { "Seen " (when(a.last_seen, "ago")) } @else { "Not installed yet" } });
	}
	if a.reloading && !a.sync_waits() {
		return ("busy", "Busy", html! { "Syncing instructions" });
	}
	if a.busy {
		return ("busy", "Busy", html! { (doing(a)) });
	}
	("free", "Free", html! { @if a.said_at > 0 { "Replied " (when(a.said_at, "ago")) } @else { "Ready" } })
}
fn doing(a: &Agent) -> &str {
	if a.task.is_empty() { "Working on a message" } else { &a.task }
}

fn role(admin: bool) -> &'static str {
	if admin { "Administrator" } else { "User" }
}

fn avatar(a: &Agent) -> Html {
	let (dot, label, _) = state(a);
	html! { span.av { (glyph(&a.name)) i class=(dot) {} span.vh { (label) } } }
}
/// Something is wrong. Users only hear of what stops the agent, and Aegis does not.
fn mark(a: &Agent, admin: bool) -> Html {
	html! {
		@if !a.error.is_empty() { span.mark { "!" span.vh { " Problem" } } }
		@else if admin && !a.aegis.is_empty() { span.mark.mild { "!" span.vh { " Aegis has a notice" } } }
		@else if admin && !a.git.is_empty() { span.mark.mild { "!" span.vh { " Git has a notice" } } }
	}
}

/// Where a button of this agent goes.
pub fn on_agent(a: &Agent, action: &str) -> String {
	format!("/agents/{}/{action}", a.name)
}
/// A button that does something with this agent. With `confirm` it asks first.
pub fn post(a: &Agent, action: &str, class: &str, confirm: Option<String>, inner: Html) -> Html {
	html! { form method="post" action=(on_agent(a, action)) data-confirm=[confirm] { button class=(class) { (inner) } } }
}
/// The same as an icon on its card.
fn quick(a: &Agent, action: &str, label: &str, path: &str, confirm: Option<String>) -> Html {
	html! { form.quick method="post" action=(on_agent(a, action)) data-confirm=[confirm] { button.icon title=(label) { (icon(path)) span.ok { (icon(CHECK)) } span.vh { (label) } } } }
}
/// Clears its chat, in the message bar and on its card. The script shows the checkmark when it is done.
fn clear_button(a: &Agent) -> Html {
	let then = if a.session { "Conversations in the Claude app stay: start a new one there." } else { "It also forgets the conversation." };
	let question = format!("Clear the chat with {}? The messages go to its archive. {then}", a.name);
	html! {
		// `data-again`: the script offers not to ask this again.
		form.clear.quick method="post" action=(on_agent(a, "archive")) data-confirm=(question) data-again="clear" {
			button.icon title="Clear the chat (/clear)" { (icon(CLEAR)) span.ok { (icon(CHECK)) } span.vh { "Clear" } }
		}
	}
}
/// What turning it off means, when it is on something.
fn turn_off(a: &Agent) -> Option<String> {
	(a.busy || a.session).then(|| format!("Turn {} off? What it is doing stops now. That message and new ones wait until you turn it on.", a.name))
}
fn sync_question(a: &Agent) -> Option<String> {
	a.session.then(|| format!("Sync the instructions of {}? It restarts, and what it is doing then stops. Conversations are kept.", a.name))
}

/* Tags. In the settings these colours are Aegis's own: see styles.css there. */

pub const ROLE: &str = "role";
pub const TEAM: &str = "team";
pub const REPO: &str = "repo";
pub const PERSON: &str = "person";
pub fn tag(kind: &str, text: &str) -> Html {
	html! { span class={ "tag " (kind) } { (text) } }
}
/// Without its server, which the tag says when somebody points at it.
fn short(kind: &str, name: &str) -> String {
	name.split_once('/').filter(|_| kind == REPO).map_or(name, |(_, path)| path).into()
}
/// Tags to choose any of.
pub fn chips<'a>(name: &str, all: impl IntoIterator<Item = &'a String>, chosen: &[String], kind: &str) -> Html {
	let mut all = all.into_iter().peekable();
	html! {
		div class={ "chips " (kind) } {
			@if all.peek().is_none() { p { "None yet" } }
			@for v in all { label { input type="checkbox" name=(name) value=(v) title=[(kind == REPO).then_some(v)] checked[chosen.contains(v)]; span.on { (icon(CHECK)) } span.no { (icon(PLUS)) } (short(kind, v)) } }
		}
	}
}
/// Tags to choose one of.
pub fn choice<'a>(name: &str, all: &[&'a str], chosen: &str, kind: &str, label: impl Fn(&'a str) -> &'a str) -> Html {
	html! {
		div class={ "chips " (kind) } {
			@if all.is_empty() { p { "None yet" } }
			@for v in all { label { input type="radio" name=(name) value=(v) required checked[*v == chosen]; span.on { (icon(CHECK)) } span.no {} (label(v)) } }
		}
	}
}
/// A form that saves itself: on every click, and for text when somebody leaves the field. Nothing in it may be dangerous half filled in,
/// and no secrets. Without the script it has a button.
pub fn at_once(path: &str, label: &str, just: &str, inner: Html) -> Html {
	html! {
		form.at-once method="post" action=(path) aria-label=[Some(label).filter(|l| !l.is_empty())] {
			div.told { b { (label) } span role="status" {} }
			(inner)
			div.save { button { "Save" } (saved(just, path.rsplit('/').next().unwrap_or_default())) }
		}
	}
}
/// A part of the settings, with everything of one subject. The script replaces it as a whole by its id.
fn part(id: &str, path: &str, title: &str, inner: Html) -> Html {
	html! { section.part.box id=(id) { h3 { (icon(path)) (title) } (inner) } }
}
/// Something short that the script replaces when it changes, wherever it is on the page. Nothing in it can be pressed.
pub fn live_part(kind: &str, name: &str, inner: Html) -> Html {
	html! { span data-live={ (kind) "/" (name) } { (inner) } }
}
/// Names, or how many when they would not fit.
fn several(names: &[String], none: &str, what: &str) -> Html {
	html! { @match names.len() { 0 => (none), 1 | 2 => (names.join(", ")), n => { (n) " " (what) } } }
}

/* The parts that refresh themselves: #list, #status, #thread, #site and #guide. */

/// It does not go on without somebody.
fn needs_somebody(a: &Agent) -> bool {
	!a.error.is_empty() || (!a.online && !a.off && a.queued > 0)
}

/// Who it is, what it is doing, and what is wrong.
fn summary(a: &Agent, admin: bool) -> Html {
	let (dot, _, doing) = state(a);
	let failed = !a.error.is_empty() && !a.busy;
	html! {
		(avatar(a))
		span.row {
			span.top {
				@if a.about.is_empty() { b { (a.name) } } @else { b.what title=(a.about) { (a.about) } }
				@if !a.turn.is_empty() && a.online && a.turn_at > 0 { span.since { (when(a.turn_at, "lasted")) } }
				@if admin && a.orchestrator { span.crown title="Orchestrator" { (icon(CROWN)) span.vh { " Orchestrator" } } }
				(mark(a, admin))
				@if a.waiting > 0 { span.count { (a.waiting) span.vh { " waiting" } } }
			}
			@if !a.about.is_empty() { span.doing.about { (a.name) } }
			@if !failed { span class={ "doing " (dot) } { (doing) } }
			@else { span.doing.bad { @if admin { (a.error) } @else { "Needs an administrator" } } }
		}
	}
}

fn group(title: Html, about: &str, view: &View, agents: &[&Agent]) -> Html {
	html! {
		@if !agents.is_empty() {
			h2 { (title) }
			@if !about.is_empty() { p { (about) } }
			ul {
				@for a in agents {
					@let href = format!("/agents/{}", a.name);
					li {
						a href=(href) data-agent=(a.name) data-said=(a.said_at) aria-current=[(view.path == href).then_some("page")] {
							(summary(a, view.user.admin))
						}
						@if view.user.admin { a.tune href={ (href) "#settings" } data-open draggable="false" title="Settings" { (icon(SETTINGS)) span.vh { "Settings of " (a.name) } } }
					}
				}
			}
		}
	}
}
pub fn category_path(name: &str) -> String {
	format!("/category?{}", form_urlencoded::Serializer::new(String::new()).append_pair("name", name).finish())
}

fn list(view: &View) -> Html {
	// What somebody put in a category stays there, also when it needs somebody: it has its mark. Users see none, whose names may say too much.
	let admin = view.user.admin;
	let (grouped, others): (Vec<_>, Vec<_>) = view.agents.iter().partition(|a| admin && !a.group.is_empty());
	let mut groups: Vec<(&String, Vec<&Agent>)> = view.categories.iter().map(|c| (c, vec![])).collect();
	for a in grouped {
		match groups.iter_mut().find(|(c, _)| **c == a.group) {
			Some((_, agents)) => agents.push(a),
			None => groups.push((&a.group, vec![a])),
		}
	}
	let (stuck, fine): (Vec<_>, Vec<_>) = others.into_iter().partition(|a| needs_somebody(a));
	let (sessions, own): (Vec<_>, Vec<_>) = fine.into_iter().partition(|a| a.session);
	html! {
		div #list {
			ul {
				li { a.all href="/all" aria-current=[["/", "/all"].contains(&view.path.as_str()).then_some("page")] { span.av { (icon(ALL)) } "All messages" } }
				@if view.user.admin { li { a.all href=(SITE) aria-current=[is_site(view).then_some("page")] { span.av { (icon(CRANE)) } "Construction Site" } } }
			}
			@for (title, agents) in &groups {
				@let title_link = html! { a.category href=(category_path(title)) data-open title={ "Edit " (title) ", or drag it to another place" } { (title) (icon(SETTINGS)) } };
				section data-group=(title) { @if agents.is_empty() { h2 { (title_link) } p { "No agents" } } @else { (group(title_link, "", view, agents)) } }
			}
			section data-group="" {
				(group(html! { "Needs attention" }, "", view, &stuck))
				(group(html! { "Sessions" }, "A person works with these in the Claude app", view, &sessions))
				(group(html! { "Agents" }, "Start by themselves on every message", view, &own))
			}
			// Only while something is dragged. Without a mouse, it is a field in the settings.
			@if admin && !view.agents.is_empty() { div.drops aria-hidden="true" { span data-group="" { "No category" } span data-new="" { "New category" } } }
			@if view.agents.is_empty() {
				@if view.user.admin { a.button.solid.start href="/new" { "Add your first agent" } } @else { p.head { "Nothing is shared with you yet." } }
			}
		}
	}
}

/// What people call an agent: its description says more to them than the name, which is what agents use.
fn title(a: &Agent) -> &str {
	if a.about.is_empty() { &a.name } else { &a.about }
}
/// `operator` is which administrator it was, or "" when that is not known.
fn who(id: &str, operator: &str, view: &View) -> String {
	if let Some(a) = view.agents.iter().find(|a| a.name == id) {
		return title(a).into();
	}
	let person = if id == "operator" { operator } else { person_of(id).unwrap_or_default() };
	if let Some(nick) = view.nicks.get(person) {
		return nick.clone();
	}
	if person.contains('@') {
		return person.into();
	}
	let mut letters = person.chars();
	match letters.next() {
		Some(first) => first.to_uppercase().chain(letters).collect(),
		None if id == "operator" => "Administrator".into(),
		None => id.into(),
	}
}
/// A name, which leads to the agent when this person can open it.
fn name(id: &str, operator: &str, view: &View) -> Html {
	let who = who(id, operator, view);
	html! { @if view.agents.iter().any(|a| a.name == id) { a href={ "/agents/" (id) } title={ (who) " (" (id) ")" } { (who) } } @else { (who) } }
}

/// `older` is what stands above it, the oldest first.
fn message(m: &Logged, older: &[&Logged], view: &View) -> Html {
	// A user is not told who the administrators are.
	let writer = |m: &Logged| if view.user.admin && !m.name.is_empty() { m.name.clone() } else { view.operator.clone() };
	let from = writer(m);
	// The administrator that an agent answers is the one who wrote to it last.
	let asker = older.iter().rev().find(|b| b.from == "operator" && b.to == m.from).map_or_else(|| view.operator.clone(), |b| writer(b));
	let follows = older.last().is_some_and(|b| b.from == m.from && b.name == m.name && b.to == m.to && b.answers == m.answers && m.at - b.at < 300_000);
	let mine = m.from == view.user.sender();
	let to = receivers(m);
	html! {
		li.mine[mine].follows[follows] data-id=(m.id) data-from=(who(&m.from, &from, view)) {
			@if !follows {
				@if !mine { (glyph(&m.from)) }
				p.head {
					b.from style=[(!mine).then(|| format!("color:{}", figure(&m.from).1))] { (name(&m.from, &from, view)) }
					@if m.to.is_empty() { " replied" }
					@for (i, id) in to.iter().enumerate() { @if i == 0 { " to " } @else { ", " } b { (name(id, &asker, view)) } }
					" " (when(m.at, "clock"))
				}
			}
			// The script puts the steps in place of the link when somebody opens it.
			@if m.began > 0 && view.user.admin {
				details.turn data-step={ "turn-" (m.id) } {
					summary { (icon(SPARK)) "Worked for " (took(m.at - m.began)) (icon(NEXT)) }
					a href={ "/agents/" (m.from) (STEPS) "?from=" (m.began) "&to=" (m.at) } { "Thinking and tool calls" }
				}
			}
			div.text { (rich(&m.text)) }
			div.tools { @if follows { (when(m.at, "clock")) } (copy_button(&m.text, "Copy message")) }
		}
	}
}

/// What an empty page is waiting for, and what to do about it.
fn nothing_yet(view: &View) -> Html {
	let Some(a) = &view.agent else {
		return html! {
			@if !view.agents.is_empty() { p.empty { "No messages yet. Choose an agent to write to it." } }
			@else if view.user.admin {
				div.empty {
					h2 { "Your yard is quiet" }
					p { "An agent is Claude Code, Codex or another harness in a container, on a machine of yours. You write to it here, and agents can write to each other." }
					a.button.solid href="/new" { "Add your first agent" }
				}
			} @else {
				div.empty {
					h2 { "Nothing is shared with you yet" }
					p { "Ask an administrator to share an agent with " b { (view.user.name) } ". It appears here by itself." }
				}
			}
		};
	};
	html! {
		@if view.install.is_some() {}
		@else if view.installing && !a.own_key && a.last_seen == 0 {
			section.note.setup {
				h2 { (a.name) " is being installed" }
				p { "Its command runs on a machine. This page shows it when that is done." }
				p { "Did it stop? Run the same command there again, within an hour. For another machine, make a new one: the old one then no longer works." }
				(post(a, "invite", "", None, html! { "New install command" }))
			}
		}
		@else if !a.cleared.is_empty() { p.empty { "The chat is cleared. Earlier messages are in the " a href="?archive=1" { "archive" } "." } }
		@else if !view.user.admin || (a.last_seen > 0 && !a.online) { p.empty { "No messages yet" } }
		@else if a.last_seen > 0 {
			section.note.setup {
				h2 { (a.name) " is in the yard" }
				p { "Write to it below. It can message no other agent until you choose which." }
				// The query: the settings on this page are from before it came into the yard.
				a.button href="?ready#settings" { "Open its settings" }
			}
		} @else if a.own_key {
			section.note.setup {
				h2 { (a.name) " is starting" }
				p { "The machine made its key, and the container is starting. This takes a few seconds." }
				p { "Nothing after a minute? The terminal there says why." }
			}
		} @else {
			section.note.setup {
				h2 { (a.name) " is not installed yet" }
				p { "Its install command expired. Make a new one, and run it on the machine that will hold the agent." }
				(post(a, "invite", "solid", None, html! { "New install command" }))
			}
		}
	}
}

fn took(ms: i64) -> String {
	match ms / 1000 {
		s @ ..60 => format!("{} s", s.max(1)),
		s @ ..3600 => format!("{} min", s / 60),
		s => format!("{} h {} min", s / 3600, s % 3600 / 60),
	}
}

/// Closed it shows its first line, as in Claude Code.
fn step(s: &Step) -> Html {
	let (class, label, path) = match s.kind.as_str() {
		"thinking" => ("thinking", "Thinking", THOUGHT),
		"text" => ("says", "Says", ALL),
		"error" => ("failed", "Failed", CLOSE),
		"tool" => ("tool", s.name.as_str(), match s.name.as_str() {
			"Bash" => PLAY,
			"Read" => FILE,
			"Edit" | "Write" | "NotebookEdit" => PEN,
			"Grep" | "Glob" | "WebSearch" | "WebFetch" => FIND,
			_ => TOOL,
		}),
		_ => ("result", "Result", RETURN),
	};
	let first: String = s.text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().chars().take(200).collect();
	html! { details class={ "step " (class) } data-step=(s.id) { summary { i.n { (icon(path)) } b { (label) } span { (first) } } pre tabindex="0" { "\n" (s.text) } } }
}

/// Nobody reads it but agents. What also answers a person is for that person.
fn between_agents(m: &Logged) -> bool {
	let to = receivers(m);
	!is_person(&m.from) && !to.is_empty() && !to.iter().any(|id| is_person(id))
}
fn receivers(m: &Logged) -> Vec<&str> {
	if m.to.is_empty() { m.answers.split(',').filter(|a| !a.is_empty()).collect() } else { vec![&m.to] }
}
/// Neighbours that are `like` each other together, with the place of the first.
fn runs_of<'a, 'b>(log: &'b [&'a Logged], like: impl Fn(&Logged) -> bool) -> Vec<(usize, &'b [&'a Logged])> {
	let mut at = 0;
	log.chunk_by(|a, b| like(a) == like(b)).map(|run| { at += run.len(); (at - run.len(), run) }).collect()
}
/// What agents said to each other, closed until somebody wants to see it. A search found something in there, so then it is open.
fn agent_talk(run: &[&Logged], view: &View, messages: Html) -> Html {
	let own = view.agent.as_ref().map_or("", |a| &a.name);
	let others: BTreeSet<&str> = run.iter().flat_map(|m| receivers(m).into_iter().chain([m.from.as_str()])).filter(|id| *id != own).collect();
	let others: Vec<String> = others.into_iter().map(|id| who(id, "", view)).collect();
	html! {
		details.talk data-step={ "talk-" (run[0].id) } open[!view.find.is_empty()] {
			summary { (icon(ALL)) b { "Agent conversation" } span { (run.len()) @if run.len() == 1 { " message" } @else { " messages" } @if !others.is_empty() { " with " (several(&others, "", "agents")) } } (icon(NEXT)) }
			ol { (messages) }
		}
	}
}

fn thread(view: &View) -> Html {
	let oldest_first: Vec<_> = view.log.iter().rev().collect();
	html! {
		div #thread tabindex="0" role="region" aria-label="Messages" {
			@if view.more {
				@let query = form_urlencoded::Serializer::new(String::new()).append_pair("before", &oldest_first[0].id).append_pair("q", &view.find).append_pair("archive", view.chat.as_ref().map_or(if view.archive { "1" } else { "" }, |c| &c.to)).finish();
				p.edge { a.button href={ "?" (query) } { "Older messages" } }
			} @else if !view.before.is_empty() { p.edge { "Nothing older is kept." } }
			@if !oldest_first.is_empty() {
				ol {
					@for (at, run) in runs_of(&oldest_first, |m| view.agent.is_some() && between_agents(m)) {
						@let messages = html! { @for (i, m) in run.iter().enumerate() { (message(m, &oldest_first[..at + i], view)) } };
						@if view.agent.is_some() && between_agents(run[0]) { li { (agent_talk(run, view, messages)) } } @else { (messages) }
					}
				}
			} @else if !view.find.is_empty() {
				p.empty { "No message has “" (view.find) "” in it." }
			} @else if view.archive && view.chat.is_none() && view.before.is_empty() {
				(conversations(&view.chats))
			} @else if !view.is_history() {
				(nothing_yet(view))
			}
			@if let Some(a) = view.agent.as_ref().filter(|_| !view.is_history()) {
				@if let Some(command) = &view.install {
					section.note.setup {
						h2 { "Install " (a.name) }
						p { "Run this on the machine that will hold it. It works once. Start it within 5 minutes: after that, this page shows a new one." }
						p { "That machine needs Linux, Docker, and a way to reach this server. To share a project with the agent, run it from that project's folder." }
						@if a.session { p { "Only the person whose Claude account it will use may run it: the agent can read that login." } }
						@if !a.session {
							@if a.harness == HARNESSES[0].id { p { "It asks you to log in to Claude. That login stays in its container, and the agent can read it." } }
							@else { p { "It uses " @if a.runs_on.is_empty() { "the shared login" } @else if a.runs_on == view.user.name { "your own login" } @else { "the login of " (a.runs_on) } ", or asks for one when that is not saved. Change that in its settings, under Harness and model." } }
							@let there = [a.harnesses.as_slice(), std::slice::from_ref(&a.harness)].concat();
							// Needs the script, which puts the choice in the command. Without it the command asks.
							fieldset.picks data-start=(a.harness) hidden {
								legend { "Harnesses in its image" }
								div.chips { @for h in &HARNESSES { label { input type="checkbox" name="pick" value=(h.id) checked[there.iter().any(|id| id == h.id)]; span.on { (icon(CHECK)) } span.no { (icon(PLUS)) } (h.name) } } }
								p { "Only these are installed. It starts on " b {} "." }
							}
						}
						pre { (command) }
						button.solid type="button" data-copy=(command) { (copy_label("Copy command")) }
						@if view.agents.iter().filter(|a| a.is_new()).count() > 1 { p { "Others to install on the same machine? " a href="/install" { "One command for all of them" } } }
						p.waiting { "This page shows it when the machine answers." }
					}
				}
				(troubles(a, view.user.admin))
				@if a.waiting > 0 { p.now { (waiting(a)) } }
				@for t in &view.todos { (todo(a, t, view)) }
				@if !a.turn.is_empty() {
					div.live {
						@if !view.steps.is_empty() {
							div.steps role="group" aria-label="Thinking and tool calls" {
								@if view.steps.len() == LIVE_STEPS { a href={ "/agents/" (a.name) (STEPS) "?from=" (a.turn_at) } { "All steps so far" } }
								@for s in &view.steps { (step(s)) }
							}
						}
						@if !a.online {
							p.now { span { "Lost contact while working, seen " (when(a.last_seen, "ago")) ". Its messages are kept." @if view.user.admin { " Check that its container is running." } } }
						} @else {
							div.now.working {
								i.signal aria-hidden="true" { i {} i {} i {} i {} }
								span { (doing(a)) @if a.turn_at > 0 { span.since { " " (when(a.turn_at, "lasted")) } } }
								@if a.cancel { b { "Stopping" } } @else {
									form method="post" action=(on_agent(a, "stop")) data-confirm={ "Stop " (a.name) "? It drops the messages it is working on. Send them again if you still need them." } data-again="stop" { button { "Stop this work" } }
								}
							}
						}
					}
				}
			}
		}
	}
}

/// A message for later, with its first line.
fn todo(a: &Agent, t: &Todo, view: &View) -> Html {
	let first: String = t.text.lines().next().unwrap_or_default().chars().take(200).collect();
	html! {
		div.now.todo {
			(icon(CLOCK))
			span { b { (when(t.at, "day")) } " " (name(&t.from, "", view)) @if t.to != t.from { " to " (name(&t.to, "", view)) } ": " (first) }
			@if view.user.admin {
				form method="post" action=(on_agent(a, "delete-todo")) data-confirm="Delete this todo? It will not be delivered." { input type="hidden" name="id" value=(t.id); button { "Delete" } }
			}
		}
	}
}

/// What was cleared, by conversation.
fn conversations(chats: &[Chat]) -> Html {
	html! {
		@if chats.is_empty() { p.empty { "The archive is empty. Clearing the chat moves its messages here." } }
		@else {
			ul.chats {
				@for c in chats {
					li { a href={ "?archive=" (c.to) } {
						b { @if c.title.is_empty() { "Earlier messages" } @else { (c.title) } }
						span.doing { (when(c.at(), "day")) " · " (c.count) @if c.count == 1 { " message" } @else { " messages" } }
					} }
				}
			}
		}
	}
}

/// How many messages wait, and for what.
fn waiting(a: &Agent) -> Html {
	html! {
		"Messages waiting: " (a.waiting) ". "
		@if a.off { (a.name) " is off, and gets them when somebody turns it on." }
		@else if !a.online { (a.name) " is offline, and gets them when it is back." }
		@else if a.session { (a.name) " reads them when a person next works with it in the Claude app, and asks for them." }
		@else if a.busy { (a.name) " reads them next." }
	}
}

/// The raw text can name folders and accounts, so only an administrator gets it.
fn troubles(a: &Agent, admin: bool) -> Html {
	html! {
		@if !a.error.is_empty() {
			div.note.error role="group" aria-label="Problem" {
				(icon(WARN))
				@if admin { p.said { (a.error) } } @else { p { (a.name) " has a problem. Tell an administrator." } }
				@if a.queued > 0 {
					p.next { "Messages are kept." @if admin && !a.session && !a.off { " It tries again by itself, at most 15 minutes apart." } }
				}
			}
		}
		@if admin && !a.aegis.is_empty() { div.note role="group" aria-label="Notice" { p.said { "Aegis: " (a.aegis) } } }
		@if admin && !a.git.is_empty() { div.note role="group" aria-label="Notice" { p.said { "Git: " (a.git) } } }
	}
}

fn status(a: &Agent) -> Html {
	html! {
		div #status {
			(avatar(a))
			div { h1 title=(title(a)) { (title(a)) } span.doing { (state(a).1) " · " (kind(a).0) @if !a.about.is_empty() { " · " (a.name) } } }
			(runs(a))
		}
	}
}
const DEFAULT_MODEL: &str = "Default model";
fn model(a: &Agent, h: &Harness) -> &'static str {
	// An old container ignores the choice, as `runs_on` says.
	let old = a.harnesses.is_empty() && a.last_seen > 0;
	h.models.iter().find(|(id, _)| !id.is_empty() && !old && *id == a.model).map_or(DEFAULT_MODEL, |(_, name)| *name)
}
/// The harness and model that are chosen for it, which is not proof of what ran. The model of a session is chosen in the Claude app.
fn runs(a: &Agent) -> Html {
	html! {
		@if let Some(h) = harness(&a.harness) {
			span.runs { (icon(PLAY)) (h.name) @if !a.session { " · " b { (model(a, h)) } } }
		}
	}
}

/// The thread, and what tells about new messages below. That is outside it, so it stays when the thread is replaced.
fn conversation(view: &View) -> Html {
	html! { (thread(view)) button #fresh type="button" hidden { "New messages" } }
}
/// Looks through the messages of this page. It opens under its icon, so it also works on a small screen.
fn search(view: &View) -> Html {
	html! {
		details.search {
			summary.icon aria-label="Search messages" title="Search messages" { (icon(FIND)) }
			form action=(if view.path == "/" { "/all" } else { &view.path }) { @if view.archive { input type="hidden" name="archive" value=(view.chat.as_ref().map_or("1", |c| &c.to)); } input type="search" name="q" value=(view.find) required aria-label="Search messages" placeholder="Search messages"; button { "Search" } }
		}
	}
}
/// Under messages from before, in place of the message box.
fn newest(view: &View) -> Html {
	html! {
		div.past {
			p {
				@if !view.find.is_empty() { "Messages with “" (view.find) "”" }
				@else if let Some(c) = &view.chat { "Conversation of " (when(c.at(), "day")) }
				@else if view.archive { "Cleared conversations" }
				@else { "Older messages" }
			}
			@if view.chat.is_some() || (view.archive && !view.find.is_empty()) { a.button href="?archive=1" { "All conversations" } }
			a.button href=(view.path) { "Back to now" }
		}
	}
}
pub fn copy_button(text: &str, label: &str) -> Html {
	html! { button.copy type="button" data-copy=(text) aria-label=(label) title=(label) { (icon(COPY)) span.ok { (icon(CHECK)) } } }
}
pub fn copy_label(label: &str) -> Html {
	html! { span { (label) } span.ok aria-hidden="true" { "Copied" } }
}

/// The Construction Site: the same agents by category, or by machine.
pub const SITE: &str = "/site";
pub const MACHINES: &str = "/site/machines";
/// Users may ask `/live` for any path, and this one names machines and folders.
fn is_site(view: &View) -> bool {
	view.user.admin && [SITE, MACHINES].contains(&view.path.as_str())
}

/// Every agent in a frame. The script places them and draws the lines, from what each card says it can message.
fn site(view: &View, aegis: &Aegis) -> Html {
	let machines = view.path == MACHINES;
	let mut frames: BTreeMap<_, Vec<&Agent>> = view.categories.iter().filter(|_| !machines).map(|c| ((false, c.to_lowercase(), c.as_str()), vec![])).collect();
	for a in &view.agents {
		let title = if !machines { &a.group } else if !a.host.is_empty() { &a.host } else if a.last_seen > 0 { "Machine not known" } else { "Not installed yet" };
		let last = if machines { a.host.is_empty() } else { a.group.is_empty() };
		frames.entry((last, title.to_lowercase(), title)).or_default().push(a);
	}
	html! {
		div #site data-by=(if machines { "machine" } else { "category" }) {
			@if frames.is_empty() { (nothing_yet(view)) }
			svg.lines aria-hidden="true" {}
			@for ((_, _, title), agents) in &frames {
				@let talks = !machines && view.talking.contains(*title);
				// Agents without a category lie on the yard itself.
				section.frame.talks[talks].loose[title.is_empty()] data-group=[(!machines).then_some(title)] {
					@if !title.is_empty() { h2 {
						@if machines { (icon(SERVERS)) span { (title) } } @else { a href=(category_path(title)) data-open draggable="false" title={ "Edit " (title) } { span { (title) } (icon(SETTINGS)) } @if talks { em { "All can talk" } } }
					} }
					@if agents.is_empty() { p { "Drag agents here" } }
					ul { @for a in agents { (card(a, view, aegis, machines)) } }
				}
			}
		}
	}
}
fn card(a: &Agent, view: &View, aegis: &Aegis, machines: bool) -> Html {
	let settings = format!("/agents/{}#settings", a.name);
	html! {
		li.card.is-off[a.off] data-name=(a.name) data-key={ @if machines { "m/" (a.host) } @else { "c/" (a.group) } "/" (a.name) } {
			a href={ "/agents/" (a.name) } draggable="false" {
				span.who { (summary(a, view.user.admin)) }
				span.under {
					span.tags { (tag("", kind(a).0)) @if a.orchestrator { (tag("lead", "Orchestrator")) } (aegis_tags(a, aegis)) }
					span.where { @let place = if machines { &a.folder } else { &a.host }; @if !place.is_empty() { span title=(place) { (place) } } }
				}
			}
			div.does {
				@if a.off { (quick(a, "on", "Turn on", POWER, None)) } @else { (quick(a, "off", "Turn off", POWER, turn_off(a))) }
				@if !a.aegis_user.is_empty() { (quick(a, "reload", "Sync instructions", SYNC, sync_question(a))) }
				@if a.turn.is_empty() || !a.online { (clear_button(a)) }
				a.button href=(settings) data-open draggable="false" { (icon(SETTINGS)) "Settings" span.vh { " of " (a.name) } }
			}
			div.ties {
				// The script opens the settings right here, at that part.
				@let written = if !a.aegis_user.is_empty() { "From Aegis" } else if a.instructions_id.is_empty() { "None" } else { "Written here" };
				@let model = harness(&a.harness).filter(|_| !a.session).map(|h| ("Model", "set-harness", html! { (h.name) @let m = model(a, h); @if m != DEFAULT_MODEL { " · " (m) } }));
				@for (label, part, value) in model.into_iter().chain([("Instructions", "set-instructions", html! { (written) }), ("Repos", "set-git", git::value(a))]) {
					a href=(settings) data-open=(part) draggable="false" { b { (label) } span.value { (value) } (icon(NEXT)) }
				}
			}
			// The script draws a line from here to another card. Without a mouse, whom it may message is in its settings.
			span.wire title="Drag to another agent to let them message each other" aria-hidden="true" {}
			ul.vh {
				@for p in a.reach().iter().filter(|p| view.agents.iter().any(|o| o.name == **p)) {
					@let at = a.sent.get(p).copied().unwrap_or(0);
					li data-to=(p) data-at=(at) data-mate=[a.mates.contains(p).then_some("")] { "Can message " (p) @if at > 0 { ", last " (when(at, "ago")) } }
				}
			}
		}
	}
}
fn site_page(view: &View, aegis: &Aegis) -> Html {
	let synced = view.agents.iter().filter(|a| !a.aegis_user.is_empty()).count();
	html! {
		main {
			header {
				(back()) h1 { "Construction Site" }
				div.switcher role="group" aria-label="Group by" { @for (path, label) in [(SITE, "Categories"), (MACHINES, "Machines")] { a href=(path) aria-current=[(view.path == path).then_some("page")] { (label) } } }
				a.icon href="/category" data-open aria-label="New category" title="New category" { (icon(PLUS)) }
				form.quick method="post" action="/site/sync" data-confirm={ "Sync the instructions of all " (synced) " agents? They go one after another, 15 seconds apart. Sessions restart." } { button.icon title="Sync all instructions" { (icon(SYNC)) span.ok { (icon(CHECK)) } span.vh { "Sync all" } } }
				@for (does, label, path) in [("out", "Zoom out", MINUS), ("in", "Zoom in", ZOOM), ("fit", "Show everything", FIT), ("tidy", "Tidy up: forget how you arranged it", TIDY)] {
					button.icon type="button" data-canvas=(does) aria-label=(label) title=(label) { (icon(path)) }
				}
			}
			div #canvas { (site(view, aegis)) p.legend { "A line: may message. Bright: did in the last hour. Drag the dot of a card to another card to add one, click a line to change it." } }
		}
	}
}

/// Everything about one category, or a new one when there is no name. An open page too, so it works without the script.
pub fn category(view: &View, aegis: &Aegis, hosts: &[String], just: &str) -> anyhow::Result<Html> {
	let name = &view.category;
	let members: Vec<&Agent> = view.agents.iter().filter(|a| !name.is_empty() && a.group == *name).collect();
	if members.is_empty() && !name.is_empty() && !view.categories.contains(name) {
		refuse!("There is no category {name}.");
	}
	let names: Vec<String> = members.iter().map(|a| a.name.clone()).collect();
	let go = |action: &str| format!("/category/{action}");
	let hidden = html! { input type="hidden" name="category" value=(name); };
	let button = |action: &str, class: &str, confirm: Option<String>, inner: Html| html! { form method="post" action=(go(action)) data-confirm=[confirm] { (hidden) button class=(class) { (inner) } } };
	let all = view.agents.iter().map(|a| &a.name);
	if name.is_empty() {
		return Ok(titled("New category", html! {
			div.page data-title="New category" {
				section.part #cat-new {
					form method="post" action=(go("members")) {
						input type="hidden" name="new" value="1";
						label { "Name" input name="category" required maxlength="40" autocomplete="off"; }
						fieldset { legend { "Agents" } (chips("members", all, &[], "")) p { "An agent is in one category at most. You can add them later." } }
						button.solid { "Create category" }
					}
				}
			}
		}));
	}
	let count = members.len();
	let on = members.iter().filter(|a| !a.off).count();
	let synced = members.iter().filter(|a| !a.aegis_user.is_empty()).count();
	let left_out: Vec<_> = members.iter().filter_map(|a| Some(git::not_ready(a)).filter(|w| !w.is_empty()).map(|why| format!("{} ({why})", a.name))).collect();
	let ready = count - left_out.len();
	Ok(titled(name, html! {
		div.page data-title=(name) {
			section.part #cat-top {
				div.acts {
					@if on < count { (button("on", "", None, html! { (icon(POWER)) "Turn all on" })) }
					@if on > 0 { (button("off", "", Some(format!("Turn all agents in {name} off? What they are doing stops now. Those messages and new ones wait until you turn them on.")), html! { (icon(POWER)) "Turn all off" })) }
					@if synced > 0 { (button("sync", "", Some(format!("Sync the instructions of {synced} agents? They go one after another, 15 seconds apart. Sessions restart.")), html! { (icon(SYNC)) "Sync instructions" })) }
					@if count > 0 { a.button href=(crate::templates::path_of("category", name)) { (icon(COPY)) "Copy or save as template" } }
					@let lent = members.iter().filter(|a| !a.lent.is_empty()).count();
					@if lent > 0 { (button("release", "", Some(format!("Release {lent} agents from {name}? They lose its instructions, keys and repositories, and are free for other work. Clones with work that is not pushed are set aside in their containers.")), html! { (icon(RETURN)) "Release the team" })) }
					@else if members.iter().any(|a| !a.spare && !a.session && !a.orchestrator) { (button("spare", "", Some(format!("Make the agents in {name} available? Orchestrators may then put a template on them, which replaces what they have now: instructions, keys, repositories and account in Aegis.")), html! { (icon(CHECK)) "Make all available" })) }
					@let new: Vec<_> = members.iter().filter(|a| a.is_new()).map(|a| &a.name).collect();
					@if !new.is_empty() { a.button href=(crate::start::swarm_path(new.iter().copied())) { (icon(SERVERS)) "Install " (new.len()) " together" } }
				}
				@if count > 0 { p { (on) " of " (count) " on" (did(just, "sync", "Sync asked")) } }
			}
			(part("cat-members", PEOPLE, "Agents", html! {
				(at_once(&go("members"), "In this category", just, html! { (hidden) (chips("members", all, &names, "")) }))
				(at_once(&go("talk"), "", just, html! {
					(hidden)
					div.rows { label { span { b { "Everyone here can message each other" } "Besides whom each agent may message by itself." } input.switch type="checkbox" name="talk" value="1" checked[view.talking.contains(name)]; } }
				}))
			}))
			(part("cat-repos", BRANCH, "Repositories for everyone", html! {
				@let repos = git::shared(&members, aegis, hosts);
				@if !repos.is_empty() {
					div.chips.repo {
						@for (repo, have) in &repos {
							// All that can have it.
							@let full = *have >= ready && *have > 0;
							form method="post" action=(go("repos")) {
								(hidden) input type="hidden" name="repo" value=(repo); input type="hidden" name="give" value=(if full { "0" } else { "1" });
								button.full[full].some[!full && *have > 0] title={ @if full { "Take " (repo) " from everyone" } @else { "Give " (repo) " to everyone" } } disabled[ready == 0 && *have == 0] {
									(icon(if full { CHECK } else { PLUS })) (short(REPO, repo)) @if !full && *have > 0 { small { (have) " of " (count) } }
								}
							}
						}
					}
					p { "A click gives it to everyone here, or takes it from everyone, with its clone. A clone with work that is not pushed stays." }
				}
				@if ready > 0 { form method="post" action=(go("add")) { (hidden) (git::add_field()) div.save { button { "Add for everyone" } (did(just, "add", "Added")) } } }
				@if !left_out.is_empty() { p { "Not for " (left_out.join(", ")) ". Set up Git in their settings first." } }
			}))
			(part("cat-name", SETTINGS, "Name and place", html! {
				form method="post" action=(go("rename")) { (hidden) input name="to" required maxlength="40" value=(name) aria-label="Name" autocomplete="off"; div.save { button { "Rename" } (did(just, "rename", "Renamed")) } }
				@if let Some(at) = view.categories.iter().position(|c| c == name) {
					@let place = |before: &str, label: &str| html! { form method="post" action=(go("move")) { (hidden) input type="hidden" name="before" value=(before); button { (label) } } };
					div.acts {
						@if at > 0 { (place(&view.categories[at - 1], "Move up")) }
						@if at + 1 < view.categories.len() { (place(view.categories.get(at + 2).map_or("", |c| c), "Move down")) }
					}
					(did(just, "move", "Moved"))
				}
				(button("delete", "danger", Some(format!("Delete the category {name}? Its agents stay, without a category. They can then no longer message each other because of it.")), html! { "Delete this category" }))
			}))
		}
	}))
}

/// Only then may it be asked from Aegis.
pub fn shows_aegis(view: &View) -> bool {
	view.user.admin && (view.agent.is_some() || is_site(view) || ["/category", OVERVIEW].contains(&view.path.as_str()))
}
pub fn live(view: &View, aegis: &Aegis) -> Html {
	html! { (list(view)) (guide(view)) @if let Some(a) = &view.agent { (status(a)) } @if is_site(view) { (site(view, aegis)) } @else { (thread(view)) }
		@if let (true, Some(a)) = (view.user.admin, &view.agent) {
			(instructions(a)) (reach_value(a, view)) (people_value(a)) (aegis_value(a, aegis)) (aegis_why(a)) (git::value(a)) (git::why(a)) (servers::states(a)) (servers::access_now(a)) (servers::names(a)) (sign_in_state(a))
		}
	}
}

/// What to do next in a new yard. The script dims the page around `data-at`, which is what to press here. It is empty where a form is to be filled in.
fn guide(view: &View) -> Html {
	let Some(step) = view.guide else { return html! { @if view.user.admin { div #guide {} } } };
	let here = view.path.as_str();
	let agent = |ready: fn(&&Agent) -> bool| view.agents.iter().find(ready).map(|a| (format!("/agents/{}", a.name), a.name.as_str()));
	// One of the server settings: the way there, by the page somebody is on.
	let setting = |to: &str, part: &str| match here {
		OVERVIEW => part.to_string(),
		_ if here == to => String::new(),
		_ if SERVER.iter().any(|(path, _)| *path == here) => format!(".tabs [href=\"{to}\"]"),
		_ => format!("footer [href=\"{OVERVIEW}\"]"),
	};
	let (title, text, to, at) = match step {
		0 => ("Save your logins", "Agents sign in to Codex and other harnesses with these. For Claude Code there is nothing to save: you log in for each agent, when you install it.".to_string(), "/logins".to_string(), setting("/logins", "#all-logins")),
		1 => ("Set up your git identity", "Agents clone and commit with this name, email and key.".into(), "/git".into(), setting("/git", "#all-git")),
		2 => ("Add your first agent", "An agent runs in a container on a machine of yours, and talks to this relay. Put it where your code or projects are.".into(), "/new".into(), if here == "/new" { "" } else { ".brand .new" }.into()),
		3 => {
			let (to, name) = agent(|a| a.last_seen == 0).unwrap_or(("/new".into(), "an agent"));
			let at = if here == to { ".setup [data-copy]".into() } else { format!("#list [href=\"{to}\"]") };
			("Install it", format!("Copy the command of {name}, and run it in any bash shell that has Docker and can reach this relay. Run it from your project's folder to share that with the agent."), to, at)
		}
		4 => {
			let (to, name) = agent(|a| a.last_seen > 0).unwrap_or(("/new".into(), "Your agent"));
			// While it works, somebody wants to see that.
			let busy = view.agents.iter().any(|a| a.busy || a.queued > 0);
			let at = if busy { String::new() } else if here == to { ".write".into() } else { format!("#list [href=\"{to}\"]") };
			("Send your first message", if busy { format!("{name} has your message. Its answer appears in the chat.") } else { format!("{name} is connected. Say hello, or ask what it sees in your project.") }, to, at)
		}
		5 => ("Look at the Construction Site", "Here you see all your agents at once: what they do and who may message whom. Press Settings on a card to change that agent.".into(), SITE.into(), if here == SITE { ".card .does .button" } else { "#list [href=\"/site\"]" }.into()),
		_ => ("Connect Aegis, if you use it", "This is optional. Aegis can give many agents their instructions and skills from one place.".into(), "/aegis".into(), setting("/aegis", "#all-aegis")),
	};
	let last = step + 1 == GUIDE_STEPS;
	let go = |step: &str, class: &str, label: &str| html! { form.quick[label == "Close"] method="post" action="/guide" { input type="hidden" name="step" value=(step); button class=(class) { (label) } } };
	html! {
		div #guide role="region" aria-label="Setup guide" {
			div.step data-at=(at) {
				p.head { "Setup, step " (step + 1) " of " (GUIDE_STEPS) }
				h2 { (title) }
				p { (text) }
				div.acts {
					@if !last { (go("done", "", "Close")) }
					@if here != to { a.button href=(to) { "Show me" } }
					@if last { (go("done", "solid", "Finish")) } @else { (go(&(step + 1).to_string(), "solid", "Next")) }
				}
			}
		}
	}
}

/// How far a sync is. It refreshes itself, so it says what is true now and not what was pressed.
fn instructions(a: &Agent) -> Html {
	live_part("sync", &a.name, html! {
		@if a.aegis_user.is_empty() && !a.session {}
		@else if a.reloading && a.off { "Syncs when it is turned on." }
		@else if a.reloading && !a.online { "Syncs when it is back online." }
		// One after another: Aegis limits how much may be asked at once.
		@else if a.sync_waits() { "Waits for others, syncs " (when(a.reload_at, "ahead")) "." }
		@else if a.reloading && a.busy && !a.session { "Syncs after this message." }
		@else if a.reloading { "Syncing…" }
		@else if !a.aegis.is_empty() { span.error { "Aegis has a problem: see below." } }
		@else if a.reloaded_at > 0 { (done("")) " Synced " (when(a.reloaded_at, "ago")) }
	})
}

/* The rest */

/// A section that shows only its title and `value` until somebody opens it.
pub fn fold(title: &str, value: Html, open: bool, inner: Html) -> Html {
	html! { details.fold open[open] { summary { b { (title) } span.value { (value) } (icon(NEXT)) } div { (inner) } } }
}
pub fn done(label: &str) -> Html {
	html! { span.done { (icon(CHECK)) span.vh { (label) } } }
}
/// Shown once, beside the button that was pressed.
pub fn saved(now: &str, action: &str) -> Html {
	did(now, action, "Saved")
}
pub fn did(now: &str, action: &str, what: &str) -> Html {
	html! { @if now == action { span.saved role="status" tabindex="-1" { (icon(CHECK)) (what) } } }
}

fn key_form(a: &Agent, label: &str, button: &str) -> Html {
	html! {
		form method="post" action={ "/agents/" (a.name) "/aegis-key" } {
			label { (label) input type="password" name="key" required autocomplete="off" placeholder="aeg_…"; }
			button { (button) }
		}
	}
}

/// What an account in Aegis receives. With no role yet, one must be chosen.
fn role_and_teams(catalog: &Catalog, role: &str, teams: &[String]) -> Html {
	let roles: Vec<_> = catalog.roles.iter().map(String::as_str).chain([role]).filter(|r| !r.is_empty()).collect::<BTreeSet<_>>().into_iter().collect();
	html! {
		fieldset { legend { "Role" } (choice("role", &roles, role, ROLE, |r| r)) }
		fieldset { legend { "Teams" } (chips("teams", catalog.teams.iter().chain(teams).collect::<BTreeSet<_>>(), teams, TEAM)) }
	}
}
fn account_form(a: &Agent, catalog: &Catalog, role: &str, teams: &[String]) -> Html {
	html! {
		form method="post" action=(on_agent(a, "aegis-account")) {
			p { "Makes an account " (tag(PERSON, &a.name)) " in Aegis. It takes a seat there." }
			(role_and_teams(catalog, role, teams))
			button { "Create account" }
		}
	}
}

/// The user of its key, unless Aegis no longer takes that key: somebody can delete the user or make a new key there.
pub fn key_owner<'a>(a: &Agent, catalog: &'a Catalog) -> Option<&'a crate::aegis::User> {
	catalog.users.iter().find(|u| u.id.to_string() == a.aegis_user && (a.aegis_key_id.is_empty() || u.api_key_id.as_deref() == Some(&a.aegis_key_id)))
}
pub fn scopes(user: &crate::aegis::User, kind: &str) -> Vec<String> {
	user.scopes.iter().filter(|s| s.r#type == kind).map(|s| s.value.clone()).collect()
}
fn aegis_value(a: &Agent, aegis: &Aegis) -> Html {
	let bad = |why: &str| html! { span.error { (why) } };
	live_part("aegis", &a.name, match &aegis.catalog {
		Err(_) if aegis.server.is_empty() => html! { "Not set up" },
		Err(_) => bad("Not connected"),
		Ok(_) if a.aegis_user.is_empty() => html! { "No account" },
		Ok(catalog) => match key_owner(a, catalog) {
			None => bad("Key refused"),
			Some(_) if !a.aegis.is_empty() => bad("Problem"),
			Some(user) => {
				let (role, teams) = (scopes(user, "role"), scopes(user, "team"));
				html! {
					@match role.first() { Some(role) => (tag(ROLE, role)), None => "No role" }
					@for team in teams.iter().take(2) { (tag(TEAM, team)) }
					@if teams.len() > 2 { span title=(teams.join(", ")) { "+" (teams.len() - 2) } }
				}
			}
		},
	})
}
/// Only what it has, for its card.
fn aegis_tags(a: &Agent, aegis: &Aegis) -> Html {
	let user = aegis.catalog.as_ref().ok().and_then(|c| key_owner(a, c));
	html! {
		@if let Some(user) = user { @for (kind, scope) in [(ROLE, "role"), (TEAM, "team")] { @for name in scopes(user, scope) { (tag(kind, &name)) } } }
		@else if !a.aegis_user.is_empty() && aegis.catalog.is_ok() { span.error { "Aegis key refused" } }
	}
}
fn aegis_why(a: &Agent) -> Html {
	live_part("aegis-why", &a.name, html! { @if !a.aegis.is_empty() { p.error.said { (a.aegis) } } })
}

fn context(a: &Agent, aegis: &Aegis, just: &str) -> Html {
	let catalog = match &aegis.catalog {
		Ok(catalog) => catalog,
		Err(_) if aegis.server.is_empty() => {
			return html! { p { "ClankYard works without it. Connected to Aegis, agents also get the instructions of roles, teams and repositories, skills, subagents and MCP servers from one place." } a.button href="/aegis" { "Connect Aegis" } };
		}
		Err(why) => return html! { p.error { (why) } a.button href="/aegis" { "Open Aegis connection" } },
	};
	if a.aegis_user.is_empty() {
		return html! {
			p { "Gives this agent the instructions, skills and agents of a role and teams." }
			(account_form(a, catalog, "", &[]))
			details.more { summary { "Use a person's key" } (key_form(a, "The person's Aegis API key", "Add key")) }
		};
	}
	let user = key_owner(a, catalog);
	let own = aegis::own(a, &aegis.server, &catalog.users).is_some();
	let role = user.and_then(|u| scopes(u, "role").into_iter().next()).unwrap_or_default();
	let teams = user.map(|u| scopes(u, "team")).unwrap_or_default();
	let who = html! { @if let Some(u) = user { (tag(PERSON, &u.name)) } @else { span.error { "Key refused" } } };
	html! {
		(aegis_why(a))
		@if user.is_some() { (at_once(&on_agent(a, "context"), "", just, role_and_teams(catalog, &role, &teams))) }
		@else if own { p.error { "Aegis no longer accepts this key. Make a new one." } }
		@else if !a.aegis_own.is_empty() { p.error { "Its account is gone: Aegis no longer accepts this key. Create a new one." } }
		@else { p.error { "Aegis no longer accepts this key. Replace it with the person's current one." } }
		(fold("Account", who, user.is_none() || just.starts_with("aegis"), html! {
			@if let Some(user) = user {
				@if own { p { "Its own account. Role and teams change for this agent only." } }
				@else { p { "The key of " (tag(PERSON, &user.name)) ". Role and teams change everywhere this person uses Aegis." } }
				@if user.provisioning_mode.as_deref() == Some("repo") {
					p.error { "Aegis sends nothing to this agent's home folder. In Aegis, change this user from repo mode to machine mode." }
				}
			}
			@if own { (post(a, "aegis-renew", "", Some(format!("Make a new key for {}? It gets it by itself. The old key works for one more hour.", a.name)), html! { "Make a new key" })) }
			@else {
				details.more open[user.is_none() && !a.aegis_own.is_empty()] { summary { "Give it its own account" } (account_form(a, catalog, &role, &teams)) }
				details.more open[user.is_none() && a.aegis_own.is_empty()] { summary { "Replace key" } (key_form(a, "New Aegis API key", "Replace key")) }
			}
			(saved(just, "aegis-key")) (did(just, "aegis-account", "Account created")) (did(just, "aegis-renew", "New key made"))
			div.look { p { "Read from Aegis " (when(aegis.at, "ago")) } (post(a, "aegis-look", "", None, html! { (icon(SYNC)) "Refresh" })) }
		}))
	}
}

/// As far as the container says so.
fn account(a: &Agent) -> Html {
	html! {
		@if !a.account.is_empty() { (a.account) }
		@else if !a.session && !a.host.is_empty() { "Not known: it signed in with a token" }
		@else { "Not known" }
	}
}

fn people_value(a: &Agent) -> Html {
	live_part("people", &a.name, several(&a.users, "Administrators only", "people"))
}
/// Those that are still there.
fn reach_value(a: &Agent, view: &View) -> Html {
	let reach: Vec<String> = a.reach().into_iter().filter(|p| view.agents.iter().any(|o| o.name == *p)).collect();
	live_part("peers", &a.name, several(&reach, "No agents", "agents"))
}
/// Whom it may message, by category. What its own category gives it cannot be taken away here.
fn reach(a: &Agent, view: &View, just: &str) -> Html {
	let mut groups = BTreeMap::<_, Vec<&Agent>>::new();
	for o in view.agents.iter().filter(|o| o.name != a.name) {
		groups.entry((o.group.is_empty(), &o.group)).or_default().push(o);
	}
	html! {
		@if groups.is_empty() { p { "There are no other agents yet." } }
		@else {
			(at_once(&on_agent(a, "peers"), "Agents", just, html! {
				@for ((none, title), others) in &groups {
					fieldset.rows {
						legend { span { @if *none { "No category" } @else { (title) } } @if others.iter().any(|o| !a.mates.contains(&o.name)) { button type="button" data-all="1" { "All" } button type="button" data-all="" { "None" } } }
						@for o in others {
							@let mate = a.mates.contains(&o.name);
							@let chosen = a.talks && a.peers.contains(&o.name);
							label {
								(glyph(&o.name)) span { b { (o.name) } @if mate { @if a.orchestrator { "As orchestrator" } @else { "Through " (a.group) } } @else { (o.about) } }
								// Greyed out it is not sent, and must not be forgotten.
								@if mate && chosen { input type="hidden" name="peers" value=(o.name); }
								@if mate { input.switch type="checkbox" checked disabled; } @else { input.switch type="checkbox" name="peers" value=(o.name) checked[chosen]; }
							}
						}
					}
				}
			}))
			@if a.reach().is_empty() { p { "With none it does its work, but starts no messages to other agents." } }
		}
	}
}

/// What people call the account of a harness that signs in from here.
fn account_kind(a: &Agent) -> &'static str {
	if a.harness == HARNESSES[0].id { "Claude" } else { "ChatGPT" }
}
/// How its sign-in goes. The link stays the same until that is over, so it can be pressed.
fn sign_in_state(a: &Agent) -> Html {
	live_part("sign-in", &a.name, html! {
		@match a.sign_in.as_str() {
			"in" if !a.sign_code.is_empty() => { "Its code is " code { (a.sign_code) } ". It lasts 15 minutes." }
			"in" if !a.sign_paste.is_empty() => "Checking the code…",
			"in" if !a.sign_url.is_empty() => { a.button.solid href=(a.sign_url) target="_blank" rel="noreferrer" { "Open Claude's login page" } }
			"in" if !a.online => "Starts when it is back online.",
			"in" if a.busy => "Starts when it has finished its message.",
			"in" => "One moment…",
			"out" => "Logging out…",
			_ if !a.sign_error.is_empty() => { span.error { (a.sign_error) } }
			_ if own_login(a) => { (done("")) " Logged in with " (account_kind(a)) ", in its container" @if a.harness == HARNESSES[0].id && !a.account.is_empty() { ": " (a.account) } }
			_ if install_login(a) => { (done("")) " Uses the Claude login from its install" }
			_ => { "Not logged in with " (account_kind(a)) }
		}
	})
}
/// Its container has a login for the harness it runs on. That goes before every other.
fn own_login(a: &Agent) -> bool {
	a.signed_in.as_ref().is_some_and(|s| s.contains(&a.harness))
}
/// It runs on the token from its install. That is in the container's environment, so nothing here can log it out.
fn install_login(a: &Agent) -> bool {
	a.given && a.harness == HARNESSES[0].id && !own_login(a)
}
/// Whose login it uses.
fn login_of(a: &Agent, view: &View, just: &str) -> Html {
	let (claude, own) = (a.harness == HARNESSES[0].id, own_login(a));
	let whose = |person: &str| view.nicks.get(person).cloned().unwrap_or_else(|| person.to_string());
	let other = Some(&a.runs_on).filter(|p| !p.is_empty() && **p != view.user.name).map(|p| format!("{}'s account", whose(p)));
	let mut all = vec!["shared", "mine"];
	if other.is_some() {
		all.push("other");
	}
	let now = if a.runs_on.is_empty() { "shared" } else if other.is_some() { "other" } else { "mine" };
	html! {
		@if !claude { (at_once(&on_agent(a, "account"), "", just, html! {
			fieldset { legend { "Account" } (choice("account", &all, now, "", |v| match v { "shared" => "Shared login", "mine" => "My account", _ => other.as_deref().unwrap_or_default() })) }
		})) }
		@if claude {
			p { "Each agent on Claude Code has a login of its own. ClankYard does not keep it." }
		} @else if a.last_seen > 0 && a.signed_in.is_none() {
			p { "Its container is too old to follow this. Run a new install command, from Machine, after you choose." }
		} @else {
			p { "Counts from its next message. Save your own logins under " a href="/account" { "Your account" } ", and the shared ones in the " a href="/logins" { "server settings" } "." }
		}
		@if a.signs_in.contains(&a.harness) {
			p { (sign_in_state(a)) }
			@if a.sign_in == "in" {
				@if claude {
					p { "Log in there with your own account. You then get a code: copy it, and paste it here." }
					form method="post" action=(on_agent(a, "sign-in-code")) {
						label { "Code from Claude" input name="code" required autocomplete="off" autocapitalize="none" spellcheck="false"; }
						button.solid { "Finish" }
					}
				} @else {
					// Fixed here: a container could name another address.
					p { "Open " a href="https://auth.openai.com/codex/device" target="_blank" rel="noreferrer" { "auth.openai.com/codex/device" } ", log in with your own ChatGPT account and type the code. ChatGPT must allow device code login: that is in its security settings." }
				}
				(post(a, "sign-out", "", None, html! { "Cancel or log out" }))
			} @else {
				@if own && !claude { p { "It uses that account, not the one chosen above." } }
				(post(a, "sign-in", if own || install_login(a) { "" } else { "solid" }, None, html! { @if own { "Log in again" } @else if install_login(a) { "Use another Claude login" } @else { "Log in with " (account_kind(a)) } }))
				@if own { (post(a, "sign-out", "", Some(format!("Log {} out of {}? It then uses {}.", a.name, account_kind(a), if claude { "the token from its install, if it has one" } else { "the account chosen above" })), html! { "Log out" })) }
				@else if install_login(a) { p { "You do not need another. One from here goes before the one from its install, and stays in its container, where " (a.name) " can read it." } }
				@else { p { "For a subscription of your own, for this agent only. The login stays in its container, and " (a.name) " can read it." } }
			}
		} @else if a.last_seen > 0 && (claude || a.harness == "codex") {
			p { "To log in from here, run a new install command for it once, from Machine." }
		} @else if own {
			p { "It uses a login of its own, in its container. To use the one chosen here, put " code { "CLANKYARD_LOGIN=saved" } " in front of a new install command." }
		}
	}
}

/// What it runs on. A person chooses that for a session in the Claude app.
fn runs_on(a: &Agent, view: &View, just: &str) -> Html {
	let installed = a.last_seen > 0;
	let known: Vec<&Harness> = HARNESSES.iter().filter(|h| !installed || a.harnesses.iter().any(|id| id == h.id) || h.id == a.harness).collect();
	// Each has its own models, and only those of the chosen one show.
	let hide: String = known.iter().map(|h| format!("form:has([name=harness][value={0}]:not(:checked)) .of-{0}{{display:none}}", h.id)).collect();
	html! {
		@if a.harnesses.is_empty() && installed { p { "Its container is from before this choice, and uses the default. Run its install command again to update it." } }
		@else if known.len() < HARNESSES.len() { p { "These are in its container. To add others, make a new install command under Machine and choose them there." } }
		style { (Html::from_already_escaped(hide)) }
		(at_once(&on_agent(a, "harness"), "", just, html! {
			fieldset { legend { "Harness" } (choice("harness", &known.iter().map(|h| h.id).collect::<Vec<_>>(), &a.harness, "", |id| harness(id).map_or(id, |h| h.name))) }
			@for h in &known {
				// One that is gone from the list counts as the default.
				@let model = h.models.iter().map(|(id, _)| *id).find(|m| h.id == a.harness && *m == a.model).unwrap_or_default();
				fieldset class={ "of-" (h.id) } {
					legend { "Model" }
					@if h.models.len() == 1 { p { "Set with its login, under " a href="/logins" { "Server settings" } "." } input type="hidden" name={ "model-" (h.id) } value=""; }
					@else { (choice(&format!("model-{}", h.id), &h.models.iter().map(|(id, _)| *id).collect::<Vec<_>>(), model, "", |id| h.models.iter().find(|(m, _)| *m == id).map_or(id, |(_, name)| name))) }
				}
			}
		}))
		p { "Another harness begins a new conversation." }
		(login_of(a, view, just))
		(at_once(&on_agent(a, "fresh"), "", just, html! {
			fieldset.rows { label { span { b { "Start fresh after 12 quiet hours" } "The next message then begins a new conversation. Its files and memory stay." } input.switch type="checkbox" name="fresh" value="1" checked[!a.keeps]; } }
		}))
	}
}

/// The start of a skill or subagent between two lines of `---`: its name and description, and what comes after it.
/// shortcut: only these two values, also as a block under `>` or `|`. A YAML library when more is needed.
fn front(text: &str) -> (String, String, &str) {
	let Some((head, body)) = text.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---")) else { return (String::new(), String::new(), text) };
	let body = body.split_once('\n').map_or("", |(_, body)| body);
	let value = |key: &str| {
		let mut lines = head.lines().skip_while(|l| !l.starts_with(key));
		let first = lines.next().map_or("", |l| l[key.len()..].trim());
		let first = if first.starts_with(['>', '|']) { "" } else { first };
		let rest = lines.take_while(|l| l.is_empty() || l.starts_with([' ', '\t'])).map(str::trim);
		let whole = [first].into_iter().chain(rest).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
		['"', '\''].iter().find_map(|q| whole.strip_prefix(*q)?.strip_suffix(*q)).map(Into::into).unwrap_or(whole)
	};
	(value("name:"), value("description:"), body)
}
const KINDS: [&str; 5] = ["Instructions", "Skills", "Subagents", "Memory", "Other files"];
/// Which of `KINDS` a file is, by its name and the nearest folder that says so.
fn kind_of(path: &str) -> usize {
	let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
	match file {
		"SKILL.md" => 1,
		"CLAUDE.md" | "CLAUDE.local.md" | "AGENTS.md" | "GEMINI.md" | "copilot-instructions.md" => 0,
		_ => folder.rsplit('/').find_map(|f| match f {
			"rules" => Some(0),
			"agents" => Some(2),
			"memory" => Some(3),
			"skills" | "commands" => Some(4),
			_ => None,
		}).unwrap_or(4),
	}
}
/// A folder in the tree of what an agent reads. A file has its name, what it says it is for, its path and its kind.
#[derive(Default)]
struct Folder<'a> {
	folders: BTreeMap<&'a str, Folder<'a>>,
	files: Vec<(String, String, &'a str, usize)>,
}
/// Where a file counts: in every repository (""), or in one. And its path from there.
/// What a harness reads in a repository is in its first folder, or in one that starts with a dot.
fn place(path: &str) -> (&str, &str) {
	let Some(inside) = path.strip_prefix("/work/") else {
		return ("", path.strip_prefix("/home/").and_then(|p| p.split_once('/')).map_or(path, |(_, rest)| rest));
	};
	let end = inside.find("/.").or_else(|| inside.rfind('/'));
	match end {
		Some(end) if !inside.starts_with('.') => (&inside[..end], &inside[end + 1..]),
		_ => ("/work", inside),
	}
}
fn tree<'a>(files: &'a [crate::yard::File]) -> BTreeMap<&'a str, Folder<'a>> {
	let mut roots: BTreeMap<&str, Folder> = BTreeMap::new();
	for f in files {
		let (root, rest) = place(&f.path);
		let (kind, (name, about, _)) = (kind_of(&f.path), front(&f.text));
		let mut parts: Vec<&str> = rest.split('/').collect();
		let mut label = parts.pop().unwrap_or_default();
		// The file of every skill has the same name, so its folder is the skill.
		if kind == 1 && let Some(folder) = parts.pop() { label = folder; }
		let folder = parts.into_iter().fold(roots.entry(root).or_default(), |at, part| at.folders.entry(part).or_default());
		folder.files.push((if [1, 2].contains(&kind) && !name.is_empty() { name } else { label.into() }, about, &f.path, kind));
	}
	roots
}
/// Folders with only one folder in them share a row.
fn joined<'a>(name: &str, mut folder: &'a Folder<'a>) -> (String, &'a Folder<'a>) {
	let mut name = name.to_string();
	while let (true, 1, Some((more, next))) = (folder.files.is_empty(), folder.folders.len(), folder.folders.first_key_value()) {
		name = format!("{name}/{more}");
		folder = next;
	}
	(name, folder)
}
fn branches(folder: &Folder, page: &str) -> Html {
	html! {
		@for (name, inner) in &folder.folders {
			@let (name, inner) = joined(name, inner);
			details open { summary { (icon(NEXT)) span { (name) "/" } } div { (branches(inner, page)) } }
		}
		@for (name, about, path, kind) in &folder.files {
			a class={ "k" (kind) } href=(page) data-file=(path) title=(about) { (icon(FILE)) span { (name) } }
		}
	}
}
/// Every file it reads, as a tree. Only names: the script gets the texts from the page of `reads` when somebody opens or searches one.
fn files(a: &Agent, reported: Option<&Reported>) -> Html {
	let page = format!("/agents/{}{READS}", a.name);
	let Some(r) = reported.filter(|r| !r.files.is_empty()) else { return html! { p { a href=(page) { "What this agent reads" } } } };
	let roots = tree(&r.files);
	html! {
		div.files data-files=(page) data-at=(r.at) {
			input type="search" hidden aria-label="Search its files" placeholder="Search its files" autocomplete="off";
			div.tree role="group" aria-label="Files it reads" {
				@for (root, folder) in &roots {
					details.root open[root.is_empty() || roots.len() <= 4] {
						summary { (icon(NEXT)) span { @if root.is_empty() { "Global" } @else if *root == "project" { "Shared folder" } @else if *root == "/work" { "Its work folder" } @else { (root) } } small { @if root.is_empty() { "In every repository" } @else { "This repository only" } } }
						div { (branches(folder, &page)) }
					}
				}
			}
			p.sorts { @for (kind, label) in KINDS.iter().enumerate() { @if r.files.iter().any(|f| kind_of(&f.path) == kind) { span class={ "k" (kind) } { (label) } } } }
			p.none role="status" hidden { "No file has that in it." }
			div.shown hidden {}
			p { a href=(page) { "Everything this agent reads" } ", with ClankYard's own rules and tools." }
		}
	}
}

/// Its global instructions, to edit unless Aegis writes them. `kept` is what was saved here, and otherwise its container says what is there.
pub fn own_instructions(a: &Agent, kept: Option<String>, reported: Option<&Reported>, just: &str) -> Html {
	let file = harness(&a.harness).map_or("", |h| h.instructions);
	let linked = !a.aegis_user.is_empty();
	let there = || reported.and_then(|r| r.files.iter().find(|f| f.path.ends_with(&format!("/{file}")))).map(|f| f.text.clone());
	let text = kept.or_else(there).unwrap_or_default();
	html! {
		@if linked { p { "Aegis writes its instructions and skills, from its role and teams. Change them there." } }
		@else {
			form method="post" action=(on_agent(a, "instructions")) {
				label { "Global instructions" textarea.code-text name="text" rows="14" maxlength="20000" spellcheck="false" placeholder="Who it is, how it works, what it must never do" { "\n" (text) } }
				div.save { button { "Save" } (saved(just, "instructions")) }
			}
			p { "Kept in its container as " code { "~/" (file) } ". " @if a.session { "Counts in new conversations. Sync instructions gives it to open ones too." } @else { "Counts from its next message." } }
			p { a href="https://aegis.krathos.systems" target="_blank" rel="noreferrer" { "Aegis" } " can write these for many agents at once, by role, team and repository." }
		}
		(files(a, reported))
	}
}

/// Everything about one agent. The site shows the same parts in a dialog.
fn settings(a: &Agent, view: &View, endpoints: &[String], aegis: &Aegis, more: &More, just: &str) -> Html {
	let name = &a.name;
	let users = view.people.iter().filter(|(_, admin)| !admin).map(|(name, _)| name);
	let account_too = if !a.aegis_own.is_empty() && a.aegis_own == aegis.server { " Its account in Aegis is deleted too." } else { "" };
	let installed = a.own_key || a.last_seen > 0;
	let invite = installed.then(|| format!("Make a new command for {name}? Whoever runs it takes over this agent."));
	html! {
		aside #settings tabindex="-1" aria-label={ "Settings of " (name) } data-title=(name) {
			div.close { h2 { "Settings" } a.icon href="#" aria-label="Close settings" { (icon(CLOSE)) } }
			section.part #set-top {
				p { b { (kind(a).0) } ". " (kind(a).1) }
				div.acts {
					@if a.off { (post(a, "on", "solid", None, html! { (icon(POWER)) "Turn on" })) } @else { (post(a, "off", "", turn_off(a), html! { (icon(POWER)) "Turn off" })) }
					@if !a.aegis_user.is_empty() || a.session { (post(a, "reload", "", sync_question(a), html! { (icon(SYNC)) "Sync instructions" })) }
					a.button href=(crate::templates::path_of("agent", name)) { (icon(COPY)) "Copy or save as template" }
				}
				@if a.orchestrator {
				p { b { "Orchestrator. " } "It can message every agent, and change their descriptions, categories, instructions, models, repositories, MCP servers and who they message. It can also turn them off and on, and start them fresh." }
				(post(a, "demote", "", None, html! { "Make it a normal agent" }))
			} @else {
				(post(a, "promote", "", Some(format!("Make {name} an orchestrator? It can then message every agent, change their instructions, give them repositories and MCP servers, and turn them off. Whoever may message {name} can ask it to.")), html! { (icon(CROWN)) "Make it an orchestrator" }))
			}
			@if !a.session && !a.orchestrator {
				(at_once(&on_agent(a, "spare"), "", just, html! {
					div.rows { label { span { b { "Available for other work" }
						@if a.lent.is_empty() { "An orchestrator may put a template on it. What it has now is then replaced: its instructions, keys, repositories and account in Aegis." }
						@else { "It works from the template " (a.lent) ". Switch this off to keep it so." }
					} input.switch type="checkbox" name="spare" value="1" checked[a.spare]; } }
				}))
			}
			@if a.off { p { "Off: it does nothing, and its messages wait." } }
				p.synced { (instructions(a)) }
				(at_once(&on_agent(a, "describe"), "", just, html! {
					label { "Description" input name="about" value=(a.about) maxlength="160" autocomplete="off" placeholder="What it does, for people and other agents"; }
					label { "Category" input name="group" value=(a.group) maxlength="40" list="categories" autocomplete="off" placeholder="None"; }
					datalist #categories { @for g in &view.categories { option value=(g) {} } }
				}))
				@if !a.group.is_empty() { p { a href=(category_path(&a.group)) data-open { "Edit " (a.group) } @if view.talking.contains(&a.group) { ", where everyone can message each other" } } }
			}
			(part("set-people", PEOPLE, "People and agents", html! {
				(fold("Can message", reach_value(a, view), just == "peers", reach(a, view, just)))
				(fold("Shared with", people_value(a), just == "people", html! {
					(at_once(&on_agent(a, "people"), "People", just, chips("users", users, &a.users, PERSON)))
					p { "They can read all its messages, write to it and stop its work. Administrators always can." }
				}))
			}))
			@if !a.session { (part("set-harness", PLAY, "Harness and model", runs_on(a, view, just))) }
			(part("set-instructions", PEN, "Instructions and skills", more.instructions.clone()))
			(part("set-git", BRANCH, "Git", more.git.clone()))
			(part("set-mcp", TOOL, "MCP servers", more.servers.clone()))
			(part("set-aegis", SHIELD, "Aegis", html! { (context(a, aegis, just)) (more.aegis_access) }))
			(part("set-machine", SERVERS, "Machine", html! {
				@if !installed { p { "Not installed. Its install command is under its messages." } }
				@else {
					dl {
						@if a.session || a.harness == HARNESSES[0].id { div { dt { "Claude account" } dd { (account(a)) } } }
						div { dt { "Machine" } dd { @if a.host.is_empty() { "Not known: run the install command again there" } @else { (a.host) } } }
						@if !a.host.is_empty() { div { dt { "Shared folder" } dd { @if a.folder.is_empty() { "None" } @else { (a.folder) } } } }
						div { dt { "Address" } dd { (a.ip) } }
					}
				}
				div.stack {
					(post(a, "invite", "", invite, html! { "New install command" }))
					@if installed { p { "To install it again, or on another machine." } }
					@if !a.own_key {
						@for (i, e) in endpoints.iter().enumerate() {
							a.button href={ "/agents/" (name) "/wg0.conf?endpoint=" (i) } download="wg0.conf" { "Config for " (e) }
						}
					}
				}
			}))
			(part("set-reset", BIN, "Reset or delete", html! {
				(did(just, "forget", "Conversation forgotten")) (did(just, "clear", "Waiting messages deleted"))
				div.stack {
					@if !a.session {
						(post(a, "forget", "", Some(format!("Let {name} forget its conversation and start again?")), html! { "Forget the conversation" }))
					}
					(post(a, "clear", "", Some(format!("Delete every waiting message of {name}?")), html! { "Delete waiting messages" }))
					(post(a, "revoke", "danger edged", Some(format!("Delete {name}? This cannot be undone. Its container can no longer connect, and its waiting messages, todos and archive are deleted.{account_too}")), html! { "Delete this agent" }))
				}
			}))
		}
	}
}

fn back() -> Html {
	html! { a.icon.back href="/" aria-label="Back to the list" { (icon(BACK)) } }
}
pub fn titled(title: &str, inner: Html) -> Html {
	html! { main { header { (back()) h1 { (title) } } (inner) } }
}

/// Of one setup at once.
pub const MANY: usize = 50;
pub fn how_many() -> Html {
	html! { label { "How many" input type="number" name="many" value="1" min="1" max=(MANY) inputmode="numeric" aria-describedby="many-help"; } p #many-help { "More than one get a number after their name, and one install command together" } }
}
fn new_agent(view: &View, templates: &Html) -> Html {
	titled("New agent", html! {
		div.page {
			form method="post" action="/agents" {
			label { "Name"
				input name="name" required pattern="[a-z][a-z0-9\\-]{0,30}" autocapitalize="none" autocomplete="off" spellcheck="false" aria-describedby="name-help"; }
			p #name-help { "Small letters, digits and dashes, for example builder" }
				(how_many())
				label { "Category" input name="into" maxlength="40" list="categories" autocomplete="off" placeholder="None"; }
				datalist #categories { @for c in &view.categories { option value=(c) {} } }
			fieldset.kinds {
				legend { "Kind" }
				@for (value, (title, about)) in [("", AGENT), ("remote", SESSION)] {
					label { input type="radio" name="kind" value=(value) checked[value.is_empty()]; span { b { (title) } (about) } }
				}
			}
			button.solid { "Create agent" }
			}
			(templates)
		}
	})
}

fn new_password(label: &str) -> Html {
	html! { label { (label) input type="password" name="password" required minlength="12" autocomplete="new-password" placeholder="At least 12 characters"; } }
}

fn logout(inner: Html) -> Html {
	html! { form.logout method="post" action="/logout" { button title="Log out" { (inner) } } }
}
/// Whoever is looking.
fn my_name(view: &View) -> &str {
	view.nicks.get(&view.user.name).unwrap_or(&view.user.name)
}
fn account_page(view: &View, logins: &Html, just: &str) -> Html {
	let me = &view.user;
	let on_page = !me.admin || view.people.iter().any(|(name, _)| *name == me.name);
	titled("Your account", html! {
		div.page {
			div.me { (glyph(&me.sender())) b { (my_name(view)) } span { (role(me.admin)) } }
			form method="post" action="/account/nick" {
				label { "Nickname" input name="nick" value=(view.nicks.get(&me.name).map_or("", String::as_str)) maxlength="40" autocomplete="nickname" placeholder=(me.name); }
				button { "Save" } " " (saved(just, "nick"))
				p { "Messages show it in place of " (me.name) "." }
			}
			@if on_page {
				(fold("Password", html! { "Change" }, false, html! {
					form method="post" action="/account/password" {
						label { "Current password" input type="password" name="current" required autocomplete="current-password"; }
						(new_password("New password"))
						button { "Change password" }
						p { "You then log in again, here and on your other devices." }
					}
				}))
			} @else {
				p { "Your login is set in the relay's .env file, under UI_USERS. Change your password there." }
			}
			(logins)
			// The script shows it when this browser was told not to ask.
			button #ask type="button" hidden { "Ask again before clearing or stopping" }
			(logout(html! { "Log out" }))
		}
	})
}

/// What counts for the whole yard, with a menu of its own. The settings icon opens the first one.
pub const OVERVIEW: &str = "/settings";
const SERVER: [(&str, &str); 6] = [(OVERVIEW, "Overview"), ("/logins", "Logins"), ("/git", "Git"), ("/aegis", "Aegis"), ("/people", "Users"), ("/backup", "Backup")];
pub fn server_settings(path: &str, inner: Html) -> Html {
	titled("Server settings", html! {
		nav.tabs aria-label="Server settings" {
			@for (to, label) in SERVER { a href=(to) aria-current=[(to == path).then_some("page")] { (label) } }
		}
		(inner)
	})
}

/// Something that is set, with a checkmark, or not. An empty value is not.
pub fn fact(label: &str, value: &str) -> Html {
	html! { div.fact { @if value.is_empty() { i.todo {} } @else { (done("Saved")) } b { (label) } span.value { @if value.is_empty() { "Not set" } @else { (value) } } } }
}
/// What is set up for the whole yard, and what is not yet.
pub fn overview(view: &View, logins: &[(&Harness, Option<Login>)], git: &SharedGit, aegis: &Aegis) -> Html {
	let row = |to: &str, inner: Html, does: &str| html! { a.way href=(to) { (inner) span.button { (does) } } };
	let (connected, says) = match &aegis.catalog {
		Ok(_) => (true, aegis.server.as_str()),
		Err(_) if aegis.server.is_empty() => (false, "Not connected. Optional"),
		Err(_) => (false, "Does not answer"),
	};
	server_settings(OVERVIEW, html! {
		div.page {
			p { "These count for every agent." }
			(part("all-logins", SHIELD, "Logins", html! {
				p { "What your agents sign in to their harness with. You need one for each harness you use, but not for Claude Code: there you log in for each agent." }
				@for (h, login) in logins {
					(row(&format!("/logins?open={}", h.id), html! { div.fact { @if login.is_some() { (done("Saved")) } @else { i.todo {} } b { (h.name) } span.value { @if let Some(l) = login { "Saved " (when(l.at, "ago")) } @else { "No login" } } } }, if login.is_some() { "Change" } else { "Log in" }))
				}
			}))
			(part("all-git", BRANCH, "Git identity", html! {
				(row("/git", html! { div.facts { (fact("Name", &git.name)) (fact("Email", &git.email)) (fact("Key", if git.key.is_empty() { "" } else { "Saved" })) } }, if git.key.is_empty() { "Set up" } else { "Change" }))
			}))
			(part("all-aegis", SPARK, "Aegis", html! {
				(row("/aegis", html! { div.fact { @if connected { (done("Connected")) } @else { i.todo {} } span.value { (says) } } }, if aegis.server.is_empty() { "Connect" } else { "Change" }))
			}))
			(part("all-users", PEOPLE, "Users", html! {
				(row("/people", html! { div.fact { span.value { @match view.people.len() { 0 => "None added yet", 1 => "1 user", n => { (n) " users" } } } } }, if view.people.is_empty() { "Add" } else { "Manage" }))
			}))
			@if view.guide.is_none() { form method="post" action="/guide" { input type="hidden" name="step" value="0"; button { "Show the setup guide again" } } }
		}
	})
}

fn connection(aegis: &Aegis, just: &str) -> Html {
	let form = html! {
		form method="post" action="/aegis" {
			label { "Address" input name="server" type="url" required value=(aegis.server) placeholder="https://your-org.aegis.krathos.systems"; }
			label { @if aegis.server.is_empty() { "API token that may assign people" } @else { "New API token, needed for every change here" } input type="password" name="token" required autocomplete="off"; }
			button.solid { @if aegis.server.is_empty() { "Connect" } @else { "Save" } }
		}
	};
	server_settings("/aegis", html! {
		div.page {
			p { "Optional. Aegis gives your agents their instructions, skills and MCP servers from one place." }
			@match &aegis.catalog {
				Ok(_) => { p { (done("")) " Connected to " b { (aegis.server) } " " (saved(just, "aegis")) } (fold("Replace the connection", html! {}, false, form)) }
				Err(why) => { @if !aegis.server.is_empty() { p.error { (why) } } (form) }
			}
		}
	})
}

/// How to get a key for each harness, and how it looks.
fn key_help(harness: &str) -> (Html, &'static str) {
	match harness {
		"codex" => (html! { "An API key from platform.openai.com." }, "sk-…"),
		"copilot" => (html! { "A fine-grained token of a personal GitHub account that has Copilot, with the permission Copilot Requests." }, "github_pat_…"),
		"cursor" => (html! { "An API key from console.x.ai." }, "xai-…"),
		"antigravity" => (html! { "A Gemini API key from aistudio.google.com." }, ""),
		_ => (html! { "Fill in a provider with its key, or the address of a server of your own, such as Ollama. A container reaches only that host and port of your network, and from its next install command on." }, ""),
	}
}

/// A form for each harness, under `at`. A key never comes back to the page. `open` is the one that shows at once.
fn login_forms(at: &str, all: &[(&Harness, Option<Login>)], just: &str, open: &str) -> Html {
	let shared = at == "/logins";
	let form = |h: &Harness, now: Option<&Login>| html! {
		form method="post" action={ (at) "/" (h.id) } {
			@let (help, looks) = key_help(h.id);
			@if h.key.is_empty() {
				label { "Provider, as Pi writes it" input name="provider" value=(now.map_or("", |l| &l.provider)) autocomplete="off" autocapitalize="none" spellcheck="false" placeholder="anthropic, openrouter, …"; }
				label { "Or your own server" input name="url" type="url" value=(now.map_or("", |l| &l.url)) autocomplete="off" placeholder="http://192.168.1.20:11434/v1"; }
				label { "Model" input name="model" required value=(now.map_or("", |l| &l.model)) autocomplete="off" autocapitalize="none" spellcheck="false"; }
			}
			label { "Key" @if h.key.is_empty() { ", if your server needs one" } input type="password" name="token" required[!h.key.is_empty()] autocomplete="off" placeholder=(looks); }
			p { (help) }
			button.solid { "Save" }
		}
	};
	html! {
		p { "Claude Code is not here: log in to it for each agent, when you install it or in its settings." }
		@for (h, now) in all {
			@let gone = just == format!("{}-removed", h.id);
			(fold(h.name, html! { @if let Some(login) = now { "Saved " (when(login.at, "ago")) } @else { "None" } }, just == h.id || open == h.id || gone, html! {
				(saved(just, h.id)) @if gone { (did("x", "x", "Removed")) }
				@if now.is_some() { p { "A new one counts from each agent's next message." } }
				@if h.id == "codex" { p { "Or log in with a button, for one agent: in its settings, under Harness and model." } }
				(form(h, now.as_ref()))
				@if now.is_some() {
					form method="post" action={ (at) "/" (h.id) "/remove" } data-confirm={ "Remove " (if shared { "the shared" } else { "your" }) " login for " (h.name) "?" } {
						p { "Agents on " (h.name) " that use it then stop working. The key itself stays valid where it was made." }
						button.danger.edged { "Remove" }
					}
				}
			}))
		}
	}
}
/// The logins that agents share.
pub fn logins(all: &[(&Harness, Option<Login>)], just: &str, open: &str) -> Html {
	server_settings("/logins", html! {
		div.page {
			p { "Agents share these accounts and their limits, and each can read the one it uses. To run an agent on your own account, save that under " a href="/account" { "Your account" } " and choose it in the agent's settings." }
			(login_forms("/logins", all, just, open))
		}
	})
}
/// Somebody's own, on the page of their account.
pub fn own_logins(all: &[(&Harness, Option<Login>)], just: &str) -> Html {
	html! {
		h2 { "Your logins" }
		p { "For agents that run on your account: choose that in an agent's settings, under Harness and model. Such an agent can read the login it uses, and whoever may message it uses your limits." }
		(login_forms("/account/logins", all, just, ""))
	}
}

/// The two roles to choose from.
fn roles(admin: bool) -> Html {
	html! {
		fieldset.kinds {
			legend { "Role" }
			@for (value, is, about) in [("user", false, "Only the agents shared with them."), ("admin", true, "Everything, also adding people.")] {
				label { input type="radio" name="role" value=(value) checked[is == admin]; span { b { (role(is)) } (about) } }
			}
		}
	}
}

fn people(view: &View, just: &str) -> Html {
	server_settings("/people", html! {
		div.page {
			p { "A user sees only the agents you share with them. Administrators from UI_USERS are not listed." }
			@for (name, admin) in &view.people {
				@let theirs: Vec<String> = view.agents.iter().filter(|a| a.users.contains(name)).map(|a| a.name.clone()).collect();
				@let count = match theirs.len() { 0 => "no agents".into(), 1 => "1 agent".into(), n => format!("{n} agents") };
				@let value = html! { @if name == just { (saved(just, name)) } @else if *admin { (role(true)) } @else { (role(false)) ", " (count) } };
				(fold(&view.nicks.get(name).map_or_else(|| name.clone(), |nick| format!("{nick} ({name})")), value, name == just, html! {
					@if !admin {
						form method="post" action={ "/people/" (name) "/agents" } {
							fieldset { legend { "Agents they can use" } (chips("agents", view.agents.iter().map(|a| &a.name), &theirs, "")) }
							p { "They can read all messages of these, write to them and stop their work." }
							button { "Save agents" }
							@if !theirs.is_empty() { p { "Open " @for (i, a) in theirs.iter().enumerate() { @if i > 0 { ", " } a href={ "/agents/" (a) "#settings" } { (a) } } } }
						}
					}
					(fold("Role", html! { (role(*admin)) }, false, html! {
						form method="post" action={ "/people/" (name) "/role" } {
							(roles(*admin))
							@if !admin { p { "An administrator has every agent. The ones shared now are not remembered." } }
							button { "Change role" }
						}
					}))
					(fold("Password", html! {}, false, html! {
						form method="post" action={ "/people/" (name) "/password" } { (new_password("New password")) button { "Change password" } }
					}))
					(fold("Delete", html! {}, false, html! {
						form method="post" action={ "/people/" (name) "/remove" } data-confirm={ "Delete " (name) "? They can no longer sign in, and lose their agents." } {
							p { "They can no longer sign in, and lose their agents." }
							button.danger.edged { "Delete " (name) }
						}
					}))
				}))
			}
			(fold("Add a user", html! {}, view.people.is_empty(), html! {
				form method="post" action="/people" {
					label { "Email" input name="name" type="email" required autocomplete="off"; }
					(new_password("Password"))
					(roles(false))
					button.solid { "Add user" }
				}
			}))
		}
	})
}

pub fn chat(view: &View, a: &Agent) -> Html {
	let hint = format!("Message {}", a.name); // a description can fill the whole box on a phone
	html! {
		main {
			header {
				(back()) (status(a)) (search(view))
				@if a.session && view.user.admin { a.button href="https://claude.ai/code" target="_blank" rel="noreferrer" { (icon(PHONE)) span { "Open Claude" } } }
				@if view.user.admin { a.icon.gear href="#settings" aria-label="Settings" { (icon(SETTINGS)) } }
			}
			(conversation(view))
			@if view.is_history() { (newest(view)) } @else {
				div.compose {
					@if view.user.admin { (clear_button(a)) }
					a.icon href="?archive=1" aria-label="Archive" title="Archive" { (icon(ARCHIVE)) }
					form.write method="post" action={ "/agents/" (a.name) "/send" } {
						textarea name="text" required rows="1" aria-label=(hint) placeholder=(hint) {}
						button.solid aria-label="Send" { (icon(SEND)) }
					}
				}
				@if !view.user.admin { p.hint { "Administrators and everybody this agent is shared with can read this." } }
			}
		}
	}
}

fn document(title: &str, class: &str, path: &str, inner: Html) -> Html {
	html! {
		(DOCTYPE)
		html lang="en" {
			head {
				meta charset="utf-8";
				meta name="viewport" content="width=device-width, interactive-widget=resizes-content";
				meta name="theme-color" content="#191815";
				title { (title) }
				link rel="icon" href=(favicon());
				style { (Html::from_already_escaped(include_str!("../assets/style.css").into())) }
				// Before somebody is logged in, the script is refused.
				@if class != "login" { script src="/app.js" defer {} }
			}
			body class=(class) data-path=(path) { (inner) @if !path.is_empty() { p #lost role="status" hidden {} p #say.vh role="status" {} } }
		}
	}
}

/// `just` is the action that was just saved, or "".
/// `more` is what other files made: settings of an agent, or the page of what it reads.
pub fn page(view: &View, endpoints: &[String], aegis: &Aegis, more: &More, just: &str) -> Html {
	let here = match (&view.agent, view.path.as_str()) {
		(Some(a), _) => &a.name,
		(_, "/new") => "New agent",
		(_, "/account") => "Your account",
		(_, SITE | MACHINES) => "Construction Site",
		(_, "/category") => "Category",
		(_, "/template") => "Template",
		(_, "/install") => "Install together",
		(_, path) if beyond(path) == Some(READS) => "What it reads",
		(_, path) if beyond(path) == Some(STEPS) => "What it did",
		(_, path) => SERVER.iter().find(|(to, _)| *to == path).map_or("All messages", |(_, label)| label),
	};
	let title = format!("{here}, ClankYard");
	let admin = view.user.admin;
	// `agent` has a column for the settings.
	let class = if view.agent.is_some() && admin { "agent" } else if view.path == "/" { "home" } else { "" };
	// Without a path the page does not refresh itself.
	document(&title, class, if view.is_history() { "" } else { &view.path }, html! {
		nav aria-label="Agents" {
			div.brand { (glyph(BRAND)) span { "ClankYard" } @if admin { a.icon.new href="/new" aria-label="New agent" { (icon(PLUS)) } } }
			(list(view))
			footer {
				a.self href="/account" aria-label={ "Your account, signed in as " (my_name(view)) } aria-current=[(view.path == "/account").then_some("page")] {
					(glyph(&view.user.sender())) span { b { (my_name(view)) } span.doing { (role(admin)) } }
				}
				@if admin {
					a.icon href=(SERVER[0].0) aria-label="Server settings" title="Server settings" aria-current=[SERVER.iter().any(|(path, _)| *path == view.path).then_some("page")] { (icon(SERVERS)) }
				}
				// The script shows it: without that there are none.
				button.icon #keys type="button" hidden aria-label="Hotkeys" title="Hotkeys" { (icon(KEYS)) }
				(logout(html! { (icon(LOGOUT)) span.vh { "Log out" } }))
			}
		}
		@if let Some(a) = &view.agent {
			(chat(view, a)) @if admin { (settings(a, view, endpoints, aegis, more, just)) }
		} @else {
			@match view.path.as_str() {
				"/new" => (new_agent(view, &more.page)),
				"/people" => (people(view, just)),
				"/aegis" => (connection(aegis, just)),
				"/account" => (account_page(view, &more.page, just)),
				path if ["/category", "/template", "/install", OVERVIEW, "/logins", "/git", "/backup"].contains(&path) || beyond(path).is_some() => (more.page),
				_ if is_site(view) => (site_page(view, aegis)),
				_ => { main { header { (back()) h1 { "All messages" } (search(view)) } (conversation(view)) @if view.is_history() { (newest(view)) } } },
			}
		}
		(guide(view))
	})
}

/// What comes after the name in an agent's address.
pub fn beyond(path: &str) -> Option<&str> {
	let rest = path.strip_prefix("/agents/")?;
	rest.find('/').map(|at| &rest[at..])
}
/// After an agent's address: what it did in one turn. Only for administrators.
pub const STEPS: &str = "/steps";
/// How many show while it works, and on that page.
pub const LIVE_STEPS: usize = 30;
pub const PAGE_STEPS: usize = 1000;
pub fn did_steps(a: &Agent, steps: &[Step]) -> Html {
	html! {
		main {
			header { a.icon.back href={ "/agents/" (a.name) } aria-label={ "Back to " (a.name) } { (icon(BACK)) } h1 { "What " (a.name) " did" } }
			div.page.reads {
				@if steps.is_empty() { p { "These steps are no longer kept." } }
				@if steps.len() == PAGE_STEPS { p { "The last " (PAGE_STEPS) " steps." } }
				div.steps { @for s in steps { (step(s)) } }
			}
		}
	}
}

/// After an agent's address: the page with everything it reads. Only for administrators.
pub const READS: &str = "/context";
pub fn reads(a: &Agent, tools: &[serde_json::Value], reported: Option<&Reported>) -> Html {
	let text = |title: &str, text: &str| fold(title, html! { (text.chars().count()) " characters" }, false, html! { pre { "\n" (text) } });
	html! {
		main {
			header { a.icon.back href={ "/agents/" (a.name) "#settings" } aria-label={ "Back to " (a.name) } { (icon(BACK)) } h1 { "What " (a.name) " reads" } }
			div.page.reads {
				p { "Not here: the harness's own instructions and tools, the tools of its MCP servers, instructions deeper in a repository, and files that one of these brings in with @." }
				h2 { "From ClankYard" }
				(text("Rules", &system(a)))
				@if !a.session { (text("With every message", &may_send(a))) }
				@for t in tools { (text(&format!("Tool {}", t["name"].as_str().unwrap_or_default()), t["description"].as_str().unwrap_or_default())) }
				h2 { "In its container" }
				@match reported {
					None => p { "Not reported yet. The container does so within a minute when it is online. One from before this page needs its install command again." }
					Some(r) => {
						p { "This is what the container says, last changed " (when(r.at, "ago")) ". Of a skill, it reads the description first, and the rest when it uses it." }
						@if !r.left_out.is_empty() { p.error { "Too long, so cut or left out here: " (r.left_out.join(", ")) } }
						@for f in &r.files {
							(fold(&f.path, html! { (f.text.chars().count()) " characters" }, false, html! {
								// The script lets somebody choose between the two.
								div.file data-file=(f.path) {
									@if f.path.ends_with(".md") { div.text { (rich(front(&f.text).2)) } }
									pre tabindex="0" { "\n" (f.text) }
								}
							}))
						}
						@if r.files.is_empty() { p { "It has no instructions there." } }
					}
				}
			}
		}
	}
}

/// `to` is where they were going.
pub fn login(to: &str, name: &str, wrong: bool) -> Html {
	document("Log in, ClankYard", "login", "", html! {
		main {
			form.page method="post" action="/login" {
				div.brand { (glyph(BRAND)) h1 { "ClankYard" } }
				input type="hidden" name="to" value=(to);
				label { "Email or name" input name="name" required value=(name) autofocus[!wrong] autocapitalize="none" autocomplete="username" spellcheck="false"; }
				label { "Password" input type="password" name="password" required autofocus[wrong] autocomplete="current-password"; }
				@if wrong { p.error role="alert" { "That login and password do not match." } }
				button.solid.wide { "Log in" }
				p { "Forgot your password? An administrator can give you a new one." }
			}
		}
	})
}

pub fn problem(text: &str) -> Html {
	document("ClankYard", "", "", html! {
		main { header { h1 { "That did not work" } } div.page { p.error { (text) } a.button href="/" data-back { "Go back" } } }
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn agents_cannot_put_html_in_the_page() {
		let evil = || r#"<img src=x onerror="a('b')">"#.to_string();
		let agent = Agent { name: "a".into(), online: true, busy: true, queued: 1, turn: "1".into(), task: evil(), error: evil(), aegis: evil(), account: evil(), host: evil(), folder: evil(), users: vec![evil()], ..Agent::default() };
		let log = vec![Logged { at: 1, id: evil(), from: "a".into(), text: evil(), ..Logged::default() }];
		let user = User { name: evil(), admin: true };
		let view = View { path: "/agents/a".into(), user, people: vec![(evil(), false)], agents: vec![agent.clone()], agent: Some(agent), log, ..View::default() };
		let page = page(&view, &[evil()], &Aegis { server: evil(), catalog: Err(evil()), at: 0 }, &More::default(), "").into_string();
		assert!(page.contains("&lt;img src=x onerror=&quot;a"));
		assert!(!page.contains("<img"));
	}

	#[test]
	fn a_user_gets_the_messages_and_nothing_to_manage() {
		let agent = Agent { name: "a".into(), session: true, last_seen: 1, account: "ana@example.com".into(), host: "attic".into(), folder: "/srv/app".into(), ..Agent::default() };
		let shown = |admin| {
			let log = vec![Logged { at: 1, from: "user:bo".into(), to: "a".into(), text: "hello".into(), ..Logged::default() }];
			let user = User { name: "bo".into(), admin };
			let view = View { path: "/agents/a".into(), user, people: vec![], agents: vec![agent.clone()], agent: Some(agent.clone()), log, ..View::default() };
			page(&view, &[], &Aegis { server: String::new(), catalog: Err(String::new()), at: 0 }, &More::default(), "").into_string()
		};
		let secret = ["ana@example.com", "attic", "/srv/app", "id=\"settings\"", "href=\"/new\"", "href=\"/settings\""];
		let (admin, user) = (shown(true), shown(false));
		for part in secret {
			assert!(admin.contains(part) && !user.contains(part), "{part}");
		}
		assert!(user.contains("hello") && user.contains("action=\"/agents/a/send\""));
		assert!(user.contains("class=\"mine\"") && !admin.contains("class=\"mine\""));
	}

	#[test]
	fn what_an_agent_reads_is_shown_as_text_and_what_is_cut_is_named() {
		let file = |path: &str, text: &str| crate::yard::File { path: path.into(), text: text.into() };
		let reported = Reported { at: 1, files: vec![file("/work/<b>/CLAUDE.md", "<script>x</script>")], left_out: vec!["big.md".into()], ..Reported::default() };
		let agent = Agent { name: "a".into(), ..Agent::default() };
		let page = reads(&agent, &[serde_json::json!({ "name": "send", "description": "Sends <i>" })], Some(&reported)).into_string();
		for part in ["listen only", "Tool send", "Sends &lt;i&gt;", "/work/&lt;b&gt;/CLAUDE.md", "&lt;script&gt;", "left out here: big.md"] {
			assert!(page.contains(part), "{part}");
		}
		assert!(reads(&agent, &[], None).into_string().contains("Not reported yet"));
	}

	fn shown(agent: Agent, admin: bool) -> String {
		let view = View { path: format!("/agents/{}", agent.name), user: User { name: "bo".into(), admin }, people: vec![], agents: vec![agent.clone()], agent: Some(agent), ..View::default() };
		live(&view, &Aegis::default()).into_string()
	}

	#[test]
	fn messages_name_the_administrator_to_administrators_and_an_agent_by_its_description() {
		let page = |admin: bool, operator: &str, name: &str| {
			let agent = Agent { name: "a".into(), about: "Fixes <b>".into(), ..Agent::default() };
			let asked = Logged { from: "operator".into(), name: name.into(), to: "a".into(), text: "do it".into(), ..Logged::default() };
			let reply = Logged { from: "a".into(), answers: "operator,user:ana".into(), text: "done".into(), ..Logged::default() };
			thread(&View { user: User { name: "bo".into(), admin }, operator: operator.into(), agents: vec![agent.clone()], agent: Some(agent), log: vec![reply, asked], ..View::default() }).into_string()
		};
		for known in [page(true, "adam", ""), page(true, "", "adam")] {
			assert_eq!((known.matches("Adam").count(), known.contains("Administrator")), (3, false), "{known}");
			assert!(known.contains("Fixes &lt;b&gt;</a>") && known.contains("<b>Ana</b>"), "{known}");
		}
		assert!(page(true, "", "").contains("Administrator"));
		let user = page(false, "", "adam");
		assert!(user.contains("Administrator") && !user.contains("dam<") && !user.contains("Adam"), "{user}");
	}

	#[test]
	fn the_time_a_turn_took_is_short() {
		assert_eq!([0, 59_999, 60_000, 3_599_000, 3_720_000].map(took), ["1 s", "59 s", "1 min", "59 min", "1 h 2 min"]);
	}

	#[test]
	fn a_todo_is_shown_as_text_and_only_an_administrator_can_delete_it() {
		let page = |admin| {
			let agent = Agent { name: "a".into(), ..Agent::default() };
			let todos = vec![Todo { id: "t1".into(), at: 1, from: "b".into(), to: "a".into(), text: "Look at <b>it</b>".into(), hops: 1 }];
			thread(&View { user: User { name: "bo".into(), admin }, agent: Some(agent), todos, ..View::default() }).into_string()
		};
		assert!(page(true).contains("Look at &lt;b&gt;it") && page(true).contains("delete-todo"));
		assert!(page(false).contains("Look at &lt;b&gt;it") && !page(false).contains("delete-todo"));
	}

	#[test]
	fn the_model_is_a_choice_but_not_for_a_session_and_an_old_container_is_told_apart() {
		let page = |session, harnesses: &[&str]| {
			let agent = Agent { name: "a".into(), session, last_seen: 1, harness: "claude-code".into(), model: "haiku".into(), harnesses: harnesses.iter().map(|h| h.to_string()).collect(), ..Agent::default() };
			let view = View { path: "/agents/a".into(), user: User { name: "bo".into(), admin: true }, agents: vec![agent.clone()], agent: Some(agent), ..View::default() };
			super::page(&view, &[], &Aegis::default(), &More::default(), "").into_string()
		};
		let new = page(false, &["claude-code"]);
		assert!(new.contains(r#"value="haiku" required checked"#) && new.contains("Claude Code") && !new.contains("before this choice"), "{new}");
		assert!(page(false, &[]).contains("before this choice"));
		assert!(!page(true, &["claude-code"]).contains("set-harness"));
		assert!(new.contains("Claude Code · <b>Haiku</b>") && page(false, &[]).contains("Claude Code · <b>Default model</b>"));
		assert!(page(true, &["claude-code"]).contains("Claude Code</span>"));
	}

	#[test]
	fn each_harness_has_its_own_models_and_a_new_agent_can_choose_any() {
		let agent = |last_seen, harnesses: &[&str]| Agent { name: "a".into(), last_seen, harness: "codex".into(), model: "gpt-6.2-sol".into(), harnesses: harnesses.iter().map(|h| h.to_string()).collect(), ..Agent::default() };
		let new = runs_on(&agent(0, &[]), &View::default(), "").into_string();
		for h in &HARNESSES {
			assert!(new.contains(&format!("name=\"harness\" value=\"{}\"", h.id)) && new.contains(&format!("name=\"model-{}\" value=\"\"", h.id)), "{}", h.id);
		}
		assert!(new.contains("value=\"gpt-6.2-sol\" required checked") && new.contains("name=\"model-copilot\" value=\"\" required checked"));
		let installed = runs_on(&agent(1, &["claude-code"]), &View::default(), "").into_string();
		assert!(installed.contains("value=\"codex\"") && !installed.contains("value=\"copilot\"") && installed.contains("new install command under Machine"));
	}

	#[test]
	fn a_key_never_comes_back_to_the_page() {
		let login = Login { token: "SECRET".into(), at: 5, provider: "<b>".into(), model: "m".into(), ..Login::default() };
		let page = logins(&[(&HARNESSES[5], Some(login)), (&HARNESSES[1], None)], "", "codex").into_string();
		assert!(!page.contains("SECRET") && page.contains("value=\"&lt;b&gt;\"") && page.contains("/logins/pi/remove") && !page.contains("/logins/codex/remove"));
		assert_eq!(page.matches(" open>").count(), 1, "the one that was asked for");
		let login = Login { token: "SECRET".into(), at: 5, ..Login::default() };
		let git = SharedGit { name: "<b>".into(), ..SharedGit::default() };
		let page = overview(&View::default(), &[(&HARNESSES[2], Some(login)), (&HARNESSES[1], None)], &git, &Aegis::default()).into_string();
		assert!(!page.contains("SECRET") && page.contains("&lt;b&gt;") && page.contains("/logins?open=codex") && page.matches("Log in").count() == 1);
	}

	#[test]
	fn instructions_start_with_what_is_there_and_are_not_for_editing_when_aegis_writes_them() {
		let there = Reported { files: vec![crate::yard::File { path: "/home/node/.claude/CLAUDE.md".into(), text: "<i>there".into() }], ..Reported::default() };
		let shown = |aegis_user: &str, kept: Option<&str>| own_instructions(&Agent { name: "a".into(), harness: "claude-code".into(), aegis_user: aegis_user.into(), ..Agent::default() }, kept.map(Into::into), Some(&there), "").into_string();
		assert!(shown("", None).contains("&lt;i&gt;there") && shown("", None).contains("/agents/a/instructions"));
		assert!(shown("", Some("mine")).contains("mine") && !shown("", Some("mine")).contains("there"));
		assert!(!shown("", Some("")).contains("there"), "emptied on purpose");
		let linked = shown("7", Some("mine"));
		assert!(linked.contains("data-file=\"/home/node/.claude/CLAUDE.md\"") && !linked.contains("<form") && !linked.contains("&lt;i&gt;there"), "only names: {linked}");
	}

	#[test]
	fn a_skill_says_its_name_and_what_it_is_for() {
		let (name, about, body) = front("---\nname: ship\ndescription: >-\n  Sends it\n  out: now\nmodel: x\n---\n# Ship\n");
		assert_eq!((name.as_str(), about.as_str(), body), ("ship", "Sends it out: now", "# Ship\n"));
		assert_eq!(front("---\ndescription: \"One line\"\n---").1, "One line");
		for plain in ["# No start", "---\nname: never ends", ""] {
			assert_eq!(front(plain), (String::new(), String::new(), plain));
		}
		for (path, kind) in [("/work/agents/CLAUDE.md", 0), ("/home/node/.claude/skills/ship/SKILL.md", 1), ("/home/node/.claude/skills/ship/more.md", 4), ("/work/memory/.claude/agents/x.md", 2), ("/home/node/.claude/projects/p/memory/MEMORY.md", 3), ("/work/x/.claude/rules/a.md", 0)] {
			assert_eq!(kind_of(path), kind, "{path}");
		}
	}

	#[test]
	fn files_are_in_a_tree_of_what_counts_everywhere_and_in_one_repository() {
		for (path, root, rest) in [
			("/home/node/.claude/CLAUDE.md", "", ".claude/CLAUDE.md"), ("/work/acme/app/.claude/skills/x/SKILL.md", "acme/app", ".claude/skills/x/SKILL.md"), ("/work/acme/app/CLAUDE.md", "acme/app", "CLAUDE.md"),
			("/work/project/AGENTS.md", "project", "AGENTS.md"), ("/work/CLAUDE.md", "/work", "CLAUDE.md"), ("/work/.claude/CLAUDE.md", "/work", ".claude/CLAUDE.md"), ("Added by the container", "", "Added by the container"),
		] {
			assert_eq!(place(path), (root, rest), "{path}");
		}
		let file = |path: &str, text: &str| crate::yard::File { path: path.into(), text: text.into() };
		let there = Reported { files: vec![file("/home/node/.claude/skills/ship/SKILL.md", "---\nname: send\ndescription: a <b>\n---\n"), file("/work/app/.claude/skills/<i>/SKILL.md", "")], ..Reported::default() };
		let page = files(&Agent { name: "a".into(), ..Agent::default() }, Some(&there)).into_string();
		for part in ["Global", ">app<", ".claude/skills/<", ">send<", "title=\"a &lt;b&gt;\"", "&lt;i&gt;<", "class=\"k1\""] {
			assert!(page.contains(part), "{part}: {page}");
		}
		assert!(!page.contains("SKILL.md<") && !page.contains("<i>") && !page.contains("Subagents"));
	}

	#[test]
	fn what_agents_say_to_each_other_is_folded_and_what_a_person_gets_is_not() {
		let said = |id: &str, from: &str, to: &str, answers: &str| Logged { id: id.into(), from: from.into(), to: to.into(), answers: answers.into(), text: format!("text-{id}"), ..Logged::default() };
		let agent = Agent { name: "a".into(), ..Agent::default() };
		let log = vec![said("5", "a", "", "b,user:ana"), said("4", "b", "a", ""), said("3", "a", "", "b"), said("2", "b", "a", ""), said("1", "operator", "a", "")];
		let page = |agent: Option<Agent>, find: &str| thread(&View { agents: vec![Agent { name: "a".into(), ..Agent::default() }], agent, log: log.clone(), find: find.into(), ..View::default() }).into_string();
		let folded = page(Some(agent.clone()), "");
		let (before, rest) = folded.split_once("<details class=\"talk\"").unwrap();
		let (inside, after) = rest.split_once("</details>").unwrap();
		assert!(before.contains("text-1") && ["text-2", "text-3", "text-4", "3 messages with b"].iter().all(|t| inside.contains(t)) && after.contains("text-5"), "{folded}");
		assert!(!inside.contains(" open>") && page(Some(agent), "text").contains("data-step=\"talk-2\" open"));
		assert!(!page(None, "").contains("class=\"talk\""), "all messages are for seeing everything");
	}

	#[test]
	fn only_an_administrator_reads_the_raw_error() {
		let broken = || Agent { name: "a".into(), online: true, queued: 1, waiting: 1, error: "failed in /srv/private".into(), aegis: "sync failed in /srv/home".into(), ..Agent::default() };
		let (admin, user) = (shown(broken(), true), shown(broken(), false));
		assert!(admin.contains("/srv/private") && admin.contains("/srv/home") && admin.contains("tries again"));
		assert!(!user.contains("/srv/") && !user.contains("Aegis") && user.contains("Tell an administrator") && user.contains("Messages are kept"));
	}

	#[test]
	fn new_instructions_are_told_as_they_are_and_only_to_an_administrator() {
		let agent = |online, reloading, aegis: &str| Agent { name: "a".into(), online, reloading, aegis: aegis.into(), aegis_user: "ana".into(), reloaded_at: 5, ..Agent::default() };
		let updated = "Synced ";
		assert!(shown(agent(true, false, ""), true).contains(updated));
		assert!(!shown(agent(true, false, ""), false).contains("sync/a"));
		let going = shown(agent(true, true, ""), true);
		assert!(going.contains("Syncing…") && !going.contains(updated));
		assert!(shown(agent(false, true, ""), true).contains("back online"));
		let waits = Agent { reload_at: i64::MAX, ..agent(true, true, "") };
		assert!(shown(waits.clone(), true).contains("Waits for others") && !shown(waits, true).contains("Syncing instructions"));
		assert!(!shown(agent(true, false, "sync failed"), true).contains(updated));
	}

	#[test]
	fn categories_are_for_administrators_and_descriptions_for_everybody() {
		let agent = Agent { name: "a".into(), online: true, error: "broken".into(), group: "Client <x>".into(), about: "Fixes <b>".into(), ..Agent::default() };
		let (admin, user) = (shown(agent.clone(), true), shown(agent, false));
		assert!(admin.contains("data-group=\"Client &lt;x&gt;\"") && !admin.contains("Needs attention") && admin.contains("class=\"drops\""));
		assert!(!user.contains("Client") && user.contains("Needs attention") && !user.contains("drops"));
		for page in [admin, user] {
			assert!(page.contains("title=\"Fixes &lt;b&gt;\">Fixes &lt;b&gt;</b>") && page.contains("<span class=\"doing about\">a</span>"), "{page}");
		}
	}

	#[test]
	fn a_running_turn_shows_over_an_old_error_and_only_while_the_agent_is_there() {
		let working = |online| Agent { name: "a".into(), online, busy: true, turn: "1".into(), task: "Building".into(), error: "old".into(), ..Agent::default() };
		let (there, gone) = (shown(working(true), true), shown(working(false), true));
		assert!(there.contains("doing busy\">Building") && there.contains("/agents/a/stop"));
		assert!(gone.contains("Lost contact") && !gone.contains("/agents/a/stop"));
	}

	#[test]
	fn steps_are_text_and_only_an_administrator_can_clear() {
		let agent = Agent { name: "a".into(), online: true, turn: "1".into(), ..Agent::default() };
		let shown = |admin, path: &str, agent: &Agent| {
			let steps = vec![Step { id: "1-0".into(), kind: "tool".into(), name: "<b>".into(), text: "\n<i>ls".into() }];
			let log = vec![Logged { from: "a".into(), text: "done".into(), began: 5, at: 9, ..Logged::default() }];
			let view = View { path: path.into(), user: User { name: "bo".into(), admin }, people: vec![], agents: vec![agent.clone()], agent: (path != "/site").then(|| agent.clone()), log, steps, ..View::default() };
			page(&view, &[], &Aegis::default(), &More::default(), "").into_string()
		};
		let (admin, user) = (shown(true, "/agents/a", &agent), shown(false, "/agents/a", &agent));
		assert!(admin.contains("Worked for 1 s") && !user.contains("Worked for"));
		assert!(admin.contains("<b>&lt;b&gt;</b><span>&lt;i&gt;ls</span>") && admin.contains("/agents/a/steps?from=5&amp;to=9"));
		assert!(admin.contains("/agents/a/archive") && admin.contains("?archive=1"));
		assert!(!user.contains("/agents/a/archive") && !user.contains("/steps") && user.contains("?archive=1"));
		let idle = Agent { turn: String::new(), ..agent.clone() };
		assert!(!shown(true, "/site", &agent).contains("/agents/a/archive") && shown(true, "/site", &idle).contains("/agents/a/archive"));
		assert_eq!([beyond("/agents/steps"), beyond("/agents/a/steps")], [None, Some(STEPS)]);
	}

	#[test]
	fn the_site_shows_machines_and_links_and_only_to_an_administrator() {
		let agent = |name: &str, host: &str| Agent { name: name.into(), host: host.into(), harness: "codex".into(), last_seen: 1, ..Agent::default() };
		let peers = |all: &[&str]| all.iter().map(|p| p.to_string()).collect::<Vec<_>>();
		let agents = vec![
			Agent { talks: true, peers: peers(&["b", "gone"]), sent: [("b".into(), 5), ("c".into(), 6)].into(), folder: "/srv/<app>".into(), ..agent("a", "attic") },
			Agent { peers: peers(&["a"]), ..agent("b", "<cellar>") },
			agent("c", ""),
			Agent { last_seen: 0, ..agent("d", "") },
		];
		let shown = |admin, path: &str| live(&View { path: path.into(), user: User { name: "bo".into(), admin }, people: vec![], agents: agents.clone(), agent: None, ..View::default() }, &Aegis::default()).into_string();
		let (admin, user) = (shown(true, MACHINES), shown(false, MACHINES));
		assert!(admin.matches("class=\"frame\"").count() == 4 && admin.contains("&lt;cellar&gt;") && admin.contains("/srv/&lt;app&gt;"));
		assert!(admin.contains("Machine not known") && admin.contains("Not installed yet"));
		assert!(["set-harness", "set-instructions", "set-git"].iter().all(|part| admin.contains(&format!("data-open=\"{part}\""))) && !user.contains("data-open"));
		// Only who exists, only while it may send, and not whom it may no longer message.
		assert!(admin.matches("data-to=").count() == 1 && admin.contains("data-to=\"b\" data-at=\"5\""));
		assert!(!user.contains("attic") && !user.contains("/srv/") && !user.contains("id=\"site\"") && !user.contains("/site"));
	}

	#[test]
	fn a_category_is_a_frame_and_has_a_page_with_what_all_of_them_share() {
		let agent = |name: &str, git: &str, off| Agent { name: name.into(), group: "Apps <x>".into(), git_key: git.into(), git_name: git.into(), off, ..Agent::default() };
		let mut agents = vec![agent("a", "k", false), agent("b", "k", true), agent("c", "", false), Agent { name: "d".into(), ..Agent::default() }];
		let repo = |n: &str| crate::yard::Repo { name: format!("h/{n}"), url: String::new(), path: n.into() };
		agents[0].repos = vec![repo("one"), repo("two")];
		agents[1].repos = vec![repo("one")];
		let view = |category: &str| View { path: SITE.into(), user: User { name: "bo".into(), admin: true }, agents: agents.clone(), category: category.into(), categories: ["Empty".to_string()].into(), talking: ["Apps <x>".to_string()].into(), ..View::default() };
		let site = live(&view(""), &Aegis::default()).into_string();
		assert!(site.contains("/category?name=Apps+%3Cx%3E") && site.contains("All can talk") && site.contains("frame loose\" data-group=\"\"><ul>"));
		assert!(site.contains("name=Empty") && site.contains("Drag agents here") && category(&view("Empty"), &Aegis::default(), &[], "").is_ok());
		let page = category(&view("Apps <x>"), &Aegis::default(), &[], "").unwrap().into_string();
		assert!(page.contains("value=\"a\" checked") && page.contains("value=\"d\">") && page.contains("2 of 3") && page.contains("c (no key)"));
		// Everybody who can have it has the first, so it can only be taken away. The other is still to be given.
		assert!(page.contains("value=\"h/one\"><input type=\"hidden\" name=\"give\" value=\"0\"") && page.contains("value=\"h/two\"><input type=\"hidden\" name=\"give\" value=\"1\"") && page.contains("1 of 3"));
		assert!(category(&view("Gone"), &Aegis::default(), &[], "").is_err() && category(&view(""), &Aegis::default(), &[], "").is_ok());
	}

	#[test]
	fn an_agent_that_is_reached_through_the_category_cannot_be_taken_away_and_is_not_forgotten() {
		let agent = |name: &str| Agent { name: name.into(), group: "Apps".into(), ..Agent::default() };
		let a = Agent { talks: true, peers: vec!["b".into()], mates: vec!["b".into(), "c".into()], ..agent("a") };
		let view = View { agents: vec![a.clone(), agent("b"), agent("c"), Agent { group: String::new(), ..agent("d") }], ..View::default() };
		let form = reach(&a, &view, "").into_string();
		assert!(form.contains("type=\"hidden\" name=\"peers\" value=\"b\"") && !form.contains("name=\"peers\" value=\"c\""));
		assert!(form.matches("Through Apps").count() == 2 && form.contains("type=\"checkbox\" name=\"peers\" value=\"d\"") && form.matches("data-all").count() == 2);
	}

	#[test]
	fn the_guide_points_at_what_to_press_here_and_only_for_an_administrator() {
		let shown = |admin, step, path: &str, agents: &[Agent]| page(&View { path: path.into(), user: User { name: "bo".into(), admin }, agents: agents.to_vec(), guide: step, ..View::default() }, &[], &Aegis::default(), &More::default(), "").into_string();
		let new = [Agent { name: "a".into(), ..Agent::default() }];
		for (step, path, at) in [(0, "/", "footer [href=&quot;/settings&quot;]"), (0, "/settings", "#all-logins"), (0, "/logins", ""), (1, "/logins", ".tabs [href=&quot;/git&quot;]"), (2, "/", ".brand .new"), (2, "/new", ""), (3, "/", "#list [href=&quot;/agents/a&quot;]"), (5, "/site", ".card .does .button"), (6, "/settings", "#all-aegis")] {
			assert!(shown(true, Some(step), path, &new).contains(&format!("data-at=\"{at}\"")), "{step} {path}");
		}
		assert!(shown(true, None, "/", &new).contains("<div id=\"guide\"></div>") && !shown(false, None, "/", &new).contains("id=\"guide\""));
		assert!(shown(true, Some(6), "/", &[]).contains("Finish") && shown(true, Some(3), "/", &[]).contains("Install it"));
	}

	#[test]
	fn the_archive_lists_conversations() {
		let chat = |title: &str| Chat { from: "1-0".into(), to: "2-0".into(), count: 1, title: title.into() };
		let view = View { archive: true, agent: Some(Agent::default()), chats: vec![chat("Fix <it>"), chat("")], ..View::default() };
		let page = thread(&view).into_string();
		assert!(page.contains("Fix &lt;it&gt;") && page.contains("Earlier messages") && page.contains("?archive=2-0") && page.contains("1 message<"));
	}

	#[test]
	fn who_is_stuck_comes_first() {
		let agent = |name: &str| Agent { name: name.into(), online: true, ..Agent::default() };
		let agents = vec![agent("fine"), Agent { queued: 1, online: false, ..agent("gone") }, Agent { off: true, queued: 1, online: false, ..agent("paused") }, Agent { error: "x".into(), ..agent("zeta") }];
		let view = View { path: "/".into(), user: User { name: "bo".into(), admin: true }, people: vec![], agents, agent: None, ..View::default() };
		let list = list(&view).into_string();
		let at = |text: &str| list.find(text).unwrap();
		assert!(at("Needs attention") < at("/agents/gone") && at("/agents/zeta") < at(">Agents") && at(">Agents") < at("/agents/paused"));
	}

	#[test]
	fn an_empty_page_says_what_it_waits_for() {
		let new = Agent { name: "a".into(), ..Agent::default() };
		let shows = |agent: Agent, text: &str| assert!(shown(agent, true).contains(text), "{text}");
		shows(new.clone(), "/agents/a/invite");
		let install = |agent: Agent| {
			let view = View { path: "/agents/a".into(), user: User { name: "x".into(), admin: true }, agents: vec![agent.clone()], agent: Some(agent), install: Some("bash -c x".into()), ..View::default() };
			thread(&view).into_string()
		};
		let picks = install(Agent { harness: "codex".into(), harnesses: vec!["pi".into()], ..new.clone() });
		assert_eq!(picks.matches("name=\"pick\"").count(), HARNESSES.len());
		assert!(picks.contains("value=\"codex\" checked") && picks.contains("value=\"pi\" checked") && !picks.contains("value=\"copilot\" checked"));
		assert!(!install(Agent { session: true, ..new.clone() }).contains("name=\"pick\""), "a session has Claude Code only");
		let started = View { agents: vec![new.clone()], agent: Some(new.clone()), user: User { name: "x".into(), admin: true }, installing: true, ..View::default() };
		assert!(thread(&started).into_string().contains("is being installed"));
		shows(Agent { own_key: true, ..new.clone() }, "is starting");
		shows(Agent { last_seen: 1, online: true, ..new.clone() }, "is in the yard");
		let user = shown(new, false);
		assert!(user.contains("No messages yet") && !user.contains("invite") && !user.contains("install command"));
	}

	#[test]
	fn only_a_password_from_the_page_can_be_changed_there() {
		let shown = |admin, people: Vec<(String, bool)>| {
			let user = User { name: "bo".into(), admin };
			let view = View { path: "/account".into(), user, people, agents: vec![], agent: None, ..View::default() };
			page(&view, &[], &Aegis { server: String::new(), catalog: Err(String::new()), at: 0 }, &More::default(), "").into_string()
		};
		let form = "action=\"/account/password\"";
		assert!(shown(false, vec![]).contains(form) && shown(true, vec![("bo".into(), true)]).contains(form));
		assert!(!shown(true, vec![]).contains(form), "UI_USERS is in .env");
	}

	#[test]
	fn a_key_that_was_added_shows_and_says_when_it_stopped_working() {
		let pane = |user: &str, key_id: Option<&str>| {
			let user_in_aegis = crate::aegis::User { id: 7, name: "Ana".into(), api_key_id: key_id.map(Into::into), scopes: vec![], provisioning_mode: None };
			let catalog = Catalog { roles: BTreeSet::new(), teams: BTreeSet::new(), users: vec![user_in_aegis], repos: Ok(vec![]) };
			let agent = Agent { aegis_user: user.into(), aegis_key_id: "abcdefg2".into(), ..Agent::default() };
			context(&agent, &Aegis { server: String::new(), catalog: Ok(catalog), at: 0 }, "").into_string()
		};
		let (added, refused) = (">Ana</span>", "no longer accepts");
		assert!(!pane("", None).contains(added) && pane("", None).contains("Add key"));
		let good = pane("7", Some("abcdefg2"));
		assert!(good.contains(added) && good.contains("<span class=\"tag person\">Ana</span>") && !good.contains(refused));
		assert!(pane("7", Some("other234")).contains(refused) && pane("8", None).contains(refused));
	}

	#[test]
	fn an_agents_settings_say_whose_account_it_uses_and_offer_nobody_elses() {
		let shown = |agent: Agent| {
			let view = View { user: User { name: "bo".into(), admin: true }, ..View::default() };
			login_of(&Agent { name: "a".into(), last_seen: 1, ..agent }, &view, "").into_string()
		};
		let codex = |runs_on: &str, signed_in: Option<&[&str]>| Agent { harness: "codex".into(), runs_on: runs_on.into(), signed_in: signed_in.map(|s| s.iter().map(|h| h.to_string()).collect()), signs_in: signed_in.map_or(vec![], |_| vec!["codex".into(), "claude-code".into()]), ..Agent::default() };
		let shared = shown(codex("", Some(&[])));
		assert!(shared.contains("value=\"shared\" required checked") && shared.contains("/sign-in\"") && !shared.contains("value=\"other\""));
		assert!(shown(codex("bo", Some(&[]))).contains("value=\"mine\" required checked"));
		let other = shown(codex("<ana>", Some(&["codex"])));
		assert!(other.contains("value=\"other\" required checked") && other.contains("&lt;ana&gt;'s account") && other.contains("/sign-out\"") && other.contains("Log in again"));
		assert!(shown(codex("", None)).contains("too old to follow this"));
		let asked = shown(Agent { sign_in: "in".into(), sign_code: "AB12-CD34".into(), ..codex("", Some(&[])) });
		assert!(asked.contains("AB12-CD34") && asked.contains("https://auth.openai.com/codex/device"));
		let claude = |sign_in: &str, url: &str| shown(Agent { harness: "claude-code".into(), sign_in: sign_in.into(), sign_url: url.into(), ..codex("", Some(&[])) });
		assert!(claude("", "").contains("Log in with Claude") && !claude("", "").contains("ChatGPT") && !claude("", "").contains("name=\"code\""));
		assert!(!claude("", "").contains("name=\"account\"") && !claude("", "").contains("chosen above"));
		let given = |harness: &str, signed_in: &[&str]| shown(Agent { harness: harness.into(), given: true, ..codex("", Some(signed_in)) });
		let install = given("claude-code", &[]);
		assert!(install.contains("login from its install") && install.contains("Use another Claude login") && !install.contains("Not logged in") && !install.contains("/sign-out\""));
		assert!(given("claude-code", &["claude-code"]).contains("Logged in with Claude") && given("codex", &[]).contains("Not logged in with ChatGPT"));
		assert!(claude("in", "https://claude.ai/oauth/authorize?x").contains("href=\"https://claude.ai/oauth/authorize?x\"") && claude("in", "").contains("name=\"code\""));
		let login = Login { token: "SECRET".into(), at: 5, ..Login::default() };
		let page = own_logins(&[(&HARNESSES[1], Some(login))], "").into_string();
		assert!(!page.contains("SECRET") && page.contains("\"/account/logins/codex\"") && page.contains("/account/logins/codex/remove"));
	}

	#[test]
	fn an_agent_gets_its_own_account_and_then_no_pasted_key() {
		let pane = |user: &str, own: &str, key_id: &str| {
			let scope = |kind: &str, value: &str| crate::aegis::Scope { r#type: kind.into(), value: value.into() };
			let account = crate::aegis::User { id: 7, name: "a".into(), api_key_id: Some("abcdefg2".into()), scopes: vec![scope("role", "dev"), scope("team", "core")], provisioning_mode: None };
			let catalog = Catalog { roles: ["dev".into(), "ops".into()].into(), teams: ["core".into()].into(), users: vec![account], repos: Ok(vec![]) };
			let agent = Agent { name: "a".into(), aegis_user: user.into(), aegis_own: own.into(), aegis_key_id: key_id.into(), ..Agent::default() };
			context(&agent, &Aegis { server: "https://a".into(), catalog: Ok(catalog), at: 0 }, "").into_string()
		};
		let (create, paste, renew) = ("/aegis-account\"", "/aegis-key\"", "/aegis-renew\"");
		let none = pane("", "", "");
		assert!(none.contains(create) && none.contains(paste) && none.contains("name=\"role\" value=\"dev\" required>") && !none.contains(renew));
		let pasted = pane("7", "", "abcdefg2");
		assert!(pasted.contains(create) && pasted.contains(paste) && !pasted.contains(renew));
		assert_eq!(pasted.matches("value=\"dev\" required checked").count(), 2, "the new account starts with the same role");
		for key_id in ["abcdefg2", "replaced"] {
			let own = pane("7", "https://a", key_id);
			assert!(own.contains(renew) && !own.contains(create) && !own.contains(paste), "{key_id}");
		}
		let gone = pane("8", "https://a", "abcdefg2");
		assert!(gone.contains("Its account is gone") && gone.contains(create) && !gone.contains(renew));
		assert!(pane("7", "https://b", "abcdefg2").contains(create), "made in another Aegis");
	}
}
