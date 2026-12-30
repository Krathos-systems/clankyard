// What the hooks do for the other harnesses: Pi has none. It says when messages came, and gives a fresh clone its context.
import { execFile } from "node:child_process";
import { promisify } from "node:util";

const run = promisify(execFile);
export default function (pi) {
	const sync = () => run("/usr/local/bin/aegis-sync.sh", { timeout: 120_000 }).catch(() => {});
	pi.on("before_agent_start", sync);
	pi.on("tool_result", async (event) => {
		if (event.toolName === "bash") await sync();
		const relay = process.env.CLANKYARD_URL ?? "http://10.77.0.1:8000";
		const text = await fetch(`${relay}/notice`, { method: "POST", signal: AbortSignal.timeout(3000) }).then((r) => r.json()).then((r) => r.text, () => "");
		if (text) return { content: [...event.content, { type: "text", text }], ...(event.structuredContent && { structuredContent: event.structuredContent }) };
	});
}
