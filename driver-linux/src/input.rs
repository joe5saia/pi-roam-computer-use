//! A viewer's mouse and keys, given to Hyprland as those of a mouse and a keyboard of this driver's own: unlike everything
//! the agents' tools do, this moves the real pointer and goes to whatever is in front, as the person's own hands would.
//! Whose turn it is and what counts is in `queue.rs`; keys held come up by a second process when this one is killed, buttons
//! by Hyprland itself.

use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::{wl_pointer, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
	zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
	zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

use crate::clock::micros;
use crate::displays::displays;
use crate::grab::connect;
use crate::hypr;
use crate::person;
use crate::queue::{Act, Area, Grip, Held, KeyOf, Queue, World};
use crate::system::desktop_shown;
use crate::wire::{Failure, failure};
use crate::xkb::{Keymap, MOST_WRITTEN, Pressed, slot, with, writing};

/// The queue of everyone's input, started with the first hands.
static QUEUE: LazyLock<Queue> = LazyLock::new(|| Queue::start(Computer));

/// Gives the viewer of `grip` hands over `area`, unless they were given back since `asked`; answers whether it has them.
/// None where they could not be taken back again: where the person at the computer goes unnoticed, or nothing would let go
/// of what is held.
pub fn give(grip: &Grip, asked: u32, area: Area) -> Result<bool, &'static str> {
	if !person::watch() {
		return Err("Hyprland does not let the driver notice this computer's own mouse and keyboard");
	}
	if !RELEASER.lock().unwrap().start() {
		return Err("the process that lets go of held keys could not be started");
	}
	renew();
	Ok(grip.give(asked, &QUEUE, area, &Computer))
}

/// Waits until what was held is let go, but no longer than `most`.
pub fn settle(most: Duration) {
	if RELEASER.lock().unwrap().second.is_some() {
		QUEUE.settle(most);
	}
}

/// This driver's own mouse and keyboard; made at their first use, and again after the desktop was gone.
static DEVICES: Mutex<Option<Devices>> = Mutex::new(None);

/// Has the mouse and keyboard fit the displays and the layout as they are now, unless somebody holds something.
fn renew() {
	let mut devices = DEVICES.lock().unwrap();
	if let Some(own) = devices.as_mut() {
		own.desktop = desktop();
		if own.names != own_keyboard() && RELEASER.lock().unwrap().told.is_empty() {
			*devices = None;
		}
	}
}

/// Does `what` with the mouse and keyboard; answers whether Hyprland took it.
fn with_devices(what: impl FnOnce(&mut Devices) -> bool) -> bool {
	let mut devices = DEVICES.lock().unwrap();
	if devices.is_none() {
		*devices = person::sending(|| Devices::new().ok());
	}
	let Some(own) = devices.as_mut() else { return false };
	own.rest();
	let went = person::sending(|| what(own) && own.settle());
	if !went {
		*devices = None;
	}
	went
}

struct Heard;

/// A mouse and two keyboards: one with the person's layout, one whose keys write what that has no key for.
struct Devices {
	queue: EventQueue<Heard>,
	pointer: ZwlrVirtualPointerV1,
	keyboard: ZwpVirtualKeyboardV1,
	keymap: Keymap,
	pressed: Pressed,
	layout: u32,
	/// The names of that layout, and which of them is chosen.
	names: ([String; 5], u32),
	writer: ZwpVirtualKeyboardV1,
	/// What the second one's keys write.
	written: Vec<char>,
	/// Whether the apps count its keys now.
	is_writing: bool,
	/// All displays together.
	desktop: Area,
	/// The last press of a button: which, where and when.
	last: Option<(Held, (f64, f64), Instant)>,
	/// Where the pointer was sent last.
	at: (f64, f64),
	last_move: Instant,
	/// When nothing was sent for a moment last.
	rested: Instant,
	/// When the pointer was last found elsewhere than it was sent, and how often in a row.
	strayed: (Instant, u32),
}

/// How long an app may take from a key to what it writes: Chromium looks that up a moment later, in the layout of then.
const CHANGES: Duration = Duration::from_millis(20);

/// The person's keyboard as Hyprland knows it: the names of its layouts, which one is chosen, and whether Caps Lock is on.
fn own_keyboard() -> ([String; 5], u32) {
	let devices = hypr::json("devices").unwrap_or_default();
	let all = devices["keyboards"].as_array().cloned().unwrap_or_default();
	let real = |keyboard: &&Value| {
		!keyboard["name"]
			.as_str()
			.is_some_and(|name| name.contains("virtual-keyboard"))
	};
	let main = all.iter().find(|keyboard| keyboard["main"] == true && real(keyboard));
	let main = main.or(all.iter().find(real)).cloned().unwrap_or_default();
	let names =
		["rules", "model", "layout", "variant", "options"].map(|name| main[name].as_str().unwrap_or("").to_owned());
	(names, main["active_layout_index"].as_u64().unwrap_or(0) as u32)
}

/// A file in memory that holds `text`, as a keyboard's layout is handed over.
pub fn file_of(text: &str) -> Option<(OwnedFd, u32)> {
	let bytes = [text.as_bytes(), &[0]].concat();
	unsafe {
		let raw = libc::memfd_create(c"computer-use".as_ptr(), libc::MFD_CLOEXEC);
		if raw < 0 {
			return None;
		}
		let file = OwnedFd::from_raw_fd(raw);
		let wrote = libc::write(raw, bytes.as_ptr().cast(), bytes.len());
		(wrote == bytes.len() as isize).then_some((file, bytes.len() as u32))
	}
}

fn now() -> u32 {
	(micros() / 1000) as u32
}

impl Devices {
	fn new() -> Result<Self, Failure> {
		let lost =
			|why: &dyn std::fmt::Display| failure("failed", format!("Hyprland takes no mouse and keyboard: {why}"));
		let (_, globals, mut queue) = connect::<Heard>()?;
		let handle = queue.handle();
		let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=1, ()).map_err(|error| lost(&error))?;
		let pointers: ZwlrVirtualPointerManagerV1 = globals.bind(&handle, 1..=2, ()).map_err(|error| lost(&error))?;
		let keyboards: ZwpVirtualKeyboardManagerV1 = globals.bind(&handle, 1..=1, ()).map_err(|error| lost(&error))?;
		let named = own_keyboard();
		let (names, layout) = (&named.0, named.1);
		let keymap = Keymap::named(names.each_ref().map(String::as_str)).or_else(|| Keymap::named([""; 5]));
		let keymap = keymap.ok_or_else(|| lost(&"its layout is unknown"))?;
		let pressed = Pressed::none(&keymap, layout).ok_or_else(|| lost(&"its layout is unknown"))?;
		let pointer = pointers.create_virtual_pointer(Some(&seat), &handle, ());
		let keyboard = keyboards.create_virtual_keyboard(&seat, &handle, ());
		let writer = keyboards.create_virtual_keyboard(&seat, &handle, ());
		let mut devices = Devices {
			pointer,
			keyboard,
			keymap,
			pressed,
			layout,
			names: named,
			writer,
			written: Vec::new(),
			is_writing: false,
			desktop: desktop(),
			last: None,
			at: (0.0, 0.0),
			last_move: Instant::now(),
			rested: Instant::now(),
			strayed: (Instant::now(), 0),
			queue: {
				queue.roundtrip(&mut Heard).map_err(|error| lost(&error))?;
				queue
			},
		};
		let text = devices.keymap.text();
		if !give_keymap(&devices.keyboard, &text) || !devices.learn(' ') {
			return Err(lost(&"it takes no layout"));
		}
		devices.say_modifiers();
		if devices.settle() {
			Ok(devices)
		} else {
			Err(lost(&"the connection broke"))
		}
	}

	/// Waits until Hyprland has done all of it; answers whether the connection still stands.
	fn settle(&mut self) -> bool {
		self.queue.roundtrip(&mut Heard).is_ok()
	}

	/// Leaves Hyprland a pause now and then, or the person at the computer would go unnoticed under a long text.
	fn rest(&mut self) {
		const EVERY: Duration = Duration::from_millis(100);
		if self.rested.elapsed() > EVERY {
			std::thread::sleep(Duration::from_millis(12));
			self.rested = Instant::now();
		}
	}

	/// Notices the person's mouse while a viewer moves the pointer too, when no pause tells the two apart: it is elsewhere
	/// again and again. Once alone it was Hyprland that moved it, to a window that got the focus.
	fn look_for_strangers(&mut self) {
		const SOON: Duration = Duration::from_millis(200);
		let Some((x, y)) = crate::pointer::place() else { return };
		if self.last_move.elapsed() > SOON || (x - self.at.0).abs() < 2.0 && (y - self.at.1).abs() < 2.0 {
			return;
		}
		let (when, times) = self.strayed;
		let times = if when.elapsed() < SOON { times + 1 } else { 1 };
		self.strayed = (Instant::now(), times);
		if times >= 3 {
			person::notice();
		}
	}

	/// The modifiers held, said apart from the keys: Hyprland takes no other word for them. This also makes the first
	/// keyboard the one in use again.
	fn say_modifiers(&self) {
		let [held, latched, locked, layout] = self.pressed.modifiers();
		self.keyboard.modifiers(held, latched, locked, layout);
	}

	/// Has the apps count the first keyboard's keys again.
	fn stop_writing(&mut self) {
		if std::mem::take(&mut self.is_writing) {
			std::thread::sleep(CHANGES);
			self.say_modifiers();
		}
	}

	fn key(&mut self, code: u16, down: bool) {
		self.stop_writing();
		let before = self.pressed.modifiers();
		self.keyboard.key(now(), code.into(), down.into());
		if self.pressed.press(code, down) != before {
			self.say_modifiers();
		}
	}

	/// Has the second keyboard write `character` too; answers whether it can.
	fn learn(&mut self, character: char) -> bool {
		if self.written.contains(&character) {
			return true;
		}
		if self.written.len() >= MOST_WRITTEN {
			self.written.clear();
		}
		self.written.push(character);
		give_keymap(&self.writer, &writing(&self.written))
	}

	/// Writes a character the layout has no key for. The second keyboard then stays the one in use: such characters often
	/// come together.
	fn write(&mut self, character: char) -> bool {
		if !self.is_writing || self.written.len() >= MOST_WRITTEN && !self.written.contains(&character) {
			self.settle();
			std::thread::sleep(CHANGES);
		}
		if !self.learn(character) {
			return false;
		}
		let at = self.written.iter().position(|one| *one == character).unwrap_or(0);
		let at = u32::from(slot(at));
		self.is_writing = true;
		self.writer.modifiers(0, 0, 0, 0);
		self.writer.key(now(), at, 1);
		self.writer.key(now(), at, 0);
		true
	}

	/// Moves the pointer to a place of the desktop, in points.
	fn move_to(&mut self, (x, y): (f64, f64)) {
		// Finer than a point: on a scaled display that is several pixels.
		const FINE: f64 = 256.0;
		let [left, top, right, bottom] = self.desktop.map(f64::from);
		let part = |at: f64, from: f64, to: f64| ((at.clamp(from, to) - from) * FINE).round() as u32;
		let all = |from: f64, to: f64| ((to - from) * FINE) as u32;
		self.pointer.motion_absolute(
			now(),
			part(x, left, right),
			part(y, top, bottom),
			all(left, right),
			all(top, bottom),
		);
		self.pointer.frame();
		self.at = (x, y);
		self.last_move = Instant::now();
	}

	fn button(&mut self, button: u8, down: bool) {
		use wl_pointer::ButtonState::{Pressed, Released};
		// Left, right, middle, as the kernel counts them.
		let code = 0x110 + u32::from(button.min(2));
		self.pointer.button(now(), code, if down { Pressed } else { Released });
		self.pointer.frame();
	}

	fn wheel(&mut self, across: bool, points: f64) {
		use wl_pointer::{Axis, AxisSource};
		let axis = if across {
			Axis::HorizontalScroll
		} else {
			Axis::VerticalScroll
		};
		self.pointer.axis_source(AxisSource::Continuous);
		self.pointer.axis(now(), axis, points);
		self.pointer.frame();
	}

	/// Moves the pointer to where the next press of `button` counts as the viewer meant it. Apps count by themselves: a press
	/// soon after another at the same place is a double click for them.
	fn place_press(&mut self, button: Held, more: bool) {
		const SOON: Duration = Duration::from_millis(500);
		let last = self
			.last
			.filter(|(before, _, when)| *before == button && when.elapsed() < SOON);
		let left = self.desktop[0].into();
		if let Some((_, last, _)) = last
			&& let Some(place) = press_place(self.at, last, more, left)
		{
			self.move_to(place);
		}
	}
}

/// Where to press instead of `at`, soon after a press at `last`, or none where `at` is right. A single one goes a little
/// aside, or a tap and then a drag of a title bar would make the window as large as the screen; one `more` goes to where the
/// last one was. Never left of `left`, where the desktop ends.
fn press_place(at: (f64, f64), last: (f64, f64), more: bool, left: f64) -> Option<(f64, f64)> {
	/// As far apart as two presses may be for a double click, in points: GTK's, the most generous.
	const WITHIN: f64 = 5.0;
	let is_near = |within: f64| (at.0 - last.0).abs() <= within && (at.1 - last.1).abs() <= WITHIN;
	if more {
		return (is_near(WITHIN + 1.0) && at != last).then_some(last);
	}
	let step = if last.0 - WITHIN - 1.0 >= left {
		-WITHIN - 1.0
	} else {
		WITHIN + 1.0
	};
	is_near(WITHIN).then_some((last.0 + step, at.1))
}

/// All displays together, as Hyprland spans a mouse over them.
fn desktop() -> Area {
	let all = displays().into_iter().map(|display| display.area);
	all.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
		.unwrap_or([0, 0, 1, 1])
}

fn give_keymap(keyboard: &ZwpVirtualKeyboardV1, text: &str) -> bool {
	const TEXT: u32 = 1;
	let Some((file, size)) = file_of(text) else {
		return false;
	};
	keyboard.keymap(TEXT, file.as_fd(), size);
	file.as_raw_fd() >= 0
}

/// Has the apps count the keys of this driver's own keyboard, which has the person's layout.
pub fn plug_in() {
	with_devices(|devices| {
		devices.say_modifiers();
		true
	});
}

/// Has the apps count the keys of the person's layout, where a viewer wrote something else last.
pub fn stop_writing() {
	let is_writing = DEVICES
		.lock()
		.unwrap()
		.as_ref()
		.is_some_and(|devices| devices.is_writing);
	if is_writing {
		with_devices(|devices| {
			devices.stop_writing();
			true
		});
	}
}

/// Has keys write the characters of `text` for a moment, whatever the layout, while `send` presses them in a window: it is
/// told the characters, each written by the key of its `slot`. None where the keys would not write that.
pub fn with_writer<T>(text: &[char], send: impl FnOnce(&[char]) -> T) -> Option<T> {
	let mut own: Vec<char> = text.to_vec();
	own.sort_unstable();
	own.dedup();
	let mut result = None;
	let mut send = Some(send);
	with_devices(|devices| {
		// What was sent before is still written in the layout it was meant in.
		std::thread::sleep(CHANGES);
		devices.written = own.clone();
		if !give_keymap(&devices.writer, &writing(&own)) {
			return false;
		}
		// An input method may keep the keyboard to itself, and hands the layout on a moment later or not at all: then the keys
		// would write something else.
		let writes = |keymap: &str| {
			Keymap::read(keymap).is_some_and(|keys| {
				let mut own = own.iter().enumerate();
				own.all(|(at, character)| keys.key_of(*character, 0) == Some((slot(at), 0)))
			})
		};
		let mut is_theirs = false;
		for _ in 0..3 {
			devices.writer.modifiers(0, 0, 0, 0);
			if !devices.settle() {
				return false;
			}
			is_theirs = person::wait_keymap(writes);
			if is_theirs {
				break;
			}
		}
		if is_theirs {
			result = send.take().map(|send| send(&own));
			std::thread::sleep(CHANGES);
		}
		devices.is_writing = false;
		devices.say_modifiers();
		true
	});
	result
}

/// Points of the desktop the pointer is sent to for a moment, for agents that may disturb: `act` there, then back.
pub fn visit(at: (f64, f64), act: impl FnOnce(&mut Visit) -> Result<(), Failure>) -> Result<(), Failure> {
	let back = crate::pointer::place();
	let mut result = Ok(());
	let went = with_devices(|devices| {
		devices.desktop = desktop();
		devices.move_to(at);
		result = act(&mut Visit(devices));
		if let Some(back) = back {
			devices.move_to(back);
		}
		true
	});
	if !went {
		return Err(failure("failed", "Hyprland took no click"));
	}
	result
}

/// The pointer while an agent has it.
pub struct Visit<'a>(&'a mut Devices);

impl Visit<'_> {
	pub fn press(&mut self, button: u8, down: bool) {
		self.0.button(button, down);
		self.settle();
	}

	pub fn wheel(&mut self, across: bool, points: f64) {
		self.0.wheel(across, points);
		self.settle();
	}

	pub fn settle(&mut self) {
		self.0.settle();
	}
}

/// This computer.
struct Computer;

impl World for Computer {
	fn is_noticed(&self) -> bool {
		person::is_noticed()
	}

	fn is_used(&self) -> bool {
		person::uses()
	}

	fn is_shown(&self) -> bool {
		desktop_shown()
	}

	/// Hyprland gives every window its input, whoever runs it.
	fn takes(&self, _: &Act) -> bool {
		true
	}

	/// Hyprland does not say what they hold. A key both hold stays down until both let go of it.
	fn is_theirs(&self, _: Held) -> bool {
		false
	}

	fn perform(&self, act: &Act, area: &Area) -> bool {
		person::viewer_did();
		with_devices(|devices| {
			match act {
				Act::Move { x, y } => {
					devices.look_for_strangers();
					devices.move_to(place(*x, *y, area));
				}
				Act::Count(button, more) => devices.place_press(*button, *more),
				Act::Press(button @ Held::Button(number), down) => {
					if *down {
						devices.last = Some((*button, devices.at, Instant::now()));
					}
					devices.button(*number, *down);
				}
				Act::Press(Held::Key(code), down) => devices.key(kernel_code(*code), *down),
				// A wheel's step is 120 for 100 points, and turns the other way down.
				Act::Wheel { across, turn } => {
					let points = f64::from(*turn) * 100.0 / 120.0;
					devices.wheel(*across, if *across { points } else { -points });
				}
				Act::Character(character) => return devices.write(*character),
				Act::Follow => std::thread::sleep(Duration::from_micros(500)),
			}
			true
		})
	}

	fn note(&self, down: &[Held]) -> bool {
		RELEASER.lock().unwrap().holds(down)
	}

	fn typing(&self) -> KeyOf {
		let named = own_keyboard();
		let (names, layout) = (&named.0, named.1);
		let keymap = Keymap::named(names.each_ref().map(String::as_str));
		Box::new(move |character| {
			let (key, held) = keymap.as_ref()?.key_of(character, layout)?;
			// What takes more than Shift is written by the second keyboard.
			(held & !with::SHIFT == 0 && key < 0x59).then_some((key, held == with::SHIFT))
		})
	}

	fn shortcut(&self, character: char) -> Option<(u16, u8)> {
		let mut found = None;
		with_devices(|devices| {
			// A layout without Latin letters has its shortcuts on those of the first that does.
			found = devices
				.keymap
				.key_of(character, devices.layout)
				.or_else(|| (0..4).find_map(|layout| devices.keymap.key_of(character, layout)));
			true
		});
		found
			.filter(|(key, _)| *key < 0x59)
			.map(|(key, held)| (key, held & with::SHIFT))
	}
}

/// A place of the picture, 0 to 65535 each way, as one of the desktop, in points.
fn place(x: u16, y: u16, [left, top, right, bottom]: &Area) -> (f64, f64) {
	let along = |at: u16, from: i32, to: i32| f64::from(from) + f64::from(at) / 65535.0 * f64::from(to - from - 1);
	(along(x, *left, *right), along(y, *top, *bottom))
}

/// The kernel's code of a key by the one a keyboard sends, as `queue.rs` names it: the same but for those marked as extended.
fn kernel_code(code: u16) -> u16 {
	match code {
		0x11c => 96,
		0x11d => 97,
		0x135 => 98,
		0x137 => 99,
		0x138 => 100,
		0x147 => 102,
		0x148 => 103,
		0x149 => 104,
		0x14b => 105,
		0x14d => 106,
		0x14f => 107,
		0x150 => 108,
		0x151 => 109,
		0x152 => 110,
		0x153 => 111,
		0x15b => 125,
		0x15c => 126,
		0x15d => 127,
		_ => code & 0xff,
	}
}

/// Lets go of the keys held if this process dies: a second one that hears what is held and acts when it hears no more.
/// Hyprland would keep them down for the app that has the keyboard. Started with the first hands.
struct Releaser {
	second: Option<(Child, ChildStdin)>,
	told: Vec<Held>,
}

static RELEASER: Mutex<Releaser> = Mutex::new(Releaser {
	second: None,
	told: Vec::new(),
});

impl Releaser {
	/// Starts the second process where none runs; answers whether one does.
	fn start(&mut self) -> bool {
		let second = self.second.as_mut();
		if !second.is_some_and(|(second, _)| matches!(second.try_wait(), Ok(None))) {
			self.told.clear();
			self.second = start_second();
		}
		self.second.is_some()
	}

	/// Tells it what is held; answers whether it heard.
	fn holds(&mut self, held: &[Held]) -> bool {
		if held == self.told {
			return true;
		}
		let Some((_, tell)) = &mut self.second else {
			return false;
		};
		let keys = held.iter().filter_map(|what| match what {
			Held::Key(code) => Some(*code),
			Held::Button(_) => None,
		});
		// More than a keyboard has are nobody's.
		let keys: Vec<u8> = keys.take(255).flat_map(u16::to_le_bytes).collect();
		let heard = tell.write_all(&[&[(keys.len() / 2) as u8], &keys[..]].concat()).is_ok();
		self.told = held.to_vec();
		heard
	}
}

fn start_second() -> Option<(Child, ChildStdin)> {
	// This very program, also where its file was replaced meanwhile.
	let mut command = Command::new("/proc/self/exe");
	command
		.arg("release")
		.stdin(Stdio::piped())
		.stdout(Stdio::null())
		.stderr(Stdio::null());
	// Out of this process's group, which may be ended as one.
	unsafe {
		command.pre_exec(|| {
			libc::setsid();
			Ok(())
		})
	};
	let mut second = command.spawn().ok()?;
	let tell = second.stdin.take()?;
	Some((second, tell))
}

/// The second process: reads what is held until no more comes, then lets go of what it heard last.
pub fn release_when_over() {
	let mut input = std::io::stdin().lock();
	let mut held: Vec<u16> = Vec::new();
	let mut count = [0];
	while input.read_exact(&mut count).is_ok() {
		let mut codes = vec![0; usize::from(count[0]) * 2];
		if input.read_exact(&mut codes).is_err() {
			break;
		}
		held = codes
			.as_chunks::<2>()
			.0
			.iter()
			.map(|code| u16::from_le_bytes(*code))
			.collect();
	}
	if held.is_empty() {
		return;
	}
	// Hyprland first has to notice that the other's keyboard is gone: while it counts, its keys do too.
	std::thread::sleep(Duration::from_millis(150));
	with_devices(|devices| {
		for code in held {
			devices.keyboard.key(now(), kernel_code(code).into(), 0);
		}
		devices.say_modifiers();
		true
	});
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Heard {
	fn event(
		_: &mut Self,
		_: &wl_registry::WlRegistry,
		_: wl_registry::Event,
		_: &GlobalListContents,
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
	}
}

delegate_noop!(Heard: ignore wl_seat::WlSeat);
delegate_noop!(Heard: ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(Heard: ignore ZwlrVirtualPointerV1);
delegate_noop!(Heard: ignore ZwpVirtualKeyboardManagerV1);
delegate_noop!(Heard: ignore ZwpVirtualKeyboardV1);

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn presses_are_as_far_apart_as_their_count_says() {
		let place = |now, last, more| press_place(now, last, more, 100.0);
		// A tap, then a drag; and farther away nothing changes.
		assert_eq!(place((500.0, 20.0), (500.0, 20.0), false), Some((494.0, 20.0)));
		assert_eq!(place((506.0, 20.0), (500.0, 20.0), false), None);
		// A click, and soon after it a double click at the same place: its two presses are together.
		assert_eq!(place((500.0, 20.0), (494.0, 20.0), true), Some((494.0, 20.0)));
		assert_eq!(place((500.0, 20.0), (500.0, 20.0), true), None);
		// Not off the desktop.
		assert_eq!(place((101.0, 5.0), (101.0, 5.0), false), Some((107.0, 5.0)));
	}

	#[test]
	fn a_place_of_the_picture_is_one_of_its_display() {
		let area = [1920, 100, 3840, 1180];
		assert_eq!(place(0, 0, &area), (1920.0, 100.0));
		assert_eq!(place(65535, 65535, &area), (3839.0, 1179.0));
	}

	#[test]
	fn keys_have_the_kernels_codes() {
		assert_eq!(
			[0x1e, 0x1c, 0x56, 0x148, 0x15b].map(kernel_code),
			[30, 28, 86, 103, 125]
		);
	}
}
