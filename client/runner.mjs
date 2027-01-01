// Asks the relay for work and runs each batch of messages as one turn of the same conversation. How each harness is run is in harnesses.mjs.
// A remote agent has no turns: there it keeps Claude's Remote Control running, for the person who signed in.
// The relay writes the prompts and decides everything; this only carries them out.
import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { closeSync, copyFileSync, existsSync, fstatSync, mkdirSync, openSync, readdirSync, readFileSync, readSync, realpathSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { createInterface } from "node:readline/promises";
import { setTimeout as sleep } from "node:timers/promises";
import { DEFAULT_HARNESS, folderOf, harnesses, prepare } from "./harnesses.mjs";

const POLL_MS = 3000;
const UNREACHABLE_MS = 5 * 60_000;
const SERVER_RETRY_MS = 15_000;
const LOGIN_CHECK_MS = 10 * 60_000;
const SYNC_RETRY_MS = 5 * 60_000;
const CONTEXT_MS = 60_000;
const CLONE_MS = 10 * 60_000;
const SIGN_IN_MS = 15 * 60_000; // the code lasts as long
const SERVER_START_MS = 90_000; // the first time, npx downloads it
const RENEW = 75; // launcher.mjs then fetches the relay's runner
const NOT_MANAGED = /not managing this machine/;
/** What was put in this image. */
const installed = process.env.CLANKYARD_HARNESSES?.split(",") ?? Object.keys(harnesses);
const OLD_REPOSITORY = "/agents-radio.git"; // on whichever server
const relay = process.env.CLANKYARD_URL ?? "http://10.77.0.1:8000";
const stateFile = `${process.env.HOME}/.clankyard.json`;
const shared = process.env.CLANKYARD_SHARED
	? `\n\nThe folder /work/project is ${process.env.CLANKYARD_SHARED} on the machine you run on: the owner's real files, not a copy. Never delete or overwrite work there that you were not asked to change.`
	: "";
const relayServer = { type: "http", url: `${relay}/mcp` };
const session = process.env.CLANKYARD_KIND === "remote";

/** Runs a command to its end. `signal` stops it together with everything it started. `line` gets each line as it comes. `talk` gets its input, which then stays open. */
export function run(cmd, args, { input = "", signal, timeout, line, env, talk } = {}) {
	return new Promise((resolve) => {
		const child = spawn(cmd, args, { detached: true, env: { ...process.env, ...env } });
		let stdout = "", stderr = "", rest = "";
		child.stdout.setEncoding("utf8"); // a character can come in two pieces
		child.stdout.on("data", (d) => {
			stdout += d;
			if (!line) return;
			const lines = (rest + d).split("\n");
			rest = lines.pop();
			lines.forEach(line);
		});
		child.stderr.on("data", (d) => (stderr += d));
		const kill = (sig) => {
			try {
				process.kill(-child.pid, sig);
			} catch {} // already gone
		};
		let force;
		const stop = () => {
			kill("SIGTERM");
			force = setTimeout(kill, 10_000, "SIGKILL");
		};
		signal?.addEventListener("abort", stop, { once: true });
		const timer = timeout && setTimeout(stop, timeout);
		const end = (code) => {
			clearTimeout(timer);
			clearTimeout(force);
			signal?.removeEventListener("abort", stop);
			if (signal?.aborted) kill("SIGKILL"); // what ignored the SIGTERM
			resolve({ code, stdout, stderr });
		};
		child.on("error", (e) => {
			stderr += e.message;
			end(-1);
		});
		child.on("close", end);
		child.stdin.on("error", () => {});
		if (talk) talk(child.stdin);
		else child.stdin.end(input);
	});
}

/** The harnesses with a login of their own here. */
export const signedIn = () => Object.keys(harnesses).filter((h) => existsSync(`${folderOf(h)}/signed-in`));

/**
 * What somebody needs to sign in, from what the program printed so far: the code of `codex login --device-auth` (checked on 0.180.0), or the
 * address of `claude auth login` (checked on 2.1.358).
 */
export function signInStep(said) {
	const plain = said.replace(/\x1b\[[0-9;]*m/g, "");
	const code = plain.match(/^\s*([A-Z0-9]{4}-[A-Z0-9]{4,6})\s*$/m)?.[1], url = plain.match(/^\s*(https:\/\/claude\.ai\/oauth\/authorize\?\S+)\s*$/m)?.[1];
	return code ? { code } : url && { url };
}

/** The email address in what `claude auth status` prints, or "" when it names none. */
export function account(status) {
	try {
		return JSON.parse(status).email ?? "";
	} catch {
		return "";
	}
}

/**
 * ~/.claude.json with the two questions answered that `claude remote-control` asks on a terminal. The install command told the person.
 * shortcut: these keys are internal to Claude Code (checked on 2.1.358), check them again when CLAUDE_VERSION changes.
 */
export function remoteConfig(config, folder) {
	const projects = { ...config.projects, [folder]: { ...config.projects?.[folder], hasTrustDialogAccepted: true } };
	return { ...config, remoteDialogSeen: true, projects };
}

/**
 * Until 2026-12-26 the work folder posed as this project's repository, and Aegis wrote the project's notes for developers there.
 * shortcut: can go once no container from before that date is left.
 */
export async function cleanFolder(folder) {
	const git = (...args) => run("git", ["-C", folder, ...args]);
	if (!(await git("remote", "get-url", "origin")).stdout.trim().endsWith(OLD_REPOSITORY)) return;
	await git("remote", "remove", "origin");
	const committed = (await git("rev-parse", "--verify", "-q", "HEAD")).code === 0;
	for (const name of ["CLAUDE.md", ".claude", ...(committed ? [] : [".git"])]) rmSync(`${folder}/${name}`, { recursive: true, force: true });
}

/** Why a clone cannot be deleted: something in it is nowhere else. "" when it can. */
async function unsaved(folder) {
	const git = async (...args) => {
		const { code, stdout } = await run("git", ["-C", folder, ...args], { timeout: 60_000 });
		if (code) throw new Error(`git ${args[0]} failed`);
		return stdout.split("\0").filter(Boolean);
	};
	try {
		// Aegis names what it writes in this file, also what the repository tracks.
		const exclude = `${folder}/.git/info/exclude`;
		const managed = existsSync(exclude) ? await git("ls-files", "-ciz", `--exclude-from=${exclude}`) : [];
		const changed = [...(await git("diff", "--name-only", "-z", "HEAD")), ...(await git("ls-files", "-oz", "--exclude-standard"))];
		if (changed.some((file) => !managed.includes(file))) return "it has changes that are not committed";
		// Every branch and the stash.
		if ((await git("rev-list", "-n", "1", "--exclude=refs/tags/*", "--all", "--not", "--remotes")).length) return "it has commits or a stash that are not pushed";
		return "";
	} catch (e) {
		return `it could not be checked: ${e.message}`;
	}
}

/**
 * Sets up the key and the identity for git, clones what is missing under `work`, and removes the clones in `gone`. Never touches another clone that is there.
 * Returns what went wrong, or "".
 */
export async function setUpGit({ key, name, email, repos, gone = [] }, home, work) {
	const file = `${home}/.ssh/clankyard`;
	const config = {
		"core.sshCommand": `ssh -i ${file} -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new -o BatchMode=yes -o LogLevel=ERROR -o ConnectTimeout=15`,
		"gpg.format": "ssh", "user.signingKey": file, "commit.gpgSign": "true", "user.name": name, "user.email": email,
	};
	mkdirSync(`${home}/.ssh`, { recursive: true, mode: 0o700 });
	rmSync(file, { force: true }); // so the new one gets its mode
	if (key) writeFileSync(file, key, { mode: 0o600 });
	for (const [field, value] of Object.entries(config)) {
		const done = await run("git", ["config", "--global", ...(key && value ? [field, value] : ["--unset-all", field])]);
		if (key && value && done.code) return `git config failed: ${done.stderr.trim()}`;
	}
	const problems = [];
	for (const { path } of gone) {
		if (!existsSync(`${work}/${path}/.git`)) continue;
		const why = await unsaved(`${work}/${path}`);
		if (why) problems.push(`Kept the clone of ${path}: ${why}. Give the repository back to go on with it.`);
		else rmSync(`${work}/${path}`, { recursive: true, force: true });
	}
	for (const { url, path } of key ? repos : []) {
		if (existsSync(`${work}/${path}/.git`)) continue;
		const { code, stderr } = await run("git", ["clone", "-q", "--", url, `${work}/${path}`], { timeout: CLONE_MS });
		if (code) problems.push(`Could not clone ${path}: ${stderr.trim().slice(-300) || "it took too long"}`);
	}
	return problems.join("\n");
}

const list = (dir) => {
	try {
		return readdirSync(dir, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1));
	} catch {
		return []; // not there
	}
};
/** Where `setAside` puts what an agent had before. */
const EARLIER = ".earlier";
/** The repositories under `work`, without the shared folder. */
function clones(work, dir = work, depth = 3) {
	return list(dir).flatMap((e) => {
		const path = `${dir}/${e.name}`;
		if (!e.isDirectory() || e.name === "node_modules" || e.name === ".git" || e.name === EARLIER || path === `${work}/project`) return [];
		if (existsSync(`${path}/.git`)) return [path];
		return depth ? clones(work, path, depth - 1) : [];
	});
}

/**
 * Makes the agent ready for other work. Clones with nothing of their own are removed. Everything else of before is set aside, where no harness
 * looks: other clones, loose files, Claude's memory and conversations, and what Aegis and the page delivered. Logins and the shared folder stay.
 */
export async function setAside(home, work, at = Date.now()) {
	for (const clone of clones(work)) if (!(await unsaved(clone))) rmSync(clone, { recursive: true, force: true });
	const move = (root, names, to) => {
		for (const name of names) {
			if (!existsSync(`${root}/${name}`)) continue;
			mkdirSync(dirname(`${to}/${name}`), { recursive: true });
			renameSync(`${root}/${name}`, `${to}/${name}`);
		}
	};
	// This deep, aegis-sync.sh does not find the clones in it.
	move(work, list(work).map((e) => e.name).filter((n) => ![EARLIER, "project"].includes(n)), `${work}/${EARLIER}/${at}/all/files`);
	const delivered = Object.values(harnesses).flatMap(({ reads, mcp }) => [...reads.home, mcp.home]).filter((f) => f !== ".claude.json");
	move(home, [...new Set([".claude/projects", ...delivered])], `${home}/${EARLIER}/${at}`);
	// Claude keeps other things in this one too.
	const config = `${home}/.claude.json`;
	if (existsSync(config)) writeFileSync(config, JSON.stringify({ ...JSON.parse(readFileSync(config, "utf8")), mcpServers: undefined }));
	rmSync(`${home}/.config/aegis.json`, { force: true }); // the key of an account that is gone
}

/** What is in a file of settings, or {} when it is not there or not good. Node reads no TOML, and Python does. */
async function settings(file) {
	try {
		if (!file.endsWith(".toml")) return JSON.parse(readFileSync(file, "utf8"));
		const { stdout } = await run("python3", ["-Ic", "import json, sys, tomllib; print(json.dumps(tomllib.load(sys.stdin.buffer), default=str))"], { input: readFileSync(file) });
		return JSON.parse(stdout);
	} catch {
		return {};
	}
}

/** The MCP servers for a harness from Aegis and from the repositories, by name, in Claude Code's form. Of two with one name, a file that git tracks loses: whoever can push may have written it. */
export async function delivered(home, work, harness = DEFAULT_HARNESS) {
	const { mcp } = harnesses[harness], found = {};
	const add = async (file) => {
		const all = await settings(file);
		for (const [name, server] of Object.entries(all?.mcpServers ?? all?.mcp_servers ?? {})) {
			if (!/^[\w-]{1,64}$/.test(name) || name === "clankyard" || Object.hasOwn(found, name)) continue;
			const { serverUrl, http_headers, ...same } = server ?? {};
			const url = same.url ?? serverUrl, headers = same.headers ?? http_headers;
			if (url || same.command) found[name] = { ...same, ...(url && { type: same.type ?? "http", url }), ...(headers && { headers }) };
		}
	};
	await add(`${home}/${mcp.home}`);
	const tracked = [];
	for (const dir of clones(work)) {
		if ((await run("git", ["-C", dir, "ls-files", "--error-unmatch", mcp.repo])).code === 1) await add(`${dir}/${mcp.repo}`);
		else tracked.push(dir);
	}
	for (const dir of tracked) await add(`${dir}/${mcp.repo}`);
	return found;
}

/**
 * Puts the keys from the page where a server asks for them, as `${NAME}` or `${NAME:-default}`. Returns it with the names that are missing.
 * What the container's environment has is left as it is, for the harness.
 */
export function fill(server, keys = {}) {
	const missing = new Set();
	const text = (s) => s.replace(/\$\{([A-Za-z_]\w*)(?::-([^}]*))?\}/g, (all, name, otherwise) => {
		if (Object.hasOwn(keys, name)) return keys[name];
		if (Object.hasOwn(process.env, name)) return all;
		if (otherwise === undefined) missing.add(name);
		return otherwise ?? all;
	});
	const each = (v) => {
		if (typeof v === "string") return text(v);
		if (Array.isArray(v)) return v.map(each);
		return v && typeof v === "object" ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, each(x)])) : v;
	};
	return { server: each(server), missing: [...missing] };
}

/** Says hello to an MCP server as Claude would. Returns what went wrong, or "". */
export async function checkServer({ url, headers, command, args = [], env }, timeout = SERVER_START_MS) {
	const hello = JSON.stringify({
		jsonrpc: "2.0", id: 1, method: "initialize",
		params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "clankyard", version: "1" } },
	});
	if (url) {
		const sent = { "content-type": "application/json", accept: "application/json, text/event-stream", ...headers };
		try {
			const res = await fetch(url, { method: "POST", headers: sent, body: hello, signal: AbortSignal.timeout(Math.min(timeout, 20_000)) });
			res.body?.cancel().catch(() => {});
			return res.ok ? "" : `It answered ${res.status}`;
		} catch (e) {
			return `No answer: ${e.cause?.message ?? e.message}`;
		}
	}
	return new Promise((resolve) => {
		const child = spawn(command, args, { detached: true, env: { ...process.env, ...env } });
		let out = "", err = "";
		const end = (why) => {
			clearTimeout(timer);
			try {
				process.kill(-child.pid, "SIGKILL");
			} catch {} // already gone
			resolve(why);
		};
		const timer = setTimeout(end, timeout, "No answer in time");
		child.stdout.on("data", (d) => {
			out += d;
			for (const line of out.split("\n").slice(0, -1)) {
				try {
					const said = JSON.parse(line);
					if (said.id === 1) return end(said.error ? `It refused: ${said.error.message}` : "");
				} catch {} // a log line
			}
		});
		child.stderr.on("data", (d) => (err = (err + d).slice(-300)));
		child.on("error", (e) => end(e.message));
		child.on("close", (code) => end(`It stopped with code ${code}. ${err.trim()}`));
		child.stdin.on("error", () => {});
		child.stdin.write(`${hello}\n`);
	});
}

/** For the page. The relay takes the arguments off, which can hold keys. */
const what = ({ url, command, args = [] }) => (url ? String(url).split("?")[0] : [command, ...args].join(" ")).slice(0, 200);

const READABLE = /\.md$|\/agents\/[^/]+\.toml$/;

/**
 * What the agent reads here, for the page: instructions, skills, subagents and its own memory. Only `.md` files, and Codex's subagents,
 * that really are in the folder they are found in: a repository could hold a link to a key.
 */
export function context(home, work, { maxFile = 100_000, maxAll = 500_000, harness = DEFAULT_HARNESS } = {}) {
	const files = [], left = [];
	let size = 0;
	const add = (root, path) => {
		let fd;
		try {
			const real = realpathSync(path);
			if (!READABLE.test(real) || !real.startsWith(`${realpathSync(root)}/`)) return;
			fd = openSync(real, "r");
			const { size: whole } = fstatSync(fd);
			const text = Buffer.alloc(Math.min(whole, maxFile));
			const file = { path, text: text.toString("utf8", 0, readSync(fd, text)) };
			const cost = Buffer.byteLength(JSON.stringify(file));
			if (whole > maxFile || size + cost > maxAll) left.push(path);
			if (size + cost > maxAll) return;
			size += cost;
			files.push(file);
		} catch {
			// not there, or not readable
		} finally {
			if (fd !== undefined) closeSync(fd);
		}
	};
	const walk = (root, dir, depth = 5) => {
		for (const e of list(dir)) {
			if (e.isDirectory() && depth) walk(root, `${dir}/${e.name}`, depth - 1);
			else if (!e.isDirectory()) add(root, `${dir}/${e.name}`);
		}
	};
	const look = (root, dir, paths) => {
		for (const path of paths) READABLE.test(path) ? add(root, `${dir}/${path}`) : walk(root, `${dir}/${path}`);
	};
	const { reads } = harnesses[harness];
	for (const path of reads.home) look(`${home}/${path.split("/")[0]}`, home, [path]);
	if (harness === DEFAULT_HARNESS) for (const e of list(`${home}/.claude/projects`)) walk(`${home}/.claude`, `${home}/.claude/projects/${e.name}/memory`);
	for (const dir of [work, `${work}/project`, ...clones(work)]) look(dir, dir, reads.repo);
	return { files, left_out: left.length > 50 ? [...left.slice(0, 50), `and ${left.length - 50} more`] : left };
}

/**
 * Puts the instructions from the page where a harness reads its own, and takes them away where the last one did. `last` is what this
 * returned before. A file that somebody else wrote or changed is copied first.
 */
export function putInstructions(home, harness, text, last) {
	const file = `${home}/${harnesses[harness].instructions}`;
	const now = (path) => (existsSync(path) ? readFileSync(path, "utf8") : undefined);
	if (last && last.file !== file && now(last.file) === last.text) rmSync(last.file);
	const before = now(file);
	if (before !== undefined && before !== text && !(last?.file === file && before === last.text)) copyFileSync(file, `${file}.bak`);
	mkdirSync(dirname(file), { recursive: true });
	if (text) writeFileSync(file, text);
	else rmSync(file, { force: true });
	return { file, text };
}

/** Whether the relay has another runner than this one. Only launcher.mjs can fetch it. */
const outdated = (work) => !!work?.runner && ![undefined, work.runner].includes(process.env.CLANKYARD_RUNNER);

async function call(method, path, body) {
	const res = await fetch(relay + path, { method, body: body && JSON.stringify(body), signal: AbortSignal.timeout(20_000) });
	if (!res.ok) throw new Error(`the relay answered ${res.status}`);
	return res.json();
}

function load() {
	try {
		return JSON.parse(readFileSync(stateFile, "utf8"));
	} catch {
		return {};
	}
}

async function main() {
	const state = load();
	const save = () => writeFileSync(stateFile, JSON.stringify(state));
	let aegis = "";
	let failures = 0;
	let git = "", gitTried, gitAt = 0;
	let told = "", contextAt = 0;
	let wanted = { id: "", own: {}, on: [] }, found = {}, chosen = {}, written = "", checked = {};
	// What the page shows about this container.
	const place = { account: "", host: process.env.CLANKYARD_HOST ?? "", folder: process.env.CLANKYARD_SHARED ?? "", harnesses: installed };

	/** Asks Claude whether it is signed in, and as whom. */
	async function checkLogin() {
		const { code, stdout } = await run("claude", ["auth", "status"], { timeout: 30_000, env: harnesses[DEFAULT_HARNESS].env() });
		place.account = account(stdout);
		return code === 0;
	}

	/** Keeps the harness that the relay names. An older relay names none. */
	function runsOn(harness) {
		if (!harness || harness === state.harness || !Object.hasOwn(harnesses, harness)) return;
		state.harness = harness;
		save();
		contextAt = 0;
	}

	/** Signs in to Aegis when the operator linked another key, then fetches the current context into the home folder. */
	async function syncContext(keyId, throttle = []) {
		const harness = state.harness ?? DEFAULT_HARNESS;
		await cleanFolder(".");
		if (!keyId) return;
		if (state.aegisKeyId !== keyId) {
			throttle = []; // that sync was of another account
			const { server, key } = await call("GET", "/aegis");
			const login = await run("aegis", ["login", "--server", server, "--key-stdin", "--harness", harness], { input: key, timeout: 60_000 });
			if (login.code) throw new Error(`sign-in failed: ${(login.stderr || login.stdout).trim()}`);
			state.aegisKeyId = keyId;
			save();
		}
		const aegisRun = async (args, input) => {
			const { code, stdout, stderr } = await run("aegis", args, { input, timeout: 60_000 });
			return { code, said: `${stdout}\n${stderr}`.trim() };
		};
		// Forced: Aegis decides what is in this home, whatever a session changed. For another harness than before, it also takes the old
		// one's files away, here and in every repository.
		if (state.syncedFor !== harness) throttle = [];
		const force = ["sync", "--force", "--harness", harness];
		let sync = await aegisRun([...force, ...throttle]);
		if (!sync.code && NOT_MANAGED.test(sync.said)) {
			// Linking the agent on the page is the operator's consent. This home holds nothing but the agent.
			const agreed = await aegisRun(["manage"], "yes, manage this machine\n");
			if (agreed.code) throw new Error(`could not let Aegis manage this container: ${agreed.said}`);
			sync = await aegisRun(force);
		}
		if (sync.code) throw new Error(`sync failed, using the last context: ${sync.said}`);
		if (NOT_MANAGED.test(sync.said)) throw new Error(`Aegis still does not manage this container: ${sync.said}`);
		if (state.syncedFor !== harness) {
			state.syncedFor = harness;
			save();
		}
	}

	/** Fetches everything again, for the home and for each cloned repository. False when the home could not be done. */
	async function refresh(keyId) {
		const beat = setInterval(() => call("POST", "/poll", { turn: "waiting", aegis }).catch(() => {}), POLL_MS);
		try {
			await syncContext(keyId);
			const { stdout } = await run("aegis-sync.sh", ["now"], { timeout: 5 * 60_000 });
			aegis = stdout.trim();
			return true;
		} catch (e) {
			aegis = e.message;
			return false;
		} finally {
			clearInterval(beat);
		}
	}

	/** Signs the harness in or out, as somebody asked on the page. A newer wish ends it. */
	async function changeSignIn({ signIn, loginId: id }) {
		const harness = state.harness ?? DEFAULT_HARNESS, runs = harnesses[harness], folder = folderOf(harness), stop = new AbortController();
		const tell = (said) => call("POST", "/sign-in", { id, ...said });
		let said = "", told = false, pasted, stdin, error = "";
		const beat = setInterval(async () => {
			const now = await call("POST", "/poll", { turn: "waiting", aegis }).catch(() => {});
			if (now && (now.loginId !== id || !now.signIn)) stop.abort();
			if (now?.signPaste && now.signPaste !== pasted) stdin?.write(`${(pasted = now.signPaste)}\n`);
		}, POLL_MS);
		try {
			// Only the login goes. What it worked on stays.
			if (signIn === "out") for (const file of [runs.loginFile(process.env.HOME), `${folder}/signed-in`]) rmSync(file, { force: true });
			else {
				prepare(harness, process.env.HOME, { folder, servers: {}, login: {} });
				const [cmd, args] = runs.login();
				const line = (l) => {
					said += `${l}\n`;
					const found = told ? undefined : signInStep(said);
					if (!found) return;
					told = true;
					tell(found).catch((e) => console.error(`The relay did not take the sign-in: ${e.message}`));
				};
				const env = { ...runs.env(folder), CLAUDE_CODE_OAUTH_TOKEN: undefined };
				const done = await run(cmd, args, { env, signal: stop.signal, timeout: SIGN_IN_MS, line, talk: (s) => (stdin = s) });
				if (stop.signal.aborted) return;
				if (done.code) error = `The login did not finish. ${(done.stderr.trim() || done.stdout.trim()).split("\n").at(-1).slice(-300)}`.trim();
				else writeFileSync(`${folder}/signed-in`, "");
			}
			await checkLogin();
		} catch (e) {
			error = e.message;
		} finally {
			clearInterval(beat);
		}
		// Until this arrives the relay would ask for it again.
		while (await tell({ done: true, error }).then(() => false, () => true)) await sleep(POLL_MS);
	}

	/** Decides which servers the harness starts: ClankYard, the ones added on the page, and those of Aegis and the repositories that are switched on there. */
	async function writeServers() {
		const harness = state.harness ?? DEFAULT_HARNESS;
		found = await delivered(process.env.HOME, "/work", harness);
		const missing = {};
		chosen = { ...wanted.own };
		for (const name of wanted.on) {
			if (!Object.hasOwn(found, name) || Object.hasOwn(chosen, name)) continue;
			({ server: chosen[name], missing: missing[name] } = fill(found[name], wanted.keys));
		}
		const now = JSON.stringify([wanted.id, harness, chosen]);
		if (now === written) return;
		if (session) writeFileSync("/etc/claude-code/managed-mcp.json", JSON.stringify({ mcpServers: { ...chosen, clankyard: relayServer } }));
		written = now;
		const results = (checked = {}); // a check of an older list writes in its own
		for (const [name, server] of Object.entries(chosen)) {
			const lacks = missing[name]?.join(", ");
			(lacks ? Promise.resolve(`Add the key ${lacks}`) : checkServer(server)).then((why) => {
				results[name] = why;
				contextAt = 0;
			});
		}
	}

	/** Fetches the instructions from the page when they changed. With Aegis, that writes the same file. */
	async function checkInstructions({ instructionsId, aegisKeyId }) {
		const key = `${state.harness ?? DEFAULT_HARNESS} ${instructionsId}`;
		if (!instructionsId || aegisKeyId || key === state.instructionsKey) return;
		try {
			const { text } = await call("GET", "/instructions");
			state.instructions = putInstructions(process.env.HOME, state.harness ?? DEFAULT_HARNESS, text, state.instructions);
			state.instructionsKey = key;
			save();
			contextAt = 0;
		} catch (e) {
			console.error(`No instructions from the relay: ${e.message}`); // asked again at the next poll
		}
	}

	/** Fetches the list of servers when the operator changed it. */
	async function checkServers({ mcpId = "" }) {
		if (mcpId === wanted.id) return;
		try {
			wanted = await call("GET", "/servers");
			contextAt = 0;
		} catch (e) {
			console.error(`No MCP servers from the relay: ${e.message}`); // asked again at the next poll
		}
	}

	/** Tells the page what Claude reads here, when that changed. It is only for people to look at, so a failure stops nothing. */
	async function tellContext() {
		contextAt = Date.now() + CONTEXT_MS;
		await writeServers();
		const servers = Object.entries(found).map(([name, server]) => ({ name, what: what(server) }));
		const all = { ...context(process.env.HOME, "/work", { harness: state.harness }), servers, checked: { ...checked }, mcp_id: wanted.id };
		if (shared && !session) all.files.unshift({ path: "Added to ClankYard's rules by the container", text: shared.trim() });
		const now = JSON.stringify(all);
		if (now === told) return;
		await call("POST", "/context", all).then(() => (told = now), () => {}); // an older relay does not know it
	}

	/** The relay gives this agent other work, and no turn before this is done. False when it failed. */
	async function checkWipe({ wipeId }) {
		if (!wipeId || wipeId === state.wipeId) return true;
		try {
			await setAside(process.env.HOME, "/work");
			for (const old of ["session", "rules", "aegisKeyId", "syncedFor", "instructions", "instructionsKey", "gitId"]) delete state[old];
			state.wipeId = wipeId;
			save();
			git = gitTried = aegis = told = "";
			contextAt = 0;
			return true;
		} catch (e) {
			git = `Could not set the old work aside: ${e.message}`;
			return false;
		}
	}

	/** Sets git up when the operator changed something, and again every 5 minutes while that fails. */
	async function checkGit({ gitId, aegisKeyId }) {
		if (gitId === undefined || gitId === (state.gitId ?? "")) return;
		if (gitId === gitTried && Date.now() < gitAt) return;
		gitTried = gitId;
		const beat = setInterval(() => call("POST", "/poll", { turn: "waiting", aegis }).catch(() => {}), POLL_MS);
		try {
			const asked = await call("GET", "/git");
			// Each only once: the agent may clone it again itself.
			const gone = asked.gone?.filter((g) => Number(g.at) > Number(state.gitId ?? 0));
			git = await setUpGit({ ...asked, gone }, process.env.HOME, "/work");
		} catch (e) {
			git = e.message;
		} finally {
			clearInterval(beat);
		}
		if (!git) {
			state.gitId = gitId;
			save();
		}
		gitAt = Date.now() + SYNC_RETRY_MS;
		await refresh(aegisKeyId); // new clones get their context
		contextAt = 0;
	}

	/** Keeps `claude remote-control` running, unless the operator turned the agent off. Its sessions belong to the account that signed in when the agent was installed. */
	async function serve() {
		let server, linked, greeted = false, off = false, error = "", startAt = 0, checkAt = 0, syncAt = 0;
		for (const signal of ["SIGTERM", "SIGINT"]) {
			process.removeAllListeners(signal);
			process.once(signal, () => {
				if (!server) process.exit(0);
				startAt = Infinity;
				server.once("exit", () => process.exit(0)); // it signs its sessions off first
				server.kill("SIGTERM");
			});
		}
		for (;;) {
			// Not reaching the relay is no reason to end here, unlike for an agent that only works on messages: a person may be busy in a session.
			const work = await call("POST", "/poll", { aegis, git, error, reloaded: state.reloaded ?? "", ...place }).catch((e) => {
				console.error(`No answer from the relay: ${e.cause?.message ?? e.message}`);
			});
			if (work && !greeted) console.log("Connected to the relay");
			greeted ||= !!work;
			// Never while Claude runs: a person may be busy in a session. Off and on again also does it.
			if (!server && outdated(work)) process.exit(RENEW);
			if (work) off = !!work.off; // without an answer it stays as it was
			if (off) {
				// It signs its sessions off, and starts again when it is turned on.
				if (server && !server.killed) server.kill("SIGTERM");
				await sleep(POLL_MS);
				continue;
			}
			if (work && (linked !== work.aegisKeyId || Date.now() > syncAt)) {
				linked = work.aegisKeyId;
				syncAt = (await refresh(linked)) ? Infinity : Date.now() + SYNC_RETRY_MS;
			}
			if (work) await checkInstructions(work);
			if (work && work.reload !== (state.reloaded ?? "")) {
				// A session whose process ended starts again with its next message: same conversation, new context.
				if ((await refresh(linked)) && server) await run("pkill", ["-TERM", "-P", String(server.pid)]);
				state.reloaded = work.reload;
				save();
				contextAt = 0;
			}
			if (work) await checkGit(work);
			if (work) await checkServers(work);
			if (work && Date.now() > contextAt) await tellContext();
			if (Date.now() > checkAt) {
				checkAt = Date.now() + LOGIN_CHECK_MS;
				error = (await checkLogin()) ? "" : "Signed out of Claude. Under Settings, Machine, make a new install command and run it on the same machine.";
			}
			if (!server && !error && linked !== undefined && Date.now() > startAt) {
				const file = `${process.env.HOME}/.claude.json`;
				writeFileSync(file, JSON.stringify(remoteConfig(existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : {}, process.cwd())));
				// Started like this it takes its earlier sessions back and still allows new ones. `--continue` would allow only one.
				// For about a minute after a stop Claude's side refuses it, and it ends by itself.
				// Its output is a status screen that is drawn again every second, so only errors go to the log.
				server = spawn("claude", ["remote-control", "--name", process.env.CLANKYARD_NAME ?? "clankyard"], { stdio: ["ignore", "ignore", "inherit"] });
				server.on("error", (e) => console.error(e.message));
				server.once("close", (code) => {
					console.log(`Remote Control ended with code ${code}`);
					server = undefined;
					startAt = Math.max(startAt, Date.now() + SERVER_RETRY_MS);
					checkAt = 0;
				});
			}
			await sleep(POLL_MS);
		}
	}

	if (session) return serve();

	async function turn({ turn, epoch, prompt, system, aegisKeyId, harness = DEFAULT_HARNESS, model }) {
		system += shared;
		const runs = installed.includes(harness) && Object.hasOwn(harnesses, harness) && harnesses[harness];
		if (!runs) return { error: `${harness} is not in this container. Run its install command again and choose it.` };
		const stop = new AbortController();
		const did = [];
		/** The heartbeat, with what Claude did since. Few at a time: the relay takes 1 MB. */
		const tell = async () => {
			const some = did.slice(0, 50);
			const { cancel } = await call("POST", "/poll", { turn, aegis, steps: some });
			did.splice(0, some.length);
			if (cancel) stop.abort();
		};
		let telling;
		const beat = setInterval(() => {
			telling ??= tell().catch(() => {}).finally(() => (telling = undefined));
		}, POLL_MS);
		try {
			// Not in full before every turn: agents that talk to each other have many. After a failure Aegis's CLI does not skip it.
			aegis = await syncContext(aegisKeyId, ["--throttle=5m"]).then(() => "", (e) => e.message);
			await tellContext();
			if (state.epoch !== epoch) Object.assign(state, { epoch, session: undefined });
			const folder = folderOf(harness);
			// Asked for each time, so another one counts at once. The relay has none for Claude: that is from the install, or from the button on the page.
			const given = harness === DEFAULT_HARNESS && !!process.env.CLAUDE_CODE_OAUTH_TOKEN;
			const own = given || existsSync(`${folder}/signed-in`);
			const login = own ? {} : await call("GET", "/login");
			let done;
			do {
				const session = state.session ?? randomUUID(), resume = !!state.session;
				// Some keep the rules that a conversation began with, whatever they are given later.
				const input = resume && runs.keepsRules && state.rules !== system ? `Your ClankYard rules changed. From now on they are:\n\n${system}\n\n${prompt}` : prompt;
				const asked = { folder, system, session, resume, model, login, prompt: input, servers: { ...chosen, clankyard: relayServer } };
				prepare(harness, process.env.HOME, asked);
				done = stop.signal.aborted
					? {}
					: runs.outcome(await run(...runs.command(asked), { env: { ...login.env, ...runs.env?.(folder) }, input: runs.input?.(input) ?? input, signal: stop.signal, line: (l) => did.push(...runs.steps(l)) }));
				if (stop.signal.aborted) done = { result: "Stopped before it was finished." };
				else if (!done.error) Object.assign(state, { session: done.session ?? session, rules: system });
				else if (done.sessionGone && state.session) state.session = undefined;
				else break;
			} while (done.error);
			save();
			clearInterval(beat);
			await telling;
			try {
				while (did.length) await tell();
			} catch {} // the reply counts for more
			return done;
		} catch (e) {
			return { error: e.message }; // no login, or the relay restarts
		} finally {
			clearInterval(beat);
		}
	}

	await checkLogin();
	let reached = Date.now();
	let connected = false;
	let known;
	for (;;) {
		let work;
		try {
			// The relay answers when there is something else than what it said last, or after 10 seconds.
			work = await call("POST", "/poll", { aegis, git, reloaded: state.reloaded ?? "", ...place, signedIn: signedIn(), given: !!process.env.CLAUDE_CODE_OAUTH_TOKEN, signsIn: installed.filter((h) => harnesses[h]?.loginFile), wiped: state.wipeId ?? "", known });
			reached = Date.now();
			if (!connected) console.log("Connected to the relay");
			connected = true;
		} catch (e) {
			console.error(`No answer from the relay: ${e.cause?.message ?? e.message}`);
			// A restart looks the relay's address up again.
			if (Date.now() - reached > UNREACHABLE_MS) process.exit(1);
		}
		if (!work?.turn && outdated(work)) process.exit(RENEW);
		known = work?.turn ? undefined : work;
		runsOn(work?.harness);
		if (work?.signIn) {
			await changeSignIn(work);
			continue;
		}
		if (work && !(await checkWipe(work))) {
			await sleep(POLL_MS);
			continue;
		}
		if (work?.off) {
			if (!work.holds) await sleep(POLL_MS);
			continue;
		}
		// An older relay does not know this. The next turn is a new Claude process, so there is nothing to restart.
		if (work?.reload !== undefined && work.reload !== (state.reloaded ?? "")) {
			await refresh(work.aegisKeyId);
			state.reloaded = work.reload;
			save();
			contextAt = 0;
			continue;
		}
		if (work) await checkInstructions(work);
		if (work) await checkGit(work);
		if (work) await checkServers(work);
		if (work && Date.now() > contextAt) await tellContext();
		if (work?.turn) {
			console.log(`Turn ${work.turn} started`);
			const { result, error } = await turn(work);
			console.log(`Turn ${work.turn} ${error ? `failed: ${error}` : "finished"}`);
			// Until this arrives the relay would hand the same messages out again.
			reached = Date.now(); // a turn can take longer than the hour that this tries
			while (Date.now() - reached < UNREACHABLE_MS * 12) {
				try {
					await call("POST", "/done", { turn: work.turn, result, error });
					reached = Date.now();
					break;
				} catch {
					await sleep(POLL_MS);
				}
			}
			if (outdated(work)) process.exit(RENEW); // also here, for an agent that always has a next turn
			failures = error ? failures + 1 : 0;
			// The messages wait at the relay meanwhile: 1, 2, 4, 8, then every 15 minutes.
			if (error) {
				const until = Date.now() + Math.min(2 ** (failures - 1), 15) * 60_000;
				while (Date.now() < until) {
					const now = await call("POST", "/poll", { turn: "waiting", aegis }).catch(() => {});
					if (now && (now.loginId ?? "") !== (work.loginId ?? "")) break; // another login: worth a try at once
					await sleep(POLL_MS);
				}
				reached = Date.now();
			}
		}
		// An older relay answers at once, so it would be asked without end.
		if (!work?.holds) await sleep(POLL_MS);
	}
}

/** Signs in with a person's own account, on their terminal. The install command runs this. */
async function login(harness) {
	const runs = harnesses[harness], folder = folderOf(harness);
	prepare(harness, process.env.HOME, { folder, servers: {}, login: {} });
	let provider = "";
	if (harness === "pi") {
		const ask = createInterface({ input: process.stdin, output: process.stdout });
		provider = (await ask.question("   Which provider? For example openai-codex, anthropic or github-copilot: ")).trim();
		ask.close();
	}
	const [cmd, args] = runs.login(provider);
	const child = spawn(cmd, args, { stdio: "inherit", env: { ...process.env, ...runs.env(folder) } });
	const code = await new Promise((resolve) => child.on("error", () => resolve(1)).on("close", resolve));
	if (!code) writeFileSync(`${folder}/signed-in`, "");
	return code ?? 1;
}

if (process.argv[1] === import.meta.filename) {
	for (const signal of ["SIGTERM", "SIGINT"]) process.on(signal, () => process.exit(0));
	if (process.argv[2] === "login") process.exit(await login(process.argv[3]));
	await main();
}
