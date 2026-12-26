//! The person at this computer while others control it from afar. Hyprland tells a program that the seat was used, not by
//! whom: so it is asked for word of every pause of a few milliseconds and its end, and what this driver sent itself is told
//! apart by when it was sent. What is left is the person's. It learns when they did something, never what.
//!
//! The same connection hears the layout the keyboard has now, for the keys agents send to one window.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use std::os::fd::AsRawFd;

use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::{wl_keyboard, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::{
	ext_idle_notification_v1::{self, ExtIdleNotificationV1},
	ext_idle_notifier_v1::ExtIdleNotifierV1,
};

use crate::clock::micros;
use crate::grab::{attend, connect};

/// How long nothing has to come for a pause, in milliseconds.
const PAUSE: u32 = 4;

/// How much later than something was sent Hyprland may still tell of it, in microseconds.
const LATE: u64 = 4_000;

/// How long after something was sent the pause must have come, in microseconds: Hyprland draws meanwhile.
const PAUSE_COMES: u64 = 60_000;

/// For how long after their last event the others stay out.
const RESTS: Duration = Duration::from_secs(1);

/// When the person last did something, by the computer's clock; 0 while nothing was seen.
static LAST: AtomicU64 = AtomicU64::new(0);

/// Whether something comes now, without a pause; and whether it is the person's.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static THEIRS: AtomicBool = AtomicBool::new(false);

/// Whether their input is noticed.
static NOTICED: AtomicBool = AtomicBool::new(false);

/// When this driver began and ended to send something last; the end is 0 while it sends.
static SENDS: Mutex<(u64, u64)> = Mutex::new((0, 0));

/// When a viewer last did something.
static SENT: AtomicU64 = AtomicU64::new(0);

/// The layout of the keyboard used last, as Hyprland writes it out.
static KEYMAP: Mutex<Option<Arc<String>>> = Mutex::new(None);
static KEYMAP_CHANGED: Condvar = Condvar::new();

/// Notices the person's input from now on, on a thread of its own, unless one does; answers whether it is noticed.
pub fn watch() -> bool {
	static STARTING: Mutex<()> = Mutex::new(());
	let _one = STARTING.lock().unwrap();
	if is_noticed() {
		return true;
	}
	let (ready, started) = std::sync::mpsc::channel();
	std::thread::spawn(move || {
		listen(&ready);
		NOTICED.store(false, Ordering::Relaxed);
	});
	let _ = started.recv_timeout(Duration::from_secs(4));
	is_noticed()
}

/// Whether the person's input is noticed: without that nobody controls this computer from afar.
pub fn is_noticed() -> bool {
	NOTICED.load(Ordering::Relaxed)
}

/// Whether the person uses the computer now, until a second after their last event.
pub fn uses() -> bool {
	idle() < RESTS
}

/// How long ago the person last used the computer; very long where nothing was seen since this program started.
pub fn idle() -> Duration {
	let (began, ended) = *SENDS.lock().unwrap();
	let goes_on = began == 0 || ended != 0 && micros() > ended + PAUSE_COMES;
	if ACTIVE.load(Ordering::Relaxed) && (goes_on || THEIRS.load(Ordering::Relaxed)) {
		// It goes on longer than what this driver sent.
		notice();
	}
	since(&LAST)
}

/// Notes that the person does something now.
pub fn notice() {
	THEIRS.store(true, Ordering::Relaxed);
	LAST.store(micros(), Ordering::Relaxed);
}

/// How long ago a viewer last did something: whoever controls the computer from afar is a person at it too.
pub fn since_sent() -> Duration {
	since(&SENT)
}

fn since(when: &AtomicU64) -> Duration {
	match when.load(Ordering::Relaxed) {
		0 => Duration::MAX,
		when => Duration::from_micros(micros().saturating_sub(when)),
	}
}

/// Does `send`, which gives Hyprland input and waits until it has it, and remembers when that was.
pub fn sending<T>(send: impl FnOnce() -> T) -> T {
	*SENDS.lock().unwrap() = (micros(), 0);
	let done = send();
	SENDS.lock().unwrap().1 = micros();
	done
}

/// Notes that a viewer did something with this driver's mouse or keyboard.
pub fn viewer_did() {
	SENT.store(micros(), Ordering::Relaxed);
}

/// Whether what came at `at` can be what this driver sent.
fn is_own(at: u64) -> bool {
	let (began, ended) = *SENDS.lock().unwrap();
	is_within(at, began, ended)
}

fn is_within(at: u64, began: u64, ended: u64) -> bool {
	began != 0 && at + 1000 >= began && (ended == 0 || at <= ended + LATE)
}

/// The keyboard's layout now, written out; none where there is no keyboard.
pub fn keymap() -> Option<Arc<String>> {
	watch();
	KEYMAP.lock().unwrap().clone()
}

/// Waits a moment until the keyboard's layout is `wanted`; answers whether it is.
pub fn wait_keymap(wanted: impl Fn(&str) -> bool) -> bool {
	let known = KEYMAP.lock().unwrap();
	let other = |known: &mut Option<Arc<String>>| !known.as_ref().is_some_and(|text| wanted(text));
	let (known, _) = KEYMAP_CHANGED
		.wait_timeout_while(known, Duration::from_millis(300), other)
		.unwrap();
	known.as_ref().is_some_and(|text| wanted(text))
}

struct Heard;

/// Hears of the seat until the desktop is gone.
fn listen(ready: &std::sync::mpsc::Sender<()>) {
	let Ok((_, globals, mut queue)) = connect::<Heard>() else {
		return;
	};
	let handle = queue.handle();
	let mut heard = Heard;
	let Ok(seat) = globals.bind::<wl_seat::WlSeat, _, _>(&handle, 5..=7, ()) else {
		return;
	};
	// From version 2 on also while something keeps the computer awake, such as a film.
	let Ok(notifier) = globals.bind::<ExtIdleNotifierV1, _, _>(&handle, 2..=2, ()) else {
		return;
	};
	let _notification = notifier.get_input_idle_notification(PAUSE, &seat, &handle, ());
	if queue.roundtrip(&mut heard).is_err() || queue.roundtrip(&mut heard).is_err() {
		return;
	}
	NOTICED.store(true, Ordering::Relaxed);
	let _ = ready.send(());
	while attend(&mut queue, &mut heard, Duration::from_secs(60)) {}
}

impl Dispatch<ExtIdleNotificationV1, ()> for Heard {
	fn event(
		_: &mut Self,
		_: &ExtIdleNotificationV1,
		event: ext_idle_notification_v1::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		let now = micros();
		match event {
			ext_idle_notification_v1::Event::Resumed => {
				ACTIVE.store(true, Ordering::Relaxed);
				THEIRS.store(false, Ordering::Relaxed);
				if !is_own(now) {
					notice();
				}
			}
			ext_idle_notification_v1::Event::Idled => {
				ACTIVE.store(false, Ordering::Relaxed);
				// Their last event came a pause ago.
				if THEIRS.swap(false, Ordering::Relaxed) {
					LAST.fetch_max(now.saturating_sub(u64::from(PAUSE) * 1000), Ordering::Relaxed);
				}
			}
			_ => {}
		}
	}
}

impl Dispatch<wl_seat::WlSeat, ()> for Heard {
	fn event(
		_: &mut Self,
		seat: &wl_seat::WlSeat,
		event: wl_seat::Event,
		_: &(),
		_: &Connection,
		handle: &QueueHandle<Self>,
	) {
		if let wl_seat::Event::Capabilities {
			capabilities: WEnum::Value(has),
		} = event
		{
			if has.contains(wl_seat::Capability::Keyboard) {
				seat.get_keyboard(handle, ());
			} else {
				*KEYMAP.lock().unwrap() = None;
			}
		}
	}
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Heard {
	fn event(
		_: &mut Self,
		_: &wl_keyboard::WlKeyboard,
		event: wl_keyboard::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		// Its keys never come here: no window of this driver has the focus.
		if let wl_keyboard::Event::Keymap { fd, size, .. } = event {
			let mut bytes = vec![0; size as usize];
			let read = unsafe { libc::pread(fd.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len(), 0) };
			bytes.truncate(read.max(0) as usize);
			let text = String::from_utf8_lossy(&bytes).trim_end_matches('\0').to_owned();
			*KEYMAP.lock().unwrap() = (!text.is_empty()).then(|| Arc::new(text));
			KEYMAP_CHANGED.notify_all();
		}
	}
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

delegate_noop!(Heard: ignore ExtIdleNotifierV1);

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn what_comes_while_nothing_is_sent_is_the_persons() {
		let own = |at| is_within(at, 100_000, 101_000);
		assert!(!is_within(5, 0, 0), "nothing was sent yet");
		assert!(!own(90_000));
		assert!(own(100_200) && own(101_000 + LATE));
		assert!(!own(101_001 + LATE));
		assert!(is_within(900_000, 100_000, 0), "still sending");
	}
}
