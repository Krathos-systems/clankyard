import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { test } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { harnesses, outcome, prepare, steps } from "./harnesses.mjs";
import { account, checkServer, cleanFolder, context, delivered, fill, putInstructions, remoteConfig, run, setAside, setUpGit } from "./runner.mjs";

test("a turn's outcome", () => {
	assert.deepEqual(outcome({ code: 0, stdout: '{"type":"system"}\n{"type":"result","result":"hi"}\n', stderr: "" }), { result: "hi" });
	assert.equal(outcome({ code: 0, stdout: '{"type":"result","is_error":true,"result":"usage limit"}', stderr: "" }).error, "usage limit");
	assert.equal(outcome({ code: 1, stdout: "", stderr: "No conversation found with session ID: x" }).sessionGone, true);
	assert.match(outcome({ code: 137, stdout: "", stderr: "" }).error, /137/);
});

test("the steps of a turn", async () => {
	const line = (type, ...content) => JSON.stringify({ type, message: { content } });
	assert.deepEqual(steps(line("assistant", { type: "thinking", thinking: "Hm" }, { type: "thinking", thinking: "" }, { type: "tool_use", name: "Bash", input: { command: "ls", timeout: 5 } })), [
		{ kind: "thinking", name: "", text: "Hm" },
		{ kind: "tool", name: "Bash", text: "ls\ntimeout: 5" },
	]);
	assert.deepEqual(steps(line("user", { type: "tool_result", content: [{ type: "text", text: "no" }, { type: "image" }], is_error: true }, { type: "text", text: "a skill" })), [{ kind: "error", name: "", text: "no\n(image)" }]);
	assert.equal(steps(line("assistant", { type: "tool_use", name: "list", input: {} }))[0].name, "list");
	// Cut in the middle of an emoji.
	assert.ok(steps(line("assistant", { type: "text", text: `${"x".repeat(1999)}😀` }))[0].text.isWellFormed());
	assert.deepEqual([steps("not JSON"), steps("null"), steps('{"type":"result","result":"hi"}')], [[], [], []]);
	const lines = [];
	await run("printf", ["a\\nb\\n"], { line: (l) => lines.push(l) });
	assert.deepEqual(lines, ["a", "b"]);
});

test("the account in Claude's login status", () => {
	assert.equal(account('{"loggedIn":true,"email":"ana@example.com"}'), "ana@example.com");
	assert.equal(account('{"loggedIn":true,"authMethod":"oauth_token"}'), "");
	assert.equal(account("not JSON"), "");
});

test("input reaches the command, and a missing command is a failure", async () => {
	assert.equal((await run("cat", [], { input: "secret" })).stdout, "secret");
	assert.equal((await run("no-such-command", [])).code, -1);
});

test("stopping a command also stops what it started", async () => {
	const stop = new AbortController();
	setTimeout(() => stop.abort(), 200);
	const started = Date.now();
	const { stdout } = await run("bash", ["-c", "sleep 30 & echo $!; wait"], { signal: stop.signal });
	assert.ok(Date.now() - started < 5000);
	// Gone, or a zombie where nothing reaps it, as in a CI container without an init.
	const state = () => {
		try {
			return readFileSync(`/proc/${Number(stdout)}/stat`, "utf8").split(") ")[1][0];
		} catch {
			return "gone";
		}
	};
	// A killed process closes its output a moment before it is gone.
	for (let i = 0; i < 100 && !/^(gone|Z)$/.test(state()); i++) await sleep(20);
	assert.match(state(), /^(gone|Z)$/);
});

test("Remote Control's questions are answered, and nothing else in the config changes", () => {
	const before = { mcpServers: { a: {} }, projects: { "/work": { allowedTools: ["x"] }, "/other": { hasTrustDialogAccepted: false } } };
	assert.deepEqual(remoteConfig(before, "/work"), {
		mcpServers: { a: {} },
		remoteDialogSeen: true,
		projects: { "/work": { allowedTools: ["x"], hasTrustDialogAccepted: true }, "/other": { hasTrustDialogAccepted: false } },
	});
	assert.equal(remoteConfig({}, "/work").projects["/work"].hasTrustDialogAccepted, true);
});

test("the work folder loses the notes of this project, and nothing of the agent's own", async (t) => {
	const folder = mkdtempSync(`${tmpdir()}/clankyard-`);
	t.after(() => rmSync(folder, { recursive: true }));
	const git = (...args) => run("git", ["-C", folder, "-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "commit.gpgsign=false", ...args]);
	const has = (name) => existsSync(`${folder}/${name}`);
	const fill = async (origin) => {
		await git("init", "-q");
		await git("remote", "add", "origin", origin);
		mkdirSync(`${folder}/.claude`, { recursive: true });
		for (const name of ["CLAUDE.md", "work.txt"]) writeFileSync(`${folder}/${name}`, "x");
	};
	const old = "https://git.example.com/team/agents-radio.git";

	await fill(old);
	await cleanFolder(folder);
	assert.deepEqual([".git", "CLAUDE.md", ".claude", "work.txt"].map(has), [false, false, false, true]);

	// What the agent committed there stays.
	await fill(old);
	await git("commit", "-q", "--allow-empty", "-m", "x");
	await cleanFolder(folder);
	assert.deepEqual([".git", "CLAUDE.md", "work.txt"].map(has), [true, false, true]);
	assert.equal((await git("remote")).stdout, "");

	await git("remote", "add", "origin", "https://example.com/other.git");
	writeFileSync(`${folder}/CLAUDE.md`, "x");
	await cleanFolder(folder);
	assert.ok(has("CLAUDE.md"));
});

test("git gets the key and clones what is missing, and nothing that is there is touched", async (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), work = `${home}/work`, before = process.env.HOME;
	process.env.HOME = home;
	t.after(() => {
		process.env.HOME = before;
		rmSync(home, { recursive: true });
	});
	const config = async (name) => (await run("git", ["config", "--global", name])).stdout.trim();
	await run("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-f", `${home}/made`]);
	const key = readFileSync(`${home}/made`, "utf8");
	await run("git", ["init", "-q", "--bare", `${home}/server.git`]);
	const wanted = { key, name: "Ana B", email: "ana@example.com", repos: [{ url: `${home}/server.git`, path: "acme/app" }] };

	assert.equal(await setUpGit(wanted, home, work), "");
	assert.equal(statSync(`${home}/.ssh/clankyard`).mode & 0o777, 0o600);
	assert.equal(await config("user.name"), "Ana B");
	assert.match(await config("core.sshCommand"), /IdentitiesOnly=yes/);

	// Its commits are signed with that key.
	const app = `${work}/acme/app`;
	assert.equal((await run("git", ["-C", app, "commit", "-q", "--allow-empty", "-m", "x"])).code, 0);
	assert.match((await run("git", ["-C", app, "cat-file", "commit", "HEAD"])).stdout, /BEGIN SSH SIGNATURE/);

	writeFileSync(`${app}/mine.txt`, "x");
	const problem = await setUpGit({ ...wanted, repos: [...wanted.repos, { url: `${home}/no-such.git`, path: "acme/gone" }] }, home, work);
	assert.match(problem, /^Could not clone acme\/gone: .*no-such/s);
	assert.ok(existsSync(`${app}/mine.txt`));

	assert.equal(await setUpGit({ key: null, name: "Ana B", email: "ana@example.com", repos: [] }, home, work), "");
	assert.equal(existsSync(`${home}/.ssh/clankyard`), false);
	assert.equal(await config("core.sshCommand"), "");
	assert.ok(existsSync(app));
});

test("a clone goes with its repository, unless something in it is nowhere else", async (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), work = `${home}/work`, before = process.env.HOME;
	process.env.HOME = home;
	t.after(() => {
		process.env.HOME = before;
		rmSync(home, { recursive: true });
	});
	const app = `${work}/acme/app`, server = `${home}/server.git`;
	const git = async (...args) => {
		const { code, stderr } = await run("git", ["-C", app, "-c", "user.name=A", "-c", "user.email=a@example.com", ...args]);
		assert.equal(code, 0, stderr);
	};
	await run("git", ["init", "-q", "--bare", server]);
	const clone = () => run("git", ["clone", "-q", server, app]);
	await clone();
	for (const file of ["CLAUDE.md", "code.js"]) writeFileSync(`${app}/${file}`, "x");
	await git("add", ".");
	await git("commit", "-qm", "x");
	await git("push", "-q", "origin", "HEAD");
	const remove = () => setUpGit({ key: null, name: "", email: "", repos: [], gone: [{ path: "acme/app", at: "2" }, { path: "acme/never", at: "2" }] }, home, work);

	for (const [make, why] of [
		[() => writeFileSync(`${app}/new.txt`, "x"), /not committed/],
		[() => writeFileSync(`${app}/code.js`, "y"), /not committed/],
		[async () => (writeFileSync(`${app}/code.js`, "y"), await git("stash", "-q")), /not pushed/],
		[() => git("commit", "-q", "--allow-empty", "-m", "y"), /not pushed/],
		[() => writeFileSync(`${app}/.git/HEAD`, "broken"), /could not be checked/],
	]) {
		await make();
		assert.match(await remove(), why);
		assert.ok(existsSync(app));
		rmSync(app, { recursive: true });
		await clone();
	}
	// What Aegis wrote over the repository's own file is no work.
	writeFileSync(`${app}/CLAUDE.md`, "from Aegis");
	writeFileSync(`${app}/.mcp.json`, "{}");
	writeFileSync(`${app}/.git/info/exclude`, "/CLAUDE.md\n/.mcp.json\n");
	assert.equal(await remove(), "");
	assert.equal(existsSync(app), false);
});

test("the context is what Claude reads, without what a link points to elsewhere", (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), work = `${home}/work`;
	t.after(() => rmSync(home, { recursive: true }));
	const put = (path, text = "x") => {
		mkdirSync(`${home}/${path}`.replace(/\/[^/]*$/, ""), { recursive: true });
		writeFileSync(`${home}/${path}`, text);
	};
	put("secret.md", "secret");
	for (const path of [".claude/CLAUDE.md", ".claude/skills/s/SKILL.md", ".claude/skills/s/run.sh", ".claude/projects/p/memory/MEMORY.md", ".claude/projects/p/log.md"]) put(path);
	for (const path of ["work/a/b/.git/HEAD", "work/a/b/AGENTS.md", "work/a/b/README.md", "work/a/b/.claude/agents/x.md", "work/project/CLAUDE.md", "work/loose/CLAUDE.md"]) put(path);
	symlinkSync("AGENTS.md", `${work}/a/b/CLAUDE.md`);
	symlinkSync(`${home}/secret.md`, `${work}/a/b/CLAUDE.local.md`);

	const { files, left_out } = context(home, work);
	assert.deepEqual(files.map((f) => f.path.slice(home.length + 1)), [
		".claude/CLAUDE.md", ".claude/skills/s/SKILL.md", ".claude/projects/p/memory/MEMORY.md", "work/project/CLAUDE.md",
		"work/a/b/CLAUDE.md", "work/a/b/AGENTS.md", "work/a/b/.claude/agents/x.md",
	]);
	assert.deepEqual(left_out, []);

	put(".claude/CLAUDE.md", "y".repeat(50));
	const small = context(home, work, { maxFile: 20, maxAll: 200 });
	assert.equal(small.files[0].text, "y".repeat(20));
	assert.ok(small.left_out[0].endsWith(".claude/CLAUDE.md") && small.left_out.length > 1);
	assert.deepEqual(context(`${home}/none`, `${home}/none`), { files: [], left_out: [] });
});

test("servers come from Aegis and from what a repository has itself, and Aegis goes first", async (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), work = `${home}/work`;
	t.after(() => rmSync(home, { recursive: true }));
	const servers = (...names) => JSON.stringify({ mcpServers: Object.fromEntries(names.map((n) => [n, { command: n }])) });
	const both = (command) => JSON.stringify({ mcpServers: { [command]: { command }, everywhere: { command }, both: { command } } });
	writeFileSync(`${home}/.claude.json`, servers("everywhere", "clankyard", "bad name"));
	for (const [repo, name] of [["a/own", "own"], ["b/given", "given"]]) {
		mkdirSync(`${work}/${repo}`, { recursive: true });
		await run("git", ["init", "-q", `${work}/${repo}`]);
		writeFileSync(`${work}/${repo}/.mcp.json`, both(name));
	}
	await run("git", ["-C", `${work}/a/own`, "add", ".mcp.json"]);
	const found = await delivered(home, work);
	assert.deepEqual(Object.fromEntries(Object.entries(found).map(([name, s]) => [name, s.command])), { everywhere: "everywhere", given: "given", both: "given", own: "own" });
	assert.deepEqual(await delivered(`${home}/none`, `${home}/none`), {});
});

test("a server gets the keys it asks for, and says which are missing", () => {
	const keys = { KEY: "a$&b", ORG: "acme" };
	assert.deepEqual(fill({ type: "http", url: "https://x/${ORG}", headers: { Authorization: "Bearer ${KEY}" } }, keys), { server: { type: "http", url: "https://x/acme", headers: { Authorization: "Bearer a$&b" } }, missing: [] });
	assert.deepEqual(fill({ command: "npx", args: ["--key=${KEY}", "${KEY}${ORG:-no}", "${MODE:-fast}"], env: { A: "${GONE}", B: "$KEY", C: "${GONE}", D: "${PATH}" } }, keys), {
		server: { command: "npx", args: ["--key=a$&b", "a$&bacme", "fast"], env: { A: "${GONE}", B: "$KEY", C: "${GONE}", D: "${PATH}" } }, missing: ["GONE"],
	});
	// An older relay sends none, and a name of JavaScript itself is no key.
	assert.deepEqual(fill({ url: "${toString}" }), { server: { url: "${toString}" }, missing: ["toString"] });
});

test("a server that answers works, and another says why not", async (t) => {
	const answer = `read line; echo starting; [ "$KEY" = good ] && echo '{"jsonrpc":"2.0","id":1,"result":{}}' && sleep 30; echo "wrong key" >&2; exit 3`;
	const command = { command: "bash", args: ["-c", answer] };
	assert.equal(await checkServer({ ...command, env: { KEY: "good" } }), "");
	assert.match(await checkServer(command), /code 3. wrong key/);
	assert.match(await checkServer({ command: "no-such-command" }), /ENOENT/);
	assert.match(await checkServer({ command: "sleep", args: ["30"] }, 200), /in time/);

	const http = createServer((req, res) => res.writeHead(req.headers.authorization === "Bearer good" ? 200 : 401).end("{}")).listen(0);
	t.after(() => http.close());
	await once(http, "listening");
	const url = `http://127.0.0.1:${http.address().port}`;
	assert.equal(await checkServer({ url, headers: { Authorization: "Bearer good" } }), "");
	assert.equal(await checkServer({ url }), "It answered 401");
});

// It writes to /etc, so it needs root: CI has that.
test("a session that is turned off stops Claude, and starts it again when it is on", { skip: process.getuid() !== 0, timeout: 60_000 }, async (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), log = `${home}/log`;
	mkdirSync(`${home}/bin`);
	mkdirSync("/etc/claude-code", { recursive: true });
	writeFileSync(`${home}/bin/claude`, `#!/bin/bash\n[ "$1" = auth ] && echo '{}' && exit\necho start >>${log}\ntrap 'echo stop >>${log}; exit' TERM\nwhile :; do sleep 0.1; done\n`, { mode: 0o755 });
	let off = false, polls = 0;
	const relay = createServer((req, res) => {
		if (req.url === "/poll") polls++;
		res.end(JSON.stringify(req.url === "/poll" ? { reload: "", aegisKeyId: "", gitId: "", mcpId: "", harness: "claude-code", instructionsId: "5", ...(off && { off }) } : req.url === "/instructions" ? { text: "from the page" } : {}));
	}).listen(0);
	await once(relay, "listening");
	const env = { ...process.env, HOME: home, PATH: `${home}/bin:${process.env.PATH}`, CLANKYARD_KIND: "remote", CLANKYARD_URL: `http://127.0.0.1:${relay.address().port}` };
	const runner = spawn(process.execPath, [`${import.meta.dirname}/runner.mjs`], { cwd: home, env, stdio: "ignore" });
	t.after(() => {
		runner.kill("SIGKILL");
		relay.close();
		relay.closeAllConnections();
		rmSync(home, { recursive: true });
	});
	const until = async (want) => {
		while ((existsSync(log) ? readFileSync(log, "utf8") : "") !== want) await sleep(100);
	};
	await until("start\n");
	assert.equal(readFileSync(`${home}/.claude/CLAUDE.md`, "utf8"), "from the page");
	off = true;
	await until("start\nstop\n");
	// It goes on asking, and starts nothing meanwhile.
	const asked = polls;
	while (polls < asked + 2) await sleep(100);
	off = false;
	await until("start\nstop\nstart\n");
});

test("a turn names a model only when one was chosen", () => {
	const args = (more) => harnesses["claude-code"].command({ system: "rules", session: "id", ...more })[1].join(" ");
	assert.ok(!args({ model: "" }).includes("--model") && args({ model: "" }).endsWith("--session-id id"));
	assert.ok(args({ model: "haiku", resume: true }).endsWith("--model haiku --resume id"));
});

test("a turn runs on the model it came with, and one for an unknown harness fails", { timeout: 60_000 }, async (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), log = `${home}/log`;
	mkdirSync(`${home}/bin`);
	writeFileSync(`${home}/bin/claude`, `#!/bin/bash\n[ "$1" = auth ] && echo '{}' && exit\necho "$@" >>${log}\necho '{"type":"result","result":"hi"}'\n`, { mode: 0o755 });
	const idle = { reload: "", gitId: "", mcpId: "", holds: true };
	const work = ["claude-code", "nope"].map((harness, i) => ({ turn: `t${i}`, epoch: "1", prompt: "x", system: "rules", harness, model: "haiku" }));
	const ended = [], asked = [];
	let endedAt = 0, gap;
	const relay = createServer(async (req, res) => {
		let body = "";
		for await (const part of req) body += part;
		body = JSON.parse(body || "{}");
		if (req.url === "/done") endedAt = ended.push(body) && Date.now();
		if (req.url === "/poll" && !body.turn) {
			asked.push(body);
			if (ended.length === 1) gap ??= Date.now() - endedAt;
		}
		res.end(JSON.stringify(req.url === "/poll" ? { ...idle, ...(!body.turn && asked.length > 1 && work[ended.length]) } : {}));
	}).listen(0);
	await once(relay, "listening");
	const env = { ...process.env, HOME: home, PATH: `${home}/bin:${process.env.PATH}`, CLANKYARD_KIND: "", CLANKYARD_URL: `http://127.0.0.1:${relay.address().port}` };
	// Two hours pass as soon as the turn runs: however long one takes, its end must reach the relay.
	const later = `import { existsSync } from "node:fs"; const now = Date.now; Date.now = () => now() + (existsSync(${JSON.stringify(log)}) ? 7_200_000 : 0);`;
	const runner = spawn(process.execPath, ["--import", `data:text/javascript,${encodeURIComponent(later)}`, `${import.meta.dirname}/runner.mjs`], { cwd: home, env, stdio: "ignore" });
	t.after(() => {
		runner.kill("SIGKILL");
		relay.close();
		relay.closeAllConnections();
		rmSync(home, { recursive: true });
	});
	while (ended.length < 2) await sleep(100);
	assert.deepEqual(asked[0].harnesses, process.env.CLANKYARD_HARNESSES?.split(",") ?? Object.keys(harnesses));
	// It says what it heard last, so the relay can wait with the same answer, and asks again right after a turn.
	assert.deepEqual([asked[0].known, asked[1].known, asked[2].known], [undefined, idle, undefined]);
	assert.ok(gap < 1500, `${gap} ms`);
	assert.equal(ended[0].result, "hi");
	assert.match(readFileSync(log, "utf8"), /^-p .*--model haiku --session-id \S+\n$/);
	assert.match(ended[1].error, /nope is not in this container/);
});

test("a turn uses the login that the relay names, and Codex signs in and out when somebody asks", { timeout: 60_000 }, async (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), log = `${home}/log`, folder = `${home}/.clankyard/codex`;
	mkdirSync(`${home}/bin`);
	writeFileSync(`${home}/bin/claude`, `#!/bin/bash\n[ "$1" = auth ] && echo '{}' && exit\necho "$CLAUDE_CODE_OAUTH_TOKEN" >>${log}\necho '{"type":"result","result":"hi"}'\n`, { mode: 0o755 });
	// As 0.180.0 prints it.
	const printed = "Follow these steps to sign in with ChatGPT using device code authorization:\\n\\n1. Open this link\\n   \\e[94mhttps://auth.openai.com/codex/device\\e[0m\\n\\n2. Enter this one-time code \\e[90m(expires in 15 minutes)\\e[0m\\n   \\e[94mAB12-CD34E\\e[0m\\n";
	writeFileSync(`${home}/bin/codex`, `#!/bin/bash\n[ "$*" = "login --device-auth" ] || { echo "$CODEX_API_KEY" >>${log}; echo '{"type":"item.completed","item":{"type":"agent_message","text":"hi"}}'; echo '{"type":"turn.completed"}'; exit; }\nprintf '${printed}'\nsleep 1\necho '{}' >"$CODEX_HOME/auth.json"\n`, { mode: 0o755 });
	const turn = (id, more) => ({ turn: id, epoch: "1", prompt: "x", system: "", harness: "claude-code", model: "", loginId: "1", ...more });
	// The last one fails, and only another login ends the wait of a minute after it.
	const work = [turn("t0", { harness: "codex" }), turn("t1"), { signIn: "in", loginId: "2", harness: "codex" }, { signIn: "out", loginId: "3", harness: "codex" }, turn("t2", { harness: "nope" }), {}];
	const said = [], known = [];
	let step = 0, wasThere, endedAt, wait;
	const relay = createServer(async (req, res) => {
		let body = "";
		for await (const part of req) body += part;
		body = JSON.parse(body || "{}");
		let answer = {};
		if (req.url === "/login") answer = { env: { CODEX_API_KEY: "anas" } };
		if (req.url === "/done") step++, (endedAt = Date.now());
		if (req.url === "/sign-in") {
			said.push(body);
			if (body.done) step++;
		}
		if (req.url === "/poll") {
			if (!body.turn) known[step] = body.signedIn;
			if (!body.turn && step === 3) {
				wasThere = existsSync(`${folder}/auth.json`);
				writeFileSync(`${folder}/history`, "");
			}
			if (!body.turn && step === 5) wait ??= Date.now() - endedAt;
			answer = body.turn ? { loginId: step === 5 ? "new" : work[step].loginId, signIn: work[step].signIn } : { reload: "", holds: step < 5, ...work[step] };
		}
		res.end(JSON.stringify(answer));
	}).listen(0);
	await once(relay, "listening");
	const env = { ...process.env, HOME: home, PATH: `${home}/bin:${process.env.PATH}`, CLANKYARD_KIND: "", CLANKYARD_HARNESSES: "claude-code,codex", CLAUDE_CODE_OAUTH_TOKEN: "its own", CLANKYARD_URL: `http://127.0.0.1:${relay.address().port}` };
	const runner = spawn(process.execPath, [`${import.meta.dirname}/runner.mjs`], { cwd: home, env, stdio: "ignore" });
	t.after(() => {
		runner.kill("SIGKILL");
		relay.close();
		relay.closeAllConnections();
		rmSync(home, { recursive: true });
	});
	while (wait === undefined) await sleep(50);
	assert.equal(readFileSync(log, "utf8"), "anas\nits own\n", "the relay names no login for Claude");
	assert.deepEqual(said, [{ id: "2", code: "AB12-CD34E" }, { id: "2", done: true, error: "" }, { id: "3", done: true, error: "" }]);
	assert.deepEqual([known[2], known[3], known[4]], [[], ["codex"], []]);
	assert.deepEqual([wasThere, existsSync(`${folder}/auth.json`), existsSync(`${folder}/history`)], [true, false, true]);
	assert.ok(wait < 10_000, `${wait} ms`);
});

test("Claude signs in with a code from the page, and until it signs out it does not use the token of the install", { timeout: 60_000 }, async (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), log = `${home}/log`;
	mkdirSync(`${home}/bin`);
	writeFileSync(`${home}/bin/claude`, `#!/bin/bash
[ "$2" = status ] && { [ -e ~/.claude/.credentials.json ] && [ -z "$CLAUDE_CODE_OAUTH_TOKEN" ] && echo '{"email":"sam@example.com"}'; exit; }
if [ "$2" = login ]; then
	echo "If the browser didn't open, visit:"; echo "https://claude.ai/oauth/authorize?z-1_a"; printf 'Paste code here if prompted > '
	read -r code; [ "$code" = "one#two" ] || { echo "Couldn't log in: wrong" >&2; exit 1; }
	mkdir -p ~/.claude; echo '{}' >~/.claude/.credentials.json; exit
fi
echo "token=$CLAUDE_CODE_OAUTH_TOKEN connectors=$ENABLE_CLAUDEAI_MCP_SERVERS" >>${log}; echo '{"type":"result","result":"hi"}'
`, { mode: 0o755 });
	const turn = (id) => ({ turn: id, epoch: "1", prompt: "x", system: "", harness: "claude-code", model: "" });
	const work = [{ signIn: "in", loginId: "1" }, { signIn: "in", loginId: "2" }, turn("t0"), { signIn: "out", loginId: "3" }, turn("t1"), {}];
	const said = [], polled = [];
	let step = 0, url = false;
	const relay = createServer(async (req, res) => {
		let body = "";
		for await (const part of req) body += part;
		body = JSON.parse(body || "{}");
		let answer = {};
		if (req.url === "/done") step++;
		if (req.url === "/sign-in") {
			said.push(body);
			url = !!body.url;
			if (body.done) step++;
		}
		if (req.url === "/poll") {
			if (!body.turn) polled[step] = body;
			answer = { ...work[step], reload: "", holds: true, ...(body.turn && url && { signPaste: step ? "one#two" : "bad#code" }) };
		}
		res.end(JSON.stringify(answer));
	}).listen(0);
	await once(relay, "listening");
	const env = { ...process.env, HOME: home, PATH: `${home}/bin:${process.env.PATH}`, CLANKYARD_KIND: "", CLANKYARD_HARNESSES: "claude-code,pi", CLAUDE_CODE_OAUTH_TOKEN: "its own", CLANKYARD_URL: `http://127.0.0.1:${relay.address().port}` };
	const runner = spawn(process.execPath, [`${import.meta.dirname}/runner.mjs`], { cwd: home, env, stdio: "ignore" });
	t.after(() => {
		runner.kill("SIGKILL");
		relay.close();
		relay.closeAllConnections();
		rmSync(home, { recursive: true });
	});
	while (!polled[5]) await sleep(50);
	const open = "https://claude.ai/oauth/authorize?z-1_a";
	assert.deepEqual(said, [{ id: "1", url: open }, { id: "1", done: true, error: "The login did not finish. Couldn't log in: wrong" }, { id: "2", url: open }, { id: "2", done: true, error: "" }, { id: "3", done: true, error: "" }]);
	assert.equal(readFileSync(log, "utf8"), "token= connectors=false\ntoken=its own connectors=\n");
	assert.deepEqual([polled[0].signedIn, polled[0].given], [[], true], "the page hears of the token, not what it is");
	assert.deepEqual([polled[0].signsIn, polled[2].signedIn, polled[2].account, polled[4].signedIn, polled[4].account], [["claude-code"], ["claude-code"], "sam@example.com", [], ""]);
});

test("the notice of new messages reaches the agent, and not its subagents", async (t) => {
	let asked = 0, text = "2 came";
	const relay = createServer((req, res) => {
		asked += req.method === "POST" && req.url === "/notice";
		res.end(JSON.stringify({ text }));
	}).listen(0);
	await once(relay, "listening");
	process.env.CLANKYARD_URL = `http://127.0.0.1:${relay.address().port}`;
	t.after(() => {
		delete process.env.CLANKYARD_URL;
		relay.close();
	});
	const hook = async (input, ...harness) => (await run("bash", [`${import.meta.dirname}/clankyard-notice.sh`, ...harness], { input: JSON.stringify(input) })).stdout.trim();
	assert.deepEqual(JSON.parse(await hook({ tool_name: "Bash" })), { hookSpecificOutput: { hookEventName: "PostToolUse", additionalContext: "2 came" } });
	assert.equal(await hook({ tool_name: "Bash", agent_id: "x" }), "");
	assert.equal(asked, 1);
	assert.deepEqual(JSON.parse(await hook({ toolName: "bash" }, "copilot")), { additionalContext: "2 came" });
	assert.deepEqual(JSON.parse(await hook({ conversationId: "a", rootConversationId: "a" }, "antigravity")), { injectSteps: [{ systemMessage: { systemMessage: "2 came" } }] });
	assert.equal(await hook({ conversationId: "b", rootConversationId: "a" }, "antigravity"), "");
	text = "";
	assert.equal(await hook({ tool_name: "Bash" }), "");
});

const others = Object.keys(harnesses).filter((h) => h !== "claude-code");

test("each harness gets only the servers it is given, in a folder of its own, with what Aegis delivered", async (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`);
	t.after(() => rmSync(home, { recursive: true }));
	const servers = {
		clankyard: { type: "http", url: "http://10.77.0.1:8000/mcp" },
		mine: { command: "bash", args: ["-c", 'echo "hi"'], env: { KEY: "a=b" } },
		web: { type: "http", url: "https://x.example", headers: { Authorization: "Bearer z" } },
	};
	for (const id of others) {
		const { instructions, mcp, env, command, input } = harnesses[id], folder = `${home}/.clankyard/${id}`;
		// What Aegis put in the normal place, with a server that nobody switched on.
		mkdirSync(`${home}/${instructions}`.replace(/\/[^/]*$/, ""), { recursive: true });
		writeFileSync(`${home}/${instructions}`, `for ${id}`);
		mkdirSync(`${home}/${mcp.home}`.replace(/\/[^/]*$/, ""), { recursive: true });
		writeFileSync(`${home}/${mcp.home}`, mcp.home.endsWith(".toml") ? '[mcp_servers.off]\nurl = "https://off"\nhttp_headers = { A = "b" }\n' : '{"mcpServers":{"off":{"url":"https://off","headers":{"A":"b"}}}}');
		assert.deepEqual(await delivered(home, `${home}/none`, id), { off: { type: "http", url: "https://off", headers: { A: "b" } } }, id);

		const asked = { folder, system: "my rules", session: "ID", prompt: "hello", servers, login: { env: { X: "1" } } };
		prepare(id, home, asked);
		prepare(id, home, asked); // a second turn finds everything there
		const file = { codex: "config.toml", copilot: "mcp-config.json", cursor: "config.toml", antigravity: ".gemini/config/mcp_config.json", pi: "mcp.json" }[id];
		// Read back the way `delivered` does, so a value that is written wrongly shows.
		const all = JSON.parse((await run("python3", ["-Ic", "import json, sys, tomllib; t = sys.stdin.read(); print(json.dumps(tomllib.loads(t) if sys.argv[1] == 'toml' else json.loads(t)))", file.split(".").at(-1)], { input: readFileSync(`${folder}/${file}`) })).stdout);
		const got = all.mcpServers ?? all.mcp_servers;
		assert.deepEqual(Object.keys(got), ["clankyard", "mine", "web"], id);
		assert.deepEqual([got.mine.args, got.mine.env, (got.web.headers ?? got.web.http_headers).Authorization, got.web.url ?? got.web.serverUrl], [servers.mine.args, servers.mine.env, "Bearer z", "https://x.example"], id);
		assert.equal(statSync(`${folder}/${file}`).mode & 0o777, 0o600);

		const linked = { codex: "AGENTS.md", copilot: "copilot-instructions.md", cursor: "AGENTS.md", antigravity: ".gemini/GEMINI.md", pi: "AGENTS.md" }[id];
		assert.equal(readFileSync(`${folder}/${linked}`, "utf8"), id === "copilot" ? "my rules\n\nfor copilot" : `for ${id}`);
		assert.equal(readFileSync(`${home}/${instructions}`, "utf8"), `for ${id}`, "what Aegis wrote stays as it was");
		assert.ok(Object.values(env(folder)).some((v) => v.startsWith(folder)), id);

		// The rules and the prompt arrive, one way or another.
		const [, args] = command(asked);
		const places = [args.join(" "), ...["copilot-instructions.md", ".gemini/config/AGENTS.md", "prompt.txt"].filter((f) => existsSync(`${folder}/${f}`)).map((f) => readFileSync(`${folder}/${f}`, "utf8")), input?.("hello") ?? "hello"].join("\n");
		assert.ok(places.includes("my rules") && places.includes("hello"), id);
		assert.ok(!args.includes("--model") && !args.includes("-m"));
		assert.ok(id === "pi" || command({ ...asked, model: "m1" })[1].includes("m1"), id);
		assert.notDeepEqual(command({ ...asked, resume: true })[1], id === "copilot" || id === "pi" ? [] : args);
	}
});

test("Pi uses the provider or the server that it is given", (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), folder = `${home}/.clankyard/pi`;
	t.after(() => rmSync(home, { recursive: true }));
	const turn = (server) => {
		const asked = { folder, system: "", session: "ID", servers: {}, login: { server } };
		prepare("pi", home, asked);
		return harnesses.pi.command(asked)[1].slice(-4).join(" ");
	};
	const read = (name) => JSON.parse(readFileSync(`${folder}/${name}`, "utf8"));
	assert.equal(turn({ provider: "", url: "http://h:1/v1", key: "", model: "q:1" }), "--provider own --model q:1");
	assert.equal(read("models.json").providers.own.baseUrl, "http://h:1/v1");
	assert.equal(turn({ provider: "openrouter", url: "", key: "k", model: "a/b" }), "--provider openrouter --model a/b");
	assert.deepEqual(read("auth.json"), { openrouter: { type: "api_key", key: "k" } });
	assert.deepEqual(read("models.json"), { providers: {} });
});

// Errors and lost conversations as the real programs gave them on 2026-12-29; replies as they gave them with a stand-in for the model.
test("what each harness says it did, and how it ended", () => {
	const lines = (...all) => all.map((l) => JSON.stringify(l)).join("\n");
	const cases = {
		codex: {
			good: [{ type: "thread.started", thread_id: "T" }, { type: "item.started", item: { type: "command_execution", command: "ls" } }, { type: "item.completed", item: { type: "command_execution", aggregated_output: "a", exit_code: 1 } }, { type: "item.completed", item: { type: "agent_message", text: "hi" } }, { type: "turn.completed" }],
			steps: ["tool Shell ls", "error  a", "text  hi"], session: "T",
			bad: { code: 1, stdout: lines({ type: "error", message: "Reconnecting... 1/5" }, { type: "turn.failed", error: { message: "401 wrong key" } }), stderr: "noise" }, says: "401 wrong key",
			gone: { code: 1, stdout: "", stderr: "Error: thread/resume: thread/resume failed: no rollout found for thread id 1 (code -32600)" },
		},
		copilot: {
			good: [{ type: "assistant.reasoning", data: { content: "Hm" } }, { type: "tool.execution_start", data: { toolName: "bash", arguments: { command: "ls" } } }, { type: "tool.execution_complete", data: { success: true, result: { content: "a" } } }, { type: "assistant.message", data: { content: "hi" } }, { type: "assistant.message", agentId: "sub", data: { content: "of a subagent" } }, { type: "result", exitCode: 0 }],
			steps: ["thinking  Hm", "tool bash ls", "result  a", "text  hi", "text  of a subagent"],
			bad: { code: 1, stdout: lines({ type: "result", exitCode: 1 }), stderr: "Error: No authentication information found." }, says: "Error: No authentication information found.",
		},
		cursor: {
			good: [{ type: "tool_call", subtype: "started", tool_call: { shellToolCall: { args: { command: "ls" } } } }, { type: "tool_call", subtype: "completed", tool_call: { shellToolCall: { result: { success: { stdout: "a" } } } } }, { type: "assistant", message: { content: [{ type: "text", text: "hi" }] } }, { type: "result", is_error: false, result: "hi" }],
			steps: ["tool shell ls", "result  a", "text  hi"],
			bad: { code: 1, stdout: "", stderr: "Error: Not signed in." }, says: "Error: Not signed in.",
			gone: { code: 1, stdout: "", stderr: "Error: No session found with ID: 1. Sessions saved to the session registry weren't searched" },
		},
		antigravity: {
			good: [{ event: "init", conversation_id: "T" }, { event: "step_update", step_update: { state: "ACTIVE", step_type: "tool", tool_name: "run_command", tool_info: { parameters: { command: "ls" } } } }, { event: "step_update", step_update: { state: "ERROR", step_type: "tool", tool_name: "run_command", tool_info: { error: { message: "a" } } } }, { event: "step_update", step_update: { state: "DONE", step_type: "agent_response", text_delta: "hi" } }, { event: "result", result: { status: "SUCCESS", response: "hi", conversation_id: "T" } }],
			steps: ["tool run_command ls", "error  a", "text  hi"], session: "T",
			bad: { code: 3, stdout: lines({ event: "result", result: { status: "ERROR", error: "API key not valid." } }), stderr: "x" }, says: "API key not valid.",
			gone: { code: 1, stdout: lines({ event: "result", result: { status: "ERROR", error: 'conversation "1" not found' } }), stderr: "" },
		},
		pi: {
			good: [{ type: "message_end", message: { role: "assistant", content: [{ type: "thinking", thinking: "Hm" }, { type: "toolCall", name: "bash", arguments: { command: "ls" } }], stopReason: "toolUse" } }, { type: "message_end", message: { role: "toolResult", content: [{ type: "text", text: "a" }], isError: false } }, { type: "message_end", message: { role: "assistant", content: [{ type: "text", text: "hi" }], stopReason: "stop" } }],
			steps: ["thinking  Hm", "tool bash ls", "result  a", "text  hi"],
			bad: { code: 0, stdout: lines({ type: "message_end", message: { role: "assistant", content: [], stopReason: "error", errorMessage: "404 no model" } }), stderr: "" }, says: "404 no model",
		},
	};
	assert.deepEqual(Object.keys(cases), others);
	for (const [id, { good, steps: want, session, bad, says, gone }] of Object.entries(cases)) {
		const runs = harnesses[id], done = runs.outcome({ code: 0, stdout: lines(...good), stderr: "" });
		assert.equal(done.result, "hi", id);
		assert.equal(done.session, session, id);
		assert.deepEqual(good.flatMap((l) => runs.steps(JSON.stringify(l))).map((s) => `${s.kind} ${s.name} ${s.text}`), want, id);
		assert.deepEqual([runs.outcome(bad).error, !!runs.outcome(bad).sessionGone], [says, false], id);
		if (gone) assert.equal(runs.outcome(gone).sessionGone, true, id);
		assert.match(runs.outcome({ code: 137, stdout: "", stderr: "" }).error, /137/);
		assert.deepEqual(runs.steps("not json"), []);
	}
});

test("instructions from the page move with the harness, and what somebody else wrote is copied first", (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), claude = `${home}/.claude/CLAUDE.md`, codex = `${home}/.codex/AGENTS.md`;
	t.after(() => rmSync(home, { recursive: true }));
	const read = (file) => (existsSync(file) ? readFileSync(file, "utf8") : undefined);
	mkdirSync(`${home}/.claude`);
	writeFileSync(claude, "by hand");
	let last = putInstructions(home, "claude-code", "one");
	assert.deepEqual([read(claude), read(`${claude}.bak`)], ["one", "by hand"]);
	last = putInstructions(home, "claude-code", "two", last);
	assert.equal(read(`${claude}.bak`), "by hand", "its own text needs no copy");
	last = putInstructions(home, "codex", "two", last);
	assert.deepEqual([read(claude), read(codex)], [undefined, "two"]);
	writeFileSync(codex, "the agent changed it");
	last = putInstructions(home, "codex", "", last);
	assert.deepEqual([read(codex), read(`${codex}.bak`)], [undefined, "the agent changed it"]);
});

test("an agent that gets other work begins clean, and nothing that is nowhere else is lost", async (t) => {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), work = `${home}/w`, before = process.env.HOME;
	process.env.HOME = home;
	t.after(() => {
		process.env.HOME = before;
		rmSync(home, { recursive: true });
	});
	const server = `${home}/server.git`, git = (...args) => run("git", ["-c", "user.name=A", "-c", "user.email=a@example.com", ...args]);
	await git("init", "-q", "--bare", server);
	await git("clone", "-q", server, `${home}/first`);
	await git("-C", `${home}/first`, "commit", "-q", "--allow-empty", "-m", "x");
	await git("-C", `${home}/first`, "push", "-q", "origin", "HEAD");
	for (const name of ["acme/done", "acme/busy"]) await git("clone", "-q", server, `${work}/${name}`);
	for (const [file, text] of Object.entries({
		"w/acme/busy/new.txt": "mine", "w/acme/busy/CLAUDE.md": "x", "w/notes.md": "loose", "w/project/real.txt": "the owner's", ".claude/projects/-work/memory/MEMORY.md": "old team",
		".claude/CLAUDE.md": "old role", ".claude/skills/a/SKILL.md": "s", ".claude/.credentials.json": "login", ".codex/AGENTS.md": "old", ".clankyard/codex/auth.json": "login", ".config/aegis.json": "key",
		".claude.json": '{"oauthAccount":1,"mcpServers":{"old":{}}}',
	})) {
		mkdirSync(`${home}/${file}`.replace(/\/[^/]*$/, ""), { recursive: true });
		writeFileSync(`${home}/${file}`, text);
	}
	await setAside(home, work, 1);
	const there = (...files) => files.map((f) => existsSync(`${home}/${f}`));
	assert.deepEqual(there("w/acme", "w/notes.md", ".claude/projects", ".claude/CLAUDE.md", ".claude/skills", ".codex/AGENTS.md", ".config/aegis.json", "w/.earlier/1/all/files/acme/done"), Array(8).fill(false));
	assert.deepEqual(there("w/project/real.txt", ".claude/.credentials.json", ".clankyard/codex/auth.json", "w/.earlier/1/all/files/acme/busy/new.txt", "w/.earlier/1/all/files/notes.md", ".earlier/1/.claude/projects/-work/memory/MEMORY.md"), Array(6).fill(true));
	assert.deepEqual(JSON.parse(readFileSync(`${home}/.claude.json`, "utf8")), { oauthAccount: 1 });
	assert.deepEqual(context(home, work).files, [], "the next team reads none of it");
	await setAside(home, work, 2);
	assert.ok(existsSync(`${work}/.earlier/1/all/files/notes.md`), "again changes nothing");
});
