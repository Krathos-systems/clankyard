import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

test("cloned repositories are synced, the shared folder never, and only known ones are taken over", () => {
	const dir = mkdtempSync(join(tmpdir(), "aegis-sync-"));
	try {
		for (const d of ["bin", "home/.config", "work/known", "work/a/unknown repo", "work/project/sub"]) mkdirSync(join(dir, d), { recursive: true });
		for (const d of ["work", "work/known", "work/a/unknown repo", "work/project", "work/project/sub"]) assert.equal(spawnSync("git", ["init", "-q", join(dir, d)]).status, 0);
		writeFileSync(join(dir, "bin/aegis"), `#!/bin/sh
echo "$PWD $*" >> "${dir}/log"
case "$1 $PWD" in
	"sync "*unknown*) echo "this repository is not registered with Aegis, so"; echo "Run aegis init to overwrite." ;;
	"sync "*known) echo "Run aegis init to overwrite." ;;
esac
`);
		chmodSync(join(dir, "bin/aegis"), 0o755);
		const sync = (...args) => {
			rmSync(join(dir, "log"), { force: true });
			const env = { PATH: `${dir}/bin:${process.env.PATH}`, HOME: `${dir}/home`, AEGIS_SYNC_ROOT: `${dir}/work` };
			assert.equal(execFileSync("bash", [new URL("aegis-sync.sh", import.meta.url).pathname, ...args], { env, encoding: "utf8" }), "");
			try {
				return readFileSync(join(dir, "log"), "utf8").trim().split("\n").sort().map((l) => l.replace(`${dir}/work`, ""));
			} catch {
				return [];
			}
		};
		assert.deepEqual(sync(), [], "not linked to Aegis");
		writeFileSync(join(dir, "home/.config/aegis.json"), "{}");
		assert.deepEqual(sync(), [" sync --force", "/a/unknown repo sync --force", "/known init --force", "/known sync --force"], "a fresh clone does not wait");
		assert.deepEqual(sync(), [" sync --force --throttle=5m", "/a/unknown repo sync --force --throttle=5m", "/known init --force", "/known sync --force --throttle=5m"]);
		for (const d of ["work", "work/known", "work/a/unknown repo"]) assert.equal(readFileSync(join(dir, d, ".git/clankyard-synced"), "utf8"), "");
		assert.deepEqual(sync("now"), [" sync --force", "/a/unknown repo sync --force", "/known init --force", "/known sync --force"]);
	} finally {
		rmSync(dir, { recursive: true });
	}
});
