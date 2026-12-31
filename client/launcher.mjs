// Starts the runner that the relay hands out, so an update of the relay also updates its agents. The one in this image runs when
// the relay's needs another image, does not start or cannot be fetched.
import { spawn } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { setTimeout as sleep } from "node:timers/promises";

const FETCH_MS = 30_000;
const STARTED_MS = 60_000; // one that stops by itself sooner is broken
const RENEW = 75; // the runner ends with this when the relay has another one
const relay = process.env.CLANKYARD_URL ?? "http://10.77.0.1:8000";
const inImage = `${import.meta.dirname}/runner.mjs`;

let child, stopping = false;
for (const signal of ["SIGTERM", "SIGINT"])
	process.on(signal, () => {
		stopping = true;
		if (!child) process.exit(0);
		child.kill(signal); // a session signs off first, so wait for it
	});

async function offered() {
	const until = Date.now() + FETCH_MS;
	do {
		try {
			const res = await fetch(`${relay}/runner`, { signal: AbortSignal.timeout(5000) });
			if (res.ok) return await res.json();
			if (res.status === 404) return; // an older relay
		} catch {} // the tunnel is not up yet, or the relay restarts
		await sleep(1000);
	} while (Date.now() < until);
}

/** Fetched anew at every start, so what an agent changes here does not stay. */
function put(files) {
	const folder = `${tmpdir()}/clankyard-runner`;
	rmSync(folder, { recursive: true, force: true });
	mkdirSync(folder, { mode: 0o700 });
	for (const name of ["runner.mjs", "harnesses.mjs"]) writeFileSync(`${folder}/${name}`, files[name]);
	return `${folder}/runner.mjs`;
}

let broken;
for (;;) {
	const offer = await offered();
	const id = offer?.id ?? "";
	let file = inImage;
	if (offer && offer.image !== process.env.CLANKYARD_IMAGE) console.log("The relay's runner needs another image. Run the install command again to update this one.");
	else if (offer && id !== broken) {
		try {
			file = put(offer.files);
		} catch (e) {
			console.error(`Could not write the relay's runner: ${e.message}`);
		}
	}
	console.log(file === inImage ? "Starting the runner of this image" : `Starting runner ${id} of the relay`);
	const began = Date.now();
	// The id also when that one does not run here, or the runner would ask for it again and again.
	child = spawn(process.execPath, [file], { stdio: "inherit", env: { ...process.env, CLANKYARD_RUNNER: id } });
	const code = await new Promise((resolve) => child.on("error", () => resolve(1)).on("exit", resolve));
	child = undefined;
	if (stopping) process.exit(code ?? 1);
	if (code === RENEW) continue;
	if (file === inImage || code === 0 || Date.now() - began > STARTED_MS) process.exit(code ?? 1);
	console.error(`The relay's runner stopped with code ${code}`);
	broken = id;
}
