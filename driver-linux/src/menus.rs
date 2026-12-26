//! Menus and lists that open over a window: only for a caller who accepts that, and never left open: an item is taken at
//! once, or the items are read and it is closed. They leave the keyboard with the app in front.

use std::time::{Duration, Instant};

use serde_json::json;

use crate::actions::{Pressed, Wanted, perform};
use crate::apps::Target;
use crate::elements::{Element, Reader};
use crate::guard::go_on;
use crate::keys;
use crate::turn;
use crate::wire::{Failure, Fields, Request, failure, fields};

/// How a caller accepts it.
const ACCEPT: &str = "Say mayDisturb: true if that is all right, best with choose: the item to take.";

/// The items of the menus an app has open over a window.
fn shown(reader: &mut Reader, target: &Target) -> Vec<Element> {
	let found = reader.read(target, true).map(|walk| walk.found).unwrap_or_default();
	found
		.into_iter()
		.filter(|item| item.in_popup && is_item(item) && !item.offscreen)
		.collect()
}

fn is_item(item: &Element) -> bool {
	matches!(
		item.role,
		"MenuItem" | "Row" | "RadioButton" | "CheckBox" | "Button" | "MenuButton"
	)
}

/// Whether an app has a menu open over a window.
pub fn is_open(reader: &mut Reader, target: &Target) -> bool {
	!shown(reader, target).is_empty()
}

/// Refuses while a menu is open: the app then waits for the menu and takes nothing else.
pub fn need_none(reader: &mut Reader, target: &Target) -> Result<(), Failure> {
	if !wait_closed(reader, target, Duration::from_millis(500)) {
		let name = &target.app.name;
		let message = format!("{name} has a menu open: press one of its items, or close it with close_menu");
		return Err(failure("menu_open", message));
	}
	Ok(())
}

/// Refuses to open what is known to be a menu without the caller's yes.
pub fn need_may_disturb(request: &Request, what: &str) -> Result<(), Failure> {
	if request.may_disturb {
		return Ok(());
	}
	let message = format!("{what} opens a menu above the windows of the person at this computer. {ACCEPT}");
	Err(failure("may_disturb", message))
}

/// Whether the app opens a menu within `time`.
pub fn wait_open(reader: &mut Reader, target: &Target, time: Duration) -> bool {
	let deadline = Instant::now() + time;
	loop {
		if is_open(reader, target) {
			return true;
		}
		if Instant::now() > deadline {
			return false;
		}
		std::thread::sleep(Duration::from_millis(30));
	}
}

/// Whether the app has no menu open any more within `time`.
fn wait_closed(reader: &mut Reader, target: &Target, time: Duration) -> bool {
	let deadline = Instant::now() + time;
	while is_open(reader, target) {
		if Instant::now() > deadline {
			return false;
		}
		std::thread::sleep(Duration::from_millis(30));
	}
	true
}

/// The names in a menu's path: `Font > Bold`.
pub fn path(text: &str) -> impl Iterator<Item = &str> {
	text.split('>').map(str::trim).filter(|name| !name.is_empty())
}

/// A menu item's name as compared: three dots are as good as the one character menus use, and the shortcut some name with
/// it does not count: `New tab Ctrl+T`.
pub fn plain(name: &str) -> String {
	let name = name.replace("...", "…").trim().to_lowercase();
	let is_shortcut = |word: &str| {
		word.contains('+') && word.len() > 2
			|| word
				.strip_prefix('f')
				.is_some_and(|number| number.parse::<u8>().is_ok())
	};
	match name.rsplit_once(' ') {
		Some((first, last)) if is_shortcut(last) => first.trim().to_owned(),
		_ => name,
	}
}

/// Deals with the menu an action opened by `opener`: takes the item asked for, or reads the items; it is closed in every
/// case.
pub fn popup(
	reader: &mut Reader,
	target: &Target,
	request: &Request,
	opener: Option<&Element>,
	did: &Fields,
) -> Result<Fields, Failure> {
	let result = if request.may_disturb {
		taken(reader, target, request)
	} else {
		let message = format!("This opened a menu above other windows. It was closed again. {ACCEPT}");
		Err(failure("may_disturb", message).with(did.clone()))
	};
	close(reader, target, opener);
	result
}

fn taken(reader: &mut Reader, target: &Target, request: &Request) -> Result<Fields, Failure> {
	if let Some(choice) = &request.choose {
		return Ok(fields(json!({ "chose": choose(reader, target, choice)? })));
	}
	let items = settled(reader, target);
	Ok(fields(json!({ "menu": listed(&items), "menuClosed": true })))
}

/// What an answer says of a menu's items.
pub fn listed(items: &[Element]) -> Vec<serde_json::Value> {
	let named = items.iter().filter(|item| !item.label.is_empty());
	named
		.map(|item| json!({ "item": item.label, "disabled": item.is("disabled") }))
		.collect()
}

/// Takes the item `choice` names of the menu that is open, submenus opened on the way.
pub fn choose(reader: &mut Reader, target: &Target, choice: &str) -> Result<String, Failure> {
	let names: Vec<&str> = path(choice).collect();
	let mut label = String::new();
	for (at, name) in names.iter().enumerate() {
		let item = wait_item(reader, target, name)?;
		if item.is("disabled") {
			return Err(disabled(&item.label));
		}
		let last = at == names.len() - 1;
		if let Pressed::Refused = perform(reader, &item, if last { Wanted::Take } else { Wanted::Open }, target)? {
			return Err(failure("failed", format!("the menu item {name} took no press")));
		}
		label = item.label;
	}
	Ok(label)
}

/// The item `name` of an open menu, once it is there: menus slide open.
fn wait_item(reader: &mut Reader, target: &Target, name: &str) -> Result<Element, Failure> {
	let deadline = Instant::now() + Duration::from_millis(1500);
	loop {
		turn::go_on()?;
		let items = shown(reader, target);
		if let Some(item) = items.iter().find(|item| plain(&item.label) == plain(name)) {
			return Ok(item.clone());
		}
		if Instant::now() > deadline {
			return Err(no_item(name, &items));
		}
		std::thread::sleep(Duration::from_millis(40));
	}
}

/// Why nothing of a menu was taken.
pub fn no_item(name: &str, items: &[Element]) -> Failure {
	let there: Vec<&str> = items
		.iter()
		.map(|item| item.label.as_str())
		.filter(|label| !label.is_empty())
		.collect();
	let message = format!("the menu has no item {name}. There are: {}.", there.join(", "));
	failure("no_match", message)
}

/// The items of the open menus once no more come: an app may fill its menu while it opens.
fn settled(reader: &mut Reader, target: &Target) -> Vec<Element> {
	let mut items = shown(reader, target);
	for _ in 0..8 {
		std::thread::sleep(Duration::from_millis(60));
		let now = shown(reader, target);
		if now.len() == items.len() {
			break;
		}
		items = now;
	}
	items
}

/// Closes the menus of an app and waits until they are gone; answers whether they are. `opener`: what opened them.
pub fn close(reader: &mut Reader, target: &Target, opener: Option<&Element>) -> bool {
	// One whose item was taken closes by itself.
	if wait_closed(reader, target, Duration::from_millis(250)) {
		return true;
	}
	for _ in 0..3 {
		// What opened it closes it.
		if let Some(opener) = opener
			&& let Some(now) = reader.again(opener, target)
			&& (now.is("expanded") || now.value == "1")
		{
			let _ = perform(reader, &now, Wanted::Take, target);
			if wait_closed(reader, target, Duration::from_millis(300)) {
				return true;
			}
		}
		if let Ok(keymap) = keys::keyboard()
			&& let Ok(escape) = keys::chord("escape", &keymap)
		{
			let _ = keys::press(target, escape, 1, &|| go_on(target));
		}
		if wait_closed(reader, target, Duration::from_millis(400)) {
			return true;
		}
	}
	false
}

/// Why a menu item is off.
pub fn disabled(item: &str) -> Failure {
	failure("disabled", format!("{item} is disabled."))
}

/// The `close_menu` request.
pub fn close_all(reader: &mut Reader, target: &Target) -> Result<Fields, Failure> {
	if !close(reader, target, None) {
		return Err(failure("menu_open", "the menu stays open"));
	}
	Ok(fields(json!({ "did": "closed the menu" })))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn an_item_is_known_without_its_shortcut_and_whatever_its_dots() {
		assert_eq!(plain("New tab Ctrl+T"), plain("new tab"));
		assert_eq!(plain("Full screen F11"), "full screen");
		assert_eq!(plain("Save As..."), plain("Save As…"));
		assert_eq!(plain("C++"), "c++");
		assert_eq!(path("Font > Bold").collect::<Vec<_>>(), ["Font", "Bold"]);
	}
}
