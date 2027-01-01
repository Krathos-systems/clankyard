# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

`README.md` says what it is and how to set it up, and `docs/guide.md` how to use it. This file holds the reasons.
The pictures and films in `docs/images/` show made-up agents. `banner.svg` draws the robots as `figure` in `relay/src/ui.rs` does, with its letters as shapes, because GitHub loads no fonts. Never replace them with ones of a real relay: they name people and machines.

## Who decides what

- **The relay decides, the runner obeys.** The prompts, the system prompt and every rule come from `relay/`, so a change
  reaches containers on other people's machines without an update there.
- **The relay hands out the runner too** (the user, 2026-12-31): `launcher.mjs` in the image fetches `runner.mjs` and `harnesses.mjs` at each start, and again when `/poll` names another id. So a fix there needs no
  update on other people's machines. It gives the relay nothing new: it could already have an agent run anything. What root owns (the entrypoint, the firewall, the managed rules) stays in the image, and
  images are never updated by themselves, because that needs Docker's socket, which is root on that machine.
- **`CLANKYARD_IMAGE` in `client/Dockerfile` says which runner fits.** Raise it when the runner needs something new of the image, such as another version of a harness. Older images then keep the runner they came with.
- **A machine makes its own tunnel key** and registers it with a single-use code. The code is the only thing worth stealing, and only
  until it is used.
- **An agent is its tunnel address.** WireGuard ties a key to one `/32`, so there are no tokens. This holds only because the
  relay's firewall (`relay/src/wg.rs`) drops anything for `10.77.0.1` that did not come through `wg0`.
- **Each agent has a preshared key too** (2026-12-30), made by the relay and kept with its other secrets. One that joined before has none, and is cut off until
  somebody runs a new install command. An older relay does not know these keys, so going back cuts off every agent.
- **An install command must be started within 5 minutes** (the user, 2026-12-30), and the page then shows a new one. Getting the script starts it (`start` in `yard.rs`), and its code then has an hour,
  because the script needs it again at the end. Codes are made when an administrator looks at the page, so an unwatched offer has none.
- **One command for several agents runs the install script of each** (`swarm.sh`, the user, 2027-01-01), so there is one way to install. Its code becomes the code of each (`start_all`), and only of agents that no machine has: it can take nobody over.
  The Claude token of the first is passed on there, in the terminal, and never by the relay. It is a `setup-token`, which does not renew itself, so sharing it logs nobody out. A session's login does renew, so each has its own.
- **OpenBao keeps one version of each secret** (`max_versions` in `init.sh`), or a replaced key would stay readable. Its audit log goes to Docker's log, which has a limit: OpenBao answers nothing when it cannot write it.
- **Clients reach port 8000 on the relay and nothing else**: not each other, not Valkey, not the page.
- **A user reaches only what `open_to_users` in `relay/src/main.rs` lists**, so a new route is closed to them until it is added there.
  `/live` takes a path of its own, so `view_of` filters too. Never show a user the install command: whoever runs it takes over the agent.
- **The Construction Site (`/site`) is for administrators**, because it names every machine and folder. `/live` is open to users, so `is_site` in `ui.rs` checks it there.
- **`UI_USERS` goes before the people added on the page** and is always administrator, so nobody can be locked out from the page.
- **A nickname is only for showing** (`nicks`, by login name). Who somebody is stays their login, also in `user:NAME`, so a new nickname gives and takes nothing.
- **A login is a random token in a cookie**; Valkey holds only its hash, tied to the password it was made with. So a new password or a removed person ends it, without a list to clean.
- **An agent gets its SSH key, so the repositories chosen on the page are no wall.** They are what is cloned and what its rules name. The user chose
  this on 2026-12-26 over a relay that stands in between. What must hold is set on the git server, for that key.
- **What a container says about its account and machine, and what Claude reads there, is information, not proof.** The agent could report anything.
- **Inside a container these are rules, not walls.** An agent runs as the same user as its runner and could call `/done`
  itself. The hop limit stops accidents, not malice. What must hold is enforced by the relay or by the entrypoint, as root.

## Why it is built this way

- **The relay is Rust, the runner is JavaScript.** The user asked for Rust on 2026-12-25; the relay was JavaScript before. The runner sits
  beside Claude Code in an image that has Node anyway. ClankYard's MCP tools need so little of MCP that `mcp.rs` is written by hand.
- **MCP servers run in the agent's container** (`servers.rs`), decided by the user on 2026-12-26 after a bridge beside the relay seemed clunky. Since 2026-12-28 they come from Aegis,
  and since 2026-12-31 also from the repositories: the form to add one and the gateway for keys that an agent must not see (`tools.rs`, `mock-gateway/`) are gone, and are in git before that day. The runner writes one file, and the harness starts what is in it and nothing else: `--strict-mcp-config` for a
  responder on Claude Code, `managed-mcp.json` for a session, and for the others the file in their own folder.
- **An agent has keys for its MCP files** (`mcp_keys`, the user, 2026-12-31), because without Aegis a repository's file was the only place for one. Only values are kept: the form to add a server stays gone. The runner fills them in (`fill`),
  only in servers that are on, so all harnesses take the same `${NAME}`. Any server that is on can ask for any of them, and the page says so. An orchestrator can switch servers on, but never reads or sets a key.
- **A managed `PreToolUse` hook allows `mcp__*`**, because Claude Code takes no such wildcard as an allow rule (2.1.358). Which servers there are is the rule.
- **The relay makes accounts through Aegis's API, not with the tools of `aegis-mcp`** (2026-12-28). Those give a new key to the model, so it ends up in a conversation and in the steps.
- **`aegisOwn` is the address of the Aegis that made the account, not a yes or no.** Ids start at 1 on every server, so after a new connection the relay could change or delete somebody else's.
- **A new account in Aegis may read there** (the user, 2027-01-01), and the same call makes its token. Older accounts keep what they have.
- **What an agent may do in Aegis is what Aegis says** (`accessLevel`, asked by `look` with the agent's own token), not what the relay gave: somebody can change it there. OpenBao's copy only counts until the first answer.
- **Aegis has no call that only ends a token**, so `end_token` asks for a new one and drops it.
- **Servers from Aegis and from a tracked `.mcp.json` start off** (tracked ones are used since 2026-12-31, decided by the user). A switch goes by name, so whoever can push to that repository can change what a server that is on runs here.
- **No toolchain on the host or in the CI image.** The Dockerfile and `test.yml` each bring their own Rust.
- **`epoch` and `reload` are text, not numbers.** The runner compares them with what it kept on disk.
- **`claude -p --resume` for each batch, not Claude Code's channels.** Channels are a research preview, are ignored under
  `-p`, and ask a question at start that a container cannot answer (checked 2026-12-25 on 2.1.358).
- **An agent that shares the git key or name has nothing of it in its own fields** (`shares_key`, `shares_name`, filled in by `load`, left out by `set_git`), so a change reaches it. It gets the
  private key only with a repository: `key_for`.
- **A harness has two logins** (the user, 2026-12-29): one saved on the relay (`Login` in `bao.rs`), or its own in the container, marked by a file `signed-in`. `GET /login` gives an agent only the saved one of the harness
  chosen for it. So whoever is in a container reads one key, not all. Claude Code has only the second kind.
  Its token from the install is reported apart from those (`given`), because it is in the container's environment, so **Log out** cannot remove it.
- **An agent can run on a person's logins** (`runs_on`, the user, 2026-12-30), and only that person can choose so. Never fall back to the shared login when theirs is missing: it would be on somebody else's account.
- **The log in buttons run the harness's own login in the agent's container** (the user, 2026-12-30), and the relay never keeps what comes of it. A real redirect back is not possible: Anthropic and OpenAI send people only to addresses
  of their own programs. Once for each agent, because such a login renews itself: two that share it log each other out. `signIn` asks, and `loginId` says which wish an answer is about.
- **The page shows no address that a container made up**: ChatGPT's is fixed, and Claude's must begin with `CLAUDE_LOGIN`. The code for Claude passes through Valkey (`signPaste`) and is deleted when the login ends; only the program that asked can use it.
- **A full Claude login could bring its owner's connectors**, such as their mail, so `env` in `harnesses.mjs` turns those off.
- **The relay keeps no Claude login and passes none on** (the user, 2026-12-30), shared or of a person: Anthropic does not let developers do that with Claude.ai logins (its legal page, 2026-12-30). Each agent logs in itself, at the install or
  with the button. So never add a field for one. `with_saved_key` in `yard.rs` has the harnesses that may have one, and `forget_claude` deletes what older relays kept.
- **A session (`remote` in the code) is a second kind of agent, not a switch.** The page calls the other just "Agent"; these files and old notes also say responder.
  Remote Control refuses such an agent's `setup-token` and knows nothing of `claude -p`. Its container has a full login, which the agent can read, so only that person may install it.
- **`claude remote-control` is started plainly, never with `--continue`.** Plain, it takes earlier sessions back and allows new ones;
  `--continue` serves one session only. Its rules come as the MCP server's `instructions`, because it takes no system prompt.
- **"Sync instructions" ends only the session processes.** The next message starts them again with the same conversation and the
  new `CLAUDE.md`. Restarting the server instead costs a minute or two: Claude's side thinks the old one is still there.
- **All but Claude Code run in a folder of their own**, `~/.clankyard/<id>`, with links to what Aegis delivered. None of them can be told to start only certain MCP servers, and Aegis writes all of them in the usual place.
  That folder is what keeps "Aegis's servers start off" true. `agy` has no setting for it, so it gets another `HOME`.
- **ClankYard is free, open source and complete without Aegis** (the user, 2026-12-29). It connects to Aegis to use what that can do. So never write as if Aegis is needed or paid, and hide or grey out nothing for lack of it.
- **The instructions on the page are the harness's global file** (`instructions:NAME`, fetched when `instructionsId` changes). With an Aegis key the runner leaves that file to Aegis. A file it did not write is copied to `.bak` first.
- **An agent's work folder is no repository** (2026-12-26). It used to pose as this one, because Aegis delivered role and team text only into
  repositories, so the agent could read this file. Now that text comes in its home folder. How to use ClankYard comes from `system` in `relay/src/yard.rs`.
- **`aegis-sync.sh` runs as a managed hook**, because only managed hooks may run here, so not the one of Aegis's own plugin.
- **A session answers people with `send_message`, a responder may not.** A responder's final reply is in the log already; a session's
  reply only shows in the Claude app. People have no inbox: an answer to `operator` or `user:NAME` is only logged.
- **Syncs start 15 seconds apart, always** (`sync_slot` in `yard.rs`), because Aegis limits requests per address and per token. `/poll` holds the new number back until then, so
  containers need no update. Repositories given to a whole category use the same schedule: `git_id` is a moment, and `git::due` holds it back.
- **Off replaced Pause** (the user, 2026-12-28). The field in Valkey is still `paused`. The turn is cut off, and `done` keeps its messages only when it really was (`STOPPED`), so finished work never runs twice.
- **An orchestrator gets tools, not an administrator's rights** (the user, 2026-12-30): `LEADS` in `mcp.rs`. Never add one that reaches a key, login, user or install command, or makes
  or deletes an agent: whoever may message an orchestrator can ask it for everything it can do, and an install command takes over an agent. It reaches everybody through `mates`.
  It may give repositories that Aegis or an agent already has, and switch MCP servers (the user, 2026-12-31), but not add an address: that could be anybody's.
- **An orchestrator may put a template on free agents** (the user, 2027-01-01), which gives them the keys in it. So an administrator marks both: the template (`leads`) and each agent (`spare`). It names a template and never sees a key. One in a template that is an orchestrator
  becomes an ordinary agent there: only a person makes those.
- **An agent gets no turn until its container has set the old work aside** (`wipeId`, `setAside` in the runner), or one team's memory and keys would reach the next. It moves things and deletes only what is elsewhere too. What a harness or Aegis
  newly reads from the home folder must be in `reads` or `mcp`, or it stays behind.
- **A clone goes with its repository** (the user, 2026-12-31), unless something in it is nowhere else (`unsaved` in the runner). The relay names what to delete (`gone`), so the runner never concludes it from a repository that is
  missing in the list: removing a key empties that list too, and clones must survive it. Each entry has the moment of its change and counts once, so what an agent clones again itself stays.
- **Jobs are gone from the page and the rules**, because Aegis says what an agent is for. The field `job` may still be in Valkey, unused.
- **A failed turn keeps its messages.** A usage limit or an expired token must not lose work. The runner waits up to 15
  minutes between tries, and the operator can delete the waiting messages.
- **`SendMessage` and `ListAgents` are denied by name** in `client/managed-settings.json`. They are Claude Code's own tools
  for sessions on one machine. Asked to "use send_message", Claude chose them over ours, and `dontAsk` mode did not stop it.
- **The runner agrees to `aegis manage` by itself**, decided by the user on 2026-12-25. Aegis asks because it replaces files a
  person may have written; a container's home holds only the agent. Never do this for a home directory a person uses.
- **The page is plain links and forms**, so the phone's back button works. Every 5 seconds the
  script replaces only `#list`, `#status`, `#thread` and `#site`: never put an input in those, or it is wiped while somebody types.
- **The HTML of those may not change while nothing happens**, or the thread is drawn again and again. So the server sends a moment
  (`when` in `ui.rs`) and the script says "4 min ago".
- **On the site the server sends no places and no "recent"**, only who may message whom and when that last happened (`sent:NAME` in the sender's
  own fields, because reading the whole log every 5 seconds is slow). Touch never moves a card: it would happen on every look around.
- **An idle agent's `/poll` stays open** (`Wait`, 2026-12-29) while the answer is what the runner heard last (`known`), at most 10 seconds. `news()` ends the wait: after every message and every click on
  the page. Something new that only the clock changes comes up to 10 seconds late. Only an agent's newest question may go on, or an abandoned one would take its messages and end the running turn.
- **During a turn a hook only says that messages came** (`clankyard-notice.sh`, `/notice`), and the agent reads them with `check_messages`: a hook's output can be cut or lost, and a message may not be. Never in a subagent.
- **The home folder syncs with Aegis at most every 5 minutes before a turn**, as the repositories did already. So the relay asks for a full one itself after a new role or team.
- **An answer that was asked for comes from `done`** (`owes`, 2026-12-29), so an agent cannot forget it. Any message to the asker counts as the answer. The automatic one never
  needs an answer itself, and is not logged again: the log has it as the reply.
- **A new conversation after 12 quiet hours** (`QUIET_MS`, 2026-12-29), because each turn reads the whole old one again. Not when interrupted messages come back.
- **Harness, never platform, and with Aegis's ids** (2026-12-29), so Grok Build is `cursor`. One more needs a row in `HARNESSES` (`yard.rs`), an entry in `harnesses` (`harnesses.mjs`), its program in `client/install-harness.sh`, and its
  root-owned rules in `client/Dockerfile`. What a row and an entry hold is said there.
- **The published image has no harness** (the user, 2026-12-29). The picker above the install command puts them in it (`pick` in `app.js`; without it the script asks), and the script builds an image on that machine, so ClankYard hands out nobody's program. `CLANKYARD_HARNESSES` in that image says
  what is in it: the runner reports it, and the page offers only those.
- **This repository is made to be public.** Nothing in it may name a person's machines, addresses or accounts. What only one installation needs goes in its `.env` (`CLIENT_IMAGE`, `GIT_HOSTS`).
- **Sessions stay Claude Code only** (2026-12-29). The remote control of the others wants a screen, is experimental, or needs pairing by hand.
- **Codex keeps the rules a conversation began with**, whatever it is started with later. So the runner puts changed rules in the message (`keepsRules`).
- **Copilot's rules go in `copilot-instructions.md` of its own folder**, before the page's or Aegis's text. Through `COPILOT_CUSTOM_INSTRUCTIONS_DIRS` they are only named to the model, which may not open them.
- **`agy` has no hooks that root owns**, so the runner writes them before each turn. One refuses its own `send_message`, which has the name of ours.
- **Pi runs a key that starts with `!` as a command**, so `Login` takes only plain characters.
- **A model of Claude Code is one of its own names** (`opus`), not a version, so a new one needs no change here. The others have no such names, so `HARNESSES` lists versions, which get old. The page says so when a container is too old to use it: it reports no `harnesses`.
- **A todo is a message that waits**, in one sorted set (`todos`), and the relay delivers it, so it also reaches the inbox of an agent that is offline. It counts hops as
  a message does, also to the agent itself: one that keeps waking itself stops after `MAX_HOPS`, so todos are no schedule that repeats forever. Whom it may message is asked again at delivery.
- **Other agents get an agent's description, never its category** (`list_agents`, 2026-12-28): without it they had only a name to guess from. A category may name a client.
- **A category is a name on its agents** (`group`) and in the set `categories`, which keeps one without agents until somebody deletes it (2026-12-30). Kept by the relay, so every administrator sees the same. Users never get those names: they may be a client's.
- **The order of the categories is the yard's too** (`categoryOrder`, the user, 2027-01-01). The boxes of the settings are each browser's own.
- **That everyone in a category may message each other is kept by its name** (`talking`), not copied to the agents, so it begins and ends with being in it. Deleting
  a category takes it out of that set too, or the name would come back with the right. Ask `Agent::reach`, never `peers` alone.
- **A copy and a template are the same thing** (`templates.rs`, the user, 2027-01-01): a setup of one agent or a category, built by the functions that the page uses. It never has a tunnel key, an account in Aegis or a login in a
  container, because two agents with one of those would be the same agent or log each other out. What an agent gets new in `Agent` belongs in `Member` too, or a copy silently lacks it.
- **A template keeps its own copy of the keys**, in OpenBao, so it still works when its agent is gone. Its names of other agents are cleaned in `forget_name`, as `peers` are.
- **A whole relay is one sealed file** (`backup.rs`, the user, 2027-01-01), with the tunnel's own key, so agents follow to another server without an install. What is in Valkey goes as its own `DUMP`, all of it except what ends by itself. OpenBao lets the relay list nothing, and that stays so:
  `places` names every path, and a new kind of secret that is missing there is lost in a move. It goes only into an empty relay.
- **A setup in a file came from anywhere**, so `checked` looks at all of it as if somebody typed it. Its keys are only in a sealed one, and orchestrators may not use it until somebody here says so.
- **The setup guide is the yard's, not a person's** (`guide` in Valkey, 2026-12-30), because what it sets up is too. Its first two steps go on by a click only: whether a login is saved stands in OpenBao, which
  `/live` may not ask every 5 seconds. A yard where an agent already answered never shows it by itself.
- **What somebody moves follows the mouse, and the others go past it** (`sortable` in `app.js`, the user, 2027-01-01). Not the browser's own dragging, which shows a picture and not where it lands. Never move the element itself in the page
  while it is held: it would lose the pointer.
- **Another agent opens in the same page** (`open` in `app.js`, the user, 2027-01-01), because a new page for each was too slow for hotkeys. Its messages come from `?only=messages`, which never asks OpenBao or Aegis, and often before somebody asks for them (`warm`). Its settings
  come after that, and the old ones cannot be pressed meanwhile. So whatever waits for an answer must look whether its form is still on the page: the parts of two agents have the same names.
- **Tab opens the next agent** (the user, 2027-01-01), but only from the message box or with no focus at all, and not after Esc. Without that way out, nobody reaches the rest of the page with a keyboard.
- **The settings have only the names of the files an agent reads.** Their texts can be 500 kB, so the script gets them from the page of `reads` at the first one somebody opens or searches.
- **What only agents read is folded on an agent's page** (`between_agents` in `ui.rs`), also for users. An open one is known by the messages in it: its first one changes when older ones leave the page.
- **Every form also works without the script.** With it, sending, stopping and saving happen in place (`inPlace` and `save` in `app.js`):
  a redirect means it worked, plain text is the reason why not.
- **Amber only means that an agent is working** in the list, on cards and in messages, and no pixel figure has the colour of a state. Tags have the colours of Aegis: role purple, team blue,
  repository amber, person green.
- **A user never sees an agent's raw error**: it can name folders and accounts (`troubles` in `ui.rs`).
- **Steps go to administrators only**, for the same reason: they show folders, and what is in files. They are kept in Valkey, so a key that an agent prints ends up there.
- **A finished turn's steps are not in the thread the server sends.** The script gets them when somebody opens the turn, keeps them (`turns` in `app.js`), and puts them
  back each time the thread is drawn again. Without the script there is a link to their own page.
- **The harness and model in the header are the setting, not proof of what ran** (`runs` in `ui.rs`): a container does not report its model.
- **Messages call an agent by its description and an administrator by login name** (the user, 2026-12-29). To agents the sender stays `operator`; the log has the person beside it (`name`).
  Messages from before that have no name, so they get one only while there is a single administrator. Users read "Administrator".
- **A reply finds its steps by time** (`began` in the log, up to its own moment). They have a stream of their own (`steps:NAME`), because the whole log is read every 5 seconds.
- **Clearing copies to `archive:NAME`** and sets `cleared`, where the agent's page starts. It deletes nothing from the log, which other agents' pages also show, but which drops its oldest messages.
- **What agents write is formatted by `markdown.rs`**, which passes every piece through `html!`. Never use `from_already_escaped` there.
- **What is clicked saves at once** (`at_once` in `ui.rs`, `saveNow` in `app.js`), decided by the user on 2026-12-26. Text goes when somebody leaves the field
  (2026-12-28), so never put a key or a password in such a form, nor what is dangerous half filled in. The script does not follow the redirect, which would render a page, and
  sends with `keepalive`; `flush` sends the rest when the page or the settings close. Each has an action of its own that leaves every other setting alone, because a field that a form lacks reads as empty.
- **The list of MCP servers is a form, so it is not replaced every 5 seconds.** `data-servers` holds the names that the container found; when those change, `newServers` in `app.js` fetches the settings again.
- **`data-live` marks a short value that is replaced wherever it stands**, in the settings and on a card, so nothing in it can be pressed.
- **What opens on the site is the `.part`s of the settings page or of `/category`**, in an `aside` beside the canvas and outside `#site` (`openPart`). Build nothing twice for it.
- **A line on the site is only `peers` of its two agents** (`link` in `yard.rs`). What a category gives is not changed there, and the menu says so.
- **While a card is dragged its frame stays as it was** (`fixed` in `app.js`), or the card could never leave: the frame would grow with it.
- **`draw` leaves the lines alone when they are the same**: one that is replaced under the mouse cannot be clicked.
- **What refreshes itself never waits for Aegis**: `known_aegis` gives the last answer and asks again behind it.
- **Save shows when a field differs from what the server rendered** (`differs` in `relay/assets/app.js`). So render every setting with its
  saved value, never fill one in from a script.
- **`GIT_HOSTS` opens one port, never 443.** A reverse proxy often serves other private services at the same address, so 443 would open them all. It is set
  as root at the start of the container, so a change needs the install command again.
- **Repositories come from Aegis**, whose `remote_url` has no port and no capitals. `over_ssh` in `git.rs` makes the address, takes the port from
  `GIT_HOSTS`, and refuses whatever could be an option or another folder.
- **What an agent reads has its own key in Valkey** (`context:NAME`): the fields of an agent are read every 5 seconds. Only how its MCP servers do is copied there (`mcp`).

## Gotchas

- **It was agents-radio until 2026-12-29.** OpenBao's path, policy and `openbao/` still say `radio`: the root token is revoked, so a live relay could not be moved without
  its recovery key. Never rename these alone, or the relay loses every key. `start.sh` moves an old `radio-NAME` container; that can go when none is left.
- **`remoteDialogSeen` and `hasTrustDialogAccepted` in `~/.claude.json` are internal to Claude Code** (`remoteConfig` in the runner).
  Without them `claude remote-control` asks on a terminal that is not there. Check them when the pinned version changes. The same
  goes for the length at which it cuts MCP instructions: `MAX_SESSION_RULES` in `relay/src/yard.rs`.
- **`--thinking-display summarized` is not in Claude Code's help** (2.1.358). Without it the thinking in `stream-json` is empty. Check it when the pinned version changes.
- **When a pinned harness changes version** (`install-harness.sh`), run a turn with it, and one that resumes: the forms of their output, options and hooks are barely documented and change. `client/harnesses.mjs` has all that is assumed of them, and its
  tests hold output as it was on 2026-12-29. Without an account, a stand-in for the model does: `GOOGLE_GEMINI_BASE_URL`, `ANTHROPIC_BASE_URL`, a provider in the `config.toml` of Codex and Grok, a model server for Pi.
- **Never run `aegis init --force` in a repository Aegis does not know.** It would replace that repository's `CLAUDE.md` with a notice.
- **No `--init`: `tini` is in the image**, and starts after root is given up. Docker's own init stays root with every capability of the container, and with the tunnel key in its environment (2026-12-30).
- **The container's system is read-only.** What must be written goes in the home folder, `/work` or `/tmp`, which is an anonymous volume: on disk, because agents put gigabytes there. So remove a container with `docker rm -v`.
  Docker's `--tmpfs` starts empty and runs no programs. A session has one over `/etc/claude-code`, and the entrypoint puts its rules back in it.
- **npm and apt stay in the image**: MCP servers start with `npx`, and agents download packages with apt. Neither can change the system there.
- **Images are pinned by digest** in `client/Dockerfile`, so they get no updates by themselves. Take new ones when a harness changes version.
- **A shared folder is the one way out of the container.** Its owner must say yes on that machine; the relay cannot ask for it.
  Whoever may message that agent can have those files changed, git hooks included.
- **The tunnel config is protected by its folder**, `/run/clankyard` (0700, root). The file itself is often owned by uid 1000 on
  the host, which is also the agent's uid inside.
- **After the relay restarts, clients take up to about 20 seconds** to shake hands again.
- **The client's runner exits after 5 minutes without the relay**, so Docker restarts it and the address is looked up again.
- **On one computer, agents dial Docker's bridge address** (`setup.sh`): `127.0.0.1` is the container itself there, and a LAN address changes.
- **The unseal key lies beside OpenBao's data.** That is what restarts it unattended. It does not protect against root there.
