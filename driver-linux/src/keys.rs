//! Keys for one window, whichever has the focus. Hyprland gives the window the keyboard for each key and takes it back
//! before it does anything else: the person's app stays in front, and what they type goes there. That app sees its keyboard
//! go and come, though, and may fold a list that was open. So this waits for a pause of the person's hands first, and
//! again whenever they go on.

use std::time::{Duration, Instant};

use serde_json::json;

use crate::apps::Target;
use crate::hypr;
use crate::input;
use crate::person;
use crate::wire::{Failure, failure, fields};
use crate::xkb::{Keymap, OFFSET, slot, with};

/// A key with what is held for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chord {
	/// By the kernel's code.
	pub key: u16,
	pub with: u8,
}

/// The keys that have names, and what xkb calls them.
const NAMED: [(&str, &str); 31] = [
	("return", "Return"),
	("enter", "Return"),
	("tab", "Tab"),
	("space", "space"),
	("escape", "Escape"),
	("esc", "Escape"),
	("backspace", "BackSpace"),
	("delete", "Delete"),
	("insert", "Insert"),
	("left", "Left"),
	("right", "Right"),
	("up", "Up"),
	("down", "Down"),
	("home", "Home"),
	("end", "End"),
	("pageup", "Prior"),
	("pagedown", "Next"),
	("menu", "Menu"),
	("printscreen", "Print"),
	("f1", "F1"),
	("f2", "F2"),
	("f3", "F3"),
	("f4", "F4"),
	("f5", "F5"),
	("f6", "F6"),
	("f7", "F7"),
	("f8", "F8"),
	("f9", "F9"),
	("f10", "F10"),
	("f11", "F11"),
	("f12", "F12"),
];

/// The modifiers `names` name. `cmd` is Ctrl here: what is Command on a Mac.
fn modifiers(names: &[&str]) -> Result<u8, Failure> {
	names.iter().try_fold(0, |held, name| {
		Ok(held
			| match name.to_lowercase().as_str() {
				"ctrl" | "control" | "cmd" | "command" => with::CTRL,
				"shift" => with::SHIFT,
				"alt" | "option" => with::ALT,
				"win" | "windows" | "super" | "meta" => with::SUPER,
				_ => {
					let message = format!("{name} is no modifier: ctrl, shift, alt, super");
					return Err(failure("bad_request", message));
				}
			})
	})
}

/// The key and modifiers `text` names on a keyboard: `ctrl+shift+s`, `return`, `alt+left`.
pub fn chord(text: &str, keymap: &Keymap) -> Result<Chord, Failure> {
	// The plus key itself ends the chord: `ctrl++`.
	let (names, name) = match text.strip_suffix("+") {
		Some(rest) => (rest.strip_suffix("+").unwrap_or(""), "+"),
		None => text.rsplit_once('+').unwrap_or(("", text)),
	};
	let names: Vec<&str> = names.split('+').filter(|name| !name.is_empty()).collect();
	let held = modifiers(&names)?;
	let wanted = name.to_lowercase();
	if let Some((_, symbol)) = NAMED.iter().find(|(named, _)| *named == wanted)
		&& let Some(key) = keymap.key_named(symbol, LAYOUT)
	{
		return Ok(Chord { key, with: held });
	}
	let mut characters = name.chars();
	if let (Some(character), None) = (characters.next(), characters.next())
		&& let Some((key, own)) = keymap
			.key_of(character, LAYOUT)
			.or_else(|| keymap.key_of(character.to_lowercase().next()?, LAYOUT))
	{
		return Ok(Chord { key, with: held | own });
	}
	let named: Vec<&str> = NAMED.iter().map(|(name, _)| *name).collect();
	let message = format!(
		"{name} is no key: one character of this keyboard, or {}",
		named.join(", ")
	);
	Err(failure("bad_request", message))
}

/// Keys for one window always count as those of the keyboard's first layout.
const LAYOUT: u32 = 0;

/// The keyboard as the apps know it now.
pub fn keyboard() -> Result<Keymap, Failure> {
	input::stop_writing();
	// One whose keys write something is a person's; another program's may write only what that has to say.
	let read = || person::keymap().and_then(|text| Keymap::read(&text));
	let is_whole =
		|keys: &Keymap| keys.key_named("Return", LAYOUT).is_some() && keys.key_named("Tab", LAYOUT).is_some();
	if let Some(keys) = read().filter(is_whole) {
		return Ok(keys);
	}
	// Without any keyboard Hyprland sends no keys, and the last one used may be gone: this driver's own is as good.
	input::plug_in();
	person::wait_keymap(|text| Keymap::read(text).as_ref().is_some_and(is_whole));
	read()
		.filter(is_whole)
		.ok_or_else(|| failure("failed", "this computer has no keyboard that can be used now"))
}

/// Asked before every few keys: an error stops there.
pub type May<'a> = &'a dyn Fn() -> Result<(), Failure>;

/// How long the person's hands have to rest before keys are sent, and how long that is waited for.
const PAUSE: Duration = Duration::from_millis(350);
const WAITS: Duration = Duration::from_secs(8);

/// Waits for a pause of the person's hands.
pub fn wait_for_pause() -> Result<(), Failure> {
	person::watch();
	let deadline = Instant::now() + WAITS;
	while person::idle() < PAUSE {
		if Instant::now() > deadline {
			let message = "Someone types or moves the mouse at this computer all the time: nothing more was sent. Try again later.";
			return Err(failure("busy", message));
		}
		std::thread::sleep(Duration::from_millis(20));
	}
	Ok(())
}

/// Presses and releases `chords` in `target`'s window, one after the other, in one breath.
fn send(target: &Target, chords: &[Chord]) -> Result<(), Failure> {
	let keys: Vec<String> = chords
		.iter()
		.map(|chord| format!("{{\"{}\",{}}}", held(chord.with), u32::from(chord.key) + OFFSET))
		.collect();
	// One that is gone by now is no error to show on the person's screen.
	hypr::run(&format!(
		"local w = \"{}\"; if hl.get_window(w) then for _, k in ipairs({{{}}}) do \
		 hl.dispatch(hl.dsp.send_shortcut({{ mods = k[1], key = \"code:\" .. k[2], window = w }})) end end",
		hypr::selector(target.window.address),
		keys.join(",")
	))
}

/// Modifiers as Hyprland names them.
fn held(with: u8) -> String {
	let all = [
		(with::SHIFT, "SHIFT"),
		(with::CTRL, "CTRL"),
		(with::ALT, "ALT"),
		(with::SUPER, "SUPER"),
		(with::THIRD, "MOD5"),
	];
	let named: Vec<&str> = all
		.iter()
		.filter(|(bit, _)| with & bit != 0)
		.map(|(_, name)| *name)
		.collect();
	named.join(" ")
}

/// Presses `chord` `count` times in `target`'s window.
pub fn press(target: &Target, chord: Chord, count: u32, may: May) -> Result<(), Failure> {
	for _ in 0..count {
		wait_for_pause()?;
		may()?;
		send(target, &[chord])?;
		std::thread::sleep(Duration::from_millis(12));
	}
	Ok(())
}

/// The keys sent in one breath: few enough that this stops soon after the person goes on.
const BREATH: usize = 12;

/// Types `text` into `target`'s window, whatever the layout. A line break is Return, a tab Tab.
pub fn text(target: &Target, text: &str, may: May) -> Result<(), Failure> {
	let keymap = keyboard()?;
	let characters: Vec<char> = text.replace("\r\n", "\n").chars().collect();
	let plain = |character: char| {
		let named = |name| keymap.key_named(name, LAYOUT).map(|key| Chord { key, with: 0 });
		match character {
			'\n' | '\r' => named("Return"),
			'\t' => named("Tab"),
			_ => keymap.key_of(character, LAYOUT).map(|(key, with)| Chord { key, with }),
		}
	};
	if characters.iter().any(|character| plain(*character).is_none()) {
		// An input method takes a moment to know a new keyboard.
		input::plug_in();
		std::thread::sleep(Duration::from_millis(100));
	}
	let mut typed = 0;
	while typed < characters.len() {
		let stopped = |failure: Failure| failure.with(fields(json!({ "typed": typed })));
		wait_for_pause().map_err(stopped)?;
		may().map_err(stopped)?;
		let rest = &characters[typed..];
		let known: Vec<Chord> = rest
			.iter()
			.take(BREATH)
			.map_while(|character| plain(*character))
			.collect();
		let count = if known.is_empty() {
			// The layout has no key for these.
			let run = rest
				.iter()
				.take(BREATH)
				.take_while(|character| plain(**character).is_none());
			let run: Vec<char> = run.copied().collect();
			write(target, &run).map_err(stopped)?;
			run.len()
		} else {
			send(target, &known).map_err(stopped)?;
			known.len()
		};
		typed += count;
		std::thread::sleep(Duration::from_millis(2 * count as u64));
	}
	Ok(())
}

/// Types characters no key of the layout writes, with keys of this driver's own that do.
fn write(target: &Target, characters: &[char]) -> Result<(), Failure> {
	let places = |own: &[char]| -> Vec<Chord> {
		let at = |character: &char| slot(own.iter().position(|one| one == character).unwrap_or(0));
		characters
			.iter()
			.map(|character| Chord {
				key: at(character),
				with: 0,
			})
			.collect()
	};
	input::with_writer(characters, |own| send(target, &places(own))).unwrap_or_else(|| {
		let which: String = characters.iter().collect();
		let message = format!(
			"This computer's keyboard has no key for {which}, and an input method keeps the keyboard to itself now. Name the \
			 field and say replace: true, or leave them out."
		);
		Err(failure("not_typed", message))
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	fn keymap() -> Keymap {
		Keymap::named(["", "", "us", "", ""]).expect("libxkbcommon and its layouts")
	}

	#[test]
	fn chords_name_a_key_and_its_modifiers() {
		let keys = keymap();
		let of = |text| chord(text, &keys).unwrap();
		assert_eq!(
			of("shift+tab"),
			Chord {
				key: 15,
				with: with::SHIFT
			}
		);
		assert_eq!(of("Return"), Chord { key: 28, with: 0 });
		assert_eq!(of("cmd+s"), of("ctrl+s"));
		assert_eq!(
			of("ctrl+S"),
			Chord {
				key: 31,
				with: with::CTRL | with::SHIFT
			}
		);
		assert_eq!(
			of("ctrl++"),
			Chord {
				key: 13,
				with: with::CTRL | with::SHIFT
			}
		);
		assert_eq!(chord("hyper+s", &keys).unwrap_err().code, "bad_request");
		assert_eq!(chord("nokey", &keys).unwrap_err().code, "bad_request");
	}

	#[test]
	fn modifiers_have_hyprlands_names() {
		assert_eq!(held(with::SHIFT | with::CTRL | with::THIRD), "SHIFT CTRL MOD5");
		assert_eq!(held(0), "");
	}
}
