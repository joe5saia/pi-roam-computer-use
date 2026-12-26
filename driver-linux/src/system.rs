//! What this computer runs, and the state of its desktop: whether somebody is signed in, whether its screen is locked.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::hypr;
use crate::wire::{Failure, Fields, failure, fields};

/// What `status` answers. Nothing has to be granted here: Hyprland lets every program of its user do all of this, unless
/// its permissions are turned on.
pub fn status() -> Fields {
	let mut status = fields(json!({
		"system": "linux",
		"osVersion": version(),
		"permissions": [],
		"limits": "The lock screen can't be seen or operated.",
	}));
	let mut add = |more: Value| status.append(&mut fields(more));
	match (hypr::session(), problem()) {
		(Err(why), _) => add(json!({ "locked": false, "signedIn": false, "problem": why.message })),
		(Ok(_), Some(why)) => add(json!({ "locked": is_locked(), "signedIn": true, "problem": why })),
		(Ok(_), None) => add(json!({ "locked": is_locked(), "signedIn": true })),
	}
	status
}

/// Why nothing works though somebody is signed in: this Hyprland is too old.
fn problem() -> Option<String> {
	let about = hypr::json("status").unwrap_or_default();
	if about["configProvider"] == "lua" {
		return None;
	}
	Some(
		"This Hyprland is too old for computer use, or is set up the old way (hyprland.conf): it needs Omarchy 4."
			.into(),
	)
}

/// The system's name and version: `Omarchy 4.6.3`.
fn version() -> String {
	let about = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
	let field = |name: &str| {
		let line = about
			.lines()
			.find_map(|line| line.strip_prefix(name)?.strip_prefix('='));
		line.map(|value| value.trim_matches('"').to_owned())
			.filter(|value| !value.is_empty())
	};
	let name = field("NAME").unwrap_or_else(|| "Linux".into());
	match field("VERSION_ID").or_else(|| field("BUILD_ID")) {
		Some(number) if number != "rolling" => format!("{name} {number}"),
		_ => name,
	}
}

/// How long an answer about the lock holds: it is asked before every single event.
const HOLDS: Duration = Duration::from_millis(50);

/// Whether the screen is locked; also where Hyprland does not say.
pub fn is_locked() -> bool {
	hypr::json("locked").map_or(true, |answer| answer["locked"] != false)
}

/// Whether the screen shows the person's own desktop: somebody is signed in and it is not locked.
pub fn desktop_shown() -> bool {
	static KNOWN: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
	let mut known = KNOWN.lock().unwrap();
	if let Some((at, shown)) = *known
		&& at.elapsed() < HOLDS
	{
		return shown;
	}
	let shown = !is_locked();
	*known = Some((Instant::now(), shown));
	shown
}

/// Refuses while there is no desktop to work on.
pub fn need_desktop() -> Result<(), Failure> {
	if desktop_shown() {
		return Ok(());
	}
	hypr::session()?;
	let message = "The screen is locked. Someone at this computer has to unlock it; nothing is done there.";
	Err(failure("locked", message))
}
