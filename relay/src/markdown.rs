//! The part of Markdown that Claude writes most. What it does not know stays as it was written.
//! Every piece goes through `html!`, which escapes it, and a link can only be http or https.
use maud::{Html, html};

use crate::ui::copy_button;

pub fn rich(text: &str) -> Html {
	let lines: Vec<&str> = text.lines().collect();
	let mut blocks = vec![];
	let mut at = 0;
	while at < lines.len() {
		let line = lines[at];
		let start = at;
		at += 1;
		if line.trim().is_empty() {
			continue;
		}
		blocks.push(if line.trim_start().starts_with("```") {
			let end = (at..lines.len()).find(|&i| lines[i].trim_start().starts_with("```")).unwrap_or(lines.len());
			let code = lines[at..end].join("\n");
			at = end + 1;
			html! { div.code { pre tabindex="0" { (code) } (copy_button(&code, "Copy code")) } }
		} else if is_row(line) && lines.get(at).is_some_and(|l| is_row(l)) {
			at = run(&lines, at, is_row);
			html! { pre.table tabindex="0" { (lines[start..at].join("\n")) } }
		} else if let Some((level, title)) = heading(line) {
			html! { @if level < 3 { h3 { (inline(title)) } } @else { h4 { (inline(title)) } } }
		} else if let Some(first) = item(line) {
			let mut items = vec![(first, vec![first.text])];
			while let Some(next) = lines.get(at) {
				if let Some(i) = item(next) {
					if i.number.is_some() != first.number.is_some() && !i.deep {
						break;
					}
					items.push((i, vec![i.text]));
				} else if !next.trim().is_empty() && next.starts_with("  ") && !next.trim_start().starts_with("```") {
					items.last_mut().expect("the first one").1.push(next.trim_start());
				} else if !(next.trim().is_empty() && lines.get(at + 1).and_then(|l| item(l)).is_some_and(|i| i.number.is_some() == first.number.is_some())) {
					break;
				}
				at += 1;
			}
			html! {
				ul.items role="list" {
					@for (i, text) in &items { li.deep[i.deep] { span aria-hidden[i.number.is_none()] { (i.number.unwrap_or("•")) } div { (inline(&text.join("\n"))) } } }
				}
			}
		} else {
			at = run(&lines, at, |l| !l.trim().is_empty() && !l.trim_start().starts_with("```") && heading(l).is_none() && item(l).is_none() && !is_row(l));
			html! { p { (inline(&lines[start..at].join("\n"))) } }
		});
	}
	html! { @for b in blocks { (b) } }
}

/// The first line from `at` that is not `like` that.
fn run(lines: &[&str], at: usize, like: impl Fn(&str) -> bool) -> usize {
	(at..lines.len()).find(|&i| !like(lines[i])).unwrap_or(lines.len())
}
fn is_row(line: &str) -> bool {
	line.trim_start().starts_with('|')
}
fn heading(line: &str) -> Option<(usize, &str)> {
	let level = line.bytes().take_while(|b| *b == b'#').count();
	let title = line[level..].strip_prefix(' ')?;
	((1..=6).contains(&level) && !title.trim().is_empty()).then_some((level, title))
}

#[derive(Clone, Copy)]
struct Item<'a> {
	/// As written, "3.", because a list can be cut in two by code.
	number: Option<&'a str>,
	deep: bool,
	text: &'a str,
}
fn item(line: &str) -> Option<Item<'_>> {
	let rest = line.trim_start();
	let deep = line.len() - rest.len() > 1;
	if let Some(text) = ["- ", "* ", "+ "].iter().find_map(|mark| rest.strip_prefix(mark)) {
		return Some(Item { number: None, deep, text });
	}
	let (number, text) = rest.split_once(' ')?;
	let digits = number.strip_suffix(['.', ')'])?;
	((1..=3).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())).then_some(Item { number: Some(number), deep, text })
}

fn inline(text: &str) -> Html {
	let mut parts = vec![];
	let (mut from, mut at, mut before) = (0, 0, ' ');
	while let Some(c) = text[at..].chars().next() {
		if let Some((html, length)) = token(&text[at..], before) {
			let plain = &text[from..at];
			parts.push(html! { (plain) (html) });
			at += length;
			from = at;
			before = ' ';
		} else {
			at += c.len_utf8();
			before = c;
		}
	}
	html! { @for p in parts { (p) } (&text[from..]) }
}

fn is_link(url: &str) -> bool {
	["https://", "http://"].iter().any(|s| url.strip_prefix(s).is_some_and(|rest| rest.starts_with(|c: char| c.is_alphanumeric() || c == '[')))
}
fn link(url: &str, label: Html) -> Html {
	html! { a href=(url) target="_blank" rel="noreferrer" { (label) } }
}

/// What starts here, and how long it is.
fn token(s: &str, before: char) -> Option<(Html, usize)> {
	match s.as_bytes()[0] {
		b'`' => {
			let marks = s.bytes().take_while(|b| *b == b'`').count();
			let end = s[marks..].find(&s[..marks])?;
			let code = &s[marks..marks + end];
			(!code.is_empty()).then(|| (html! { code { (code) } }, end + 2 * marks))
		}
		b'*' => {
			let rest = s.strip_prefix("**")?;
			if rest.starts_with(|c: char| c.is_whitespace() || c == '*') {
				return None;
			}
			let end = rest.find("**")?;
			Some((html! { b { (inline(&rest[..end])) } }, end + 4))
		}
		b'[' => {
			// Not further, or a message full of brackets takes long.
			let near = &s[..s.char_indices().nth(1000).map_or(s.len(), |(i, _)| i)];
			let (label, rest) = near[1..].split_once("](")?;
			let url = &rest[..rest.find(')')?];
			let good = !label.is_empty() && !label.contains(']') && is_link(url) && !url.contains(char::is_whitespace);
			good.then(|| (link(url, html! { (label) }), label.len() + url.len() + 4))
		}
		b'h' if !before.is_alphanumeric() && is_link(s) => {
			let end = s.find(|c: char| c.is_whitespace() || "<>\"`".contains(c)).unwrap_or(s.len());
			let url = s[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'', '*']);
			is_link(url).then(|| (link(url, html! { (url) }), url.len()))
		}
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn said(text: &str) -> String {
		rich(text).into_string()
	}

	#[test]
	fn what_claude_writes() {
		assert_eq!(said("## Done **now**\nline one\nline two"), "<h3>Done <b>now</b></h3><p>line one\nline two</p>");
		assert_eq!(said("use `a **b**` and x"), "<p>use <code>a **b**</code> and x</p>");
		let list = said("1. one\n   more\n2. two\n\n3. three\n\nafter");
		assert_eq!((list.matches("<li").count(), list.contains("one\nmore"), list.ends_with("<p>after</p>")), (3, true, true));
		assert_eq!(said("- a\n  - b").matches("class=\"deep\"").count(), 1);
		let code = said("```rust\nlet a = \"**\";\n\n# not a title\n```\nend");
		assert!(code.contains("<pre tabindex=\"0\">let a = &quot;**&quot;;\n\n# not a title</pre>") && code.ends_with("<p>end</p>"));
		assert!(said("```\nnever closed").contains(">never closed</pre>"));
		assert!(said("| a | b |\n|---|---|\n| 1 | 2 |").contains("| 1 | 2 |</pre>"));
		assert!(said("see https://example.com/a?b=1&c=2.").contains("href=\"https://example.com/a?b=1&amp;c=2\""));
		assert!(said("[the *docs*](https://example.com)").contains("noreferrer\">the *docs*</a>"));
	}

	#[test]
	fn what_is_no_markdown_stays() {
		for text in ["2 * 3 ** 4", "a ** b", "#hashtag", "-5 degrees", "`", "**", "****", "[x]", "[x](y)", "`` ` ``x é**", "https://", "10.77.0.1 is it", "| one line"] {
			let shown = said(text);
			let plain = shown.replace("<code>", "").replace("</code>", "");
			assert!(plain.starts_with("<p>") && !plain.contains("<b>") && !plain.contains("<a"), "{shown}");
		}
	}

	#[test]
	fn nothing_an_agent_writes_becomes_html_or_a_script() {
		let evil = "<img src=x onerror=\"a('b')\">";
		for text in [format!("```\n{evil}\n```"), format!("# {evil}"), format!("| {evil} |\n| {evil} |"), format!("- **{evil}**"), format!("`{evil}`"), format!("[{evil}](https://a.b/\"onclick=\"x)"), format!("https://a.b/{evil}")] {
			let shown = said(&text);
			assert!(!shown.contains("<img") && !shown.contains("\"onclick") && shown.contains("&lt;img"), "{shown}");
		}
		for text in ["[x](javascript:alert(1))", "[x](JAVASCRIPT:alert(1))", "[x](data:text/html,x)", "javascript:alert(1)", "[x]( https://a.b)"] {
			assert!(!said(text).contains("<a") || !said(text).contains("href=\"j"), "{text}");
			assert!(!said(text).contains("href=\"data"), "{text}");
		}
	}

	#[test]
	fn a_message_made_to_be_slow_is_not() {
		let since = std::time::Instant::now();
		for piece in ["[", "**a", "`", "*", "``a`", "https://", "[a](", "- ", "|\n", "# "] {
			said(&piece.repeat(20_000 / piece.len()));
		}
		assert!(since.elapsed().as_secs() < 5, "{:?}", since.elapsed());
	}
}
