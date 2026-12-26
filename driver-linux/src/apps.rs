//! Apps and their windows, as Hyprland lists them: found by name, never raised.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use serde_json::{Value, json};

use crate::hypr;
use crate::wire::{Failure, Fields, Request, failure, fields};

/// A place in a window, in its points: x, y, width, height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
	pub x: f64,
	pub y: f64,
	pub width: f64,
	pub height: f64,
}

impl Frame {
	pub fn numbers(&self) -> [i64; 4] {
		[self.x, self.y, self.width, self.height].map(|number| number.round() as i64)
	}

	pub fn is_empty(&self) -> bool {
		self.width <= 0.0 || self.height <= 0.0
	}

	/// The part of this frame inside `other`; empty where they don't meet.
	pub fn inside(&self, other: &Frame) -> Frame {
		let x = self.x.max(other.x);
		let y = self.y.max(other.y);
		let width = (self.x + self.width).min(other.x + other.width) - x;
		let height = (self.y + self.height).min(other.y + other.height) - y;
		Frame {
			x,
			y,
			width: width.max(0.0),
			height: height.max(0.0),
		}
	}

	pub fn middle(&self) -> (f64, f64) {
		(self.x + self.width / 2.0, self.y + self.height / 2.0)
	}

	pub fn holds(&self, (x, y): (f64, f64)) -> bool {
		x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
	}
}

/// A window of an app.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
	/// What names it to Hyprland, and its number in answers.
	pub address: u64,
	/// What names it to who captures it.
	pub stable: String,
	/// Which app it is of: the class it gives itself, of its process.
	pub class: String,
	pub pid: u32,
	pub title: String,
	/// Where it is on the desktop, in points.
	pub at: Frame,
	/// On a workspace that is shown now.
	pub on_screen: bool,
	pub is_floating: bool,
	pub is_fullscreen: bool,
	/// Pixels per point on its display.
	pub scale: f64,
	/// Its place among the windows used last: 0 has the focus.
	history: i64,
}

impl Window {
	pub fn number(&self) -> u64 {
		self.address
	}

	pub fn fields(&self) -> Fields {
		fields(json!({
			"window": self.number(), "title": self.title, "at": self.at.numbers(), "onScreen": self.on_screen,
		}))
	}

	/// The whole window in its own points.
	pub fn whole(&self) -> Frame {
		Frame {
			x: 0.0,
			y: 0.0,
			..self.at
		}
	}

	/// Whether both are windows of one app. A browser and the web apps it shows are one process, but not one app.
	pub fn is_app_of(&self, other: &Window) -> bool {
		self.pid == other.pid && self.class == other.class
	}
}

/// An app: a process and the class of its windows.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
	pub pid: u32,
	/// What a person calls it.
	pub name: String,
	/// The class of its windows: `org.gnome.Nautilus`.
	pub id: String,
}

/// The windows of every app, front to back: those of other workspaces last.
pub fn windows() -> Vec<Window> {
	let (Ok(clients), Ok(monitors)) = (hypr::json("clients"), hypr::json("monitors")) else {
		return Vec::new();
	};
	let shown: HashSet<&str> = monitors
		.as_array()
		.into_iter()
		.flatten()
		.flat_map(|monitor| [&monitor["activeWorkspace"], &monitor["specialWorkspace"]])
		.filter_map(|workspace| workspace["address"].as_str())
		.filter(|address| !address.is_empty())
		.collect();
	let scale = |client: &Value| {
		let all = monitors.as_array()?;
		all.iter().find(|monitor| monitor["id"] == client["monitor"])?["scale"].as_f64()
	};
	let all = clients.as_array().cloned().unwrap_or_default();
	let read = |client| window(client, &shown, scale(client).unwrap_or(1.0));
	let mut found: Vec<Window> = all.iter().filter_map(read).collect();
	// Hyprland lists what it draws first first; floating windows are above the others.
	found.reverse();
	found.sort_by_key(|window| (!window.on_screen, !window.is_fullscreen, !window.is_floating));
	found
}

fn window(client: &Value, shown: &HashSet<&str>, scale: f64) -> Option<Window> {
	if client["mapped"] != true {
		return None;
	}
	let text = |name: &str| client[name].as_str().unwrap_or("").to_owned();
	let pair = |name: &str| Some((client[name][0].as_f64()?, client[name][1].as_f64()?));
	let ((x, y), (width, height)) = (pair("at")?, pair("size")?);
	let class = Some(text("class")).filter(|class| !class.is_empty());
	let workspace = client["workspace"]["address"].as_str().unwrap_or("");
	Some(Window {
		address: hypr::address(client["address"].as_str()?),
		stable: text("stableId"),
		class: class.unwrap_or_else(|| text("initialClass")),
		pid: client["pid"].as_u64()?.try_into().ok()?,
		title: text("title"),
		at: Frame { x, y, width, height },
		on_screen: client["hidden"] != true && (shown.contains(workspace) || client["pinned"] == true),
		is_floating: client["floating"] == true,
		is_fullscreen: client["fullscreen"].as_i64().unwrap_or(0) > 0,
		scale,
		history: client["focusHistoryID"].as_i64().unwrap_or(-1),
	})
}

/// The window that gets what is typed; none where no window does.
pub fn front() -> Option<Window> {
	let active = hypr::json("activewindow").ok()?;
	let address = hypr::address(active["address"].as_str()?);
	windows().into_iter().find(|window| window.address == address)
}

/// The names of the installed apps, by the class of their windows or the name of their file, in lower case.
fn installed() -> HashMap<String, String> {
	let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
	let own = std::env::var_os("XDG_DATA_HOME").map_or(home.join(".local/share"), PathBuf::from);
	let shared = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
	let shared = shared.split(':').filter(|folder| !folder.is_empty()).map(PathBuf::from);
	let usual = ["/usr/local/share", "/usr/share", "/var/lib/flatpak/exports/share"].map(PathBuf::from);
	let mut names = HashMap::new();
	for folder in std::iter::once(own).chain(shared).chain(usual) {
		let Ok(files) = std::fs::read_dir(folder.join("applications")) else {
			continue;
		};
		for path in files.flatten().map(|file| file.path()) {
			if path.extension().is_none_or(|kind| kind != "desktop") {
				continue;
			}
			let Ok(text) = std::fs::read_to_string(&path) else {
				continue;
			};
			let Some((class, name)) = described(&text) else {
				continue;
			};
			let file = path.file_stem().map(|name| name.to_string_lossy().into_owned());
			for key in [class, file].into_iter().flatten() {
				names.entry(key.to_lowercase()).or_insert_with(|| name.clone());
			}
		}
	}
	names
}

/// The class and the name a desktop file gives its app: of its first group, as the others are actions.
fn described(text: &str) -> Option<(Option<String>, String)> {
	let own = text.split("\n[").next().unwrap_or(text);
	let field = |name: &str| {
		own.lines()
			.find_map(|line| Some(line.strip_prefix(name)?.strip_prefix('=')?.trim().to_owned()))
	};
	Some((field("StartupWMClass"), field("Name")?))
}

/// The app of `window`, with its name.
pub fn app(window: &Window) -> App {
	static KNOWN: Mutex<Option<(Instant, HashMap<String, String>)>> = Mutex::new(None);
	/// How long the list of installed apps holds.
	const HOLDS: u64 = 60;
	let mut known = KNOWN.lock().unwrap();
	if known.as_ref().is_none_or(|(at, _)| at.elapsed().as_secs() > HOLDS) {
		*known = Some((Instant::now(), installed()));
	}
	let named = known
		.as_ref()
		.and_then(|(_, names)| names.get(&window.class.to_lowercase()));
	App {
		pid: window.pid,
		name: named.cloned().unwrap_or_else(|| plain_name(&window.class)),
		id: window.class.clone(),
	}
}

/// The name of an app that is not installed as one, by its class: `org.omarchy.agent` is `agent`.
fn plain_name(class: &str) -> String {
	let is_address = class.contains('.') && !class.contains([' ', '_', '/']);
	let last = class.rsplit('.').next().filter(|last| is_address && !last.is_empty());
	last.unwrap_or(class).to_owned()
}

/// The apps with windows, or the one named, each with its windows.
pub fn apps(request: &Request) -> Result<Fields, Failure> {
	let all = windows();
	let front = front();
	let named = request.app.as_deref().map(|name| named(name, &all)).transpose()?;
	let mut firsts: Vec<&Window> = Vec::new();
	for window in &all {
		if !firsts.iter().any(|first| first.is_app_of(window)) && named.as_ref().is_none_or(|apps| has(apps, window)) {
			firsts.push(window);
		}
	}
	let rows: Vec<_> = firsts
		.into_iter()
		.map(|first| {
			let app = app(first);
			let own: Vec<_> = all
				.iter()
				.filter(|window| window.is_app_of(first))
				.map(Window::fields)
				.collect();
			let in_front = front.as_ref().is_some_and(|front| front.is_app_of(first));
			json!({ "app": app.name, "bundle": app.id, "pid": app.pid, "inFront": in_front, "windows": own })
		})
		.collect();
	Ok(fields(json!({ "apps": rows })))
}

/// Whether `window` belongs to one of `apps`.
fn has(apps: &[App], window: &Window) -> bool {
	apps.iter().any(|app| app.pid == window.pid && app.id == window.class)
}

/// The app with windows that `name` names: its class, its name or its process id, in any case. An app may be several
/// processes, each with windows of its own.
fn named(name: &str, windows: &[Window]) -> Result<Vec<App>, Failure> {
	let wanted = name.to_lowercase();
	let mut open: Vec<App> = Vec::new();
	for window in windows {
		if !has(&open, window) {
			open.push(app(window));
		}
	}
	let fits: [&dyn Fn(&App) -> bool; 3] = [
		&|app| app.pid.to_string() == wanted || app.name.to_lowercase() == wanted || app.id.to_lowercase() == wanted,
		// "nautilus" for "org.gnome.Nautilus".
		&|app| app.id.to_lowercase().rsplit('.').next() == Some(&wanted),
		// "Chrome" for "Google Chrome".
		&|app| app.name.to_lowercase().split_whitespace().any(|word| word == wanted),
	];
	for fits in fits {
		let found: Vec<App> = open.iter().filter(|app| fits(app)).cloned().collect();
		if !found.is_empty() {
			return Ok(found);
		}
	}
	let mut names: Vec<String> = open.into_iter().map(|app| app.name).collect();
	names.sort();
	names.dedup();
	Err(failure(
		"no_app",
		format!("{name} has no window open. Open are: {}.", names.join(", ")),
	))
}

/// What an action works on: an app and one of its windows.
#[derive(Clone, Debug)]
pub struct Target {
	pub app: App,
	pub window: Window,
}

impl Target {
	/// Whether `window` is of the app that is worked on.
	pub fn is_app_of(&self, window: &Window) -> bool {
		self.window.is_app_of(window)
	}
}

/// The app and window a request names: without `window`, the one of the app's windows that was used last.
pub fn target(request: &Request) -> Result<Target, Failure> {
	let name = request
		.app
		.as_deref()
		.ok_or_else(|| failure("bad_request", "name an app: its id or its name"))?;
	let all = windows();
	let apps = named(name, &all)?;
	let own: Vec<&Window> = all.iter().filter(|window| has(&apps, window)).collect();
	let found = match &request.window {
		Some(wanted) => {
			let title = wanted.to_lowercase();
			own.iter()
				.find(|window| window.number().to_string() == *wanted)
				.or_else(|| own.iter().find(|window| window.title.to_lowercase().contains(&title)))
				.ok_or_else(|| {
					let there: Vec<_> = own.iter().map(|window| window.fields()).collect();
					failure("no_window", format!("{name} has no window {wanted}"))
						.with(fields(json!({ "windows": there })))
				})?
		}
		None => own
			.iter()
			.min_by_key(|window| (window.history < 0, window.history))
			.unwrap(),
	};
	Ok(Target {
		window: (*found).clone(),
		app: app(found),
	})
}

/// `target`'s window as it is now; an error once it is gone.
pub fn again(target: &Target) -> Result<Window, Failure> {
	let window = windows()
		.into_iter()
		.find(|window| window.address == target.window.address);
	window.ok_or_else(|| failure("gone", format!("the window of {} has closed", target.app.name)))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_desktop_file_names_its_app_by_its_first_group() {
		let text = "[Desktop Entry]\nName=Discord\nStartupWMClass=chrome-discord.com__-Default\n[Desktop Action new]\nName=New";
		let class = Some("chrome-discord.com__-Default".to_owned());
		assert_eq!(described(text), Some((class, "Discord".to_owned())));
		assert_eq!(described("[Desktop Entry]\nExec=x\n[Desktop Action a]\nName=A"), None);
	}

	#[test]
	fn an_app_that_is_not_installed_has_the_end_of_its_class_for_a_name() {
		assert_eq!(plain_name("org.omarchy.agent"), "agent");
		assert_eq!(plain_name("foot"), "foot");
		assert_eq!(plain_name("chrome-x.com__-Default"), "chrome-x.com__-Default");
	}

	#[test]
	fn a_window_is_on_screen_while_its_workspace_is_shown() {
		let client = |workspace: &str| {
			json!({ "address": "0x55fe39b45950", "mapped": true, "hidden": false, "at": [21, 20], "size": [933, 1038],
				"workspace": { "address": workspace }, "class": "foot", "title": "~", "pid": 7, "stableId": "18000000" })
		};
		let shown = HashSet::from(["1", "special:notes"]);
		let read = |workspace| window(&client(workspace), &shown, 1.0).unwrap();
		assert_eq!((read("1").address, read("1").on_screen), (0x55fe_39b4_5950, true));
		assert!(read("special:notes").on_screen && !read("2").on_screen);
	}
}
