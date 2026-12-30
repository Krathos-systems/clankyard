//! What the install command runs. It holds no key: that machine makes its own.
use crate::yard::{Agent, HARNESSES, harness};

/// Everything that ends up in the script is checked before it gets here. It chooses one of the relay's `endpoints`, and `hosts` are what the
/// container may reach on a private network, with `pi_host` when it runs on Pi. `saved`: the harnesses that the relay has a login for.
#[allow(clippy::too_many_arguments)]
pub fn start_script(image: &str, agent: &Agent, url: &str, endpoints: &[String], hosts: &[String], pi_host: &str, invited: bool, saved: &[&str]) -> String {
	let harness = harness(&agent.harness).unwrap_or(&HARNESSES[0]);
	include_str!("../assets/start.sh")
		.replace("@NAME@", &agent.name)
		.replace("@URL@", url)
		.replace("@PAGE@", &format!("{}/agents/{}", url.split("/join/").next().unwrap_or_default(), agent.name))
		.replace("@IMAGE@", image)
		.replace("@ENDPOINT@", &endpoints[0])
		.replace("@OTHERS@", &endpoints[1..].join(" "))
		.replace("@GIT_HOSTS@", &hosts.join(","))
		.replace("@KIND@", if agent.session { "remote" } else { "" })
		.replace("@HARNESS@", harness.id)
		.replace("@IDS@", &HARNESSES.map(|h| h.id).join(" "))
		.replace("@TOOLS@", &HARNESSES.map(|h| format!("'{}'", h.name)).join(" "))
		.replace("@SAVED@", &saved.join(" "))
		.replace("@PI_HOST@", pi_host)
		.replace("@INVITED@", if invited { "yes" } else { "" })
}

#[cfg(test)]
mod tests {
	use std::process::Command;

	use super::*;

	fn script(endpoints: &[&str], invited: bool, agent: Agent, saved: &[&str]) -> String {
		let endpoints: Vec<_> = endpoints.iter().map(|e| e.to_string()).collect();
		start_script("yard.example/client:latest", &Agent { name: "a".into(), ..agent }, "u", &endpoints, &[], "", invited, saved)
	}

	#[test]
	fn only_a_project_folder_can_be_shared() {
		let script = script(&["h:1"], true, Agent::default(), &[]);
		let from = script.find("too_wide() {").unwrap();
		let too_wide = &script[from..from + script[from..].find("\n}").unwrap() + 2];
		let code = format!("realpath() {{ echo \"$1\"; }}\n{too_wide}\n! too_wide \"$1\"");
		let allowed = |dir| Command::new("bash").args(["-c", &code, "-", dir]).env("HOME", "/home/me").status().unwrap().success();
		for dir in ["/", "/home", "/home/me", "/home/other", "/root", "/etc", "/etc/nginx", "/usr/local", "/var/lib/docker", "/home/me/.ssh", "/run/x"] {
			assert!(!allowed(dir), "{dir}");
		}
		for dir in ["/home/me/app", "/home/other/app", "/root/app", "/srv/app", "/opt/app", "/mnt/data", "/var/www/site", "/home/me/a b"] {
			assert!(allowed(dir), "{dir}");
		}
	}

	#[test]
	fn the_relays_own_name_is_dialled_where_it_exists() {
		let dialled = |endpoints: &[&str], known: &str| {
			let script = script(endpoints, true, Agent::default(), &[]);
			let from = script.find("endpoint=").unwrap();
			let choose = &script[from..from + script[from..].find("export CLANKYARD_CONF").unwrap()];
			let code = format!("set -euo pipefail\ngetent() {{ [ \"$2\" = '{known}' ]; }}\nCLANKYARD_CONF=$(printf 'PrivateKey = k\\nEndpoint = old:1\\n' | base64 -w0)\n{choose}\nbase64 -d <<<\"$CLANKYARD_CONF\"");
			String::from_utf8(Command::new("bash").args(["-c", &code]).output().unwrap().stdout).unwrap()
		};
		assert_eq!(dialled(&["192.0.2.35:1", "yard.lan:2"], "yard.lan"), "PrivateKey = k\nEndpoint = yard.lan:2\n");
		assert_eq!(dialled(&["192.0.2.35:1", "yard.lan:2"], ""), "PrivateKey = k\nEndpoint = 192.0.2.35:1\n");
		assert_eq!(dialled(&["192.0.2.35:1"], ""), "PrivateKey = k\nEndpoint = 192.0.2.35:1\n");
	}

	#[test]
	fn an_agent_on_claude_keeps_its_own_login_and_never_the_one_that_was_shared() {
		let token = |own: &str, given: &str, kept: &str, from_relay: &str, here: bool| {
			let script = script(&["h:1"], true, Agent::default(), &[]);
			let from = script.find("signed_in=\n").unwrap();
			let sign_in = &script[from..from + script[from..].find("if [ \"$harness\" != claude-code ]; then\n\t:").unwrap()];
			let code = format!("set -euo pipefail\nok() {{ :; }}; say() {{ :; }}; kept() {{ case $1 in CLAUDE_CODE_OAUTH_TOKEN) echo '{kept}';; CLANKYARD_CLAUDE) echo '{from_relay}';; esac; }}\ndocker() {{ case \"$*\" in *signed-in*) {here};; *) echo asked >&2; exit 1;; esac; }}; die() {{ exit 1; }}\nkind= harness=claude-code image=x box=b tmp=/nowhere\n{sign_in}\necho \"$CLAUDE_CODE_OAUTH_TOKEN$signed_in\"");
			let out = Command::new("bash").args(["-c", &code]).env("CLAUDE_CODE_OAUTH_TOKEN", given).env("CLANKYARD_LOGIN", own).output().unwrap();
			(String::from_utf8(out.stdout).unwrap() + &String::from_utf8(out.stderr).unwrap()).trim().to_string()
		};
		assert_eq!(token("", "given", "kept", "", false), "given");
		assert_eq!(token("", "", "kept", "", false), "kept");
		assert_eq!(token("own", "", "kept", "", true), "asked");
		assert_eq!(token("", "", "", "", false), "asked");
		assert_eq!(token("", "", "shared", "saved", false), "asked");
		assert_eq!(token("", "", "shared", "saved", true), "yes", "logged in with the button");
	}

	#[test]
	fn a_first_install_has_nothing_kept_and_goes_on() {
		let script = script(&["h:1"], true, Agent::default(), &[]);
		let kept = script.lines().find(|l| l.starts_with("kept() {")).unwrap();
		let code = format!("set -euo pipefail\ndocker() {{ return 1; }}\nwas=x\n{kept}\nX=$(kept X)\necho on");
		assert_eq!(Command::new("bash").args(["-c", &code]).output().unwrap().stdout, b"on\n");
	}

	#[test]
	fn another_harness_signs_in_there_only_when_nothing_else_is_known_or_somebody_asks() {
		let does = |asked: &str, saved: bool, here: bool| {
			let script = script(&["h:1"], true, Agent { harness: "codex".into(), ..Agent::default() }, if saved { &["codex"] } else { &["pi"] });
			let from = script.find("if [ \"$harness\" != claude-code ]; then\n\t# Another").unwrap();
			let sign_in = &script[from..from + script[from..].find("\nstep 🔑").unwrap()];
			let code = format!("set -euo pipefail\nok() {{ :; }}; say() {{ :; }}; die() {{ exit 1; }}\ndocker() {{ case \"$*\" in *'rm -rf'*) echo clears;; *signed-in*) {here};; *'login codex'*) echo asks;; esac; }}\nhas() {{ [[ \" $1 \" == *\" $2 \"* ]]; }}\nharness=codex runs=codex tool=Codex saved_logins='{}' image=x box=b dim= off= bold= login=()\n{sign_in}", if saved { " codex " } else { " pi " });
			let out = Command::new("bash").args(["-c", &code]).env("CLANKYARD_LOGIN", asked).output().unwrap();
			assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
			String::from_utf8(out.stdout).unwrap().trim().to_string()
		};
		assert_eq!(does("", true, false), "clears", "the saved one, and nothing of its own before it");
		assert_eq!(does("", true, true), "", "its own goes on");
		assert_eq!(does("", false, false), "asks");
		assert_eq!(does("own", true, true), "asks");
		assert_eq!(does("saved", true, true), "clears");
	}

	#[test]
	fn whoever_installs_an_agent_chooses_what_is_in_its_image() {
		// What is in the image, and what it runs on.
		let chosen = |page: &str, invited: bool, kept: &str, asked: &str| {
			let script = script(&["h:1"], invited, Agent { harness: page.into(), ..Agent::default() }, &[]);
			let set = &script[script.find("ids=(").unwrap()..script.find("saved_logins=").unwrap()];
			let from = script.find("has() {").unwrap();
			let choose = &script[from..from + script[from..].find("\nok ").unwrap()];
			let code = format!("set -euo pipefail\nok() {{ :; }}; say() {{ :; }}; die() {{ echo no; exit 0; }}; kept() {{ echo '{kept}'; }}\nharness={page} kind= invited={} green= off=\n{set}\n{choose}\necho \"${{wanted[*]}} on $harness\"", if invited { "yes" } else { "" });
			// No terminal, so the question gets no answer.
			let out = Command::new("setsid").args(["-w", "bash", "-c", &code]).env("CLANKYARD_HARNESSES", asked).stdin(std::process::Stdio::null()).output().unwrap();
			String::from_utf8(out.stdout).unwrap().lines().last().unwrap_or_default().to_string()
		};
		assert!(chosen("claude-code", true, "", "").ends_with("claude-code on claude-code"));
		assert!(chosen("codex", true, "pi,claude-code", "").ends_with("claude-code codex pi on codex"), "an update keeps what is there");
		assert_eq!(chosen("claude-code", true, "", "pi,codex"), "codex pi on pi", "the first one that somebody names");
		assert_eq!(chosen("claude-code", false, "", "pi"), "claude-code pi on claude-code", "a used command does not change what it runs on");
		assert_eq!(chosen("codex", true, "", "pi,codex"), "codex pi on codex");
		assert_eq!(chosen("codex", true, "", "x;reboot"), "no");
	}

	#[test]
	fn the_install_script_is_valid_bash_with_everything_filled_in() {
		for (session, id) in [(true, "")].into_iter().chain(HARNESSES.iter().map(|h| (false, h.id))) {
			let agent = Agent { name: "sam-1".into(), session, harness: id.into(), ..Agent::default() };
			let script = start_script("yard.example/client:latest", &agent, "https://yard.example/join/sam-1/code", &["192.0.2.35:51821".into(), "yard.lan:51821".into()], &["git.example:2222".into(), "h:22".into()], "m.lan:11434", true, &["pi"]);
			assert!(script.contains(&format!("\nharness={} #", if session { "claude-code" } else { id })));
			assert!(Command::new("bash").args(["-n", "-c", &script]).status().unwrap().success());
			assert!(script.contains("\nhosts=git.example:2222,h:22\n"));
			for wall in ["--read-only", "--cap-drop ALL", "--security-opt no-new-privileges", "--memory ", "--pids-limit ", "--ulimit core=0"] {
				assert!(script.contains(wall), "{wall}");
			}
			assert!(!script.contains("--init"), "Docker's init would stay root");
			// The relay's answer has this one.
			let left = script.replace("@PRIVATE@", "");
			assert!(!left.split('@').skip(1).step_by(1).any(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_uppercase())));
			assert!(script.contains("https://yard.example/agents/sam-1\n") || script.contains("https://yard.example/agents/sam-1\""));
			assert!(script.contains(if session { "\nkind=remote\n" } else { "\nkind=\n" }));
		}
	}
}
