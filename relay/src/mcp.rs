//! ClankYard's tools, over MCP's streamable HTTP. Every request stands alone, so there are no sessions and no streams.
use anyhow::Result;
use serde_json::{Value, json};

use crate::{
	git, servers,
	ui::Aegis,
	yard::{Agent, Delivered, Refused, Settings, Yard, harness, is_person, moment, news, refuse, system},
};

const VERSIONS: [&str; 5] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05", "2024-10-07"];

/// Only an orchestrator gets these. None of them reaches a key, a login, a user or an install command, makes or deletes an agent, or gives a repository that is new here.
const LEADS: [&str; 7] = ["read_agent", "edit_agent", "start_fresh", "stop_agent", TEAMS[0], TEAMS[1], TEAMS[2]];
/// These take more than the yard, so `templates.rs` does them.
const TEAMS: [&str; 3] = ["list_templates", "use_template", "release_team"];

/// The tool and what it is given, when it is one of those.
pub fn team_call(request: &Value) -> Option<(String, Value)> {
	let call = &request["params"];
	let tool = call["name"].as_str().filter(|t| request["method"] == "tools/call" && TEAMS.contains(t))?;
	Some((tool.into(), call["arguments"].clone()))
}
/// Refuses a tool that this agent may not use now.
pub fn check_may(me: &Agent, tool: &str) -> Result<()> {
	if me.off {
		refuse!("An administrator turned you off. Stop here.");
	}
	if LEADS.contains(&tool) && !me.orchestrator {
		refuse!("Only an orchestrator can do that. An administrator can make you one.");
	}
	Ok(())
}

/// Only these look at the repositories that Aegis has, so nothing else waits for it.
pub fn needs_aegis(request: &Value) -> bool {
	let call = &request["params"];
	call["name"] == "read_agent" || (call["name"] == "edit_agent" && !call["arguments"]["repositories"].is_null())
}

pub fn tools(me: &Agent) -> Value {
	let tool = |name, description, properties: Value, required: &[&str]| {
		json!({ "name": name, "description": description, "inputSchema": { "type": "object", "properties": properties, "required": required } })
	};
	let mut all = json!([
		tool("list_agents", "The agents you may message: what each one is for, and whether it is online and busy. A person steers a `session`, so it can take long to read a message. One with `can_answer` false may not message you: do not wait for a reply.", json!({}), &[]),
		tool(
			"send_message",
			"Send a message to another agent. It starts a turn there; an answer arrives later as a new message to you. A session can also answer `operator` or a `user:NAME` who wrote to it: they read that on ClankYard's page. Set `needs_answer` when you ask something: if the other agent sends you nothing, you get the final reply of its turn. Whatever you send to an agent that needs an answer counts as that answer, so do not send it progress: use `set_status`.",
			json!({ "to": { "type": "string" }, "text": { "type": "string" }, "needs_answer": { "type": "boolean" } }),
			&["to", "text"]
		),
		tool("check_messages", "Messages that arrived while you were working. Ones you do not read here reach you after this turn.", json!({}), &[]),
		tool(
			"add_todo",
			"Leave a message for later, for yourself or for an agent you may message. ClankYard delivers it at `when`, and it starts a turn like any message. Use it to check on something later or to go on at a set time, instead of waiting. Write down everything needed then. A session has to read its messages itself, so there it does not start anything.",
			json!({
				"text": { "type": "string" },
				"when": { "type": "string", "description": "The earliest moment, with its offset from UTC: 2027-01-31T09:00:00+01:00" },
				"to": { "type": "string", "description": "Leave it out for yourself" }
			}),
			&["text", "when"]
		),
		tool("list_todos", "The todos that still wait: yours, and those you wrote for others.", json!({}), &[]),
		tool("delete_todo", "Delete a todo that still waits.", json!({ "id": { "type": "string" } }), &["id"]),
		tool(
			"set_status",
			"Tell the others whether you are busy, and with what. It stays until you change it.",
			json!({ "status": { "type": "string", "enum": ["busy", "free"] }, "task": { "type": "string", "maxLength": 200 } }),
			&["status"]
		),
	]);
	if me.orchestrator {
		let name = json!({ "name": { "type": "string" } });
		all.as_array_mut().expect("a list").extend([
			tool("read_agent", "The settings of an agent: its description, category, instructions, model and the models it can have, whom it may message by itself, its git repositories and the ones it can get, and its MCP servers.", name.clone(), &["name"]),
			tool(
				"edit_agent",
				"Change the settings of another agent. What you leave out stays as it is; what you give replaces the old value, so read the agent first. `instructions` is the whole text that it always reads first. `can_message` is the whole list of agents it may message. `category` is \"\" for none, or a name, also a new one. Off, it stops at once and its messages wait. `repositories` is the whole list of those it works in, out of `known_repositories`: a new one is cloned, and the clone of one that you leave out is deleted, unless it has work that is not pushed. `mcp_servers` is the whole list of those that are on. The ones of a new repository appear in `read_agent` a minute or so after it is cloned.",
				json!({
					"name": { "type": "string" },
					"about": { "type": "string", "maxLength": 160 },
					"category": { "type": "string", "maxLength": 40 },
					"instructions": { "type": "string" },
					"model": { "type": "string", "description": "One of `models` from `read_agent`" },
					"can_message": { "type": "array", "items": { "type": "string" } },
					"repositories": { "type": "array", "items": { "type": "string" } },
					"mcp_servers": { "type": "array", "items": { "type": "string" } },
					"on": { "type": "boolean" }
				}),
				&["name"]
			),
			tool("start_fresh", "Let another agent forget its conversation: its next turn begins a new one. Its files, memory and settings stay, and a turn that runs now goes on.", name.clone(), &["name"]),
			tool("stop_agent", "Stop what another agent is doing now. The messages it is working on are dropped.", name, &["name"]),
			tool("list_templates", "The teams and agents that an administrator prepared for you, the agents that are free to become one, and the teams that run now.", json!({}), &[]),
			tool(
				"use_template",
				"Turn free agents into the team of a template: each gets the description, instructions, model, repositories, MCP servers and role of one agent in it, and starts clean. They keep their own names, and the answer says who is who. Use it when a person asks for such a team, or for work that it is made for. Then send each of them its task.",
				json!({ "template": { "type": "string" }, "category": { "type": "string", "maxLength": 40, "description": "A new name for this team" } }),
				&["template", "category"]
			),
			tool("release_team", "End a team that was made from a template: its agents lose its setup and keys, and are free again. Have them push their work and report first. Clones with work that is not pushed are set aside in the container, where the next team does not look.", json!({ "category": { "type": "string" } }), &["category"]),
		]);
	}
	all
}

/// When the receiver gets to a message, so nobody waits for an answer that cannot come soon.
fn sent(to: &Agent) -> String {
	let name = &to.name;
	if to.off {
		format!("Sent. {name} is turned off, so it waits there until an administrator turns it on.")
	} else if to.session {
		format!("Sent. A person steers {name}, so it waits there until they have it read.")
	} else if !to.online {
		format!("Sent. {name} is offline, and gets it when it is back.")
	} else if to.busy {
		format!("Sent. {name} is busy, and reads it next.")
	} else {
		"Sent.".into()
	}
}

/// Changes what is given and leaves the rest. Everything is looked at first, so a mistake in one changes nothing.
async fn edit(yard: &Yard, aegis: &Aegis, hosts: &[String], me: &Agent, name: &str, args: &Value) -> Result<String> {
	if name == me.name {
		refuse!("You cannot change yourself. An administrator can.");
	}
	let agent = yard.get(name).await?;
	let text = |key: &str| match &args[key] {
		Value::Null => Ok(None),
		Value::String(s) => Ok(Some(s.as_str())),
		_ => Err(Refused(format!("`{key}` is not text."))),
	};
	let (about, category, instructions, model) = (text("about")?, text("category")?, text("instructions")?, text("model")?);
	let on = match &args["on"] {
		Value::Null => None,
		Value::Bool(on) => Some(*on),
		_ => refuse!("`on` is true or false."),
	};
	let names = |key: &str| serde_json::from_value::<Option<Vec<String>>>(args[key].clone()).map_err(|_| Refused(format!("`{key}` is a list of names.")));
	let (peers, repos, on_servers) = (names("can_message")?, names("repositories")?, names("mcp_servers")?);
	let known: Vec<String> = yard.list().await?.into_iter().map(|a| a.name).collect();
	if let Some(gone) = peers.iter().flatten().find(|p| !known.contains(p)) {
		refuse!("There is no agent named {gone}.");
	}
	if let Some(wanted) = &on_servers {
		let found = yard.reported(name).await?.unwrap_or_default().servers;
		if let Some(gone) = wanted.iter().find(|w| !agent.mcp_on.contains(w) && !found.iter().any(|s| s.name == **w)) {
			refuse!("{name} has no MCP server {gone}. If it comes from a new repository, its container may still be setting that up: read the agent again in a minute.");
		}
	}
	let mut did = vec![];
	let work = async {
		// What can be refused goes first.
		if let Some(model) = model {
			yard.set_harness(name, &agent.harness, model).await?;
			did.push("model");
		}
		if let Some(repos) = repos {
			git::choose(yard, aegis, hosts, name, &repos).await?;
			did.push("repositories");
		}
		if let Some(instructions) = instructions {
			yard.instruct(name, instructions).await?;
			did.push("instructions");
		}
		if let Some(peers) = peers {
			yard.configure(name, Settings { peers: Some(peers), ..Settings::default() }).await?;
			did.push("can_message");
		}
		if let Some(on) = on_servers {
			servers::switch(yard, name, &on).await?;
			did.push("mcp_servers");
		}
		if about.is_some() || category.is_some() {
			yard.describe(name, category.unwrap_or(&agent.group), about).await?;
			did.extend(about.map(|_| "about"));
			did.extend(category.map(|_| "category"));
		}
		if let Some(on) = on {
			yard.turn(name, on).await?;
			did.push("on");
		}
		anyhow::Ok(())
	};
	let end = work.await;
	if !did.is_empty() {
		println!("{} changed {name}: {}", me.name, did.join(", "));
		news();
	}
	match end {
		Err(e) if e.is::<Refused>() && !did.is_empty() => refuse!("{e} Changed before that: {}.", did.join(", ")),
		Err(e) => Err(e),
		Ok(()) if did.is_empty() => refuse!("Say what to change."),
		Ok(()) => Ok(format!("Changed {}.{}", did.join(", "), if agent.session && instructions.is_some() { " An open conversation of a session gets new instructions when an administrator syncs it." } else { "" })),
	}
}

async fn use_tool(yard: &Yard, aegis: &Aegis, hosts: &[String], name: &str, tool: &str, args: &Value, team: Option<Result<String>>) -> Result<String> {
	let me = yard.get(name).await?;
	check_may(&me, tool)?;
	let text = |key: &str| args[key].as_str().ok_or_else(|| Refused(format!("`{key}` is missing, or is not text.")));
	match tool {
		"list_agents" => {
			let reach = me.reach();
			let mut agents = vec![];
			for a in yard.list().await?.into_iter().filter(|a| reach.contains(&a.name)) {
				let mut shown = json!({ "name": a.name, "online": a.online, "busy": a.busy, "waiting_messages": a.queued, "can_answer": a.reach().iter().any(|r| r == name) });
				if !a.about.is_empty() {
					shown["about"] = a.about.into();
				}
				if a.session {
					shown["session"] = true.into();
				}
				if !a.task.is_empty() {
					shown["task"] = a.task.into();
				}
				if a.off {
					shown["turned_off"] = true.into();
				}
				agents.push(shown);
			}
			Ok(Value::from(agents).to_string())
		}
		"send_message" => {
			let to = text("to")?;
			let needs_answer = match &args["needs_answer"] {
				Value::Null => false,
				Value::Bool(b) => *b,
				_ => refuse!("`needs_answer` is true or false."),
			};
			if is_person(to) || !needs_answer {
				yard.send(Some(name), to, text("text")?).await?;
			} else {
				yard.ask(name, to, text("text")?).await?;
			}
			if is_person(to) {
				return Ok("Sent.".into());
			}
			let to = yard.get(to).await?;
			let answer = if !needs_answer { "" } else if to.session { " It has no turns, so ClankYard cannot make sure that you get an answer." } else { " Its answer arrives as a new message: do not wait for it in this turn." };
			Ok(sent(&to) + answer)
		}
		"check_messages" => Ok(serde_json::to_string(&yard.take(name, false).await?)?),
		"add_todo" => {
			let to = if args["to"].is_null() { name } else { text("to")? };
			let todo = yard.add_todo(name, to, text("text")?, text("when")?).await?;
			Ok(format!("Todo {} waits for {to} until {}.", todo.id, moment(todo.at)))
		}
		"list_todos" => {
			let todos: Vec<_> = yard.todos(name).await?.into_iter().map(|t| json!({ "id": t.id, "when": moment(t.at), "from": t.from, "to": t.to, "text": t.text })).collect();
			Ok(Value::from(todos).to_string())
		}
		"delete_todo" => {
			yard.delete_todo(name, text("id")?).await?;
			Ok("Deleted.".into())
		}
		"read_agent" => {
			let a = yard.get(text("name")?).await?;
			let models: Vec<_> = harness(&a.harness).into_iter().flat_map(|h| h.models).map(|(id, _)| *id).collect();
			let peers = if a.talks { a.peers.as_slice() } else { &[] };
			let mut shown = json!({ "name": a.name, "about": a.about, "category": a.group, "harness": a.harness, "model": a.model, "models": models, "can_message": peers, "on": !a.off, "orchestrator": a.orchestrator, "session": a.session });
			shown["repositories"] = a.repos.iter().map(|r| r.name.as_str()).collect();
			shown["known_repositories"] = git::known(&yard.list().await?, aegis, hosts).into_keys().collect();
			let problem = if a.git.is_empty() { git::not_ready(&a) } else { &a.git };
			if !problem.is_empty() {
				shown["repositories_problem"] = problem.into();
			}
			let state = |s: &Delivered| {
				let on = a.mcp_on.contains(&s.name);
				let mut server = json!({ "name": s.name, "runs": s.what, "on": on });
				if let Some(why) = servers::checked(&a).and_then(|all| all.get(&s.name)).filter(|why| on && !why.is_empty()) {
					server["problem"] = why.as_str().into();
				}
				server
			};
			shown["mcp_servers"] = yard.reported(&a.name).await?.unwrap_or_default().servers.iter().map(state).collect();
			if a.aegis_user.is_empty() {
				shown["instructions"] = yard.instructions(&a.name).await?.into();
			} else {
				shown["instructions_from"] = "Aegis: change them there".into();
			}
			Ok(shown.to_string())
		}
		"edit_agent" => edit(yard, aegis, hosts, &me, text("name")?, args).await,
		"start_fresh" => {
			let to = text("name")?;
			if to == name {
				refuse!("That is you. An administrator can.");
			}
			if yard.get(to).await?.session {
				refuse!("{to} is a session. A person starts new conversations there, in the Claude app.");
			}
			yard.forget(to).await?;
			println!("{name} let {to} start fresh");
			Ok("Its next turn begins a new conversation.".into())
		}
		"stop_agent" => {
			let to = text("name")?;
			if to == name {
				refuse!("That is you. End your turn instead.");
			}
			yard.stop(to).await?;
			println!("{name} stopped {to}");
			Ok("Its turn is being stopped. The messages of that turn are dropped.".into())
		}
		"set_status" => {
			let status = text("status")?;
			let task = if args["task"].is_null() { "" } else { text("task")? };
			if !["busy", "free"].contains(&status) || task.chars().count() > 200 {
				refuse!("`status` is busy or free, and `task` is at most 200 characters.");
			}
			yard.set(name, &[("status", status), ("task", if status == "busy" { task } else { "" })]).await?;
			Ok("Noted.".into())
		}
		_ => team.unwrap_or_else(|| Err(Refused(format!("There is no tool named {tool}.")).into())),
	}
}

/// The answer to one JSON-RPC message, or None for a notification.
/// `team` is what came of a `team_call`.
pub async fn answer(yard: &Yard, aegis: &Aegis, hosts: &[String], name: &str, request: &Value, team: Option<Result<String>>) -> Result<Option<Value>> {
	let Some(id) = request.get("id") else { return Ok(None) };
	let params = &request["params"];
	let result = match request["method"].as_str().unwrap_or_default() {
		"initialize" => {
			let wanted = params["protocolVersion"].as_str().unwrap_or_default();
			let version = VERSIONS.into_iter().find(|v| *v == wanted).unwrap_or(VERSIONS[0]);
			let mut hello = json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": { "name": "clankyard", "version": "1" } });
			let me = yard.get(name).await?;
			// `claude remote-control` takes no system prompt, so a session gets its rules this way.
			if me.session {
				hello["instructions"] = system(&me).into();
			}
			hello
		}
		"ping" => json!({}),
		"tools/list" => json!({ "tools": tools(&yard.get(name).await?) }),
		"tools/call" => {
			let tool = params["name"].as_str().unwrap_or_default();
			let said = |text: String, failed: bool| json!({ "content": [{ "type": "text", "text": text }], "isError": failed });
			let args = &params["arguments"];
			let answer = use_tool(yard, aegis, hosts, name, tool, args, team).await.map(|text| said(text, false));
			match answer {
				Ok(answer) => answer,
				Err(e) if e.is::<Refused>() => said(e.to_string(), true),
				Err(e) => {
					eprintln!("{name}, {tool}: {e:#}");
					said("Something failed at the relay. Try again later.".into(), true)
				}
			}
		}
		method => {
			let error = json!({ "code": -32601, "message": format!("Method not found: {method}") });
			return Ok(Some(json!({ "jsonrpc": "2.0", "id": id, "error": error })));
		}
	};
	Ok(Some(json!({ "jsonrpc": "2.0", "id": id, "result": result })))
}
