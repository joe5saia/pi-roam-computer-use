//! One capture per display, shared by everyone who watches it: Hyprland copies each picture once for all of them. The
//! capture has a thread of its own, runs while someone watches, and has ended before the last one's end returns.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::changes::{Rect, differing, joined};
use crate::displays::displays;
use crate::grab::{Grab, Missing, What};
use crate::pixels::Pixels;
use crate::system::{desktop_shown, is_locked};
use crate::wire::{Failure, failure};

/// The captures running, by display.
static RUNNING: Mutex<BTreeMap<u32, Running>> = Mutex::new(BTreeMap::new());

/// A capture and how many watch it.
struct Running {
	shared: Arc<Shared>,
	watchers: usize,
	thread: JoinHandle<()>,
}

/// What the capture's thread and the watchers share.
#[derive(Default)]
struct Shared {
	state: Mutex<State>,
	changed: Condvar,
}

#[derive(Default)]
struct State {
	picture: Pixels,
	/// The newest pictures' numbers and where each was new.
	news: VecDeque<(u64, Vec<Rect>)>,
	number: u64,
	/// When it came, by the computer's clock in microseconds.
	at: u64,
	/// Rises when the picture starts over: another size, or the screen back from its lock.
	round: u64,
	/// The screen is locked.
	locked: bool,
	/// Why the capture ended, once it did.
	over: Option<String>,
	stop: bool,
}

/// The most pictures remembered: a watcher further behind looks at the whole picture.
const REMEMBERED: usize = 32;

/// How long the capture waits for a picture before it looks whether it is still wanted.
const PATIENCE: Duration = Duration::from_millis(50);

/// How often it looks whether the screen was locked while nothing on it changes.
const LOOK: Duration = Duration::from_millis(100);

/// The shortest time between two pictures: each costs Hyprland a copy from the graphics card.
const BEAT: Duration = Duration::from_millis(15);

/// What a watcher finds.
pub enum News {
	Nothing,
	/// The picture is new in these places; its own copy has them already.
	New(Vec<Rect>),
	/// The picture starts over, whole, in its own copy: at another size, or after a lock.
	Anew,
	Locked,
	/// The display is gone, or Hyprland gives no more pictures of it.
	Over(String),
}

/// A watcher's share in a display's capture, and its own copy of the picture.
pub struct Screen {
	pub display: u32,
	shared: Arc<Shared>,
	pub picture: Pixels,
	/// When it came, by the computer's clock in microseconds; 0 before the first.
	pub at: u64,
	number: u64,
	round: u64,
	/// Set by a `Waker`: a look ends then.
	woken: Arc<AtomicBool>,
}

/// Ends a watcher's look before its time: its viewer has said something. It waits for nobody.
#[derive(Clone)]
pub struct Waker {
	shared: Arc<Shared>,
	woken: Arc<AtomicBool>,
}

impl Waker {
	pub fn wake(&self) {
		self.woken.store(true, Ordering::Relaxed);
		self.shared.changed.notify_all();
	}
}

impl Screen {
	/// Watches display `id`; starts its capture where none runs.
	pub fn watch(id: u32) -> Result<Self, Failure> {
		let mut running = RUNNING.lock().unwrap();
		// One that ended by itself is started again.
		if running.get(&id).is_some_and(|one| one.thread.is_finished())
			&& let Some(ended) = running.remove(&id)
		{
			let _ = ended.thread.join();
		}
		if let Some(one) = running.get_mut(&id) {
			one.watchers += 1;
			return Ok(Screen::of(id, one.shared.clone()));
		}
		let shared = Arc::new(Shared::default());
		let (started, start) = mpsc::channel();
		let own = shared.clone();
		let thread = std::thread::spawn(move || run(id, &own, &started));
		start
			.recv()
			.unwrap_or_else(|_| Err(failure("failed", "the capture ended as it started")))?;
		let screen = Screen::of(id, shared.clone());
		let watchers = 1;
		running.insert(
			id,
			Running {
				shared,
				watchers,
				thread,
			},
		);
		Ok(screen)
	}

	fn of(display: u32, shared: Arc<Shared>) -> Self {
		let (picture, round) = {
			let state = shared.state.lock().unwrap();
			(Pixels::new(state.picture.width, state.picture.height), state.round)
		};
		Screen {
			display,
			shared,
			picture,
			at: 0,
			number: 0,
			round,
			woken: Arc::default(),
		}
	}

	pub fn waker(&self) -> Waker {
		Waker {
			shared: self.shared.clone(),
			woken: self.woken.clone(),
		}
	}

	/// Whether it was woken since the last time this was asked.
	pub fn was_woken(&self) -> bool {
		self.woken.swap(false, Ordering::Relaxed)
	}

	/// Waits up to `patience` for something new, and takes it over.
	pub fn look(&mut self, patience: Duration) -> News {
		let shared = self.shared.clone();
		let state = shared.state.lock().unwrap();
		// Before its first picture there is nothing to show yet.
		let same = |state: &mut State| {
			let known = state.number == self.number && state.round == self.round;
			(state.number == 0 || known) && !state.locked && state.over.is_none() && !self.woken.load(Ordering::Relaxed)
		};
		let (state, _) = shared.changed.wait_timeout_while(state, patience, same).unwrap();
		if let Some(why) = &state.over {
			return News::Over(why.clone());
		}
		if state.locked {
			return News::Locked;
		}
		if state.number == 0 || state.number == self.number && state.round == self.round {
			return News::Nothing;
		}
		self.at = state.at;
		if state.round != self.round {
			self.picture = state.picture.clone();
			(self.round, self.number) = (state.round, state.number);
			return News::Anew;
		}
		let known = self.number > 0 && state.news.front().is_some_and(|(first, _)| *first <= self.number + 1);
		let named = if known {
			let missed = state.news.iter().filter(|(number, _)| *number > self.number);
			joined(missed.flat_map(|(_, places)| places).copied().collect())
		} else {
			vec![state.picture.whole()]
		};
		self.number = state.number;
		let stride = self.picture.width * 4;
		let new = differing(&state.picture.bytes, &self.picture.bytes, stride, &named);
		for place in &new {
			self.picture.take(&state.picture, place);
		}
		News::New(new)
	}
}

impl Drop for Screen {
	/// Ends the capture with its last watcher, and returns once it has.
	fn drop(&mut self) {
		let mut running = RUNNING.lock().unwrap();
		let Some(one) = running.get_mut(&self.display) else {
			return;
		};
		// It may be another's by now, where this one's had ended by itself.
		if !Arc::ptr_eq(&one.shared, &self.shared) {
			return;
		}
		one.watchers -= 1;
		if one.watchers == 0
			&& let Some(last) = running.remove(&self.display)
		{
			last.shared.state.lock().unwrap().stop = true;
			let _ = last.thread.join();
		}
	}
}

/// Captures display `id` until nobody watches; says on `started` how its start went.
fn run(id: u32, shared: &Shared, started: &mpsc::Sender<Result<(), Failure>>) {
	let mut capture = match begin(id) {
		Ok(capture) => {
			shared.state.lock().unwrap().picture = Pixels::new(capture.shown.width, capture.shown.height);
			let _ = started.send(Ok(()));
			Some(capture)
		}
		Err(failure) => {
			let _ = started.send(Err(failure));
			return;
		}
	};
	let (mut looked, mut came) = (Instant::now(), Instant::now());
	let mut patience = Patience::default();
	let mut first = First::new(Instant::now());
	while !shared.state.lock().unwrap().stop {
		if looked.elapsed() > LOOK || capture.is_none() {
			looked = Instant::now();
			let shown = desktop_shown();
			if !shown {
				capture = None;
			}
			shared.state.lock().unwrap().locked = !shown;
			shared.changed.notify_all();
		}
		match &mut capture {
			Some(running) => match running.next(PATIENCE) {
				// Locked since: this is a picture of the lock screen.
				Ok(_) if is_locked() => capture = None,
				Ok(places) => {
					first.came();
					shared.take(running, places);
					std::thread::sleep(BEAT.saturating_sub(came.elapsed()));
					came = Instant::now();
				}
				Err(Missing::Quiet) if first.is_late(Instant::now()) => capture = None,
				Err(Missing::Quiet) => {}
				Err(Missing::Lost) => capture = None,
			},
			// The lock screen is there.
			None if !desktop_shown() => {
				patience = Patience::default();
				std::thread::sleep(AGAIN);
			}
			None if first.is_over() => {
				shared.state.lock().unwrap().over = Some("Hyprland gives no picture of this screen.".to_owned());
				shared.changed.notify_all();
				return;
			}
			None => match begin(id) {
				Ok(begun) => {
					first.begins(Instant::now());
					patience = Patience::default();
					shared.renew(&begun);
					capture = Some(begun);
				}
				Err(why) if why.code == "no_display" || patience.is_over(Instant::now()) => {
					shared.state.lock().unwrap().over = Some(why.message);
					shared.changed.notify_all();
					return;
				}
				Err(_) => std::thread::sleep(AGAIN),
			},
		}
	}
}

/// How often a capture that was lost is tried again, and for how long: a picture that stands still without a word is worse
/// than none.
const AGAIN: Duration = Duration::from_millis(250);
const TRIES: Duration = Duration::from_secs(5);

/// How long it goes on without a capture while the desktop is shown.
#[derive(Default)]
struct Patience(Option<Instant>);

impl Patience {
	fn is_over(&mut self, now: Instant) -> bool {
		now - *self.0.get_or_insert(now) >= TRIES
	}
}

/// How long the first picture of a capture may take, and how many captures are tried without one.
const FIRST: Duration = Duration::from_millis(1500);
const CAPTURES: usize = 4;

/// Waits for the first picture of a capture: one that begins but gives none is begun anew.
struct First {
	since: Option<Instant>,
	tries: usize,
}

impl First {
	fn new(now: Instant) -> Self {
		First {
			since: Some(now),
			tries: 1,
		}
	}

	fn came(&mut self) {
		(self.since, self.tries) = (None, 0);
	}

	fn begins(&mut self, now: Instant) {
		self.since = Some(now);
		self.tries += 1;
	}

	fn is_late(&self, now: Instant) -> bool {
		self.since
			.is_some_and(|since| now.saturating_duration_since(since) >= FIRST)
	}

	/// Whether enough captures were tried.
	fn is_over(&self) -> bool {
		self.tries >= CAPTURES
	}
}

impl Shared {
	/// The picture starts over with a new capture.
	fn renew(&self, capture: &Grab) {
		let mut state = self.state.lock().unwrap();
		state.picture = Pixels::new(capture.shown.width, capture.shown.height);
		state.news.clear();
		state.number = 0;
		state.round += 1;
	}

	/// Takes over what is new in a picture.
	fn take(&self, capture: &Grab, places: Vec<Rect>) {
		if places.is_empty() {
			return;
		}
		let mut state = self.state.lock().unwrap();
		for place in &places {
			state.picture.take(&capture.shown, place);
		}
		state.number += 1;
		state.at = capture.at;
		let number = state.number;
		state.news.push_back((number, places));
		if state.news.len() > REMEMBERED {
			state.news.pop_front();
		}
		drop(state);
		self.changed.notify_all();
	}
}

/// Starts capturing display `id`.
fn begin(id: u32) -> Result<Grab, Failure> {
	let all = displays();
	let display = all.iter().find(|display| display.id == id);
	let display = display.ok_or_else(|| failure("no_display", "the display is gone"))?;
	Grab::start(&What::Display(&display.output), true)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_capture_without_a_picture_is_tried_again_a_few_times() {
		let now = Instant::now();
		let mut first = First::new(now);
		assert!(!first.is_late(now) && first.is_late(now + FIRST));
		for _ in 1..CAPTURES {
			assert!(!first.is_over());
			first.begins(now);
		}
		assert!(first.is_over());
		first.came();
		assert!(!first.is_over() && !first.is_late(now + FIRST));
	}

	#[test]
	fn a_lost_capture_is_given_up_after_a_while() {
		let (now, mut patience) = (Instant::now(), Patience::default());
		assert!(!patience.is_over(now));
		assert!(!patience.is_over(now + TRIES / 2));
		assert!(patience.is_over(now + TRIES));
	}
}
