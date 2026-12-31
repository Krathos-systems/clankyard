import assert from "node:assert/strict";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { test } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";

/** The launcher beside a runner "of the image", and a relay that answers with `routes`. Each runner writes its name to a log. */
async function start(t, routes, runner) {
	const home = mkdtempSync(`${tmpdir()}/clankyard-`), log = `${home}/log`;
	mkdirSync(`${home}/bin`);
	mkdirSync(`${home}/image`);
	writeFileSync(`${home}/bin/claude`, `#!/bin/bash\n[ "$1" = auth ] && echo '{}' && exit\necho '{"type":"result","result":"hi"}'\n`, { mode: 0o755 });
	copyFileSync(`${import.meta.dirname}/launcher.mjs`, `${home}/image/launcher.mjs`);
	writeFileSync(`${home}/image/runner.mjs`, runner ?? says(log, "image", "setInterval(() => {}, 1000);"));
	const relay = createServer(async (req, res) => {
		let body = "";
		for await (const part of req) body += part;
		const answer = routes[req.url]?.(JSON.parse(body || "{}"), log);
		res.writeHead(answer ? 200 : 404).end(JSON.stringify(answer ?? {}));
	}).listen(0);
	await once(relay, "listening");
	const env = { ...process.env, HOME: home, TMPDIR: home, PATH: `${home}/bin:${process.env.PATH}`, CLANKYARD_KIND: "", CLANKYARD_IMAGE: "1", CLANKYARD_URL: `http://127.0.0.1:${relay.address().port}` };
	const launcher = spawn(process.execPath, [`${home}/image/launcher.mjs`], { cwd: home, env, stdio: "ignore", detached: true });
	t.after(() => {
		try {
			process.kill(-launcher.pid, "SIGKILL");
		} catch {} // it ended
		relay.close();
		relay.closeAllConnections();
		rmSync(home, { recursive: true });
	});
	const until = async (want) => {
		while ((existsSync(log) ? readFileSync(log, "utf8") : "") !== want) await sleep(50);
	};
	return { launcher, until };
}
const says = (log, name, then) => `import { appendFileSync } from "node:fs"; appendFileSync(${JSON.stringify(log)}, "${name} " + process.env.CLANKYARD_RUNNER + "\\n"); ${then}`;
const offer = (id, runner, image = "1") => ({ id, image, files: { "runner.mjs": runner, "harnesses.mjs": "" } });

test("the relay's runner runs, a newer one takes its place, and a stop reaches it", { timeout: 30_000 }, async (t) => {
	let asked = 0;
	const { launcher, until } = await start(t, {
		"/runner": (_, log) => (asked++ ? offer("b", says(log, "new", `process.on("SIGTERM", () => { appendFileSync(${JSON.stringify(log)}, "bye\\n"); process.exit(0); }); setInterval(() => {}, 1000);`)) : offer("a", says(log, "old", "process.exit(75);"))),
	});
	await until("old a\nnew b\n");
	launcher.kill("SIGTERM");
	assert.deepEqual(await once(launcher, "exit"), [0, null]);
	await until("old a\nnew b\nbye\n");
});

test("the image's runner runs when the relay's is broken, needs another image, or is not there", { timeout: 30_000 }, async (t) => {
	const broken = await start(t, { "/runner": () => offer("a", "this is not JavaScript") });
	const other = await start(t, { "/runner": (_, log) => offer("a", says(log, "relay", ""), "2") });
	const older = await start(t, {});
	// It knows the id it did not get, so it does not ask for that one again.
	await Promise.all([broken.until("image a\n"), other.until("image a\n"), older.until("image \n")]);
});

test("the real runner makes way for another one when it is idle and after a turn, never before its end is told", { timeout: 60_000 }, async (t) => {
	const files = Object.fromEntries(["runner.mjs", "harnesses.mjs"].map((name) => [name, readFileSync(`${import.meta.dirname}/${name}`, "utf8")]));
	for (const turn of [undefined, "t1"]) {
		const seen = [];
		let id = "a";
		await start(t, {
			"/runner": () => seen.push(`runner ${id}`) && { id, image: "1", files },
			"/poll": ({ turn: beat }) => {
				if (beat) return {};
				seen.push("poll");
				id = "b";
				return { reload: "", gitId: "", mcpId: "", runner: id, ...(turn && { turn, epoch: "1", prompt: "x", system: "x", harness: "claude-code", model: "" }) };
			},
			"/done": ({ result }) => seen.push(`done ${result}`) && {},
			"/login": () => ({}),
			"/context": () => ({}),
		});
		const want = ["runner a", "poll", ...(turn ? ["done hi"] : []), "runner b", "poll"];
		while (seen.length < want.length) await sleep(50);
		assert.deepEqual(seen.slice(0, want.length), want);
		await sleep(1500);
		assert.equal(seen.filter((s) => s.startsWith("runner")).length, 2, "the newest one stays");
	}
});
