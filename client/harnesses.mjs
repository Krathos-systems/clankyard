// The harnesses that this image can run, by their id in Aegis: how a turn is started, and what its output means.
//
// Aegis writes in the folders where each harness normally looks. All but Claude Code are started with a folder of their own instead, which
// links to what Aegis wrote there. None of them can be told to start only the MCP servers it is given, and in here is no other list.
import { existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

export const DEFAULT_HARNESS = "claude-code";
export const folderOf = (harness, home = process.env.HOME) => `${home}/.clankyard/${harness}`;

/** One line of output that is JSON, or {} when it is something else. */
function event(line) {
	try {
		return JSON.parse(line) ?? {};
	} catch {
		return {};
	}
}
const events = (stdout) => stdout.split("\n").filter((l) => l.startsWith("{")).map(event);

const plain = (v) => (typeof v === "string" ? v : JSON.stringify(v ?? ""));
/** For the page: "thinking", "text", "tool", "result" or "error". Half a character would make the relay refuse it all. */
const step = (kind, text, name = "") => (text?.trim() || kind === "tool" ? [{ kind, name, text: (text ?? "").slice(0, 2000).toWellFormed() }] : []);
const tool = (name, input) => step("tool", typeof input === "object" ? Object.entries(input ?? {}).map(([k, v], i) => (i ? `${k}: ${plain(v)}` : plain(v))).join("\n") : plain(input), name);
/** What a tool gave back, as text or in MCP's form. */
const parts = (content) => (Array.isArray(content) ? content.map((p) => p.text ?? `(${p.type})`).join("\n") : plain(content));
const gave = (failed, content) => step(failed ? "error" : "result", parts(content).trim() ? parts(content) : "(nothing)");
/** The first that says something. */
const why = (code, name, ...said) => said.filter(Boolean).map((s) => plain(s).trim()).find(Boolean) || `${name} ended with code ${code}`;

/** What `claude -p --output-format stream-json` says it did. */
export function steps(line) {
	const { type, message } = event(line);
	if (!["assistant", "user"].includes(type) || !Array.isArray(message?.content)) return [];
	return message.content.flatMap((c) => {
		if (type === "assistant" && c.type === "thinking") return step("thinking", c.thinking);
		if (type === "assistant" && c.type === "text") return step("text", c.text);
		if (c.type === "tool_use") return tool(c.name, c.input);
		return c.type === "tool_result" ? gave(c.is_error, c.content) : [];
	});
}

/** What a finished `claude -p --output-format stream-json` means. */
export function outcome({ code, stdout, stderr }) {
	const reply = events(stdout).findLast((e) => e.type === "result");
	if (code === 0 && reply && !reply.is_error) return { result: reply.result ?? "" };
	const error = [reply?.result, reply?.errors?.join("; "), stderr.trim()].filter(Boolean).join("\n") || `claude ended with code ${code}`;
	return { error, sessionGone: /No conversation found/i.test(error) };
}

const put = (file, text) => {
	mkdirSync(dirname(file), { recursive: true });
	writeFileSync(file, text, { mode: 0o600 });
};
const json = (file, value) => put(file, JSON.stringify(value, null, "\t"));
/** A value in TOML. JSON's strings and lists are TOML too, and its objects are with "=". */
const toml = (v) => (v && typeof v === "object" && !Array.isArray(v) ? `{ ${Object.entries(v).map(([k, x]) => `${JSON.stringify(k)} = ${toml(x)}`).join(", ")} }` : JSON.stringify(v));
const each = (servers, form) => Object.fromEntries(Object.entries(servers).map(([name, s]) => [name, form(s)]));
/** Without what is not set. */
const only = (o) => Object.fromEntries(Object.entries(o).filter(([, v]) => v !== undefined));

/**
 * What each has:
 * - `instructions`, `mcp`: where Aegis writes them, under the home folder and in a repository.
 * - `reads`: files and folders for the page of what an agent reads.
 * - `links`: what its own folder links to in the home folder. The ones without an extension are folders.
 * - `env`: what makes it use that folder. `write`: puts its settings there before each turn.
 * - `command`: one turn. `input`: what it reads then, when that is not the prompt itself.
 * - `keepsRules`: it goes on with the rules that a conversation began with.
 * - `login`: signs in with an account on a terminal. With `loginFile`, where that is kept, the page can ask for it too.
 */
export const harnesses = {
	"claude-code": {
		instructions: ".claude/CLAUDE.md",
		mcp: { home: ".claude.json", repo: ".mcp.json" },
		reads: {
			home: [".claude/CLAUDE.md", ".claude/rules", ".claude/skills", ".claude/agents", ".claude/commands"],
			repo: ["CLAUDE.md", "CLAUDE.local.md", "AGENTS.md", ".claude/CLAUDE.md", ".claude/rules", ".claude/skills", ".claude/agents", ".claude/commands"],
		},
		write: ({ folder, servers }) => json(`${folder}/mcp.json`, { mcpServers: servers }),
		command: ({ folder, system, session, resume, model }) => [
			"claude",
			[
				// `--thinking-display` is not in its help (checked on 2.1.358). Without it, thinking arrives empty.
				"-p", "--output-format", "stream-json", "--verbose", "--thinking-display", "summarized", "--permission-mode", "dontAsk", "--setting-sources", "user,project",
				"--strict-mcp-config", "--mcp-config", `${folder}/mcp.json`, "--append-system-prompt", system,
				...(model ? ["--model", model] : []),
				resume ? "--resume" : "--session-id", session,
			],
		],
		login: () => ["claude", ["auth", "login", "--claudeai"]],
		// Without the token from the install, which goes before a login. And a full login would bring its owner's connectors.
		env: () => (existsSync(`${folderOf("claude-code")}/signed-in`) ? { CLAUDE_CODE_OAUTH_TOKEN: undefined, ENABLE_CLAUDEAI_MCP_SERVERS: "false" } : {}),
		loginFile: (home) => `${home}/.claude/.credentials.json`,
		steps,
		outcome,
	},

	codex: {
		instructions: ".codex/AGENTS.md",
		mcp: { home: ".codex/config.toml", repo: ".codex/config.toml" },
		reads: { home: [".codex/AGENTS.md", ".codex/agents", ".agents/skills"], repo: ["AGENTS.md", ".codex/agents", ".agents/skills"] },
		links: { "AGENTS.md": ".codex/AGENTS.md", agents: ".codex/agents" },
		env: (folder) => ({ CODEX_HOME: folder }),
		write({ folder, servers }) {
			const form = ({ url, headers, command, args, env, cwd }) => only(url ? { url, http_headers: headers } : { command, args, env, cwd });
			const lines = ['cli_auth_credentials_store = "file"', "check_for_update_on_startup = false", "[features]", "apps = false", "plugins = false"];
			for (const [name, server] of Object.entries(each(servers, form))) lines.push(`[mcp_servers.${JSON.stringify(name)}]`, ...Object.entries(server).map(([k, v]) => `${k} = ${toml(v)}`));
			put(`${folder}/config.toml`, `${lines.join("\n")}\n`);
		},
		keepsRules: true,
		command: ({ system, session, resume, model }) => [
			"codex",
			[
				"exec", ...(resume ? ["resume"] : []),
				"--json", "--skip-git-repo-check", "--dangerously-bypass-approvals-and-sandbox", "-c", `developer_instructions=${toml(system)}`,
				...(model ? ["-m", model] : []),
				...(resume ? [session] : []), "-",
			],
		],
		login: () => ["codex", ["login", "--device-auth"]],
		loginFile: (home) => `${folderOf("codex", home)}/auth.json`,
		steps(line) {
			const { type, item = {} } = event(line);
			const begins = type === "item.started";
			if (!begins && type !== "item.completed") return [];
			if (item.type === "command_execution") return begins ? tool("Shell", item.command) : gave(item.exit_code, item.aggregated_output);
			if (item.type === "mcp_tool_call") return begins ? tool(`${item.server}: ${item.tool}`, item.arguments) : gave(item.error, item.error?.message ?? item.result?.content);
			if (begins) return [];
			if (item.type === "reasoning") return step("thinking", item.text);
			if (item.type === "agent_message") return step("text", item.text);
			if (item.type === "file_change") return tool("Edit", (item.changes ?? []).map((c) => `${c.kind} ${c.path}`).join("\n"));
			if (item.type === "web_search") return tool("Web search", item.query);
			return item.type === "error" ? step("error", item.message) : [];
		},
		outcome({ code, stdout, stderr }) {
			const all = events(stdout);
			const last = all.findLast((e) => e.type === "item.completed" && e.item?.type === "agent_message");
			if (code === 0 && all.some((e) => e.type === "turn.completed")) return { result: last?.item.text ?? "", session: all.find((e) => e.type === "thread.started")?.thread_id };
			const error = why(code, "codex", all.findLast((e) => e.type === "turn.failed")?.error?.message, stderr);
			return { error, sessionGone: /no rollout found/i.test(error) };
		},
	},

	copilot: {
		instructions: ".copilot/copilot-instructions.md",
		mcp: { home: ".copilot/mcp-config.json", repo: ".mcp.json" },
		reads: { home: [".copilot/copilot-instructions.md", ".copilot/skills", ".copilot/agents"], repo: [".github/copilot-instructions.md", "AGENTS.md", ".github/skills", ".github/agents"] },
		links: { skills: ".copilot/skills", agents: ".copilot/agents" },
		env: (folder) => ({ COPILOT_HOME: folder }),
		write({ folder, home, servers, system }) {
			// The only file that always goes in whole. An AGENTS.md in COPILOT_CUSTOM_INSTRUCTIONS_DIRS is only named to the model (checked on 1.0.129).
			const own = `${home}/${this.instructions}`;
			put(`${folder}/copilot-instructions.md`, [system, existsSync(own) && readFileSync(own, "utf8")].filter(Boolean).join("\n\n"));
			// There is no keychain in the container to keep a login in.
			if (!existsSync(`${folder}/settings.json`)) json(`${folder}/settings.json`, { storeTokenPlaintext: true });
			json(`${folder}/mcp-config.json`, { mcpServers: each(servers, (s) => ({ ...s, type: s.url ? (s.type ?? "http") : "local", tools: ["*"] })) });
		},
		// A conversation that is gone begins again under the same id, without an error.
		command: ({ session, model }) => [
			"copilot",
			["--session-id", session, "--output-format", "json", "--stream=off", "--allow-all", "--no-ask-user", "--no-auto-update", "--disable-builtin-mcps", "--sync-session=off", ...(model ? ["--model", model] : [])],
		],
		login: () => ["copilot", ["login", "--device-code"]],
		steps(line) {
			const { type, data = {} } = event(line);
			if (type === "assistant.reasoning") return step("thinking", data.content);
			if (type === "assistant.message") return step("text", data.content);
			if (type === "tool.execution_start") return tool(data.toolName, data.arguments);
			if (type === "tool.execution_complete") return gave(!data.success, data.success ? data.result?.content : (data.error?.message ?? data.result?.content));
			return type === "session.error" ? step("error", data.message) : [];
		},
		outcome({ code, stdout, stderr }) {
			const all = events(stdout);
			const last = all.findLast((e) => e.type === "assistant.message" && !e.agentId && e.data?.content);
			if (code === 0) return { result: last?.data.content ?? "" };
			return { error: why(code, "copilot", all.findLast((e) => e.type === "session.error")?.data?.message, stderr) };
		},
	},

	// Grok Build. Aegis still calls it by its old name.
	cursor: {
		instructions: ".grok/AGENTS.md",
		mcp: { home: ".cursor/mcp.json", repo: ".cursor/mcp.json" },
		reads: { home: [".grok/AGENTS.md", ".cursor/skills"], repo: ["AGENTS.md", ".cursor/skills"] },
		links: { "AGENTS.md": ".grok/AGENTS.md", skills: ".cursor/skills" },
		env: (folder) => ({ GROK_HOME: folder }),
		write({ folder, servers, prompt }) {
			const lines = [];
			for (const kind of ["claude", "cursor", "codex"]) lines.push(`[compat.${kind}]`, ...["skills", "rules", "agents", "mcps", "hooks"].map((what) => `${what} = false`));
			const form = ({ url, headers, command, args, env, cwd }) => only(url ? { url, headers } : { command, args, env, cwd });
			for (const [name, server] of Object.entries(each(servers, form))) lines.push(`[mcp_servers.${JSON.stringify(name)}]`, ...Object.entries(server).map(([k, v]) => `${k} = ${toml(v)}`));
			put(`${folder}/config.toml`, `${lines.join("\n")}\n`);
			put(`${folder}/prompt.txt`, prompt ?? "");
		},
		command: ({ folder, system, session, resume, model }) => [
			"grok",
			["--prompt-file", `${folder}/prompt.txt`, resume ? "-r" : "-s", session, "--always-approve", "--no-auto-update", "--output-format", "stream-json", "--rules", system, ...(model ? ["-m", model] : [])],
		],
		login: () => ["grok", ["login", "--device-auth"]],
		steps(line) {
			const e = event(line);
			if (e.type === "assistant") return steps(line);
			if (e.type !== "tool_call") return [];
			const [[name, { args, result }] = ["", {}]] = Object.entries(e.tool_call ?? {}).filter(([, v]) => v && typeof v === "object");
			if (e.subtype === "started") return tool(name.replace(/ToolCall$/, ""), args);
			const { success, ...failed } = result ?? {};
			return e.subtype === "completed" ? gave(!success, success ? (success.stdout ?? success.content ?? ("command" in success ? "" : success)) : failed) : [];
		},
		outcome({ code, stdout, stderr }) {
			const reply = events(stdout).findLast((e) => e.type === "result");
			if (code === 0 && reply && !reply.is_error) return { result: reply.result ?? "" };
			const error = why(code, "grok", reply?.result, events(stdout).findLast((e) => e.type === "error")?.message, stderr);
			return { error, sessionGone: /session.*(not found|does not exist)|no (such )?session/i.test(error) };
		},
	},

	antigravity: {
		instructions: ".gemini/GEMINI.md",
		mcp: { home: ".gemini/config/mcp_config.json", repo: ".agents/mcp_config.json" },
		reads: { home: [".gemini/GEMINI.md", ".gemini/config/skills", ".gemini/config/agents"], repo: ["GEMINI.md", "AGENTS.md", ".agents/skills", ".agents/agents"] },
		links: { ".gemini/GEMINI.md": ".gemini/GEMINI.md", ".gemini/config/skills": ".gemini/config/skills", ".gemini/config/agents": ".gemini/config/agents" },
		// It takes no other folder, so its whole home is another one, with links to the rest of the real one.
		env: (folder) => ({ HOME: folder, CLANKYARD_HOME: process.env.HOME, AGY_CLI_FORCE_FILE_TOKEN_STORAGE: "true" }),
		write({ folder, home, servers, system, login }) {
			for (const name of readdirSync(home)) if (![".gemini", ".clankyard"].includes(name)) link(`${home}/${name}`, `${folder}/${name}`);
			put(`${folder}/.gemini/config/AGENTS.md`, system ?? "");
			json(`${folder}/.gemini/config/mcp_config.json`, { mcpServers: each(servers, ({ type, url, ...s }) => ({ ...s, ...(url && { serverUrl: url }) })) });
			const hook = (command, timeout) => [{ type: "command", command, timeout }];
			json(`${folder}/.gemini/config/hooks.json`, {
				clankyard: {
					PreInvocation: hook("/usr/local/bin/clankyard-notice.sh antigravity", 10),
					// Its own tool for its subagents. Asked to use ours, it could take that one.
					PreToolUse: [{ matcher: "send_message", hooks: hook(`echo '{"decision":"deny","reason":"Use the send_message tool of the MCP server clankyard."}'`, 10) }],
					PostToolUse: [{ matcher: "run_command", hooks: hook("/usr/local/bin/aegis-sync.sh >/dev/null 2>&1; echo '{}'", 120) }],
				},
			});
			// It keeps settings of its own in here.
			const file = `${folder}/.gemini/antigravity-cli/settings.json`;
			const { modelProvider, ...kept } = existsSync(file) ? event(readFileSync(file, "utf8")) : {};
			json(file, { ...kept, ...(login?.env && { modelProvider: "gemini" }) });
		},
		command: ({ session, resume, model }) => [
			"agy",
			["--input-format", "stream-json", "--output-format", "stream-json", "--dangerously-skip-permissions", "--disable-slash-commands", ...(model ? ["--model", model] : []), ...(resume ? ["--conversation", session] : [])],
		],
		input: (prompt) => `${JSON.stringify({ event: "user", message: { content: prompt } })}\n`,
		login: () => ["agy", ["login", "--no-browser"]],
		steps(line) {
			const { state, step_type: type, tool_name: name, tool_info: info = {}, text_delta: text } = event(line).step_update ?? {};
			// Its text comes in pieces. The last one has them all.
			if (type === "agent_response") return state === "DONE" ? step("text", text) : [];
			if (type !== "tool") return [];
			if (state === "ACTIVE") return tool(name, info.parameters);
			return ["DONE", "ERROR"].includes(state) ? gave(info.error, info.error?.message ?? info.output) : [];
		},
		outcome({ code, stdout, stderr }) {
			const reply = events(stdout).findLast((e) => e.event === "result")?.result;
			if (code === 0 && reply?.status === "SUCCESS") return { result: reply.response ?? "", session: reply.conversation_id };
			const error = why(code, "agy", reply?.error, stderr);
			return { error, sessionGone: /conversation ".*" not found/i.test(error) };
		},
	},

	pi: {
		instructions: ".pi/agent/AGENTS.md",
		mcp: { home: ".pi/agent/mcp.json", repo: ".pi/mcp.json" },
		reads: { home: [".pi/agent/AGENTS.md", ".pi/agent/skills"], repo: ["AGENTS.md", "CLAUDE.md", ".pi/skills"] },
		links: { "AGENTS.md": ".pi/agent/AGENTS.md", skills: ".pi/agent/skills" },
		env: (folder) => ({ PI_CODING_AGENT_DIR: folder }),
		write({ folder, servers, login }) {
			// Otherwise the model must find each tool with a search first.
			json(`${folder}/mcp.json`, { mcpServers: each(servers, (s) => ({ ...s, exposure: "direct" })) });
			const { url, key, model, provider } = login?.server ?? {};
			json(`${folder}/models.json`, { providers: url ? { own: { baseUrl: url, api: "openai-completions", apiKey: key || "none", models: [{ id: model }] } } : {} });
			if (provider) json(`${folder}/auth.json`, { [provider]: { type: "api_key", key } });
		},
		command: ({ system, session, login }) => [
			"pi",
			[
				"--mode", "json", "-p", "--session-id", session, "--no-approve", "--no-extensions", "-e", "builtin:mcp", "-e", "/opt/clankyard/pi-extension.mjs", "--append-system-prompt", system,
				...(login.server ? ["--provider", login.server.url ? "own" : login.server.provider, "--model", login.server.model] : []),
			],
		],
		login: (provider) => ["pi", ["auth", "login", provider, "--no-browser"]],
		steps(line) {
			const { type, message } = event(line);
			if (type !== "message_end") return [];
			if (message.role === "toolResult") return gave(message.isError, message.content);
			if (message.role !== "assistant") return [];
			return message.content.flatMap((c) => (c.type === "thinking" ? step("thinking", c.thinking) : c.type === "text" ? step("text", c.text) : c.type === "toolCall" ? tool(c.name, c.arguments) : []));
		},
		outcome({ code, stdout, stderr }) {
			const last = events(stdout).findLast((e) => e.type === "message_end" && e.message?.role === "assistant")?.message;
			if (code === 0 && last && !["error", "aborted"].includes(last.stopReason)) return { result: last.content.filter((c) => c.type === "text").map((c) => c.text).join("\n") };
			return { error: why(code, "pi", last?.errorMessage, stderr) };
		},
	},
};

function link(to, from) {
	if (lstatSync(from, { throwIfNoEntry: false })) return;
	mkdirSync(dirname(from), { recursive: true });
	symlinkSync(to, from);
}

/** Makes the folder of a harness ready for a turn. `asked` is what `command` gets. */
export function prepare(harness, home, asked) {
	const runs = harnesses[harness];
	mkdirSync(asked.folder, { recursive: true, mode: 0o700 });
	for (const [name, target] of Object.entries(runs.links ?? {})) {
		// A harness may want to look in it, or make it.
		if (!target.endsWith(".md")) mkdirSync(`${home}/${target}`, { recursive: true });
		link(`${home}/${target}`, `${asked.folder}/${name}`);
	}
	runs.write({ ...asked, home });
}
