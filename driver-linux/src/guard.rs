//! The promise of the background: an action leaves the window in front, the keyboard, the order of the windows and the
//! pointer as they were. All are read before and after; a change nobody at the computer can have made fails the action,
//! loudly. An app in front is refused: someone is using it.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::apps::{Target, Window, app, front, windows};
use crate::elements::{Element, Reader};
use crate::wire::{Answer, Failure, Fields, Request, failure, fields};
use crate::{hypr, menus, person, pointer, screenshot, system, turn};

/// What must not change.
struct Surroundings {
	/// The window in front: it gets what is typed, too.
	front: Option<Window>,
	pointer: (f64, f64),
	/// The windows that show, front to back.
	order: Vec<Window>,
}

impl Surroundings {
	fn now() -> Self {
		Surroundings {
			front: front(),
			pointer: pointer::place().unwrap_or_default(),
			order: windows().into_iter().filter(|window| window.on_screen).collect(),
		}
	}

	fn fields(&self) -> Value {
		let name = self.front.as_ref().map(|window| app(window).name).unwrap_or_default();
		json!({
			"front": name, "keyboard": name, "pointer": [self.pointer.0, self.pointer.1],
			"windowOrder": self.order.iter().take(6).map(Window::number).collect::<Vec<_>>(),
		})
	}

	/// The windows of other apps that cover the first window of `target`'s app somewhere: side by side none is above.
	fn above(&self, target: &Target) -> HashSet<u64> {
		let Some(first) = self.order.iter().find(|window| target.is_app_of(window)) else {
			return HashSet::new();
		};
		let others = self.order.iter().take_while(|window| !target.is_app_of(window));
		let covers = |window: &&Window| !window.at.inside(&first.at).is_empty();
		others.filter(covers).map(|window| window.address).collect()
	}

	/// Whether `target`'s app has a window above one in `later` that was above all of its windows here.
	fn raised(&self, target: &Target, later: &Surroundings) -> bool {
		let first = |all: &Surroundings| {
			let own = all.order.iter().find(|window| target.is_app_of(window));
			own.map(|window| window.address)
		};
		if first(self).is_none() || first(self) != first(later) {
			// It opened or closed one.
			return false;
		}
		let there: HashSet<u64> = later.order.iter().map(|window| window.address).collect();
		let above = later.above(target);
		self.above(target)
			.intersection(&there)
			.any(|window| !above.contains(window))
	}
}

/// Whether the app `target` names is in front now.
fn is_in_front(target: &Target) -> bool {
	front().is_some_and(|front| target.is_app_of(&front))
}

/// Whether an action on `target` may take its next step: it is still wanted, the screen is not locked, and no person has
/// brought the app to the front since. Asked right before every single step, by whichever thread takes it.
pub fn go_on(target: &Target) -> Result<(), Failure> {
	turn::go_on()?;
	system::need_desktop()?;
	if is_in_front(target) {
		return Err(in_use(target, "It was stopped there."));
	}
	Ok(())
}

fn in_use(target: &Target, what: &str) -> Failure {
	let message = format!(
		"{} is in front: someone is using it. {what} Act once another app is in front.",
		target.app.name
	);
	failure("in_use", message)
}

/// How long the effects of an action get before the surroundings are read again; longer for what is known to open.
const SETTLE: Duration = Duration::from_millis(150);
const OPENS: Duration = Duration::from_millis(1500);

/// What an action did, and what it acted on where a menu may follow from it.
pub struct Done {
	pub fields: Fields,
	pub opener: Option<Element>,
	/// Whether it is known to open a menu.
	pub opens: bool,
}

impl From<Fields> for Done {
	fn from(fields: Fields) -> Self {
		Done {
			fields,
			opener: None,
			opens: false,
		}
	}
}

/// Does `act` on `target`, takes what it wants of a menu that opens, and answers what it says with the surroundings
/// before and after.
pub fn guarded(
	reader: &mut Reader,
	target: &Target,
	request: &Request,
	act: impl FnOnce(&mut Reader) -> Result<Done, Failure>,
) -> Result<Answer, Failure> {
	person::watch();
	let before = Surroundings::now();
	if is_in_front(target) {
		return Err(in_use(target, "Nothing was done."));
	}
	let started = Instant::now();
	let shown = (request.see.as_deref() == Some("changes")).then(|| reader.snapshot(target));
	let Done {
		mut fields,
		opener,
		opens,
	} = act(reader)?;
	let may_open = opener.is_some();
	if may_open && menus::wait_open(reader, target, if opens { OPENS } else { SETTLE }) {
		let mut taken = menus::popup(reader, target, request, opener.as_ref(), &fields)?;
		fields.append(&mut taken);
	} else if request.context_menu {
		let message = "no context menu opened: the app shows none in the background";
		return Err(failure("no_action", message).with(fields));
	} else if let Some(choice) = request.choose.as_ref().filter(|_| !fields.contains_key("chose")) {
		return Err(failure("no_match", format!("nothing opened that has an item {choice}")).with(fields));
	}
	std::thread::sleep(SETTLE);
	let after = Surroundings::now();
	fields.insert(
		"surroundings".into(),
		json!({ "before": before.fields(), "after": after.fields() }),
	);
	let touched = person::idle().min(person::since_sent()) < started.elapsed();
	if touched {
		let note = "A person used this computer meanwhile: what changed around may be theirs.";
		fields.insert("note".into(), json!(note));
	}
	if before.raised(target, &after) {
		fields.insert("raised".into(), json!(true));
	}
	check(&before, &after, target, request, touched, &fields)?;
	seen(reader, target, request, shown, fields)
}

/// Fails an action that changed what it must leave alone.
fn check(
	before: &Surroundings,
	after: &Surroundings,
	target: &Target,
	request: &Request,
	touched: bool,
	fields: &Fields,
) -> Result<(), Failure> {
	let name = &target.app.name;
	let broke =
		|code, what: String| Err(failure(code, format!("The action was done, but {what}")).with(fields.clone()));
	if touched {
		return Ok(());
	}
	let came = after.front.as_ref().is_some_and(|front| target.is_app_of(front));
	if came {
		let Some(was) = &before.front else { return Ok(()) };
		let front = app(was).name;
		// Some apps come to the front for some of what they do, whoever asks: seen for a moment, where the caller accepts that.
		return match give_back(was, before.pointer) {
			true if request.may_disturb => Ok(()),
			true => broke(
				"took_focus",
				format!(
					"{name} came to the front with it for a moment: {front} is in front again. Say mayDisturb: true if that \
					 is all right."
				),
			),
			false => broke("took_focus", format!("{name} came to the front with it.")),
		};
	}
	if fields.contains_key("raised") && !request.may_disturb {
		return broke("raised_window", "it brought the window above others.".to_owned());
	}
	let moved = (before.pointer.0 - after.pointer.0).abs() + (before.pointer.1 - after.pointer.1).abs();
	if moved > 1.0 {
		return broke("moved_pointer", "the pointer moved with it.".to_owned());
	}
	Ok(())
}

/// Gives the window that was in front the keyboard again, which another took, and leaves the pointer where it was; answers
/// whether it has it.
pub fn give_back(was: &Window, pointer: (f64, f64)) -> bool {
	if !windows().iter().any(|window| window.address == was.address) {
		return false;
	}
	let focus = format!(
		"hl.dispatch(hl.dsp.focus({{ window = \"{}\" }})) hl.dispatch(hl.dsp.cursor.move({{ x = {}, y = {} }}))",
		hypr::selector(was.address),
		pointer.0,
		pointer.1
	);
	if hypr::run(&focus).is_err() {
		return false;
	}
	let deadline = Instant::now() + Duration::from_millis(600);
	while front().is_none_or(|front| front.address != was.address) {
		if Instant::now() > deadline {
			return false;
		}
		std::thread::sleep(Duration::from_millis(20));
	}
	true
}

/// Adds what the caller asked to see of the window after an action.
fn seen(
	reader: &mut Reader,
	target: &Target,
	request: &Request,
	shown: Option<Vec<(String, Element)>>,
	mut fields: Fields,
) -> Result<Answer, Failure> {
	if request.see.is_none() {
		return Ok(fields.into());
	}
	std::thread::sleep(SETTLE);
	if let Some(shown) = shown {
		let later = reader.snapshot(target);
		fields.insert("changes".into(), Value::Object(changes(reader, target, &shown, &later)));
	}
	if request.see.as_deref() != Some("screenshot") {
		return Ok(fields.into());
	}
	// The action may have closed its window; what it did still counts.
	match screenshot::picture(target, &Request::default()) {
		Ok(picture) => {
			fields.insert("screenshot".into(), Value::Object(picture.fields));
			Ok(Answer {
				fields,
				bytes: picture.bytes,
			})
		}
		Err(failure) => {
			fields.insert("screenshotFailed".into(), json!(failure.message));
			Ok(fields.into())
		}
	}
}

/// The most rows a list of changes has.
const MOST_ROWS: usize = 25;

/// What differs in `later`: elements that came, went, or say something else; the first of each.
fn changes(reader: &mut Reader, target: &Target, before: &[(String, Element)], later: &[(String, Element)]) -> Fields {
	let find = |rows: &[(String, Element)], name: &str| rows.iter().position(|(own, _)| own == name);
	let same = |a: &Element, b: &Element| a.label == b.label && a.value == b.value && a.states == b.states;
	let came = later.iter().filter(|(name, _)| find(before, name).is_none());
	let went = before.iter().filter(|(name, _)| find(later, name).is_none());
	let changed = later
		.iter()
		.filter(|(name, item)| find(before, name).is_some_and(|at| !same(&before[at].1, item)));
	let lists: [(&str, Vec<&Element>); 3] = [
		("came", came.map(|(_, item)| item).collect()),
		("went", went.map(|(_, item)| item).collect()),
		("changed", changed.map(|(_, item)| item).collect()),
	];
	let mut fields = fields(json!({}));
	for (name, rows) in lists {
		let first: Vec<_> = rows
			.iter()
			.take(MOST_ROWS)
			.map(|item| reader.fields(item, target.app.pid))
			.collect();
		fields.insert(name.into(), json!(first));
		if rows.len() > MOST_ROWS {
			fields.insert(format!("{name}More"), json!(rows.len() - MOST_ROWS));
		}
	}
	fields
}
