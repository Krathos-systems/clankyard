//! Logins for the page: the ones in UI_USERS, which are always administrators, and the people added on the page.
//! Make an entry for UI_USERS with: clankyard-relay login NAME   (the password is read from standard input)
use std::{collections::HashMap, time::Duration};

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::yard::{Person, person_id, refuse};

fn hash(password: &str, salt: &[u8]) -> Result<[u8; 32]> {
	let mut out = [0; 32];
	scrypt::scrypt(password.as_bytes(), salt, &scrypt::Params::new(14, 8, 1)?, &mut out)?;
	Ok(out)
}

pub fn entry(name: &str, password: &str) -> Result<String> {
	let good = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-@.+".contains(c)); // never a colon, which splits an entry
	if !good || password.chars().count() < 12 {
		refuse!("That is no email address or name that can be used. A password has at least 12 characters.");
	}
	let mut salt = [0; 16];
	getrandom::fill(&mut salt)?;
	Ok(format!("{name}:{}:{}", URL_SAFE_NO_PAD.encode(salt), URL_SAFE_NO_PAD.encode(hash(password, &salt)?)))
}

type Secret = (Vec<u8>, Vec<u8>);
fn parse(entry: &str) -> Result<(String, Secret)> {
	let parts: Vec<_> = entry.split(':').collect();
	let [name, salt, hash] = parts[..] else { anyhow::bail!("a login is malformed: see README") };
	let decode = |s| URL_SAFE_NO_PAD.decode(s).context("a login is malformed: see README");
	Ok((name.into(), (decode(salt)?, decode(hash)?)))
}

/// `__Host-`: browsers take it only over HTTPS and from this very host, so no neighbour under the same domain can set one.
const COOKIE: &str = "__Host-clankyard";
pub const STAYS_S: u64 = 30 * 24 * 3600;
/// The token in a Cookie header.
pub fn token_in(header: &str) -> Option<&str> {
	header.split(';').find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('=')).filter(|t| !t.is_empty())
}
/// What sets the cookie, or ends it when `token` is "".
pub fn cookie(token: &str) -> String {
	format!("{COOKIE}={token}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax", if token.is_empty() { 0 } else { STAYS_S })
}
pub fn new_token() -> Result<String> {
	let mut token = [0; 32];
	getrandom::fill(&mut token)?;
	Ok(URL_SAFE_NO_PAD.encode(token))
}
/// What is kept of a token or a login, so that reading the database gives nobody either of them.
pub fn digest(text: impl AsRef<[u8]>) -> String {
	URL_SAFE_NO_PAD.encode(Sha256::digest(text))
}
/// Where to go after signing in: only a place on this site.
pub fn safe_path(to: &str) -> &str {
	if to.starts_with('/') && !to.starts_with("//") && !to.contains('\\') && to.chars().all(|c| c.is_ascii_graphic()) { to } else { "/" }
}

/// Who is looking at the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct User {
	pub name: String,
	pub admin: bool,
}
impl User {
	/// What their messages are from.
	pub fn sender(&self) -> String {
		if self.admin { "operator".into() } else { person_id(&self.name) }
	}
}

pub struct Logins {
	known: HashMap<String, Secret>,
	/// One password at a time, so nobody can try many at once.
	checking: tokio::sync::Mutex<()>,
}

impl Logins {
	/// `users` is comma-separated entries.
	pub fn new(users: &str) -> Result<Self> {
		let mut known = HashMap::new();
		for entry in users.split(',').map(str::trim).filter(|e| !e.is_empty()) {
			let (name, secret) = parse(entry).context("UI_USERS")?;
			known.insert(name, secret);
		}
		ensure!(!known.is_empty(), "UI_USERS is empty: see README");
		Ok(Self { known, checking: Default::default() })
	}

	pub fn names(&self) -> impl Iterator<Item = &String> {
		self.known.keys()
	}
	pub fn has(&self, name: &str) -> bool {
		self.known.contains_key(name)
	}

	/// `person` is who the page knows by that name; UI_USERS goes first.
	fn login(&self, name: &str, person: Option<&Person>) -> Option<(User, Secret)> {
		let fixed = self.known.get(name).cloned();
		let admin = fixed.is_some() || person?.admin;
		let secret = match fixed {
			Some(secret) => secret,
			None => parse(&person?.login).ok()?.1,
		};
		Some((User { name: name.into(), admin }, secret))
	}

	/// Who this is, when the password is right. A wrong one takes a second.
	pub async fn who(&self, name: &str, password: &str, person: Option<&Person>) -> Option<User> {
		let _one = self.checking.lock().await;
		let found = self.login(name, person).filter(|(_, (salt, want))| {
			tokio::task::block_in_place(|| hash(password, salt)).is_ok_and(|h| bool::from(h.ct_eq(want)))
		});
		if found.is_none() {
			tokio::time::sleep(Duration::from_secs(1)).await;
		}
		found.map(|(user, _)| user)
	}

	/// Who has this name now, and a mark that changes with the password: it ends every session from before.
	pub fn now(&self, name: &str, person: Option<&Person>) -> Option<(User, String)> {
		let (user, (salt, want)) = self.login(name, person)?;
		Some((user, digest([salt, want].concat())))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test(flavor = "multi_thread")]
	async fn logins() {
		// The first one was made by the relay when it was JavaScript: those must keep working.
		let old = "vector:gWYOPU4O6MByMyedCgAMzQ:unl6y6ym8p8ifP4I6StgonKWxmstBXurnfRtApRhdAA";
		let logins = Logins::new(&format!("{old},{}", entry("sam", "battery staple").unwrap())).unwrap();
		let admin = |name: &str| Some(User { name: name.into(), admin: true });
		assert_eq!(logins.who("vector", "correct:horse battery", None).await, admin("vector"));
		assert_eq!(logins.who("sam", "battery staple", None).await, admin("sam"));
		for (name, password) in [("vector", "battery staple"), ("sam", ""), ("nobody", "x"), ("", "")] {
			assert_eq!(logins.who(name, password, None).await, None);
		}
		assert!(Logins::new(&entry("ana+x@example.com", "battery staple").unwrap()).unwrap().has("ana+x@example.com") && entry("a:b", "battery staple").is_err());
		assert!(Logins::new("").is_err() && Logins::new("a:b").is_err() && entry("a", "short").is_err());
	}

	#[test]
	fn a_cookie_is_found_among_others_and_only_paths_here_are_safe() {
		assert_eq!(token_in("a=1; __Host-clankyard=abc; b=2"), Some("abc"));
		for bad in ["", "__Host-clankyard=", "__Host-clankyardx=abc", "x__Host-clankyard=abc", "clankyard=abc"] {
			assert_eq!(token_in(bad), None, "{bad}");
		}
		assert!(cookie("").contains("Max-Age=0") && cookie("x").contains("HttpOnly; Secure"));
		assert_eq!(safe_path("/agents/a?archive=1"), "/agents/a?archive=1");
		for bad in ["", "https://evil.example", "//evil.example", "/\\evil.example", "/a\r\nb"] {
			assert_eq!(safe_path(bad), "/", "{bad}");
		}
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_person_from_the_page_loses_an_old_login_at_once_and_cannot_stand_in_for_ui_users() {
		let logins = Logins::new(&entry("root", "battery staple").unwrap()).unwrap();
		let person = |name: &str, password: &str, admin| Person { login: entry(name, password).unwrap(), admin };
		let ana = person("ana", "first password", false);
		assert_eq!(logins.who("ana", "first password", Some(&ana)).await, Some(User { name: "ana".into(), admin: false }));
		assert_eq!(logins.who("ana", "wrong password", Some(&ana)).await, None);
		// The mark of a session is the same until the password changes or the person goes.
		let mark = |person: Option<&Person>| logins.now("ana", person).map(|(_, mark)| mark);
		assert!(mark(Some(&ana)).is_some() && mark(Some(&ana)) == mark(Some(&ana)));
		assert_ne!(mark(Some(&ana)), mark(Some(&person("ana", "first password", false))));
		assert_eq!(mark(None), None);
		assert!(logins.who("bo", "third password", Some(&person("bo", "third password", true))).await.unwrap().admin);
		assert_eq!(logins.who("root", "third password", Some(&person("root", "third password", false))).await, None);
		assert!(logins.now("root", Some(&ana)).unwrap().0.admin);
	}
}
