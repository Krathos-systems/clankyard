const $ = (selector, from = document) => from.querySelector(selector);
const all = (selector, from = document) => [...from.querySelectorAll(selector)];
const path = document.body.dataset.path;
const thread = $("#thread"), write = $(".write"), pane = $("aside#settings");
const fine = matchMedia("(pointer:fine)");
/** For a screen reader. */
const say = (text) => { const p = $("#say"); if (p) p.textContent = text; };

/* Times: the server sends them in UTC. */

const clock = (d) => d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
const midnight = (d) => new Date(d).setHours(0, 0, 0, 0);
function day(d) {
	const days = Math.round((midnight(Date.now()) - midnight(d)) / 864e5);
	return days === 0 ? "Today" : days === 1 ? "Yesterday" : d.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" });
}
function lasted(d) {
	const min = Math.floor((Date.now() - d) / 6e4);
	return min < 1 ? "" : min < 60 ? `${min} min` : min < 1440 ? `${Math.floor(min / 60)} h` : `${Math.floor(min / 1440)} d`;
}
const as = {
	clock,
	ago: (d) => (lasted(d) ? `${lasted(d)} ago` : "just now"),
	lasted: (d) => lasted(d) || "just now",
	ahead: (d) => (d - Date.now() < 6e4 ? "in a moment" : `in ${Math.ceil((d - Date.now()) / 6e4)} min`),
	day: (d) => `${day(d)} ${clock(d)}`,
};
function tell(from = document) {
	for (const t of all("time[data-as]", from)) {
		const d = new Date(t.dateTime), text = as[t.dataset.as](d);
		if (t.textContent !== text) t.textContent = text;
		t.title = d.toLocaleString();
	}
}
/* Which agents answered since this browser last showed them. */

const title = document.title;
const seen = JSON.parse(localStorage.getItem("seen") ?? "{}");
// Nothing from before the first visit is new.
seen[""] ??= Date.now();
function markUnread() {
	let unread = 0;
	for (const a of all("#list a[data-agent]")) {
		const { agent, said } = a.dataset;
		if (a.ariaCurrent && !document.hidden) seen[agent] = Math.max(+said, seen[agent] ?? 0);
		const is = +said > (seen[agent] ?? seen[""]);
		if (is) unread++;
		a.classList.toggle("unread", is);
		if (is && !$(".vh.reply", a)) a.append(Object.assign(document.createElement("span"), { className: "vh reply", textContent: " New reply" }));
	}
	localStorage.setItem("seen", JSON.stringify(seen));
	document.title = unread ? `(${unread}) ${title}` : title;
}

/** Local times, and a line above the first message of each day. */
function dress(region) {
	pick(region);
	tell(region);
	const line = (li, d) => li.before(Object.assign(document.createElement("li"), { className: "day", textContent: d }));
	let last, talk, inner;
	for (const li of all("li[data-id]", region)) {
		const d = day(new Date(parseInt(li.dataset.id))), own = li.closest(".talk");
		// A folded conversation counts as one, with the day it began. Its later days are inside.
		if (own && own === talk) {
			if (d !== inner) line(li, d);
			inner = d;
			continue;
		}
		if (d !== last) line(own ? own.parentElement : li, d);
		last = inner = d;
		talk = own;
	}
}

/* The parts that refresh themselves */

const regions = ["list", "status", "thread", "site", "guide"].map((id) => document.getElementById(id)).filter(Boolean);
/** What the server sent last. Not innerHTML: `dress` changes that. */
const sent = new Map(regions.map((r) => [r, r.innerHTML]));
const atEnd = () => thread.scrollHeight - thread.scrollTop - thread.clientHeight < 80;
/** The newest message, from its start when it is longer than the screen. */
function newest() {
	if (!thread) return;
	thread.scrollTop = thread.scrollHeight;
	const last = all("li[data-id]", thread).at(-1);
	if (last?.offsetHeight > thread.clientHeight && !$(".live .steps", thread)) thread.scrollTop += last.getBoundingClientRect().top - thread.getBoundingClientRect().top - 16;
	$("#fresh").hidden = true;
}
/** The short values, wherever they are on the page: in the settings, and on a card. */
function freshen(next) {
	for (const now of all("[data-live]", next))
		for (const old of all(`[data-live="${CSS.escape(now.dataset.live)}"]`)) if (old.innerHTML !== now.innerHTML) { old.innerHTML = now.innerHTML; tell(old); }
}
const keyOf = (e) => (e.matches(".picks input") ? e.value : null) ?? e.getAttribute("href") ?? e.dataset.copy ?? (e.matches("summary") ? e.parentElement.dataset.step : e.form && e.form.getAttribute("action"));

/** The harnesses that somebody chose for the install command. The thread is drawn again and again, so they are kept here. */
let picked;
function pick(region) {
	const picks = $(".picks", region), button = picks && $("[data-copy]", picks.parentElement);
	if (!button) return;
	const boxes = all("input", picks);
	if (picked) for (const b of boxes) b.checked = picked.includes(b.value);
	const chosen = boxes.filter((b) => b.checked), start = chosen.find((b) => b.value === picks.dataset.start) ?? chosen[0];
	picks.dataset.command ??= button.dataset.copy;
	button.dataset.copy = `CLANKYARD_HARNESSES=${chosen.map((b) => b.value).join(",")} ${picks.dataset.command}`;
	$("pre", picks.parentElement).textContent = button.dataset.copy;
	$("p b", picks).textContent = start.parentElement.textContent.trim();
	picks.hidden = false;
}
thread?.addEventListener("change", (e) => {
	if (!e.target.matches(".picks input")) return;
	const now = all(".picks input:checked", thread).map((b) => b.value);
	if (now.length) picked = now;
	else { picked = [e.target.value]; say("It needs at least one harness."); }
	pick(thread);
});

/** The steps of finished turns that somebody opened. They are not in what the server sends, so each new thread gets them from here. */
const turns = new Map();
function fill(turn) {
	const link = $(":scope>a", turn), steps = turns.get(turn.dataset.step);
	if (link && steps) link.outerHTML = steps;
}
// Capture: this event does not bubble.
thread?.addEventListener("toggle", async (e) => {
	const turn = e.target, key = turn.dataset.step, link = turn.open && turn.matches(".turn") && $(":scope>a", turn);
	if (!link) return;
	if (!turns.has(key)) {
		const r = await fetch(link.href, { signal: AbortSignal.timeout(8000) }).catch(() => null);
		const page = r?.ok && !r.redirected && $(".reads", parse(await r.text().catch(() => "")));
		if (!page) return; // the link stays
		turns.set(key, page.innerHTML);
	}
	// The thread may be a new one by now.
	const now = $(`[data-step="${CSS.escape(key)}"]`, thread);
	if (now) fill(now);
}, true);

function swap(region, html) {
	const focused = region.contains(document.activeElement) && document.activeElement !== region ? keyOf(document.activeElement) : null;
	const ids = new Set(all("li[data-id]", region).map((li) => li.dataset.id));
	const open = new Set(all("details[open]", region).map((d) => d.dataset.step));
	// By what is in it: its first message changes when older ones leave the page.
	const talks = new Set(all(".talk[open] li[data-id]", region).map((li) => li.dataset.id));
	const [top, follow] = [region.scrollTop, region === thread && atEnd()];
	const edge = region.getBoundingClientRect().top;
	// Where each message in view or below it is. The first one that is still there afterwards keeps its place.
	const places = all("li[data-id]", region).filter((li) => li.getBoundingClientRect().bottom > edge).map((li) => [li.dataset.id, li.getBoundingClientRect().top]);

	region.innerHTML = html;
	sent.set(region, html);
	for (const d of all(".turn", region)) if (open.has(d.dataset.step)) fill(d);
	for (const d of all("[data-step]", region)) d.open = open.has(d.dataset.step) || (d.matches(".talk") && all("li[data-id]", d).some((li) => talks.has(li.dataset.id)));
	dress(region);
	region.scrollTop = top;
	if (region.id === "site") arrange();
	if (region === thread) {
		const added = all("li[data-id]", region).filter((li) => !ids.has(li.dataset.id));
		for (const li of added) li.classList.add("new");
		const others = added.filter((li) => !li.matches(".mine") && !li.closest(".talk:not([open])"));
		if (others.length) say(others.length === 1 ? `New message from ${others[0].dataset.from}` : `${others.length} new messages, the last from ${others.at(-1).dataset.from}`);
		if (follow) newest();
		else {
			const kept = new Map(all("li[data-id]", region).map((li) => [li.dataset.id, li]));
			const same = places.find(([id]) => kept.has(id));
			if (same) region.scrollTop += kept.get(same[0]).getBoundingClientRect().top - same[1];
		}
		if (!follow && others.length) $("#fresh").hidden = false;
	}
	if (focused) (all("a,button,summary,.picks input", region).find((e) => keyOf(e) === focused) ?? (region === thread ? thread : null))?.focus({ preventScroll: true });
}

let selectedAt = 0;
document.addEventListener("selectionchange", () => { selectedAt = Date.now(); });
/** Somebody is copying something in there. Not forever: a selection is easily forgotten. */
const inUse = (region) => {
	if (region.id === "site") return held.size > 0;
	if (region.id === "list" && (dragged || carried)) return true;
	const s = getSelection();
	return !s.isCollapsed && region.contains(s.anchorNode) && Date.now() - selectedAt < 6e4;
};

let timer, running, failures = 0, worked = new Date(), hurryUntil = 0;
function refresh() {
	if (!path) return;
	clearTimeout(timer);
	running ??= update().finally(() => {
		running = undefined;
		const quick = $(".working") || Date.now() < hurryUntil;
		timer = setTimeout(refresh, document.hidden ? 6e4 : quick ? 2000 : 5000);
	});
	return running;
}
const live = (at) => fetch("/live?at=" + encodeURIComponent(at), { signal: AbortSignal.timeout(8000) }).catch(() => null);
const parse = (html) => new DOMParser().parseFromString(html, "text/html");
async function update() {
	const r = await live(path);
	const html = r?.ok ? await r.text().catch(() => null) : null;
	// Deleted, or no longer shared: the server says so on the page itself.
	// Logged out in another tab: then it is the login page.
	if ([401, 404].includes(r?.status)) return location.reload();
	const lost = $("#lost");
	if (html === null) {
		if (++failures > 1) {
			lost.textContent = `Not updating since ${clock(worked)}. Trying again.`;
			lost.hidden = false;
			document.body.classList.add("stale");
		}
		return;
	}
	[failures, worked] = [0, new Date()];
	lost.hidden = true;
	document.body.classList.remove("stale");
	const next = parse(html);
	for (const region of regions) {
		const now = next.getElementById(region.id)?.innerHTML;
		if (now !== undefined && now !== sent.get(region) && !inUse(region)) swap(region, now);
	}
	freshen(next);
	const beside = opened()?.dataset.path, its = beside?.startsWith("/agents/") && (await live(beside));
	const other = its?.ok && parse(await its.text().catch(() => ""));
	if (other) freshen(other);
	await newServers(other || next);
	tell();
	markUnread();
	if (canvas) draw();
	point();
}
/** After an action, its result is a few seconds away at most. */
function hurry() {
	hurryUntil = Date.now() + 3e4;
	return running ? running.then(refresh) : refresh();
}
document.addEventListener("visibilitychange", () => { if (!document.hidden) refresh(); });

/* Forms. Without this script they are plain forms that load the next page. */

/** The questions that this browser no longer asks. */
const unasked = () => JSON.parse(localStorage.getItem("unasked") ?? "[]");
/**
 * Asks in the page, with what the button does as the answer. With an `input` the answer is what was typed, or "".
 * With `again`, a name for this question, it can be the last time.
 */
function sure(question, action, input, again) {
	if (again && unasked().includes(again)) return Promise.resolve(true);
	const box = document.createElement("dialog");
	const [text, row, no, yes] = ["p", "div", "button", "button"].map((tag) => document.createElement(tag));
	[text.textContent, no.textContent, yes.textContent] = [question, "Cancel", action];
	text.id = "question";
	box.setAttribute("aria-labelledby", text.id);
	yes.className = input ? "solid" : "danger";
	(input ?? no).autofocus = true;
	input?.setAttribute("aria-labelledby", text.id);
	input?.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); yes.click(); } });
	row.append(no, yes);
	const never = document.createElement("label"), tick = Object.assign(document.createElement("input"), { type: "checkbox" });
	never.className = "never";
	never.append(tick, "Don't ask again");
	box.append(text, ...(input ? [input] : []), ...(again ? [never] : []), row);
	document.body.append(box);
	return new Promise((answer) => {
		no.onclick = () => box.close();
		yes.onclick = () => box.close("yes");
		box.onclose = () => {
			if (box.returnValue === "yes" && tick.checked) localStorage.setItem("unasked", JSON.stringify([...unasked(), again]));
			box.remove();
			answer(box.returnValue === "yes" && (input ? input.value.trim() : true));
		};
		box.showModal();
	});
}

/** Undefined when it worked, otherwise why not. */
async function failed(r) {
	if (r.type === "opaqueredirect" || (r.redirected && r.ok)) return;
	return r.headers.get("content-type")?.startsWith("text/plain") ? await r.text() : `The server answered ${r.status}. Reload the page and try again.`;
}
const filled = (form) => new URLSearchParams(new FormData(form)).toString();
const post = (form, redirect, body = filled(form), keepalive = false) => fetch(form.getAttribute("action"), { method: "POST", keepalive, headers: { "Content-Type": "application/x-www-form-urlencoded" }, body, redirect, signal: AbortSignal.timeout(3e4) });
const UNSURE = "No answer from the server. It may have arrived: look before you try again.";
function refuse(form, why) {
	$(".refused", form)?.remove();
	if (!why) return;
	const p = Object.assign(document.createElement("p"), { className: "refused error", textContent: why });
	p.setAttribute("role", "alert");
	form.append(p);
}

/** Send, Stop, Clear, deleting a todo and what is on a card: the page stays, and shows the result with the next refresh. */
async function inPlace(form) {
	const box = $("textarea", form), text = box?.value;
	const why = await post(form, "manual").then(failed, () => UNSURE);
	refuse(form, why);
	if (why) return;
	if (box && box.value === text) box.value = "";
	keepDraft();
	if (form.matches(".quick")) { say("Done"); tick($("button", form)); }
	await hurry();
	if (box) newest();
}

/** The parts of the settings on this page, from a newer one. What was typed or opened in a part stays, unless it is the one in `own`. */
function renew(next, own) {
	for (const old of all(".part[id]")) {
		const fresh = next.getElementById(old.id);
		if (!fresh || (old !== own && $(".changed", old))) continue;
		const open = all("details", old).map((d) => d.open);
		const at = old.contains(document.activeElement) && keyOf(document.activeElement);
		all("details", fresh).forEach((d, i) => { d.open ||= open[i] ?? false; });
		old.replaceWith(fresh);
		tell(fresh);
		dressSettings();
		if (at) all("a,button", fresh).find((e) => keyOf(e) === at)?.focus({ preventScroll: true });
	}
	const title = $("[data-title]", next)?.dataset.title, box = opened();
	if (title && box) box.dataset.title = $("h2", box).textContent = title;
	else if (title && $("main .page[data-title]")) $("main h1").textContent = title;
	freshen(next);
	check();
}
/** Shows the settings again when the container found other MCP servers, such as those of a repository that is cloned now. */
async function newServers(next) {
	const old = $("[data-servers]"), now = old && $(`[data-servers="${CSS.escape(old.dataset.servers)}"]`, next);
	// What was clicked is still on its way: the next refresh looks again.
	if (!now || now.textContent === old.textContent || $("form[data-sent]")) return;
	const r = await fetch(opened()?.dataset.path ?? location.pathname + location.search).catch(() => null);
	if (r?.ok && !r.redirected && old.isConnected && !$("form[data-sent]")) renew(parse(await r.text()));
}
/** A form in the settings that needs its button. */
async function save(form) {
	const own = form.closest(".part"), id = own.id, action = form.getAttribute("action");
	const r = await post(form, "follow").catch(() => null);
	const why = r ? await failed(r) : UNSURE;
	refuse(form, why);
	if (why) return;
	const next = parse(await r.text()), box = opened();
	// It is gone, or something else is open now: a new category, or the site after one was deleted.
	if (!next.getElementById(id)) {
		if (!box || !r.redirected) return location.assign(r.url);
		shut();
		if (new URL(r.url).pathname === "/category") openPart({ href: r.url });
		return hurry();
	}
	const was = new URL(r.url);
	if (was.pathname === "/category") {
		const now = `/category?name=${encodeURIComponent(was.searchParams.get("name"))}`;
		if (box) box.dataset.path = now;
		else history.replaceState(null, "", now);
	}
	renew(next, own);
	const note = $(`#${id} .saved`);
	(note ?? $(`#${id} form[action="${action}"] button`) ?? $(`#${id} button`))?.focus({ preventScroll: true });
	note?.scrollIntoView({ block: "nearest" });
	// It is about what was pressed just now, not about what is true later.
	if (note) setTimeout(() => note.remove(), 1e4);
	hurry();
}

/** What a self-saving form holds now is what the server has. */
function settle(form) {
	for (const e of form.elements) {
		if (["checkbox", "radio"].includes(e.type)) e.defaultChecked = e.checked;
		else if (e.type !== "hidden") e.defaultValue = e.value;
	}
}
/**
 * A form that saves itself. It stays as it is, so the focus does too, and so does what was typed beside it. The answer is only whether
 * it worked: rendering the whole page for it would take long. `keepalive`: it arrives also when the page is left at once.
 */
async function saveNow(form) {
	const told = $(".told [role=status]", form);
	told.textContent = "Saving…";
	refuse(form);
	let body, why;
	// What was clicked while it was on its way goes after it, so answers cannot cross.
	do {
		body = filled(form);
		form.dataset.sent = body;
		why = await post(form, "manual", body, true).then(failed, () => UNSURE);
	} while (!why && body !== filled(form) && form.checkValidity());
	delete form.dataset.sent;
	if (why) {
		// Clicks go back to what is true. Text stays, to correct it.
		for (const e of form.elements) if (["checkbox", "radio"].includes(e.type)) e.checked = e.defaultChecked;
		told.textContent = "";
		check();
		return form.isConnected ? refuse(form, why) : alert(why);
	}
	settle(form);
	check();
	const note = Object.assign(document.createElement("span"), { className: "saved", textContent: "Saved" });
	told.replaceChildren(note);
	setTimeout(() => note.remove(), 5000);
	// Another category, or other members: then other parts of the settings say something else.
	const own = form.closest(".part");
	if (own && /\/(describe|members)$/.test(form.action)) {
		const from = opened()?.dataset.path ?? location.pathname + location.search;
		const r = await fetch(from).catch(() => null);
		if (r?.ok && !r.redirected && own.isConnected) renew(parse(await r.text()));
		else if (r && !r.ok && from.startsWith("/category")) opened() ? shut() : location.assign("/site");
	}
	hurry();
}
// For text this comes when somebody leaves the field.
document.addEventListener("change", (e) => {
	const form = e.target.form;
	if (!form?.matches(".at-once")) return;
	check();
	if (!form.matches(".changed")) return;
	if (form.checkValidity()) form.requestSubmit();
	else $(".told [role=status]", form).textContent = "Not saved yet: fill in every field";
});
/** Sends what is not saved yet, when there is no time to wait for the answer. */
function flush(from = document) {
	for (const form of all(".at-once.changed", from)) {
		const body = filled(form);
		if (!form.checkValidity() || form.dataset.sent === body) continue;
		post(form, "manual", body, true).then(failed, () => UNSURE).then((why) => why && alert(why));
		settle(form);
	}
	check();
}
addEventListener("pagehide", () => flush());
/** Every switch in this block. They are saved together. */
document.addEventListener("click", (e) => {
	const button = e.target.closest("[data-all]");
	if (!button) return;
	const boxes = all("input[type=checkbox]:not(:disabled)", button.closest("fieldset"));
	for (const box of boxes) box.checked = !!button.dataset.all;
	boxes[0]?.dispatchEvent(new Event("change", { bubbles: true }));
});

document.addEventListener("submit", async (e) => {
	const form = e.target, button = e.submitter ?? $("button", form);
	if (form.method !== "post") return;
	e.preventDefault();
	// A form that saves itself looks for newer clicks when it is done.
	if (form.matches(".sent")) return;
	if (form.dataset.confirm && !(await sure(form.dataset.confirm, button.textContent.trim(), null, form.dataset.again))) return;
	form.classList.add("sent");
	button.setAttribute("aria-busy", "true");
	const action = form.getAttribute("action").split("/").at(-1);
	if (form.matches(".at-once")) await saveNow(form);
	else if (form.matches(".quick") || ["send", "stop", "delete-todo"].includes(action)) await inPlace(form);
	else if (form.closest(".part") && !["invite", "revoke"].includes(action)) await save(form);
	else return HTMLFormElement.prototype.submit.call(form);
	form.classList.remove("sent");
	button.removeAttribute("aria-busy");
	// Changed in the last moment before it was done.
	if (form.matches(".at-once.changed") && form.isConnected && !$(".refused", form) && form.checkValidity()) form.requestSubmit();
});

/** The settings of an agent or a category that lie beside the site. */
const opened = () => $("aside#settings[data-path]");

const differs = (e) =>
	e.type === "hidden" ? false
	: ["checkbox", "radio"].includes(e.type) ? e.checked !== e.defaultChecked
	: "defaultValue" in e && e.value !== e.defaultValue;
const check = () => { for (const f of all(".part form")) f.classList.toggle("changed", [...f.elements].some(differs)); };
document.addEventListener("input", check);
// Also after going back from an error: the browser puts back what was typed.
addEventListener("pageshow", () => {
	for (const f of all(".sent")) f.classList.remove("sent");
	for (const b of all("[aria-busy]")) b.removeAttribute("aria-busy");
	check();
});
addEventListener("beforeunload", (e) => { if ($(".changed:not(.sent,.at-once)")) e.preventDefault(); });

/* Categories: an administrator drags an agent to another one in the list. A finger cannot: there it is a field in the settings. */

let dragged = null;
const list = $("#list");
const over = (e) => dragged && e.target.closest?.("[data-group],[data-new]");
function endDrag() {
	dragged = null;
	list.classList.remove("sorting");
	for (const e of all(".over", list)) e.classList.remove("over");
}
async function regroup(name, group) {
	const body = new URLSearchParams({ group });
	const why = await fetch(`/agents/${name}/group`, { method: "POST", body, redirect: "manual", signal: AbortSignal.timeout(3e4) }).then(failed, () => UNSURE);
	if (why) {
		alert(why);
		return false;
	}
	say(group ? `${name} is now in ${group}` : `${name} is now in no category`);
	// The settings of this agent may be open, and saving them would put it back.
	const field = [path, opened()?.dataset.path].includes(`/agents/${name}`) && $("#set-top [name=group]");
	if (field) { field.value = field.defaultValue = group; check(); }
	await hurry();
	return true;
}
list?.addEventListener("dragstart", (e) => {
	const agent = e.target.closest?.("[data-agent]")?.dataset.agent;
	if (!agent || !$(".drops", list)) return;
	dragged = agent;
	e.dataTransfer.effectAllowed = "move";
	// Not at once: Chrome ends a drag when the page changes under it.
	setTimeout(() => { if (dragged) list.classList.add("sorting"); });
});
list?.addEventListener("dragover", (e) => {
	const to = over(e);
	for (const o of all(".over", list)) if (o !== to) o.classList.remove("over");
	if (!to) return;
	e.preventDefault();
	to.classList.add("over");
});
list?.addEventListener("drop", async (e) => {
	const to = over(e), name = dragged;
	if (!to) return;
	e.preventDefault();
	const from = $(`[data-agent="${name}"]`, list)?.closest("[data-group]").dataset.group;
	endDrag();
	let group = to.dataset.group;
	if ("new" in to.dataset) {
		group = await sure(`Which category should ${name} start?`, "Create category", Object.assign(document.createElement("input"), { maxLength: 40, placeholder: "Name of the category" }));
		if (!group) return;
	}
	if (group !== from) await regroup(name, group);
});
document.addEventListener("dragend", () => { if (dragged) endDrag(); });

/* What can be dragged to another place among its like: categories in the list, and the boxes of the settings. */

let carried = null;
/** `item` has the place, `handle` is what somebody takes it by. `done` gets what moved, the item it was dropped on, and whether it goes after that. */
function sortable(root, item, handle, done) {
	const end = () => {
		carried = null;
		for (const e of all(".before,.after", root)) e.classList.remove("before", "after");
	};
	root.addEventListener("dragstart", (e) => {
		const from = e.target.closest?.(handle)?.closest(item);
		if (!from) return;
		carried = { from, done };
		e.dataTransfer.effectAllowed = "move";
		e.dataTransfer.setData("text/plain", "");
	});
	const over = (e) => carried?.done === done && e.target.closest?.(item);
	const after = (to, e) => { const { top, height } = to.getBoundingClientRect(); return e.clientY > top + height / 2; };
	root.addEventListener("dragover", (e) => {
		const to = over(e);
		for (const o of all(".before,.after", root)) if (o !== to) o.classList.remove("before", "after");
		if (!to) return;
		e.preventDefault();
		to.classList.toggle("after", after(to, e));
		to.classList.toggle("before", !after(to, e));
	});
	root.addEventListener("drop", (e) => {
		const to = over(e);
		if (!to) return;
		e.preventDefault();
		const { from } = carried, later = after(to, e);
		end();
		if (to !== from) done(from, to, later);
	});
	root.addEventListener("dragend", () => { if (carried?.done === done) end(); });
}
// The order is the same for every administrator, so the relay keeps it.
if (list && $(".category", list)) sortable(list, "section[data-group]:not([data-group=''])", ".category", async (from, to, later) => {
	const category = from.dataset.group, before = (later ? to.nextElementSibling?.dataset.group : to.dataset.group) ?? "";
	if (before === category) return;
	const why = await fetch("/category/move", { method: "POST", body: new URLSearchParams({ category, before }), redirect: "manual", signal: AbortSignal.timeout(3e4) }).then(failed, () => UNSURE);
	if (why) return alert(why);
	say(`${category} moved`);
	await hurry();
});

/** How this browser likes the boxes of an agent's settings: in which order, and which are shut. A session has no harness, so that is in here anyway. */
const liked = { order: ["people", "harness", "instructions", "git", "mcp", "aegis", "machine", "reset"].map((id) => `set-${id}`), shut: [], ...JSON.parse(localStorage.getItem("boxes") ?? "{}") };
const keepBoxes = () => localStorage.setItem("boxes", JSON.stringify(liked));
const BOX = "aside#settings>.part.box";
function shutBox(part, shut) {
	part.classList.toggle("shut", shut);
	$("h3>button", part).ariaExpanded = String(!shut);
}
/** Every box gets its button, its place and whether it is shut. Again after each new one. */
function boxes() {
	const parts = all(BOX);
	for (const part of parts) {
		const h3 = $("h3", part);
		if ($("button", h3)) continue;
		const button = Object.assign(document.createElement("button"), { type: "button", title: "Drag to move, or Alt with the up and down arrows" });
		button.append(...h3.childNodes);
		h3.append(button);
		h3.draggable = true;
		shutBox(part, liked.shut.includes(part.id));
	}
	const at = (part) => { const i = liked.order.indexOf(part.id); return i < 0 ? 1e3 : i; };
	const sorted = [...parts].sort((a, b) => at(a) - at(b));
	// Not for nothing: what moves loses the focus.
	if (sorted.some((part, i) => part !== parts[i])) parts[0].parentElement.append(...sorted);
}
function moveBox(from, to, later) {
	const ids = all(BOX).map((part) => part.id).filter((id) => id !== from.id);
	ids.splice(ids.indexOf(to.id) + later, 0, from.id);
	// What is not on this page keeps its place.
	const next = ids.values();
	liked.order = [...new Set([...liked.order, ...ids])].map((id) => (ids.includes(id) ? next.next().value : id));
	keepBoxes();
	boxes();
	say(`${$("h3", from).textContent} is now number ${ids.indexOf(from.id) + 1}`);
}
sortable(document, BOX, `${BOX}>h3`, moveBox);
document.addEventListener("click", (e) => {
	const part = e.target.closest(`${BOX}>h3>button`)?.closest(BOX);
	if (!part) return;
	const shut = !part.matches(".shut");
	shutBox(part, shut);
	liked.shut = liked.shut.filter((id) => id !== part.id).concat(shut ? part.id : []);
	keepBoxes();
});
document.addEventListener("keydown", (e) => {
	const part = e.altKey && ["ArrowUp", "ArrowDown"].includes(e.key) && e.target.closest(`${BOX}>h3>button`)?.closest(BOX);
	if (!part) return;
	e.preventDefault();
	const later = e.key === "ArrowDown", to = all(BOX)[all(BOX).indexOf(part) + (later ? 1 : -1)];
	if (!to) return;
	moveBox(part, to, later);
	$("h3>button", part).focus();
});

/* The files that an agent reads. The settings have their names; the texts come from the page that has everything, once. */

const views = JSON.parse(localStorage.getItem("views") ?? "{}");
function viewAs(change) {
	Object.assign(views, change);
	localStorage.setItem("views", JSON.stringify(views));
	document.body.classList.toggle("raw", !!views.raw);
	document.body.classList.toggle("nowrap", !!views.nowrap);
	for (const b of all("[data-view]")) b.ariaPressed = String(b.dataset.view === "wrap" ? !views.nowrap : (b.dataset.view === "raw") === !!views.raw);
}
/** Puts the buttons above the text of a file. */
function viewer(file) {
	const bar = Object.assign(document.createElement("div"), { className: "views" });
	const button = (view, label) => Object.assign(bar.appendChild(document.createElement("button")), { type: "button", textContent: label }).dataset.view = view;
	if ($(":scope>.text", file)) { button("preview", "Preview"); button("raw", "Markdown"); }
	button("wrap", "Wrap");
	file.prepend(bar);
}
document.addEventListener("click", (e) => {
	const view = e.target.closest("[data-view]")?.dataset.view;
	if (!view) return;
	viewAs(view === "wrap" ? { nowrap: !views.nowrap } : { raw: view === "raw" });
	mark();
});
const texts = new Map();
/** Every file of this agent by its path, or undefined when the relay does not answer. */
function textsOf(files) {
	const { files: href, at } = files.dataset, key = `${href} ${at}`;
	if (!texts.has(key)) {
		texts.clear();
		texts.set(key, fetch(href, { signal: AbortSignal.timeout(3e4) }).then(async (r) => {
			if (!r.ok || r.redirected) throw 0;
			return new Map(all(".file", parse(await r.text())).map((f) => [f.dataset.file, f]));
		}).catch(() => { texts.delete(key); }));
	}
	return texts.get(key);
}
// Capture: this event does not bubble.
document.addEventListener("toggle", async (e) => {
	const doc = e.target;
	if (!doc.open || !doc.matches(".files .doc")) return;
	const link = $(":scope>div>a", doc);
	if (link) {
		link.ariaBusy = "true";
		const file = (await textsOf(doc.closest(".files")))?.get(doc.dataset.file)?.cloneNode(true);
		link.ariaBusy = null;
		if (!file || !link.isConnected) return; // the link stays
		viewer(file);
		link.replaceWith(file);
		viewAs();
	}
	mark();
}, true);
const wanted = (text) => new RegExp(text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
/** Marks what somebody searches in the files that are open, without a change to them. */
function mark() {
	const ranges = [];
	for (const files of all(".files")) {
		const text = $("input[type=search]", files).value.trim();
		if (text) for (const box of all(".doc[open]:not([hidden]) .file>:is(.text,pre)", files)) {
			if (!box.offsetHeight) continue;
			const walk = document.createTreeWalker(box, NodeFilter.SHOW_TEXT), first = ranges.length;
			for (let node; (node = walk.nextNode());) for (const hit of node.data.matchAll(wanted(text))) {
				const range = new Range();
				range.setStart(node, hit.index);
				range.setEnd(node, hit.index + hit[0].length);
				ranges.push(range);
			}
			if (ranges[first]) box.scrollTop += ranges[first].getBoundingClientRect().top - box.getBoundingClientRect().top - box.clientHeight / 3;
		}
	}
	// Older browsers only filter.
	if (window.Highlight) CSS.highlights.set("found", new Highlight(...ranges));
}
document.addEventListener("input", async (e) => {
	const files = e.target.matches("[type=search]") && e.target.closest(".files");
	if (!files) return;
	const found = e.target.value.trim() && (await textsOf(files)), text = e.target.value.trim(), docs = all(".doc", files);
	for (const doc of docs) {
		const file = found && found.get(doc.dataset.file), inside = file && $(":scope>pre", file).textContent;
		doc.hidden = !!text && !wanted(text).test(`${doc.dataset.file}\n${$("summary", doc).textContent}\n${inside || ""}`);
	}
	$(".none", files).hidden = docs.some((d) => !d.hidden);
	mark();
});
/** What needs the script, in settings that are new on the page. */
function dressSettings() {
	boxes();
	for (const input of all(".files>input")) input.hidden = false;
}
for (const file of all(".reads .file")) viewer(file);
viewAs();
dressSettings();

/* The message box */

const draft = "draft:" + path;
const keepDraft = () => { if (write) $("textarea", write).value ? sessionStorage.setItem(draft, $("textarea", write).value) : sessionStorage.removeItem(draft); };
if (write) {
	const box = $("textarea", write);
	box.value ||= sessionStorage.getItem(draft) ?? "";
	box.addEventListener("input", keepDraft);
	box.addEventListener("keydown", (e) => {
		if (e.key !== "Enter" || e.shiftKey || e.isComposing || !fine.matches) return;
		e.preventDefault();
		write.requestSubmit();
	});
}

/* The settings lie over the page on all but wide screens */

const wide = matchMedia("(min-width:1401px)");
let openedHere = false, wasOpen = false;
function overlay() {
	const open = !!pane && location.hash === "#settings" && !wide.matches;
	for (const e of [$("body>nav"), $("main")]) e.inert = open;
	if (open && !wasOpen) pane.focus({ preventScroll: true });
	if (!open && wasOpen) $(".gear").focus({ preventScroll: true });
	wasOpen = open;
}
/** The back button must not open again what was closed. */
function close() {
	if (openedHere) history.back();
	else location.replace("#");
	openedHere = false;
}
if (pane) {
	addEventListener("hashchange", overlay);
	wide.addEventListener("change", overlay);
	$(".gear").addEventListener("click", () => { openedHere = true; });
	$(".close a").addEventListener("click", (e) => { e.preventDefault(); close(); });
	overlay();
}
document.addEventListener("keydown", (e) => {
	if (e.key !== "Escape" || $("dialog[open],#menu")) return;
	const search = $(".search[open]");
	if (search) { search.open = false; $("summary", search).focus(); }
	else if (wasOpen) close();
	else shut();
});
// What is behind it cannot be clicked, so such a click lands on the body.
document.addEventListener("click", (e) => { if (e.target !== document.body) return; if (wasOpen) close(); else if ($("main").inert) shut(); });
$(".back")?.addEventListener("click", (e) => {
	if (document.referrer !== location.origin + "/") return;
	e.preventDefault();
	history.back();
});

/* The keyboard on a phone: Android makes the page smaller by itself, an iPhone lays it over the page. */

let ended = true;
if (thread) {
	new ResizeObserver(() => { if (ended) thread.scrollTop = thread.scrollHeight; }).observe(thread);
	thread.addEventListener("scroll", () => { ended = atEnd(); }, { passive: true });
}
window.visualViewport?.addEventListener("resize", () => {
	const covered = innerHeight - visualViewport.height * visualViewport.scale > 100;
	document.documentElement.style.setProperty("--full", covered ? `${visualViewport.height}px` : "100dvh");
	if (covered) scrollTo(0, 0);
});

/* The Construction Site. The server sends the cards in frames, by category or by machine; here they get their place, their frames and the lines between them. */

const canvas = $("#canvas");
const GAP = 28, PAD = 16, HEAD = 44, HOUR = 36e5, LEAST = 0.2, READABLE = 0.7;
const between = (low, n, high) => Math.min(high, Math.max(low, n));
/** Where somebody put the cards, by frame and name: in another frame it gets a new place. */
let arranged = JSON.parse(localStorage.getItem("site") ?? "{}");
let frames = [], size = [0, 0];
/** Until somebody moves the view, everything stays in it. */
let look = { x: 0, y: 0, z: 1 }, fitted = true;
/** It only moved to show what has its settings open, so it goes back when they close. */
let away = false;
/** The fingers or the mouse button that are down, and what they do. */
const held = new Map();
let grip = null, single = false, moved = false;
/** The line that somebody is drawing: from which card, and to which point. */
let wire = null;
/** A frame without agents. */
const EMPTY = 100;

const byCategory = () => $("#site").dataset.by === "category";
function box({ cards, fixed, x: left, y: top }) {
	const [w, h] = size;
	if (fixed) return fixed;
	if (!cards.length) return { x: left, y: top, w: w + 2 * PAD, h: HEAD + EMPTY };
	const xs = cards.map((c) => c.x), ys = cards.map((c) => c.y);
	const [x, y] = [Math.min(...xs) - PAD, Math.min(...ys) - HEAD];
	return { x, y, w: Math.max(...xs) + w + PAD - x, h: Math.max(...ys) + h + PAD - y };
}
function around(boxes) {
	const [x, y] = [Math.min(...boxes.map((b) => b.x)), Math.min(...boxes.map((b) => b.y))];
	return { x, y, w: Math.max(...boxes.map((b) => b.x + b.w)) - x, h: Math.max(...boxes.map((b) => b.y + b.h)) - y };
}

/** Everything that has no place yet gets one: in its frame when that has one, otherwise in rows below the rest. */
function arrange() {
	frames = all(".frame", canvas).map((frame) => ({
		frame,
		x: arranged[`f/${frame.dataset.group}`]?.[0],
		y: arranged[`f/${frame.dataset.group}`]?.[1],
		cards: all(".card", frame).map((li) => { const [x, y] = arranged[li.dataset.key] ?? []; return { li, x, y }; }),
	}));
	if (!frames.length) return draw();
	const first = $(".card", canvas);
	size = first ? [first.offsetWidth, first.offsetHeight] : [264, 252];
	const loose = [...frames.filter((f) => !f.cards.length), ...frames.flatMap((f) => f.cards)].filter((c) => c.x === undefined);
	// The settings beside it make the canvas narrower, and that alone may not move anything.
	const room = canvas.clientWidth + (beside.matches && opened() ? opened().offsetWidth + 8 : 0);
	// Rows wider than the canvas can still give bigger cards, because everything is made to fit. When it cannot fit
	// readably, as on a phone, the rows stay within the canvas, and only the height does not.
	const tries = [1, 1.25, 1.5, 2].map((wider) => {
		for (const c of loose) c.x = c.y = undefined;
		flow(room * wider - 2 * GAP);
		return { z: whole(room), at: loose.map((c) => [c.x, c.y]) };
	});
	const most = tries.reduce((a, b) => (b.z > a.z ? b : a)), best = most.z < READABLE ? tries[0] : most;
	loose.forEach((c, i) => { [c.x, c.y] = best.at[i]; });
	for (const f of frames) ({ x: f.x, y: f.y } = box(f));
	fitted ? fit() : draw();
}
function flow(wide) {
	const [w, h] = size, room = Math.max(wide, w + 2 * PAD);
	const placed = frames.map((f) => ({ ...f, cards: f.cards.filter((c) => c.x !== undefined) })).filter((f) => f.cards.length || f.x !== undefined);
	const old = placed.length ? around(placed.map(box)) : { x: 0, y: -GAP, h: 0 };
	let [x, y, row] = [old.x, old.y + old.h + GAP, 0];
	for (const f of frames) {
		const { cards } = f;
		if (!cards.length && f.x !== undefined) continue;
		const known = cards.filter((c) => c.x !== undefined), loose = cards.filter((c) => c.x === undefined);
		const cols = between(1, Math.ceil(Math.sqrt(loose.length)), Math.floor((room - 2 * PAD + GAP) / (w + GAP)));
		let from;
		// The agent that comes into an empty frame stays where that is.
		if (!known.length && cards.length && f.x !== undefined) from = [f.x + PAD, f.y + HEAD];
		else if (known.length) from = [Math.min(...known.map((c) => c.x)), Math.max(...known.map((c) => c.y)) + h + GAP];
		else {
			const wide = cols * (w + GAP) - GAP + 2 * PAD;
			if (x > old.x && x + wide > old.x + room) [x, y, row] = [old.x, y + row + GAP, 0];
			from = [x + PAD, y + HEAD];
			if (!cards.length) [f.x, f.y] = [x, y];
			x += wide + GAP;
			row = Math.max(row, cards.length ? Math.ceil(loose.length / cols) * (h + GAP) - GAP + HEAD + PAD : HEAD + EMPTY);
		}
		loose.forEach((c, i) => { c.x = from[0] + (i % cols) * (w + GAP); c.y = from[1] + Math.floor(i / cols) * (h + GAP); });
	}
}
/** How big everything can be drawn and still fit. */
function whole(room = canvas.clientWidth) {
	const { w, h } = around(frames.map(box));
	return Math.min((room - 2 * GAP) / w, (canvas.clientHeight - 3 * GAP) / h, 1);
}

/** From the side of one card that faces the other, with an arrow at each end that gets messages. */
function line(a, b, toA, toB) {
	const [w, h] = size, [dx, dy] = [b.x - a.x, b.y - a.y];
	const [ux, uy] = Math.abs(dx) - w > Math.abs(dy) - h ? [Math.sign(dx), 0] : [0, Math.sign(dy) || 1];
	const end = (c, s) => [c.x + (w / 2) * (1 + s * ux), c.y + (h / 2) * (1 + s * uy)];
	const [[x1, y1], [x2, y2]] = [end(a, 1), end(b, -1)];
	const bend = Math.max(24, Math.abs(ux ? x2 - x1 : y2 - y1) / 2);
	const head = (x, y, s) => `M${x - s * 8 * ux - 5 * uy} ${y - s * 8 * uy - 5 * ux}L${x} ${y}L${x - s * 8 * ux + 5 * uy} ${y - s * 8 * uy + 5 * ux}`;
	return `M${x1} ${y1}C${x1 + bend * ux} ${y1 + bend * uy} ${x2 - bend * ux} ${y2 - bend * uy} ${x2} ${y2}${toB ? head(x2, y2, 1) : ""}${toA ? head(x1, y1, -1) : ""}`;
}

function draw() {
	const { x, y, z } = look, world = $("#site");
	world.style.transform = frames.length ? `translate(${x}px,${y}px) scale(${z})` : "";
	canvas.style.backgroundPosition = `${x}px ${y}px`;
	canvas.style.backgroundSize = `${24 * z}px ${24 * z}px`;
	const put = (e, left, top) => { e.style.left = `${left}px`; e.style.top = `${top}px`; };
	const cards = new Map(), pairs = new Map();
	for (const f of frames) {
		const b = box(f);
		put(f.frame, b.x, b.y);
		f.frame.style.width = `${b.w}px`;
		f.frame.style.height = `${b.h}px`;
		for (const c of f.cards) {
			put(c.li, c.x - b.x, c.y - b.y);
			cards.set(c.li.dataset.name, c);
		}
	}
	const chosen = $(".card:has(:focus-visible)", world)?.dataset.name ?? $(".card:hover", world)?.dataset.name;
	for (const [name, c] of cards) {
		for (const { dataset: { to, at, mate } } of all("[data-to]", c.li)) {
			// Its frame says already that everybody there may talk, so such a line only shows that they do.
			if (byCategory() && mate !== undefined && Date.now() - at > HOUR && ![name, to].includes(chosen)) continue;
			const [a, b] = [name, to].sort(), pair = pairs.get(`${a} ${b}`) ?? { a, b, at: 0, can: {}, stays: {} };
			pair.can[to] = true;
			pair.stays[to] = mate !== undefined;
			pair.at = Math.max(pair.at, +at);
			pairs.set(`${a} ${b}`, pair);
		}
	}
	const svg = $(".lines", world);
	svg.classList.toggle("some", [...pairs.values()].some((p) => [p.a, p.b].includes(chosen)));
	lines = [...pairs.values()];
	// Only numbers and fixed words go in here. Not again when nothing changed: a line that is replaced under the mouse cannot be clicked.
	const drawn = lines.map((p, i) => {
		const c = [Date.now() - p.at < HOUR && "recent", [p.a, p.b].includes(chosen) && "chosen"].filter(Boolean).join(" ");
		const d = line(cards.get(p.a), cards.get(p.b), p.can[p.a], p.can[p.b]);
		return `<path class="hit" data-line="${i}" d="${d}"/><path class="${c}" d="${d}"/>`;
	}).join("") + (wire ? `<path class="drawing" d="M${wire.card.x + size[0]} ${wire.card.y + size[1] / 2}L${wire.x} ${wire.y}"/>` : "");
	if (svg.drawn !== drawn) svg.innerHTML = svg.drawn = drawn;
	// What has its settings open.
	const [open, query] = (opened()?.dataset.path ?? "").split("?"), group = open === "/category" ? new URLSearchParams(query).get("name") : null;
	for (const [name, c] of cards) c.li.classList.toggle("open", open === `/agents/${name}`);
	for (const f of frames) f.frame.classList.toggle("open", !!group && f.frame.dataset.group === group);
	for (const a of all("#list a[data-agent]")) a.classList.toggle("open", open === `/agents/${a.dataset.agent}`);
	for (const a of all("#list .category")) a.classList.toggle("open", !!group && a.closest("[data-group]").dataset.group === group);
}
let lines = [];

async function link(from, to, way) {
	const why = await fetch(`/agents/${from}/link`, { method: "POST", body: new URLSearchParams({ to, way }), redirect: "manual", signal: AbortSignal.timeout(3e4) }).then(failed, () => UNSURE);
	if (why) return alert(why);
	say("Saved");
	await hurry();
}
/** Which way a line goes. */
function lineMenu({ a, b, can, stays }, x, y) {
	$("#menu")?.remove();
	const menu = Object.assign(document.createElement("div"), { id: "menu", popover: "auto" });
	menu.setAttribute("role", "menu");
	const fixed = stays[a] || stays[b], now = can[a] && can[b] ? "both" : can[b] ? "to" : "from";
	if (!(stays[a] && stays[b])) {
		for (const [way, text] of [["both", "Both ways"], ["to", `Only ${a} to ${b}`], ["from", `Only ${b} to ${a}`], ["none", "Remove the line"]]) {
			const button = Object.assign(document.createElement("button"), { type: "button", textContent: text, className: way === "none" ? "danger" : "" });
			button.setAttribute("role", "menuitemradio");
			button.ariaChecked = String(way === now);
			button.onclick = () => { menu.hidePopover(); if (way !== now) link(a, b, way); };
			menu.append(button);
		}
	}
	if (fixed) menu.append(Object.assign(document.createElement("p"), { textContent: "Part of this comes from their category or an orchestrator, and stays. Change that in the settings there." }));
	document.body.append(menu);
	menu.addEventListener("toggle", (e) => { if (e.newState === "closed") menu.remove(); });
	menu.showPopover();
	menu.style.left = `${between(8, x, innerWidth - menu.offsetWidth - 8)}px`;
	menu.style.top = `${between(8, y, innerHeight - menu.offsetHeight - 8)}px`;
	$("button", menu)?.focus();
}

/** The button shows everything, however small. By itself the page stays readable, and shows the first part. */
function fit(small) {
	fitted = true;
	away = false;
	if (frames.length) {
		const all = around(frames.map(box)), [w, h] = [canvas.clientWidth, canvas.clientHeight];
		const z = small || whole() >= READABLE ? Math.max(LEAST, whole()) : between(READABLE, (w - 2 * GAP) / all.w, 1);
		// What does not fit starts at its top left corner.
		look = { x: Math.max(GAP, (w - all.w * z) / 2) - all.x * z, y: Math.max(GAP, (h - all.h * z) / 2) - all.y * z, z };
	}
	draw();
}
function pan(dx, dy) {
	look.x += dx;
	look.y += dy;
	fitted = away = false;
	draw();
}
/** What is at this point of the canvas stays there. */
function zoom(by, x = canvas.clientWidth / 2, y = canvas.clientHeight / 2) {
	const z = between(LEAST, look.z * by, 2), real = z / look.z;
	look = { x: x - (x - look.x) * real, y: y - (y - look.y) * real, z };
	fitted = away = false;
	draw();
}

/** There is room for the settings beside the canvas. Otherwise they lie over the page. */
const beside = matchMedia("(min-width:1101px)");
const cover = () => { for (const e of [$("body>nav"), $("main")]) e.inert = !!opened() && !beside.matches; };
/** Closes the settings beside the site. `next`: others take their place. */
function shut(next) {
	const box = opened();
	if (!box) return;
	// Closing does not make a field say that it changed.
	check();
	flush(box);
	box.remove();
	if (next) return;
	document.body.classList.remove("docked");
	cover();
	// What opened it was drawn again since.
	box.from?.()?.focus({ preventScroll: true });
	away ? fit() : draw();
	hurry();
}
let asked = 0;
/** The settings of an agent or a category, beside the site. Not inside it, because that is drawn again all the time. */
async function openPart(link) {
	const mine = ++asked;
	link.ariaBusy = "true";
	const to = new URL(link.href), at = link.dataset?.open;
	const r = await fetch(to.pathname + to.search).catch(() => null);
	const next = r?.ok && !r.redirected && parse(await r.text().catch(() => ""));
	const parts = next ? all(".part[id]", next) : [];
	link.ariaBusy = null;
	if (!parts.length) return location.assign(link.href);
	// Something else was clicked since.
	if (mine !== asked || $("dialog[open]")) return;
	const old = opened();
	shut(true);
	const box = Object.assign(document.createElement("aside"), { id: "settings", tabIndex: -1 });
	const [head, title, close] = ["div", "h2", "button"].map((tag) => document.createElement(tag));
	box.dataset.path = to.pathname + to.search;
	if (link.dataset) {
		const key = keyOf(link), where = link.closest("#list") ? "#list" : "main";
		box.from = () => all(`${where} [data-open]`).find((e) => keyOf(e) === key);
	} else box.from = old?.from;
	title.id = "opened";
	title.textContent = $("[data-title]", next).dataset.title;
	box.setAttribute("aria-labelledby", title.id);
	head.className = "close";
	Object.assign(close, { type: "button", textContent: "Close" });
	close.onclick = () => shut();
	head.append(title, close);
	if (to.pathname !== "/category") head.insertBefore(Object.assign(document.createElement("a"), { className: "button", href: to.pathname, textContent: "Open chat" }), close);
	box.append(head, ...parts);
	$("main").after(box);
	document.body.classList.add("docked");
	cover();
	tell(box);
	dressSettings();
	box.focus({ preventScroll: true });
	const part = at && $(`#${at}`, box);
	if (part) { shutBox(part, false); part.scrollIntoView(); }
	const whole = fitted || away;
	whole ? fit() : draw();
	const card = $(".card.open,.frame.open", canvas);
	if (card) reveal(card);
	away = whole && !fitted;
}
/** The browser cannot scroll to something on the canvas, so the canvas goes there. */
function reveal(card) {
	const [c, v] = [card.getBoundingClientRect(), canvas.getBoundingClientRect()];
	const into = (from, to, low, high) => (from < low + GAP / 2 ? low + GAP - from : to > high - GAP / 2 ? Math.max(high - GAP - to, low + GAP - from) : 0);
	const [dx, dy] = [into(c.left, c.right, v.left, v.right), into(c.top, c.bottom, v.top, v.bottom)];
	if (dx || dy) pan(dx, dy);
}

if (canvas) {
	beside.addEventListener("change", cover);
	const inWorld = (e) => { const { left, top } = canvas.getBoundingClientRect(); return { x: (e.clientX - left - look.x) / look.z, y: (e.clientY - top - look.y) / look.z }; };
	const cardAt = ({ x, y }) => frames.flatMap((f) => f.cards).find((c) => x > c.x && x < c.x + size[0] && y > c.y && y < c.y + size[1]);
	canvas.addEventListener("pointerdown", (e) => {
		if (e.button) return;
		if (!held.size) {
			moved = false;
			// Only a mouse or a pen moves cards: with a finger, looking around would rearrange them.
			const li = e.target.closest(".card"), title = e.target.closest(".frame h2");
			const mine = e.pointerType === "touch" ? null : frames.find((f) => f.frame.contains(li ?? title));
			grip = mine ? (li ? mine.cards.filter((c) => c.li === li) : [mine, ...mine.cards]) : null;
			single = !!li;
			const card = e.target.closest(".wire") && frames.flatMap((f) => f.cards).find((c) => c.li === li);
			wire = card ? { card, ...inWorld(e) } : null;
		}
		held.set(e.pointerId, [e.clientX, e.clientY]);
	});
	canvas.addEventListener("pointermove", (e) => {
		const was = held.get(e.pointerId);
		if (!was) return;
		const [dx, dy] = [e.clientX - was[0], e.clientY - was[1]];
		if (!moved && Math.hypot(dx, dy) < 5) return;
		moved = true;
		canvas.setPointerCapture(e.pointerId); // not at once, or a click would no longer reach the link
		canvas.classList.add("moving");
		held.set(e.pointerId, [e.clientX, e.clientY]);
		const other = [...held].find(([id]) => id !== e.pointerId)?.[1];
		if (wire) {
			Object.assign(wire, inWorld(e));
			const to = cardAt(wire);
			for (const c of frames.flatMap((f) => f.cards)) c.li.classList.toggle("target", c === to && c !== wire.card);
			draw();
		} else if (other) {
			const { left, top } = canvas.getBoundingClientRect();
			const far = ([x, y]) => Math.max(1, Math.hypot(x - other[0], y - other[1]));
			zoom(far([e.clientX, e.clientY]) / far(was), other[0] - left, other[1] - top);
		} else if (grip) {
			// A card can leave its category, so that does not grow with it.
			const own = single && byCategory() && frames.find((f) => f.cards.includes(grip[0]));
			if (own && !own.frame.matches(".loose")) own.fixed ??= box(own);
			for (const c of grip) { c.x += dx / look.z; c.y += dy / look.z; }
			fitted = away = false;
			draw();
		} else pan(dx, dy);
	});
	const keep = () => {
		for (const c of frames.flatMap((f) => f.cards)) arranged[c.li.dataset.key] = [c.x, c.y];
		if (byCategory()) for (const f of frames) { const { x, y } = box(f); arranged[`f/${f.frame.dataset.group}`] = [x, y]; }
		localStorage.setItem("site", JSON.stringify(arranged));
	};
	/** With its middle in the frame of another category, the card moves there. Outside every frame it has none. False when it stays. */
	const moveOver = (card) => {
		const own = frames.find((f) => f.cards.includes(card)), [x, y] = [card.x + size[0] / 2, card.y + size[1] / 2];
		const inside = (b, more = 0) => x > b.x - more && x < b.x + b.w + more && y > b.y - more && y < b.y + b.h + more;
		if (own.fixed && inside(own.fixed)) return false;
		const into = frames.find((f) => f !== own && !f.frame.matches(".loose") && inside(box(f)));
		// A little over the edge only makes the frame bigger.
		if (!into && (!own.fixed || inside(own.fixed, size[1] / 2))) return false;
		const { name, key } = card.li.dataset, group = into?.frame.dataset.group ?? "", was = arranged[key];
		keep();
		arranged[`c/${group}/${name}`] = [card.x, card.y];
		// Its frame stays as it is until the server has answered.
		regroup(name, group).then((done) => {
			if (done) delete arranged[key];
			else if (was) arranged[key] = was;
			else delete arranged[key];
			localStorage.setItem("site", JSON.stringify(arranged));
			arrange();
		});
		return true;
	};
	const drop = (e) => {
		if (!held.delete(e.pointerId) || held.size) return;
		canvas.classList.remove("moving");
		if (wire) {
			const { card } = wire, to = moved && e.type === "pointerup" && cardAt(wire);
			wire = null;
			for (const li of all(".target", canvas)) li.classList.remove("target");
			draw();
			if (to && to !== card) link(card.li.dataset.name, to.li.dataset.name, "both");
			return;
		}
		if (!grip || !moved) return;
		if (single && byCategory() && moveOver(grip[0])) return;
		for (const f of frames) delete f.fixed;
		keep();
		draw();
	};
	for (const type of ["pointerup", "pointercancel"]) addEventListener(type, drop);
	canvas.addEventListener("click", (e) => { if (moved && e.detail) e.preventDefault(); }, true);
	for (const type of ["click", "contextmenu"]) canvas.addEventListener(type, (e) => {
		const hit = e.target.closest(".hit");
		if (!hit || (moved && type === "click")) return;
		e.preventDefault();
		lineMenu(lines[hit.dataset.line], e.clientX, e.clientY);
	});
	canvas.addEventListener("wheel", (e) => {
		e.preventDefault();
		const unit = e.deltaMode ? 16 : 1, { left, top } = canvas.getBoundingClientRect();
		if (e.ctrlKey || e.metaKey) zoom(Math.exp(-between(-25, e.deltaY * unit, 25) / 100), e.clientX - left, e.clientY - top);
		else pan(-e.deltaX * unit, -e.deltaY * unit);
	}, { passive: false });
	for (const type of ["pointerover", "focusin", "focusout"]) canvas.addEventListener(type, () => { if (!held.size) draw(); });
	canvas.addEventListener("pointerleave", () => draw());
	// The one that Tab reached.
	addEventListener("keyup", (e) => {
		const card = e.key === "Tab" && document.activeElement.closest(".card");
		if (card) reveal(card);
	});
	const does = {
		in: () => zoom(1.25),
		out: () => zoom(0.8),
		fit: () => fit(true),
		tidy() { arranged = {}; localStorage.setItem("site", "{}"); fitted = true; arrange(); },
	};
	for (const b of all("[data-canvas]")) b.addEventListener("click", does[b.dataset.canvas]);
	// Also runs once at the start.
	new ResizeObserver(() => { if (fitted) arrange(); }).observe(canvas);
	arrange();
}

document.addEventListener("click", (e) => {
	const link = e.target.closest("a[data-open]");
	if (!link || !canvas || e.defaultPrevented || e.ctrlKey || e.metaKey || e.shiftKey) return;
	e.preventDefault();
	openPart(link);
});

/* The rest */

/** The setup guide: dims the page around what to press next. */
const spot = $("#guide") && document.body.appendChild(Object.assign(document.createElement("div"), { className: "spot", hidden: true }));
let pointed;
function point() {
	const at = spot && $("#guide .step")?.dataset.at, target = at && !$("aside#settings[data-path]") && $(at);
	if (target && pointed !== at) target.scrollIntoView({ block: "nearest" });
	pointed = at;
	const r = target && target.getBoundingClientRect();
	if (spot) spot.hidden = !r?.width;
	if (!r?.width) return;
	// It lies at the top when it would cover more of that at the bottom.
	const card = $("#guide"), covers = (up) => {
		card.classList.toggle("up", up);
		const g = card.getBoundingClientRect(), both = (a, b, c, d) => Math.max(0, Math.min(b, d) - Math.max(a, c));
		return both(g.left, g.right, r.left, r.right) * both(g.top, g.bottom, r.top, r.bottom);
	};
	if (covers(false) <= covers(true)) card.classList.remove("up");
	const more = 6;
	for (const [side, px] of [["left", r.left - more], ["top", r.top - more], ["width", r.width + 2 * more], ["height", r.height + 2 * more]]) spot.style[side] = `${px}px`;
}
if (spot) {
	addEventListener("resize", point);
	document.addEventListener("scroll", point, { capture: true, passive: true });
	document.fonts.ready.then(point);
	// The canvas moves without scrolling.
	canvas?.addEventListener("pointermove", point);
	canvas?.addEventListener("wheel", point, { passive: true });
	document.addEventListener("click", () => setTimeout(point, 50));
}

const ask = $("#ask");
if (ask) {
	ask.hidden = !unasked().length;
	ask.onclick = () => { localStorage.removeItem("unasked"); ask.hidden = true; say("It asks again"); };
}

/** It worked: a checkmark in place of its icon. */
function tick(button) {
	button.classList.add("copied");
	setTimeout(() => button.classList.remove("copied"), 2000);
}
async function copy(button) {
	const text = button.dataset.copy;
	try {
		await navigator.clipboard.writeText(text);
	} catch {
		// Not allowed: then it is selected, to copy by hand.
		const from = button.parentElement.querySelector("pre");
		if (from) getSelection().selectAllChildren(from);
		return say("Could not copy. The text is selected.");
	}
	say("Copied");
	tick(button);
}
document.addEventListener("click", (e) => {
	const b = e.target.closest("[data-copy],[data-back],#fresh");
	if (!b) return;
	if (b.id === "fresh") { newest(); thread.focus({ preventScroll: true }); }
	else if ("back" in b.dataset) { e.preventDefault(); history.back(); }
	else copy(b);
});
$(".search")?.addEventListener("toggle", (e) => { if (e.target.open) $("input", e.target).focus(); });
thread?.addEventListener("scroll", () => { if (atEnd()) $("#fresh").hidden = true; }, { passive: true });

for (const r of regions) dress(r);
tell();
markUnread();
$("#list [aria-current]")?.scrollIntoView({ block: "nearest" });
newest();
document.fonts.ready.then(newest);
// On a phone the pane only shows once the page has loaded.
addEventListener("load", () => {
	if (!new URLSearchParams(location.search).has("saved")) return;
	$(".saved")?.scrollIntoView({ block: "center" });
	$(".saved")?.focus({ preventScroll: true });
	history.replaceState(null, "", location.pathname + location.hash);
});
timer = setTimeout(refresh, 2000);
