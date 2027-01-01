//! Everything of a relay in one file, to keep or to move to another one, and the sealing of such files. A setup is in a file of its own: `templates.rs`.
use std::collections::BTreeMap;

use anyhow::{Result, anyhow};
use base64::{Engine, engine::general_purpose::STANDARD};
use chacha20poly1305::{
	KeyInit, XChaCha20Poly1305,
	aead::{Aead, Payload},
};
use maud::{Html, html};
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::task::block_in_place;

use crate::{
	App, bao, servers, templates,
	ui::{did, server_settings},
	yard::{HARNESSES, now, refuse},
};

/// A sealed file is this, 16 bytes of salt, 24 of nonce and the rest. What is not sealed is JSON.
const MAGIC: &[u8] = b"CLANKYARD-SEALED-1\n";
const HEAD: usize = MAGIC.len() + 16 + 24;
/// Of what is in it.
pub const VERSION: u32 = 1;
/// A log of a few years fits.
pub const MAX_BYTES: usize = 200_000_000;
const MIN_PASSPHRASE: usize = 12;
/// The server's own keys in the tunnel. Every agent knows the public one.
const SERVER: &str = "server";

fn cipher(passphrase: &str, salt: &[u8]) -> Result<XChaCha20Poly1305> {
	let mut key = [0; 32];
	// More than for a login: whoever has the file can try for as long as they like.
	scrypt::scrypt(passphrase.as_bytes(), salt, &scrypt::Params::new(if cfg!(test) { 10 } else { 17 }, 8, 1)?, &mut key)?;
	Ok(XChaCha20Poly1305::new(&key.into()))
}
pub fn seal(data: &impl Serialize, passphrase: &str) -> Result<Vec<u8>> {
	block_in_place(|| {
		let mut file = MAGIC.to_vec();
		file.resize(HEAD, 0);
		getrandom::fill(&mut file[MAGIC.len()..])?;
		let nonce: [u8; 24] = file[HEAD - 24..].try_into()?;
		let text = serde_json::to_vec(data)?;
		let sealed = cipher(passphrase, &file[MAGIC.len()..HEAD - 24])?.encrypt(&nonce.into(), Payload { msg: &text, aad: MAGIC }).map_err(|_| anyhow!("could not seal"))?;
		file.extend(sealed);
		Ok(file)
	})
}
/// What is in a file, sealed or not.
pub fn open(file: &[u8], passphrase: &str) -> Result<Value> {
	let strange = || crate::yard::Refused("That is not a file from ClankYard, or it is damaged.".into());
	let found: Value = if file.starts_with(MAGIC) {
		if file.len() < HEAD {
			return Err(strange().into());
		}
		if passphrase.is_empty() {
			refuse!("This file needs its passphrase.");
		}
		block_in_place(|| {
			let nonce: [u8; 24] = file[HEAD - 24..HEAD].try_into()?;
			let Ok(text) = cipher(passphrase, &file[MAGIC.len()..HEAD - 24])?.decrypt(&nonce.into(), Payload { msg: &file[HEAD..], aad: MAGIC }) else {
				refuse!("That is not the passphrase of this file, or the file is damaged.")
			};
			anyhow::Ok(serde_json::from_slice(&text)?)
		})?
	} else {
		serde_json::from_slice(file).map_err(|_| strange())?
	};
	if !["setup", "relay"].iter().any(|kind| found["clankyard"] == *kind) {
		return Err(strange().into());
	}
	if found["version"] != VERSION {
		refuse!("This file is from another version of ClankYard. Update both relays, and make it again.");
	}
	Ok(found)
}
/// The passphrase of a form that asks for it twice, or "".
pub fn passphrase(form: &crate::Form) -> Result<&str> {
	let (one, again) = (form.get("passphrase"), form.get("again"));
	if one != again {
		refuse!("The two passphrases are not the same.");
	}
	if !one.is_empty() && one.chars().count() < MIN_PASSPHRASE {
		refuse!("A passphrase has at least {MIN_PASSPHRASE} characters.");
	}
	Ok(one)
}
pub fn passphrase_fields(required: bool) -> Html {
	html! {
		label { "Passphrase" input type="password" name="passphrase" minlength=(MIN_PASSPHRASE) required[required] autocomplete="new-password"; }
		label { "The same passphrase again" input type="password" name="again" minlength=(MIN_PASSPHRASE) required[required] autocomplete="new-password"; }
	}
}

#[derive(Serialize, Deserialize)]
struct Everything {
	clankyard: String,
	version: u32,
	at: i64,
	/// From OpenBao, by path.
	secrets: BTreeMap<String, Value>,
	/// From Valkey, by key, as its own DUMP gives them: also inboxes, with what was taken and not finished.
	data: BTreeMap<String, String>,
}

/// OpenBao lets the relay list nothing, so these are all the places where it puts something. A new kind of secret belongs here too, or a move loses it.
async fn places(app: &App) -> Result<Vec<String>> {
	let mut all = vec![SERVER.to_string(), "aegis".into(), "git".into()];
	let people = app.yard.people().await?;
	for person in app.logins.names().chain(people.keys()).map(String::as_str).chain([""]) {
		all.extend(HARNESSES.iter().map(|h| bao::Login::path(person, h.id)));
	}
	for agent in app.yard.list().await? {
		all.extend([format!("agents/{}", agent.name), servers::path(&agent.name)]);
	}
	all.extend(templates::places(&app.yard).await?);
	Ok(all)
}

pub async fn everything(app: &App, passphrase: &str) -> Result<Vec<u8>> {
	if passphrase.is_empty() {
		refuse!("This file holds every key of the relay, so it needs a passphrase.");
	}
	let mut db = app.yard.0.clone();
	let keys: Vec<String> = db.keys("*").await?;
	let mut pipe = redis::pipe();
	for key in &keys {
		pipe.pttl(key);
	}
	let ends: Vec<i64> = pipe.query_async(&mut db).await?;
	// Logins on the page and install commands end by themselves, and mean nothing elsewhere.
	let lasting: Vec<String> = keys.into_iter().zip(ends).filter(|(_, ends)| *ends == -1).map(|(key, _)| key).collect();
	if lasting.is_empty() {
		refuse!("There is nothing on this relay yet.");
	}
	let mut pipe = redis::pipe();
	pipe.atomic();
	for key in &lasting {
		pipe.cmd("DUMP").arg(key);
	}
	let dumps: Vec<Option<Vec<u8>>> = pipe.query_async(&mut db).await?;
	let data = lasting.into_iter().zip(dumps).filter_map(|(key, dump)| Some((key, STANDARD.encode(dump?)))).collect();
	let mut secrets = BTreeMap::new();
	for place in places(app).await? {
		if let Some(secret) = bao::get::<Value>(&place).await? {
			secrets.insert(place, secret);
		}
	}
	seal(&Everything { clankyard: "relay".into(), version: VERSION, at: now(), secrets, data }, passphrase)
}

/// Makes this relay the one in the file. It must start again after this, for the keys of the tunnel.
pub async fn take_over(app: &App, file: Value) -> Result<()> {
	let all: Everything = serde_json::from_value(file)?;
	if !app.yard.list().await?.is_empty() || !templates::places(&app.yard).await?.is_empty() {
		refuse!("This relay already has agents or templates. A whole relay goes only into an empty one.");
	}
	if !all.secrets.contains_key(SERVER) || all.secrets.keys().any(|p| p.split('/').any(|part| part.is_empty() || part.starts_with('.'))) {
		refuse!("This file is not complete.");
	}
	let mut pipe = redis::pipe();
	pipe.atomic();
	for (key, dump) in &all.data {
		pipe.cmd("RESTORE").arg(key).arg(0).arg(STANDARD.decode(dump)?).arg("REPLACE").ignore();
	}
	// These first: until the agents are there too, the relay counts as empty, and this can be tried again.
	for (place, secret) in &all.secrets {
		bao::put(place, secret).await?;
	}
	let mut db = app.yard.0.clone();
	if let Err(e) = pipe.query_async::<()>(&mut db).await {
		// Valkey goes on after one that fails.
		let _: () = db.del(all.data.keys().collect::<Vec<_>>()).await?;
		eprintln!("A relay could not be put in: {e}");
		refuse!("Valkey does not take this file. Most often the other relay has a newer one: update this relay first. Nothing was put in.");
	}
	Ok(())
}

pub fn page(just: &str, empty: bool) -> Html {
	server_settings("/backup", html! {
		div.page {
			@if just == "all" { p.note role="status" { "Everything is in. The relay starts again now, which takes a few seconds. Agents come back by themselves when its address leads here." } }
			section.part.box #backup-out {
				h3 { "Download this relay" }
				p { "One file with everything: agents, messages, settings, users, templates, logins and keys. Keep it as a backup, or open it on another relay to move there." }
				form.download method="post" action="/backup/export" {
					(passphrase_fields(true))
					p { "Without the passphrase nobody can open the file, not even you. With it, somebody has every key in here." }
					button.solid { "Download everything" }
				}
				p { "For one agent or category, use " b { "Copy or save as template" } " in its settings." }
			}
			section.part.box #backup-in {
				h3 { "Open a file" (did(just, "setup", "Added")) }
				form method="post" action="/import" enctype="multipart/form-data" {
					label { "File from ClankYard" input type="file" name="file" required; }
					label { "Its passphrase, if it has one" input type="password" name="passphrase" autocomplete="off"; }
					p { "An agent or a team becomes a template here. " @if empty { "A whole relay replaces what is on this one, and then it starts again." } @else { "A whole relay can only be opened on one without agents and templates, so not on this one." } }
					button { "Open" }
				}
			}
		}
	})
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	#[tokio::test(flavor = "multi_thread")]
	async fn a_sealed_file_opens_only_with_its_passphrase_and_unchanged() {
		let data = json!({ "clankyard": "setup", "version": 1, "secret": "hush" });
		let file = seal(&data, "a long passphrase").unwrap();
		assert!(!file.windows(4).any(|w| w == b"hush"));
		assert_eq!(open(&file, "a long passphrase").unwrap(), data);
		assert_ne!(file, seal(&data, "a long passphrase").unwrap());
		let why = |file: &[u8], passphrase: &str| open(file, passphrase).unwrap_err().to_string();
		assert!(why(&file, "another passphrase").contains("not the passphrase") && why(&file, "").contains("needs its passphrase"));
		for at in [MAGIC.len(), HEAD - 1, HEAD, file.len() - 1] {
			let mut bad = file.clone();
			bad[at] ^= 1;
			assert!(why(&bad, "a long passphrase").contains("damaged"), "{at}");
		}
		assert!(why(&file[..HEAD - 1], "x").contains("damaged") && why(b"PK", "").contains("not a file"));
		assert!(why(br#"{"clankyard":"setup","version":2}"#, "").contains("another version"));
		assert!(why(b"{}", "").contains("not a file"));
	}
}
