//! The actions: each on one app and window, by element where it names one, and guarded (`guard.rs`). An element's own
//! actions come first: they need neither the keyboard nor the pointer. Keys go to the one window; the pointer is taken along
//! for a moment only where nothing else is left, and where the caller accepts that.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::apps::{Frame, Target, again, front, target, windows};
use crate::bus::Node;
use crate::elements::{Element, Reader, TEXT_ROLES, USABLE_ROLES, silent};
use crate::guard::{Done, give_back, go_on, guarded};
use crate::menus::{self, need_may_disturb, need_none, path, plain};
use crate::wire::{Answer, Failure, Request, failure, fields};
use crate::{hypr, input, keys, screenshot, turn};

/// The `press` request: an element's own press, or its context menu; with `menu`, an item of the menu bar.
pub fn press(reader: &mut Reader, request: &Request) -> Result<Answer, Failure> {
	let target = target(request)?;
	if let Some(menu) = &request.menu {
		return press_menu(reader, request, &target, menu);
	}
	if !request.names_element() {
		return Err(failure("bad_request", "name what to press: a label, a role or a ref"));
	}
	let item = reader.find(request, &target, &USABLE_ROLES)?;
	if !item.in_popup && !item.opens {
		need_none(reader, &target)?;
	}
	if item.is("disabled") {
		let element = json!({ "element": reader.fields(&item, target.app.pid) });
		return Err(failure("disabled", format!("{} is disabled", item.words())).with(fields(element)));
	}
	press_item(reader, request, &target, item)
}

fn press_item(reader: &mut Reader, request: &Request, target: &Target, item: Element) -> Result<Answer, Failure> {
	if request.context_menu {
		need_may_disturb(request, &item.words())?;
		return guarded(reader, target, request, |reader| {
			open_context_menu(reader, target, item)
		});
	}
	// Many a box takes a choice without opening, and says what there is.
	let choices = if matches!(item.role, "PopUpButton" | "ComboBox") {
		choices(reader, target, &item)?
	} else {
		Vec::new()
	};
	let opens = item.opens && !item.on_page && choices.is_empty();
	if opens {
		need_may_disturb(request, &item.words())?;
	}
	guarded(reader, target, request, |reader| {
		let described = json!(reader.fields(&item, target.app.pid));
		if !choices.is_empty() {
			let Some(choice) = &request.choose else {
				let menu = menus::listed(&choices);
				return Ok(fields(json!({ "did": "read its items", "element": described, "menu": menu })).into());
			};
			let found = choices.iter().find(|one| plain(&one.label) == plain(choice));
			let found = found.ok_or_else(|| menus::no_item(choice, &choices))?;
			if found.is("disabled") {
				return Err(menus::disabled(&found.label));
			}
			let number = choices.iter().position(|one| one.node == found.node).unwrap_or(0) as i32;
			if !choose_closed(reader, target, &item, found, number)? {
				let message = format!("{} did not take {}", item.words(), found.label);
				return Err(failure("failed", message).with(fields(json!({ "element": described }))));
			}
			return Ok(fields(json!({ "did": "chose", "chose": found.label, "element": described })).into());
		}
		let wanted = if opens { Wanted::Open } else { Wanted::Take };
		let did = match perform(reader, &item, wanted, target)? {
			Pressed::Done(did) => fields(json!({ "did": did, "element": described })),
			// An app that answers late took it: it is showing a menu or a dialog.
			Pressed::Slow => fields(json!({ "did": "pressed", "element": described, "slow": true })),
			Pressed::Refused => {
				let message = format!("{} can't be pressed here: it offers no action", item.words());
				return Err(failure("no_action", message).with(fields(json!({ "element": described }))));
			}
		};
		// A menu that closed a moment ago may not open yet.
		if opens && !menus::wait_open(reader, target, Duration::from_millis(700)) {
			perform(reader, &item, wanted, target)?;
		}
		// A page draws its own menus; every other press may open one, known or not.
		let opener = (!item.on_page && !item.in_popup).then_some(item);
		Ok(Done {
			fields: did,
			opener,
			opens,
		})
	})
}

/// Has a box take one of its items without opening; answers whether it did.
fn choose_closed(
	reader: &mut Reader,
	target: &Target,
	item: &Element,
	choice: &Element,
	number: i32,
) -> Result<bool, Failure> {
	if plain(&item.value) == plain(&choice.label) {
		return Ok(true);
	}
	go_on(target)?;
	// A page's items take a press; GTK's boxes choose by number.
	if !item.on_page && reader.bus()?.select(&item.node, number) && has_chosen(reader, target, item, choice) {
		return Ok(true);
	}
	perform(reader, choice, Wanted::Take, target)?;
	Ok(has_chosen(reader, target, item, choice))
}

/// Whether a box shows what was chosen, within a moment.
fn has_chosen(reader: &mut Reader, target: &Target, item: &Element, choice: &Element) -> bool {
	let deadline = Instant::now() + Duration::from_millis(800);
	loop {
		std::thread::sleep(Duration::from_millis(50));
		let shows = |text: &str| plain(text) == plain(&choice.label);
		if reader
			.again(item, target)
			.is_none_or(|now| shows(&now.value) || shows(&now.label))
		{
			return true;
		}
		if Instant::now() > deadline {
			return false;
		}
	}
}

/// What a box offers, open or not, where its app says so while it is closed.
fn choices(reader: &mut Reader, target: &Target, item: &Element) -> Result<Vec<Element>, Failure> {
	let found = reader.read(target, true)?.found;
	let inside = found.iter().skip_while(|one| one.node != item.node).skip(1);
	let inside = inside.take_while(|one| one.is_below(item));
	Ok(inside
		.filter(|one| matches!(one.role, "MenuItem" | "Row"))
		.cloned()
		.collect())
}

/// An item of the menu bar, by opening its menus.
fn press_menu(reader: &mut Reader, request: &Request, target: &Target, menu: &str) -> Result<Answer, Failure> {
	let mut names = path(menu);
	let first = names.next().unwrap_or_default().to_owned();
	let rest: Vec<&str> = names.collect();
	let walk = reader.read(target, true)?;
	if walk.is_silent {
		return Err(failure("unsupported", silent(target)));
	}
	let is_first = |item: &&Element| item.role == "MenuBarItem" && plain(&item.label) == plain(&first);
	let item = walk.found.iter().find(is_first).cloned().ok_or_else(|| {
		let bar: Vec<&str> = walk
			.found
			.iter()
			.filter(|item| item.role == "MenuBarItem")
			.map(|item| item.label.as_str())
			.collect();
		let there = if bar.is_empty() {
			"It has no menu bar: press what opens its menu.".to_owned()
		} else {
			format!("There are: {}.", bar.join(", "))
		};
		failure(
			"no_match",
			format!("{} has no menu {first} in a menu bar. {there}", target.app.name),
		)
	})?;
	if rest.is_empty() && request.choose.is_none() {
		let below = walk.found.iter().skip_while(|one| one.node != item.node).skip(1);
		let below = below
			.take_while(|one| one.is_below(&item))
			.filter(|one| one.role == "MenuItem");
		let below: Vec<&Element> = below.collect();
		let nearest = below.iter().map(|one| one.depth).min().unwrap_or(0);
		let items: Vec<Element> = below.into_iter().filter(|one| one.depth == nearest).cloned().collect();
		if !items.is_empty() {
			let described = json!(reader.fields(&item, target.app.pid));
			let listed = json!({ "did": "read its items", "element": described, "menu": menus::listed(&items) });
			return Ok(fields(listed).into());
		}
	}
	if let Some(closed) = closed_item(&walk.found, &item, &rest).cloned() {
		if closed.is("disabled") {
			return Err(menus::disabled(&closed.label));
		}
		return guarded(reader, target, request, |reader| {
			match perform(reader, &closed, Wanted::Take, target)? {
				Pressed::Refused => Err(failure(
					"no_action",
					format!("{} can't be pressed: it offers no action", closed.words()),
				)),
				_ => Ok(fields(json!({ "did": "pressed", "chose": closed.label })).into()),
			}
		});
	}
	let chosen = Request {
		choose: (!rest.is_empty()).then(|| rest.join(" > ")).or(request.choose.clone()),
		..request.clone()
	};
	press_item(reader, &chosen, target, item)
}

/// The item `names` lead to below menu `first` of the menu bar, where the app tells what is in it while it is closed: GTK's do.
fn closed_item<'a>(found: &'a [Element], first: &Element, names: &[&str]) -> Option<&'a Element> {
	let mut at = found.iter().position(|item| item.node == first.node)?;
	for (step, name) in names.iter().enumerate() {
		let holder = &found[at];
		let below = found[at + 1..].iter().take_while(|item| item.is_below(holder));
		let named =
			|item: &&Element| matches!(item.role, "MenuItem" | "MenuBarItem") && plain(&item.label) == plain(name);
		// The nearest below: the same name may come again farther down.
		let next = below.filter(named).min_by_key(|item| item.depth)?;
		at = found.iter().position(|item| item.node == next.node)?;
		if step == names.len() - 1 {
			return Some(next).filter(|item| !item.opens);
		}
	}
	None
}

/// What is wanted of an item: to take it, or to open what is below it.
#[derive(Clone, Copy, PartialEq)]
pub enum Wanted {
	Take,
	Open,
}

/// How a press went.
pub enum Pressed {
	/// What it did.
	Done(&'static str),
	/// No answer yet: the app is showing something.
	Slow,
	/// The element offers nothing to press.
	Refused,
}

/// How long an action may take before it counts as under way: an app often answers only once its dialog has closed.
const PATIENCE: Duration = Duration::from_secs(3);

/// The names toolkits give to what a press is, the plainest first. Chromium's have none.
const PRESSES: [&str; 13] = [
	"click",
	"press",
	"activate",
	"dodefault",
	"toggle",
	"check",
	"uncheck",
	"open",
	"jump",
	"select",
	"listitem.select",
	"list.activate-item",
	"expand or contract",
];

/// The names for opening what is below.
const OPENS: [&str; 4] = ["showmenu", "open", "expand", "expand or contract"];

/// The names for a context menu.
const CONTEXT_MENUS: [&str; 3] = ["showcontextmenu", "showmenu", "menu.popup"];

/// The number of the first of `wanted` among the `actions` an element offers.
fn number_of(actions: &[String], wanted: &[&str]) -> Option<i32> {
	let plain = |name: &String| name.to_lowercase().replace(' ', "");
	let wanted = wanted.iter().map(|name| name.replace(' ', ""));
	let at = wanted
		.filter_map(|name| actions.iter().position(|action| plain(action) == name))
		.next();
	at.map(|at| at as i32)
}

/// Presses `item` through its own actions, and waits for the end of it, but no longer than an app takes to show a dialog.
pub fn perform(reader: &mut Reader, item: &Element, wanted: Wanted, target: &Target) -> Result<Pressed, Failure> {
	go_on(target)?;
	let bus = reader.bus()?;
	let actions = bus.actions(&item.presses);
	let opens = (wanted == Wanted::Open).then(|| number_of(&actions, &OPENS)).flatten();
	// Without names the first is the plain press.
	let unnamed = actions.first().is_some_and(String::is_empty).then_some(0);
	let press = opens.or_else(|| number_of(&actions, &PRESSES)).or(unnamed);
	let within = item
		.within
		.clone()
		.filter(|_| matches!(item.role, "Row" | "Tab" | "MenuItem" | "Cell"));
	if press.is_none() && item.in_popup {
		return take_chosen(reader, item, target);
	}
	let Some(press) = press else {
		// Its list can choose it.
		let chosen = within.is_some_and(|(list, number)| bus.select(&list, number));
		return Ok(if chosen {
			Pressed::Done("selected")
		} else {
			Pressed::Refused
		});
	};
	go_on(target)?;
	let node = item.presses.clone();
	let went = in_time(move || bus.act(&node, press));
	Ok(match went {
		Some(Some(false)) => Pressed::Refused,
		// Said, or gone with what it closed.
		Some(_) => Pressed::Done("pressed"),
		None => Pressed::Slow,
	})
}

/// Takes an item of a list that opened over the window: GTK's offer no press. It is chosen there first, and looked at: the
/// key then takes what is chosen.
fn take_chosen(reader: &mut Reader, item: &Element, target: &Target) -> Result<Pressed, Failure> {
	let Some((list, number)) = &item.within else {
		return Ok(Pressed::Refused);
	};
	if !reader.bus()?.select(list, *number) {
		return Ok(Pressed::Refused);
	}
	std::thread::sleep(Duration::from_millis(60));
	if !reader
		.again(item, target)
		.is_some_and(|now| now.is("selected") && !now.offscreen)
	{
		return Ok(Pressed::Refused);
	}
	keys::press(target, keys::chord("return", &keys::keyboard()?)?, 1, &|| go_on(target))?;
	Ok(Pressed::Done("selected"))
}

/// Does `act` on a thread of its own and answers what it says; nothing where that takes too long.
fn in_time<T: Send + 'static>(act: impl FnOnce() -> T + Send + 'static) -> Option<T> {
	let (done, wait) = mpsc::channel();
	std::thread::spawn(move || {
		let _ = done.send(act());
	});
	wait.recv_timeout(PATIENCE).ok()
}

/// Opens an element's context menu: as the element offers it, else with the key for it.
fn open_context_menu(reader: &mut Reader, target: &Target, item: Element) -> Result<Done, Failure> {
	let did = fields(json!({ "did": "opened its context menu", "element": reader.fields(&item, target.app.pid) }));
	let bus = reader.bus()?;
	let actions = bus.actions(&item.node);
	// Chromium's second action, all without names.
	let unnamed = (actions.len() > 1 && actions[1].is_empty()).then_some(1);
	go_on(target)?;
	match number_of(&actions, &CONTEXT_MENUS).or(unnamed) {
		Some(action) => {
			let node = item.node.clone();
			in_time(move || bus.act(&node, action));
		}
		None => {
			focus(reader, target, &item)?;
			let keymap = keys::keyboard()?;
			keys::press(target, keys::chord("shift+f10", &keymap)?, 1, &|| go_on(target))?;
		}
	}
	Ok(Done {
		fields: did,
		opener: Some(item),
		opens: true,
	})
}

/// The middle of what shows of `item` in its window.
fn middle(item: &Element, target: &Target) -> (f64, f64) {
	item.frame.inside(&target.window.whole()).middle()
}

/// Where a request points: at its element, or at a point of the window.
fn place(reader: &mut Reader, request: &Request, target: &Target) -> Result<((f64, f64), Option<Element>), Failure> {
	if request.names_element() {
		let item = reader.find(request, target, &USABLE_ROLES)?;
		if item.offscreen || item.frame.inside(&target.window.whole()).is_empty() {
			let message = format!("{} is scrolled out of the window: scroll to it first", item.words());
			return Err(failure("scrolled_out", message));
		}
		return Ok((middle(&item, target), Some(item)));
	}
	let (Some(x), Some(y)) = (request.x, request.y) else {
		let message = "say where: an element (label, role or ref), or x and y in the window";
		return Err(failure("bad_request", message));
	};
	if !target.window.whole().holds((x, y)) {
		return Err(failure("bad_request", format!("{x}, {y} is outside the window"))
			.with(fields(json!({ "window": target.window.fields() }))));
	}
	Ok(((x, y), reader.at(target, (x, y), Element::says)))
}

/// Whether nothing covers `point` of the desktop above `target`'s window: a click there would go to what does.
fn need_uncovered(target: &Target, point: (f64, f64)) -> Result<(), Failure> {
	let window = again(target)?;
	if !window.on_screen {
		let message = "This window is on a workspace that is not shown: a click or the wheel can't reach it. press and type by \
			element still work where the app names them; else someone has to show it.";
		return Err(failure("not_on_screen", message));
	}
	let top = windows()
		.into_iter()
		.find(|window| window.on_screen && window.at.holds(point));
	let covered_by = top.filter(|top| top.address != window.address).map(|top| top.title);
	if let Some(cover) = covered_by.or_else(|| layer_at(point)) {
		let message = format!("{cover} covers this place of the window: a click there would go to that");
		return Err(failure("not_on_screen", message));
	}
	Ok(())
}

/// The bar, a notification or a menu of the desktop at a point: what is drawn above every window.
fn layer_at(point: (f64, f64)) -> Option<String> {
	let layers = hypr::json("layers").ok()?;
	let displays = layers.as_object()?.values();
	let above = displays.flat_map(|display| ["2", "3"].map(|level| display["levels"][level].clone()));
	let all: Vec<Value> = above.filter_map(|level| level.as_array().cloned()).flatten().collect();
	let holds = |layer: &&Value| {
		let number = |name: &str| layer[name].as_f64().unwrap_or(0.0);
		let frame = Frame {
			x: number("x"),
			y: number("y"),
			width: number("w"),
			height: number("h"),
		};
		// One over a whole display lets clicks through where it shows nothing, as Omarchy's do.
		frame.holds(point) && !(frame.width > 600.0 && frame.height > 600.0)
	};
	let found = all.iter().find(holds)?;
	Some(
		found["namespace"]
			.as_str()
			.unwrap_or("something of the desktop")
			.to_owned(),
	)
}

/// What a place is where an app draws what it shows itself: nothing in it has a name.
const BLANK_ROLES: [&str; 5] = ["Window", "Group", "WebArea", "Image", "TextArea"];

/// Takes the pointer to `at` of the window for `act`, and back, with the keyboard where it was.
fn with_pointer(
	target: &Target,
	(x, y): (f64, f64),
	act: impl FnOnce(&mut input::Visit) -> Result<(), Failure>,
) -> Result<(), Failure> {
	let window = again(target)?;
	let point = (window.at.x + x, window.at.y + y);
	need_uncovered(target, point)?;
	keys::wait_for_pause()?;
	go_on(target)?;
	let was = front();
	let pointer = crate::pointer::place();
	let went = input::visit(point, act);
	// The click, or the pointer alone, gave the window the keyboard.
	if let (Some(was), Some(pointer)) = (&was, pointer) {
		give_back(was, pointer);
	}
	went
}

/// How long an app has to see that the pointer is there, and that a button is down.
const NOTICES: Duration = Duration::from_millis(25);

/// The `click` request: left or right, once or more. The pointer goes there for a moment, so the caller has to accept that.
pub fn click(reader: &mut Reader, request: &Request) -> Result<Answer, Failure> {
	if !request.may_disturb {
		let message =
			"A click takes the pointer along for a moment. Use press, or say mayDisturb: true if that is all right.";
		return Err(failure("may_disturb", message));
	}
	let target = target(request)?;
	need_none(reader, &target)?;
	let (at, item) = place(reader, request, &target)?;
	let right = request.button.as_deref() == Some("right");
	// Where the app names nothing at that place only the picture tells whether the click did anything.
	let is_blank = item.as_ref().is_none_or(|item| BLANK_ROLES.contains(&item.role));
	let shown = is_blank.then(|| screenshot::glance(&target)).flatten();
	guarded(reader, &target, request, |reader| {
		let count = request.count.unwrap_or(1).clamp(1, 3);
		with_pointer(&target, at, |pointer| {
			std::thread::sleep(NOTICES);
			for _ in 0..count {
				turn::go_on()?;
				pointer.press(right.into(), true);
				std::thread::sleep(NOTICES);
				pointer.press(right.into(), false);
				std::thread::sleep(NOTICES);
			}
			Ok(())
		})?;
		let mut did = fields(json!({ "did": if right { "right-clicked" } else { "clicked" } }));
		if let Some(item) = &item {
			did.insert("element".into(), json!(reader.fields(item, target.app.pid)));
		}
		if let Some(shown) = &shown {
			did.insert("pictureChanged".into(), json!(screenshot::changes(&target, shown)));
		}
		Ok(Done {
			fields: did,
			opener: item
				.filter(|item| !item.on_page)
				.filter(|_| right || request.choose.is_some()),
			opens: right,
		})
	})
}

/// The `scroll` request: in points, down and right positive; without a place, in the window's middle.
pub fn scroll(reader: &mut Reader, request: &Request) -> Result<Answer, Failure> {
	let target = target(request)?;
	need_none(reader, &target)?;
	let mut request = request.clone();
	if !request.names_element() && request.x.is_none() && request.y.is_none() {
		let (x, y) = target.window.whole().middle();
		(request.x, request.y) = (Some(x), Some(y));
	}
	let (at, item) = place(reader, &request, &target)?;
	let (dx, dy) = (request.dx.unwrap_or(0.0), request.dy.unwrap_or(0.0));
	guarded(reader, &target, &request, |reader| {
		let mut did = fields(json!({ "did": "scrolled" }));
		if let Some(item) = &item {
			did.insert("element".into(), json!(reader.fields(item, target.app.pid)));
		}
		if scroll_page(reader, &target, at, dx, dy)? || scroll_bar(reader, &target, at, dx, dy)? {
			return Ok(did.into());
		}
		if !request.may_disturb {
			let message = format!(
				"{} does not say how to scroll there. Its wheel can be turned with the pointer over it for a moment: say \
				 mayDisturb: true if that is all right, or send a key: pagedown.",
				target.app.name
			);
			return Err(failure("may_disturb", message));
		}
		with_pointer(&target, at, |pointer| {
			std::thread::sleep(NOTICES);
			for (across, points) in [(false, dy), (true, dx)] {
				let mut rest = points;
				while rest.abs() >= 1.0 {
					turn::go_on()?;
					let part = rest.clamp(-120.0, 120.0);
					pointer.wheel(across, part);
					rest -= part;
					std::thread::sleep(Duration::from_millis(8));
				}
			}
			std::thread::sleep(NOTICES);
			Ok(())
		})?;
		Ok(did.into())
	})
}

/// Scrolls a page of the web by having something in it come to where it should be; answers whether that went.
fn scroll_page(reader: &mut Reader, target: &Target, at: (f64, f64), dx: f64, dy: f64) -> Result<bool, Failure> {
	let found = reader.read(target, false)?.found;
	let of_page = |item: &Element| item.on_page && item.role != "WebArea";
	if !found.iter().any(|item| item.on_page) {
		return Ok(false);
	}
	// Where nothing with a name shows, something out of sight does as well.
	let found = if found.iter().any(of_page) {
		found
	} else {
		reader.read(target, true)?.found
	};
	// The smallest there first: what scrolls may be a part of the page.
	let mut there: Vec<&Element> = found.iter().filter(|item| of_page(item)).collect();
	if there.is_empty() {
		return Ok(false);
	}
	let size = |item: &Element| item.frame.width * item.frame.height;
	there.sort_by(|a, b| {
		(!a.frame.holds(at))
			.cmp(&!b.frame.holds(at))
			.then(size(a).total_cmp(&size(b)))
	});
	let item = there[0];
	go_on(target)?;
	// Places in Chromium's pages are pixels.
	let dense = if item.is_chromium { target.window.scale } else { 1.0 };
	let to = [item.frame.x - dx, item.frame.y - dy].map(|at| (at * dense).round() as i32);
	Ok(reader.bus()?.scroll_to(&item.node, (to[0], to[1])))
}

/// How many times what shows a list is taken to be long, where its scroll bar does not say.
const PAGES: f64 = 4.0;

/// Scrolls by the scroll bar beside a place; answers whether there is one that took it.
fn scroll_bar(reader: &mut Reader, target: &Target, at: (f64, f64), dx: f64, dy: f64) -> Result<bool, Failure> {
	let found = reader.read(target, false)?.found;
	let bus = reader.bus()?;
	let mut went = false;
	for (by, is_down) in [(dy, true), (dx, false)] {
		if by == 0.0 {
			continue;
		}
		// The nearest that runs along the place.
		let beside = |bar: &&Element| {
			let frame = bar.frame;
			let is_tall = frame.height > frame.width;
			let along = if is_tall {
				at.1 >= frame.y && at.1 < frame.y + frame.height
			} else {
				at.0 >= frame.x && at.0 < frame.x + frame.width
			};
			bar.role == "ScrollBar" && is_tall == is_down && along
		};
		let away = |bar: &Element| {
			if is_down {
				(bar.frame.x - at.0).abs()
			} else {
				(bar.frame.y - at.1).abs()
			}
		};
		let bar = found.iter().filter(beside).min_by(|a, b| away(a).total_cmp(&away(b)));
		let Some(bar) = bar else { continue };
		let (Some((least, most)), Ok(now)) = (bus.bounds(&bar.node), bar.value.parse::<f64>()) else {
			continue;
		};
		// One that counts to 1 or to 100 says parts of all there is, which it does not say the length of.
		let step = if most - least <= 100.0 {
			by / (if is_down { bar.frame.height } else { bar.frame.width }).max(1.0) * (most - least) / PAGES
		} else {
			by
		};
		go_on(target)?;
		went |= bus.set_number(&bar.node, (now + step).clamp(least, most));
	}
	Ok(went)
}

/// Gives an element the focus of its window; fails where it does not get it: what is typed would go elsewhere. Answers
/// whether the element says that it has it.
fn focus(reader: &mut Reader, target: &Target, item: &Element) -> Result<bool, Failure> {
	if item.is("focused") {
		return Ok(true);
	}
	go_on(target)?;
	let bus = reader.bus()?;
	// Chromium's own fields, as the one for the address, come to it by their press, and say nothing of it.
	if item.is_chromium && !item.on_page {
		return if bus.act(&item.node, 0) == Some(true) {
			std::thread::sleep(Duration::from_millis(60));
			Ok(false)
		} else {
			Err(no_focus(item))
		};
	}
	let took = bus.focus(&item.node);
	let deadline = Instant::now() + Duration::from_millis(1000);
	loop {
		std::thread::sleep(Duration::from_millis(40));
		if is_focused(&bus, &item.node) {
			return Ok(true);
		}
		if !took || Instant::now() > deadline {
			return Err(no_focus(item));
		}
	}
}

/// Why nothing was typed.
fn no_focus(item: &Element) -> Failure {
	let hint = if item.is_gtk {
		" Apps made with GTK let nobody ask for that: click it with mayDisturb: true, then send the key without naming it."
	} else {
		""
	};
	failure(
		"no_focus",
		format!(
			"{} does not take the focus: nothing was sent to it.{hint}",
			item.words()
		),
	)
}

fn is_focused(bus: &crate::bus::Bus, node: &Node) -> bool {
	let said = bus.read(std::slice::from_ref(node)).pop().flatten();
	said.is_some_and(|said| said.states >> crate::bus::state::FOCUSED & 1 == 1)
}

/// The field a request names, or the one that has the focus; none where the app does not say, as a terminal does not.
fn field(reader: &mut Reader, request: &Request, target: &Target) -> Result<Option<Element>, Failure> {
	if request.names_element() {
		return reader.find(request, target, &TEXT_ROLES).map(Some);
	}
	match reader.focused(target)? {
		Some(item) if TEXT_ROLES.contains(&item.role) => Ok(Some(item)),
		// A letter would press it, or do nothing.
		Some(item) if USABLE_ROLES.contains(&item.role) => {
			let message = format!(
				"{} has the focus, which is no field: name the field to type in.",
				item.words()
			);
			Err(failure("no_focus", message))
		}
		_ => Ok(None),
	}
}

/// The `type` request: text into a field, or into what has the focus; `replace` puts it in place of what is there.
pub fn type_text(reader: &mut Reader, request: &Request) -> Result<Answer, Failure> {
	let text = request
		.text
		.as_deref()
		.ok_or_else(|| failure("bad_request", "give the text to type"))?;
	let target = target(request)?;
	need_none(reader, &target)?;
	let item = field(reader, request, &target)?;
	// Chromium cuts such a character in half when it comes as a key, and takes text in no other way.
	if item.as_ref().is_some_and(|item| item.is_chromium)
		&& let Some(large) = text.chars().find(|character| u32::from(*character) > 0xffff)
	{
		let message = format!(
			"{} takes no {large} in the background: leave out emoji and the like.",
			target.app.name
		);
		return Err(failure("not_typed", message));
	}
	if item.is_none() && request.replace {
		let message = format!("replace needs a field: {}", silent(&target));
		return Err(failure("no_focus", message));
	}
	guarded(reader, &target, request, |reader| {
		let Some(item) = item else {
			keys::text(&target, text, &|| go_on(&target))?;
			let note = "The app does not say what it holds: look with screenshot whether the text is there.";
			return Ok(fields(json!({ "did": "typed", "arrived": "unknown", "warning": note })).into());
		};
		let did = if request.replace {
			replace(reader, &target, &item, text)?
		} else {
			insert(reader, &target, &item, text)?
		};
		let now = reader.again(&item, &target).unwrap_or(item);
		let element = json!(reader.fields(&now, target.app.pid));
		let Some((did, arrived)) = did else {
			let message = format!(
				"the text did not arrive: this field of {} takes none in the background{}",
				target.app.name,
				if request.replace { "" } else { ". Try replace: true" }
			);
			return Err(failure("not_typed", message).with(fields(json!({ "element": element }))));
		};
		Ok(fields(json!({ "did": did, "element": element, "arrived": arrived })).into())
	})
}

/// What was done with a text, and whether it is there: `yes`, `changed` or `unknown`.
type Typed = (&'static str, &'static str);

/// Puts `text` in place of what a field holds.
fn replace(reader: &mut Reader, target: &Target, item: &Element, text: &str) -> Result<Option<Typed>, Failure> {
	let unseen = item.is("password");
	go_on(target)?;
	let set = reader.bus()?.set_text(&item.node, text) == Some(true);
	let there = |now: &str| same_text(now, text);
	if set && (unseen || wait_text(reader, item, target, there)) {
		return Ok(Some(("replaced", if unseen { "unknown" } else { "yes" })));
	}
	let says = focus(reader, target, item)?;
	let may = may_type(reader, target, item, says)?;
	let keymap = keys::keyboard()?;
	keys::press(target, keys::chord("ctrl+a", &keymap)?, 1, &may)?;
	if text.is_empty() {
		keys::press(target, keys::chord("backspace", &keymap)?, 1, &may)?;
	} else {
		keys::text(target, text, &may)?;
	}
	if unseen {
		return Ok(Some(("replaced", "unknown")));
	}
	let arrived = wait_text(reader, item, target, there).then_some("yes");
	Ok(arrived
		.or_else(|| changed(reader, item, target))
		.map(|arrived| ("replaced", arrived)))
}

/// Puts `text` where a field's caret is; answers what was done and whether the text is there.
fn insert(reader: &mut Reader, target: &Target, item: &Element, text: &str) -> Result<Option<Typed>, Failure> {
	let unseen = item.is("password");
	let there = |now: &str| now != item.value && plain_lines(now).contains(&plain_lines(text));
	// A field nobody was in yet has its caret before its text.
	let end = item.value.chars().count() as i32;
	let bus = reader.bus()?;
	let at = item
		.is("focused")
		.then(|| bus.caret(&item.node))
		.flatten()
		.map_or(end, |at| at.clamp(0, end));
	go_on(target)?;
	if bus.insert(&item.node, at, text) == Some(true) {
		let did = if at == end && at > 0 {
			"added at the end"
		} else {
			"typed"
		};
		if unseen {
			return Ok(Some((did, "unknown")));
		}
		if wait_text(reader, item, target, there) {
			return Ok(Some((did, "yes")));
		}
		// Never a second time.
		if let Some(arrived) = changed(reader, item, target) {
			return Ok(Some((did, arrived)));
		}
	}
	let had = item.is("focused");
	let says = focus(reader, target, item)?;
	let may = may_type(reader, target, item, says)?;
	if !had && end > 0 {
		// Where a person would go on writing.
		keys::press(target, keys::chord("ctrl+end", &keys::keyboard()?)?, 1, &may)?;
	}
	keys::text(target, text, &may)?;
	if unseen {
		return Ok(Some(("typed", "unknown")));
	}
	let arrived = wait_text(reader, item, target, there).then_some("yes");
	Ok(arrived
		.or_else(|| changed(reader, item, target))
		.map(|arrived| ("typed", arrived)))
}

/// What is asked before every few keys: whether the action may go on, and the field still has the focus, where it `says`.
fn may_type(
	reader: &mut Reader,
	target: &Target,
	item: &Element,
	says: bool,
) -> Result<impl Fn() -> Result<(), Failure> + use<>, Failure> {
	let (bus, node, target) = (reader.bus()?, item.node.clone(), target.clone());
	Ok(move || {
		go_on(&target)?;
		if !says || is_focused(&bus, &node) {
			Ok(())
		} else {
			Err(failure("no_focus", "the field lost the focus: typing stopped there"))
		}
	})
}

/// `changed` where a field holds something else than before though not the text it got: it writes it in its own way.
fn changed(reader: &mut Reader, item: &Element, target: &Target) -> Option<&'static str> {
	(reader.text(item, target)? != item.value).then_some("changed")
}

/// Whether two texts are the same but for how a field ends its lines.
fn same_text(a: &str, b: &str) -> bool {
	plain_lines(a).trim_end_matches('\n') == plain_lines(b).trim_end_matches('\n')
}

fn plain_lines(text: &str) -> String {
	text.replace("\r\n", "\n")
		.replace(['\r', '\u{a0}'], "\n")
		.replace('\u{fffc}', "")
}

/// Waits a moment until what `item` holds `fits`.
fn wait_text(reader: &mut Reader, item: &Element, target: &Target, fits: impl Fn(&str) -> bool) -> bool {
	let deadline = Instant::now() + Duration::from_millis(1200);
	loop {
		if reader.text(item, target).is_some_and(|now| fits(&now)) {
			return true;
		}
		if Instant::now() > deadline {
			return false;
		}
		std::thread::sleep(Duration::from_millis(25));
	}
}

/// The `key` request: a key with its modifiers, into a field where one is named.
pub fn key(reader: &mut Reader, request: &Request) -> Result<Answer, Failure> {
	let name = request
		.key
		.as_deref()
		.ok_or_else(|| failure("bad_request", "name a key"))?;
	let chord = keys::chord(name, &keys::keyboard()?)?;
	if chord.with & crate::xkb::with::SUPER != 0 {
		let message = "a shortcut with the Super key acts on the whole desktop, not on one app";
		return Err(failure("unsupported", message));
	}
	let target = target(request)?;
	let count = request.count.unwrap_or(1).clamp(1, 100);
	let named = request
		.names_element()
		.then(|| reader.find(request, &target, &USABLE_ROLES))
		.transpose()?;
	guarded(reader, &target, request, |reader| {
		if let Some(item) = &named {
			focus(reader, &target, item)?;
		}
		// A page may move its focus with a key: the first goes to what was named, the rest where that leads.
		keys::press(&target, chord, count, &|| go_on(&target))?;
		std::thread::sleep(Duration::from_millis(60));
		let mut did = fields(json!({ "did": format!("sent {name}") }));
		// What has the focus now says what the key did.
		if let Ok(Some(now)) = reader.focused(&target) {
			did.insert("focus".into(), json!(reader.fields(&now, target.app.pid)));
		}
		Ok(did.into())
	})
}

/// The `close_menu` request: closes what menu is open over the window.
pub fn close_menu(reader: &mut Reader, request: &Request) -> Result<Answer, Failure> {
	let target = target(request)?;
	if !menus::is_open(reader, &target) {
		return Ok(fields(json!({ "did": "nothing: no menu is open over this window" })).into());
	}
	guarded(reader, &target, request, |reader| {
		Ok(menus::close_all(reader, &target)?.into())
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_plainest_action_is_the_press() {
		let of = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
		assert_eq!(number_of(&of(&["SetFocus", "Press"]), &PRESSES), Some(1));
		assert_eq!(number_of(&of(&["clipboard.copy", "menu.popup"]), &PRESSES), None);
		assert_eq!(
			number_of(&of(&["clipboard.copy", "menu.popup"]), &CONTEXT_MENUS),
			Some(1)
		);
	}
}
