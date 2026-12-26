//! Keyboard layouts, by the library every Wayland desktop brings (libxkbcommon). It is looked for once it is needed: a
//! computer without a desktop still gets an answer from this driver.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::OnceLock;

type Pointer = *mut c_void;

/// The names of a layout, as xkbcommon takes them.
#[repr(C)]
struct RuleNames {
	rules: *const c_char,
	model: *const c_char,
	layout: *const c_char,
	variant: *const c_char,
	options: *const c_char,
}

macro_rules! functions {
	($($name:ident: fn($($argument:ty),*) $(-> $answer:ty)?;)*) => {
		/// What this driver uses of the library.
		struct Library { $($name: unsafe extern "C" fn($($argument),*) $(-> $answer)?,)* }

		impl Library {
			fn open() -> Option<Self> {
				unsafe {
					let library = libc::dlopen(c"libxkbcommon.so.0".as_ptr(), libc::RTLD_NOW);
					if library.is_null() {
						return None;
					}
					$(
						let name = concat!("xkb_", stringify!($name), "\0");
						let $name = libc::dlsym(library, name.as_ptr().cast());
						if $name.is_null() {
							return None;
						}
					)*
					Some(Library { $($name: std::mem::transmute::<Pointer, unsafe extern "C" fn($($argument),*) $(-> $answer)?>($name),)* })
				}
			}
		}
	};
}

functions! {
	context_new: fn(c_int) -> Pointer;
	context_unref: fn(Pointer);
	keymap_new_from_names: fn(Pointer, *const RuleNames, c_int) -> Pointer;
	keymap_new_from_string: fn(Pointer, *const c_char, c_int, c_int) -> Pointer;
	keymap_get_as_string: fn(Pointer, c_int) -> *mut c_char;
	keymap_unref: fn(Pointer);
	keymap_min_keycode: fn(Pointer) -> u32;
	keymap_max_keycode: fn(Pointer) -> u32;
	keymap_num_layouts_for_key: fn(Pointer, u32) -> u32;
	keymap_num_levels_for_key: fn(Pointer, u32, u32) -> u32;
	keymap_key_get_syms_by_level: fn(Pointer, u32, u32, u32, *mut *const u32) -> c_int;
	keymap_key_get_mods_for_level: fn(Pointer, u32, u32, u32, *mut u32, usize) -> usize;
	keymap_mod_get_index: fn(Pointer, *const c_char) -> u32;
	utf32_to_keysym: fn(u32) -> u32;
	keysym_from_name: fn(*const c_char, c_int) -> u32;
	state_new: fn(Pointer) -> Pointer;
	state_unref: fn(Pointer);
	state_update_key: fn(Pointer, u32, c_int) -> c_int;
	state_update_mask: fn(Pointer, u32, u32, u32, u32, u32, u32) -> c_int;
	state_serialize_mods: fn(Pointer, c_int) -> u32;
}

fn library() -> Option<&'static Library> {
	static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
	LIBRARY.get_or_init(Library::open).as_ref()
}

/// The numbers xkbcommon adds to a key's code from the kernel.
pub const OFFSET: u32 = 8;

const TEXT_FORMAT: c_int = 1;

/// Modifiers as this driver counts them: 1 Shift, 2 Ctrl, 4 Alt, 8 Super, 16 the third level (AltGr).
pub mod with {
	pub const SHIFT: u8 = 1;
	pub const CTRL: u8 = 2;
	pub const ALT: u8 = 4;
	pub const SUPER: u8 = 8;
	pub const THIRD: u8 = 16;
}

/// The keys of a keyboard and what they write. The library's own memory for it is its alone: two threads may not share one.
pub struct Keymap {
	raw: Pointer,
	context: Pointer,
}

/// Nothing changes a keymap once it is made.
unsafe impl Send for Keymap {}
unsafe impl Sync for Keymap {}

impl Drop for Keymap {
	fn drop(&mut self) {
		if let Some(library) = library() {
			unsafe {
				(library.keymap_unref)(self.raw);
				(library.context_unref)(self.context);
			}
		}
	}
}

impl Keymap {
	fn made(make: impl FnOnce(&Library, Pointer) -> Pointer) -> Option<Self> {
		let library = library()?;
		let context = unsafe { (library.context_new)(0) };
		if context.is_null() {
			return None;
		}
		let raw = make(library, context);
		if raw.is_null() {
			unsafe { (library.context_unref)(context) };
			return None;
		}
		Some(Keymap { raw, context })
	}

	/// The keymap of a layout by its names; empty ones are the computer's own.
	pub fn named([rules, model, layout, variant, options]: [&str; 5]) -> Option<Self> {
		let texts = [rules, model, layout, variant, options].map(|text| CString::new(text).unwrap_or_default());
		let or_none = |at: usize| {
			if texts[at].is_empty() {
				std::ptr::null()
			} else {
				texts[at].as_ptr()
			}
		};
		let names = RuleNames {
			rules: or_none(0),
			model: or_none(1),
			layout: or_none(2),
			variant: or_none(3),
			options: or_none(4),
		};
		Self::made(|library, context| unsafe { (library.keymap_new_from_names)(context, &names, 0) })
	}

	/// The keymap written out in `text`.
	pub fn read(text: &str) -> Option<Self> {
		let text = CString::new(text.trim_end_matches('\0')).ok()?;
		Self::made(|library, context| unsafe {
			(library.keymap_new_from_string)(context, text.as_ptr(), TEXT_FORMAT, 0)
		})
	}

	/// All of it, written out.
	pub fn text(&self) -> String {
		let Some(library) = library() else { return String::new() };
		unsafe {
			let text = (library.keymap_get_as_string)(self.raw, TEXT_FORMAT);
			if text.is_null() {
				return String::new();
			}
			let own = CStr::from_ptr(text).to_string_lossy().into_owned();
			libc::free(text.cast());
			own
		}
	}

	/// The key that writes `character` in `layout`, by its code from the kernel, and what is held for it.
	pub fn key_of(&self, character: char, layout: u32) -> Option<(u16, u8)> {
		let symbol = unsafe { (library()?.utf32_to_keysym)(character.into()) };
		self.key_with(symbol, layout)
	}

	/// The key called `name` (`Return`, `F5`), likewise.
	pub fn key_named(&self, name: &str, layout: u32) -> Option<u16> {
		let name = CString::new(name).ok()?;
		let symbol = unsafe { (library()?.keysym_from_name)(name.as_ptr(), 0) };
		self.key_with(symbol, layout).map(|(key, _)| key)
	}

	fn key_with(&self, symbol: u32, layout: u32) -> Option<(u16, u8)> {
		if symbol == 0 {
			return None;
		}
		let library = library()?;
		let keys = unsafe { (library.keymap_min_keycode)(self.raw)..=(library.keymap_max_keycode)(self.raw) };
		let mut best: Option<(u16, u8)> = None;
		for key in keys {
			let layouts = unsafe { (library.keymap_num_layouts_for_key)(self.raw, key) };
			if layouts == 0 || key < OFFSET {
				continue;
			}
			// A key without this layout has its last one, as when it is pressed.
			let layout = layout.min(layouts - 1);
			for level in 0..unsafe { (library.keymap_num_levels_for_key)(self.raw, key, layout) } {
				let mut symbols = std::ptr::null();
				let count =
					unsafe { (library.keymap_key_get_syms_by_level)(self.raw, key, layout, level, &mut symbols) };
				if count != 1 || unsafe { *symbols } != symbol {
					continue;
				}
				if let Some(held) = self.held_for(key, layout, level)
					&& best.is_none_or(|(_, other)| held.count_ones() < other.count_ones())
				{
					best = Some(((key - OFFSET) as u16, held));
				}
			}
		}
		best
	}

	/// What is held for `level` of a key: the first way without a lock, in Shift and the third level alone.
	fn held_for(&self, key: u32, layout: u32, level: u32) -> Option<u8> {
		let library = library()?;
		let mut masks = [0u32; 16];
		let count = unsafe {
			(library.keymap_key_get_mods_for_level)(self.raw, key, layout, level, masks.as_mut_ptr(), masks.len())
		};
		let known = [("Shift", with::SHIFT), ("Mod5", with::THIRD)].map(|(name, bit)| (self.modifier(name), bit));
		masks[..count.min(masks.len())].iter().find_map(|mask| {
			let (mut left, mut held) = (*mask, 0);
			for (its, bit) in known {
				if its != 0 && left & its != 0 {
					left &= !its;
					held |= bit;
				}
			}
			(left == 0).then_some(held)
		})
	}

	/// The bit of a modifier, by its real name.
	fn modifier(&self, name: &str) -> u32 {
		let name = CString::new(name).unwrap_or_default();
		let Some(library) = library() else { return 0 };
		let at = unsafe { (library.keymap_mod_get_index)(self.raw, name.as_ptr()) };
		if at < 32 { 1 << at } else { 0 }
	}
}

/// Which keys of a keyboard are down: what it says of its modifiers follows from that. Only for the thread of its keymap.
pub struct Pressed {
	raw: Pointer,
	layout: u32,
}

unsafe impl Send for Pressed {}

impl Pressed {
	/// None down, layout `layout` chosen.
	pub fn none(keymap: &Keymap, layout: u32) -> Option<Self> {
		let raw = unsafe { (library()?.state_new)(keymap.raw) };
		if raw.is_null() {
			return None;
		}
		unsafe { (library()?.state_update_mask)(raw, 0, 0, 0, 0, 0, layout) };
		Some(Pressed { raw, layout })
	}

	/// Key `code` of the kernel goes down or comes up; answers the modifiers held, latched and locked, and the layout.
	pub fn press(&mut self, code: u16, down: bool) -> [u32; 4] {
		let Some(library) = library() else { return [0; 4] };
		unsafe { (library.state_update_key)(self.raw, u32::from(code) + OFFSET, down.into()) };
		self.modifiers()
	}

	pub fn modifiers(&self) -> [u32; 4] {
		let Some(library) = library() else { return [0; 4] };
		let of = |kind| unsafe { (library.state_serialize_mods)(self.raw, kind) };
		[of(1), of(2), of(4), self.layout]
	}
}

impl Drop for Pressed {
	fn drop(&mut self) {
		if let Some(library) = library() {
			unsafe { (library.state_unref)(self.raw) };
		}
	}
}

/// The most characters a keymap of `writing` holds.
pub const MOST_WRITTEN: usize = 200;

/// The key, by the kernel's code, that writes the character at `place` in `writing`: first those that write something on
/// every keyboard, as apps look at the key too, and Escape stays Escape for them.
pub fn slot(place: usize) -> u16 {
	let writing = (2..=13).chain(16..=27).chain(30..=41).chain(43..=53);
	writing.chain(90..=250).nth(place).unwrap_or(250)
}

/// A keymap whose keys write `characters`, each the one of its `slot`.
pub fn writing(characters: &[char]) -> String {
	let keys: Vec<(u32, char)> = characters
		.iter()
		.enumerate()
		.map(|(place, character)| (u32::from(slot(place)) + OFFSET, *character))
		.collect();
	let codes: String = keys.iter().map(|(code, _)| format!("<K{code}> = {code};\n")).collect();
	let symbols: String = keys
		.iter()
		.map(|(code, character)| format!("key <K{code}> {{[ U{:04X} ]}};\n", u32::from(*character)))
		.collect();
	format!(
		"xkb_keymap {{\nxkb_keycodes \"own\" {{\nminimum = {OFFSET};\nmaximum = 255;\n{codes}}};\n\
		 xkb_types \"own\" {{ include \"complete\" }};\nxkb_compatibility \"own\" {{ include \"complete\" }};\n\
		 xkb_symbols \"own\" {{\n{symbols}}};\n}};\n"
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn german() -> Keymap {
		Keymap::named(["", "", "de", "", ""]).expect("libxkbcommon and its layouts")
	}

	#[test]
	fn a_character_is_written_by_its_key_and_what_is_held() {
		let keys = german();
		assert_eq!(keys.key_of('a', 0), Some((30, 0)));
		assert_eq!(keys.key_of('A', 0), Some((30, with::SHIFT)));
		assert_eq!(keys.key_of('z', 0), Some((21, 0)));
		assert_eq!(keys.key_of('@', 0), Some((16, with::THIRD)));
		assert_eq!(keys.key_of('ü', 0), Some((26, 0)));
		assert_eq!(keys.key_of('\u{1f600}', 0), None);
		assert_eq!(keys.key_named("Return", 0), Some(28));
	}

	#[test]
	fn a_keymap_survives_being_written_out() {
		let again = Keymap::read(&german().text()).unwrap();
		assert_eq!(again.key_of('ß', 0), Some((12, 0)));
	}

	#[test]
	fn a_keymap_of_its_own_writes_whatever_it_is_made_for() {
		let keys = Keymap::read(&writing(&['\u{1f600}', 'é'])).unwrap();
		assert_eq!(keys.key_of('\u{1f600}', 0), Some((slot(0), 0)));
		assert_eq!(keys.key_of('é', 0), Some((slot(1), 0)));
		let many: Vec<char> = (0x4e00..).filter_map(char::from_u32).take(MOST_WRITTEN).collect();
		let keys = Keymap::read(&writing(&many)).unwrap();
		assert!((0..MOST_WRITTEN).all(|at| keys.key_of(many[at], 0) == Some((slot(at), 0))));
	}

	#[test]
	fn a_key_held_says_its_modifier() {
		let keys = german();
		let mut pressed = Pressed::none(&keys, 0).unwrap();
		assert_eq!(pressed.press(42, true)[0], 1);
		assert_eq!(pressed.press(42, false), [0, 0, 0, 0]);
	}
}
