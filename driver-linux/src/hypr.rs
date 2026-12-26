//! Hyprland, asked and told over its own socket: its windows and displays, and what it does for one window alone. A
//! driver started over SSH or by a service finds the desktop of its user here: the socket lies in that user's own folder.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;

use crate::wire::{Failure, failure};

/// A running Hyprland of this user.
#[derive(Clone, Debug)]
pub struct Session {
	/// The folder of its sockets.
	folder: PathBuf,
	/// Its Wayland socket.
	pub wayland: PathBuf,
}

/// Why there is no desktop to work on.
const NOBODY: &str = "Nobody is signed in at this computer's screen with Hyprland, or not the user this connection signs in \
	as. Computer use needs that desktop: sign in at the screen.";

/// How long Hyprland may take to answer.
const ANSWER: Duration = Duration::from_secs(4);

static KNOWN: Mutex<Option<Session>> = Mutex::new(None);

/// The folder of this user's sockets.
pub fn runtime_folder() -> PathBuf {
	std::env::var_os("XDG_RUNTIME_DIR").map_or_else(
		|| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })),
		PathBuf::from,
	)
}

/// The running Hyprland: the one this process was started in where it still runs, else the newest.
fn find() -> Option<Session> {
	let runtime = runtime_folder();
	let own = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE");
	let mut found: Vec<_> = std::fs::read_dir(runtime.join("hypr"))
		.ok()?
		.filter_map(|entry| {
			let entry = entry.ok()?;
			let folder = entry.path();
			let lock = std::fs::read_to_string(folder.join("hyprland.lock")).ok()?;
			// Its process, then the name of its Wayland socket.
			let wayland = runtime.join(lock.lines().nth(1)?.trim());
			let since = entry.metadata().ok()?.modified().ok()?;
			Some((Some(entry.file_name()) == own, since, Session { folder, wayland }))
		})
		.collect();
	found.sort_by_key(|(own, since, _)| (*own, *since));
	found
		.into_iter()
		.rev()
		.map(|(_, _, session)| session)
		.find(|session| connect(session).is_some())
}

fn connect(session: &Session) -> Option<UnixStream> {
	UnixStream::connect(session.folder.join(".socket.sock")).ok()
}

/// The desktop to work on; an error says why there is none.
pub fn session() -> Result<Session, Failure> {
	let mut known = KNOWN.lock().unwrap();
	if known.as_ref().is_none_or(|session| connect(session).is_none()) {
		*known = find();
	}
	known.clone().ok_or_else(|| failure("no_desktop", NOBODY))
}

/// What Hyprland answers to `request`.
pub fn ask(request: &str) -> Result<String, Failure> {
	let session = session()?;
	let silent = |error: std::io::Error| failure("failed", format!("Hyprland did not answer: {error}"));
	let mut stream = connect(&session).ok_or_else(|| failure("no_desktop", NOBODY))?;
	stream.set_read_timeout(Some(ANSWER)).map_err(silent)?;
	stream.write_all(request.as_bytes()).map_err(silent)?;
	let mut answer = Vec::new();
	stream.read_to_end(&mut answer).map_err(silent)?;
	Ok(String::from_utf8_lossy(&answer).into_owned())
}

/// What Hyprland says of `what` (`clients`, `monitors`), as JSON.
pub fn json(what: &str) -> Result<Value, Failure> {
	let answer = ask(&format!("j/{what}"))?;
	serde_json::from_str(&answer).map_err(|_| failure("failed", format!("Hyprland did not say its {what}: {answer}")))
}

/// Runs `code`, Lua, in Hyprland.
pub fn run(code: &str) -> Result<(), Failure> {
	let answer = ask(&format!("eval {code}"))?;
	if answer.trim() == "ok" {
		Ok(())
	} else {
		Err(failure("failed", format!("Hyprland: {}", answer.trim())))
	}
}

/// How windows are named to Hyprland.
pub fn selector(address: u64) -> String {
	format!("address:0x{address:x}")
}

/// The number in a text like `0x55fe39b45950`.
pub fn address(text: &str) -> u64 {
	u64::from_str_radix(text.trim_start_matches("0x"), 16).unwrap_or(0)
}
