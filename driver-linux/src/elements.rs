//! The elements of a window, from the app's accessibility: read in one bounded walk, named by short references that stay
//! the same while the element lives, found by label and role. Roles are named as on macOS, so that an agent's words fit
//! every system.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::apps::{Frame, Target, target};
use crate::bus::{Bus, Node, Said, state};
use crate::wire::{Failure, Fields, Request, failure, fields};
use crate::{screenshot, turn};

/// The bounds of one walk.
const MOST_ELEMENTS: usize = 20_000;
const MOST_DEPTH: usize = 100;
const MOST_TIME: Duration = Duration::from_secs(12);

/// The most characters read of one field.
const MOST_TEXT: i32 = 100_000;

/// More references than any window needs. Past it the names start over, and an old one reads as gone.
const MOST_REFERENCES: usize = 50_000;

/// Roles whose elements a person presses, picks or types in.
pub const USABLE_ROLES: [&str; 18] = [
	"Button",
	"MenuItem",
	"MenuButton",
	"MenuBarItem",
	"PopUpButton",
	"RadioButton",
	"CheckBox",
	"Link",
	"Tab",
	"TextField",
	"TextArea",
	"ComboBox",
	"Slider",
	"Incrementor",
	"Row",
	"Cell",
	"SearchField",
	"Image",
];

/// Roles a person types in.
pub const TEXT_ROLES: [&str; 4] = ["TextField", "TextArea", "ComboBox", "SearchField"];

/// The numbers of AT-SPI's roles this driver tells apart.
mod kind {
	pub const ALERT: u32 = 2;
	pub const CHECK_BOX: u32 = 7;
	pub const CHECK_MENU_ITEM: u32 = 8;
	pub const COMBO_BOX: u32 = 11;
	pub const DIALOG: u32 = 16;
	pub const FRAME: u32 = 23;
	pub const ICON: u32 = 26;
	pub const IMAGE: u32 = 27;
	pub const LABEL: u32 = 29;
	pub const LIST: u32 = 31;
	pub const LIST_ITEM: u32 = 32;
	pub const MENU: u32 = 33;
	pub const MENU_BAR: u32 = 34;
	pub const MENU_ITEM: u32 = 35;
	pub const TAB: u32 = 37;
	pub const TABS: u32 = 38;
	pub const PASSWORD: u32 = 40;
	pub const POPUP_MENU: u32 = 41;
	pub const PROGRESS: u32 = 42;
	pub const BUTTON: u32 = 43;
	pub const RADIO_BUTTON: u32 = 44;
	pub const RADIO_MENU_ITEM: u32 = 45;
	pub const COLUMN_HEADER: u32 = 57;
	pub const SCROLL_BAR: u32 = 48;
	pub const SLIDER: u32 = 51;
	pub const SPIN_BUTTON: u32 = 52;
	pub const TABLE: u32 = 55;
	pub const TABLE_CELL: u32 = 56;
	pub const TERMINAL: u32 = 60;
	pub const TEXT: u32 = 61;
	pub const TOGGLE_BUTTON: u32 = 62;
	pub const TOOL_BAR: u32 = 63;
	pub const TREE: u32 = 65;
	pub const TREE_TABLE: u32 = 66;
	pub const WINDOW: u32 = 69;
	pub const ENTRY: u32 = 79;
	pub const DOCUMENT: u32 = 82;
	pub const HEADING: u32 = 83;
	pub const LINK: u32 = 88;
	pub const PARAGRAPH: u32 = 73;
	pub const TABLE_ROW: u32 = 90;
	pub const TREE_ITEM: u32 = 91;
	pub const DOCUMENT_WEB: u32 = 95;
	pub const LIST_BOX: u32 = 98;
	pub const STATIC: u32 = 116;
	pub const BUTTON_MENU: u32 = 129;
	pub const SWITCH: u32 = 130;
}

/// An element as one read found it. `frame` is in its window's points.
#[derive(Clone, Debug)]
pub struct Element {
	pub node: Node,
	/// What takes its press: itself, or the button in it that opens it.
	pub presses: Node,
	pub role: &'static str,
	pub label: String,
	pub value: String,
	pub frame: Frame,
	pub states: Vec<&'static str>,
	/// Whether it is scrolled out of what contains it.
	pub offscreen: bool,
	/// Whether it is part of a page of the web.
	pub on_page: bool,
	/// Whether its app is made with Chromium.
	pub is_chromium: bool,
	/// Whether its app is made with GTK.
	pub is_gtk: bool,
	/// Whether it is in a menu or a list that opened over the window.
	pub in_popup: bool,
	pub opens: bool,
	/// The one it is in, and its number there.
	pub within: Option<(Node, i32)>,
	pub depth: usize,
}

impl Element {
	pub fn is(&self, state: &str) -> bool {
		self.states.contains(&state)
	}

	/// How a message names it.
	pub fn words(&self) -> String {
		format!("{} \"{}\"", self.role, self.label)
	}

	/// Whether it comes below `other` in the window's tree, where it follows it in a walk.
	pub fn is_below(&self, other: &Element) -> bool {
		self.depth > other.depth
	}

	/// Whether it tells a reader anything by itself.
	pub fn says(&self) -> bool {
		!matches!(self.role, "Group" | "StaticText") || !self.label.is_empty() || !self.value.is_empty()
	}
}

/// The first `most` characters of `text`.
fn beginning(text: &str, most: usize) -> &str {
	text.char_indices().nth(most).map_or(text, |(at, _)| &text[..at])
}

/// The names given to elements, `e1`, `e2`, …: an element keeps its name while the driver runs.
#[derive(Default)]
struct References {
	names: HashMap<Node, String>,
	elements: HashMap<String, (Node, u32)>,
}

/// The last name given: none is given twice, whoever reads.
static LAST: AtomicUsize = AtomicUsize::new(0);

impl References {
	fn of(&mut self, node: &Node, pid: u32) -> String {
		if let Some(name) = self.names.get(node) {
			return name.clone();
		}
		if self.names.len() >= MOST_REFERENCES {
			self.names.clear();
			self.elements.clear();
		}
		let name = format!("e{}", LAST.fetch_add(1, Ordering::Relaxed) + 1);
		self.names.insert(node.clone(), name.clone());
		self.elements.insert(name.clone(), (node.clone(), pid));
		name
	}

	fn find(&self, name: &str, pid: u32) -> Option<Node> {
		self.elements
			.get(name)
			.filter(|(_, own)| *own == pid)
			.map(|(node, _)| node.clone())
	}
}

/// What one read of a window found.
#[derive(Default, Clone)]
pub struct Walk {
	pub found: Vec<Element>,
	/// Elements outside the window or scrolled out, left out with what is in them.
	outside: usize,
	/// Whether a bound ended it.
	cut: bool,
	/// Whether the app says nothing at all of this window.
	pub is_silent: bool,
}

/// An element as it said itself, and where it is in the window's tree.
struct Leaf {
	node: Node,
	said: Said,
	depth: usize,
	parent: Option<usize>,
	/// Its number among its parent's.
	number: i32,
	children: Vec<usize>,
}

impl Leaf {
	/// The same where it comes `by` later in a list.
	fn moved(mut self, by: usize) -> Self {
		self.parent = self.parent.map(|parent| parent + by);
		self.children.iter_mut().for_each(|child| *child += by);
		self
	}
}

/// What an app's window is on the bus.
#[derive(Clone)]
struct Place {
	frame: Node,
	/// Where the window's own corner is in what the app says of places.
	corner: (i32, i32),
	/// The app's other windows without a name: a menu may have opened in one.
	others: Vec<Node>,
	is_chromium: bool,
	is_gtk: bool,
}

/// Reads windows' elements and keeps their names.
pub struct Reader {
	bus: Option<Bus>,
	references: References,
	/// Chromium windows whose pages have shown up once.
	opened: HashSet<Node>,
	/// The apps were asked only now to tell what they show.
	asked: Option<Instant>,
}

impl Reader {
	pub fn new() -> Self {
		Reader {
			bus: None,
			references: References::default(),
			opened: HashSet::new(),
			asked: None,
		}
	}

	/// The connection to the apps, made at its first use, and again after it broke.
	pub fn bus(&mut self) -> Result<Bus, Failure> {
		if let Some(bus) = &self.bus {
			return Ok(bus.clone());
		}
		let (bus, asked) = Bus::open()?;
		if asked {
			self.asked = Some(Instant::now());
		}
		self.bus = Some(bus.clone());
		Ok(bus)
	}

	/// What answers say of `item`, those that say nothing left out.
	pub fn fields(&mut self, item: &Element, pid: u32) -> Fields {
		let name = self.references.of(&item.node, pid);
		let mut fields = fields(json!({ "ref": name, "role": item.role, "at": item.frame.numbers() }));
		if !item.label.is_empty() {
			fields.insert("label".into(), json!(beginning(&item.label, 300)));
		}
		if !item.value.is_empty() && item.value != item.label {
			fields.insert("value".into(), json!(beginning(&item.value, 500)));
			let length = item.value.chars().count();
			if length > 500 {
				fields.insert("valueLength".into(), json!(length));
			}
		}
		if !item.states.is_empty() {
			fields.insert("states".into(), json!(item.states));
		}
		fields
	}

	/// The window of `target` on the bus: of its process, by its title, else by its size, else its only one.
	fn place(&mut self, target: &Target) -> Result<Option<Place>, Failure> {
		let bus = self.bus()?;
		// Apps that were asked only now need a moment to come.
		let deadline = Instant::now() + Duration::from_secs(if self.asked.take().is_some() { 3 } else { 0 });
		loop {
			let mut apps = bus.apps();
			if apps.is_empty() && !bus.is_alive() {
				self.bus = None;
				apps = self.bus()?.apps();
			}
			for (app, _) in apps.iter().filter(|(_, pid)| *pid == target.window.pid) {
				let frames = bus.frames(app);
				let window = &target.window;
				let size = |said: &Said| said.at.map(|(_, _, width, height)| (width, height));
				let same_size = |said: &Said| {
					let (width, height) = size(said).unwrap_or_default();
					(f64::from(width) - window.at.width).abs() < 3.0
						&& (f64::from(height) - window.at.height).abs() < 3.0
				};
				let of_title: Vec<_> = frames.iter().filter(|(_, said)| said.name == window.title).collect();
				let found = match of_title[..] {
					[only] => Some(only),
					[] => frames
						.iter()
						.find(|(_, said)| same_size(said))
						.or(frames.first().filter(|_| frames.len() == 1)),
					_ => of_title
						.iter()
						.copied()
						.find(|(_, said)| same_size(said))
						.or(of_title.first().copied()),
				};
				if let Some((frame, said)) = found {
					let (x, y, ..) = said.at.unwrap_or_default();
					let toolkit = bus.toolkit(app).to_lowercase();
					let nameless = frames
						.iter()
						.filter(|(node, said)| said.name.is_empty() && node != frame);
					return Ok(Some(Place {
						frame: frame.clone(),
						corner: (x, y),
						others: nameless.map(|(node, _)| node.clone()).collect(),
						is_chromium: toolkit == "chromium",
						is_gtk: toolkit.starts_with("gtk"),
					}));
				}
			}
			if Instant::now() > deadline {
				return Ok(None);
			}
			turn::go_on()?;
			std::thread::sleep(Duration::from_millis(100));
		}
	}

	/// Reads what is in the window `frame`, level by level.
	fn leaves(&self, bus: &Bus, frame: &Node, offscreen: bool, walk: &mut Walk) -> Vec<Leaf> {
		let deadline = Instant::now() + MOST_TIME;
		let mut leaves: Vec<Leaf> = Vec::new();
		let mut next = vec![(frame.clone(), None, 0)];
		for depth in 0.. {
			if next.is_empty() {
				break;
			}
			if depth > MOST_DEPTH || leaves.len() > MOST_ELEMENTS || Instant::now() > deadline || turn::is_over() {
				walk.cut = true;
				break;
			}
			let nodes: Vec<Node> = next.iter().map(|(node, ..)| node.clone()).collect();
			let mut below = Vec::new();
			for (said, (node, parent, number)) in bus.read(&nodes).into_iter().zip(next) {
				let Some(mut said) = said else { continue };
				// Some say it shows and that it is nowhere: a menu that is closed.
				if said.at.is_some_and(|(x, y, ..)| x == i32::MIN || y == i32::MIN) {
					said.states &= !(1 << state::SHOWING);
					said.at = None;
				}
				let is_shown = said.states >> state::SHOWING & 1 == 1;
				// What a closed list holds is read with it: it can be chosen without opening it.
				let of_box = parent.is_some_and(|parent: usize| {
					let parent: &Leaf = &leaves[parent];
					parent.said.role == kind::COMBO_BOX || parent.said.role == kind::MENU && !is_shown
				});
				if depth > 0 && !is_shown && !offscreen && !of_box {
					walk.outside += 1;
					continue;
				}
				let at = leaves.len();
				let children = std::mem::take(&mut said.children);
				// The arrows and the thumb of a scroll bar say nothing its value does not.
				if said.role != kind::SCROLL_BAR {
					below.extend(
						children
							.into_iter()
							.zip(0..)
							.map(|(child, number)| (child, Some(at), number)),
					);
				}
				if let Some(parent) = parent {
					leaves[parent].children.push(at);
				}
				leaves.push(Leaf {
					node,
					said,
					depth,
					parent,
					number,
					children: Vec::new(),
				});
			}
			next = below;
		}
		leaves
	}

	/// Reads what is in a target's window now, and what opened over it.
	pub fn read(&mut self, target: &Target, offscreen: bool) -> Result<Walk, Failure> {
		let mut walk = Walk::default();
		let Some(place) = self.place(target)? else {
			walk.is_silent = true;
			return Ok(walk);
		};
		let bus = self.bus()?;
		self.open_page(&bus, &place);
		screenshot::refresh(target);
		let mut leaves = self.leaves(&bus, &place.frame, offscreen, &mut walk);
		let own = leaves.len();
		for other in &place.others {
			let start = leaves.len();
			leaves.extend(
				self.leaves(&bus, other, false, &mut walk)
					.into_iter()
					.map(|leaf| leaf.moved(start)),
			);
		}
		// Fields' texts and sliders' numbers, asked for together.
		let with = |fits: fn(u32, u64) -> bool| -> Vec<usize> {
			(0..leaves.len())
				.filter(|&at| fits(leaves[at].said.role, leaves[at].said.states))
				.collect()
		};
		let (mut texts, numbers) = (with(holds_text), with(holds_number));
		// A paragraph is named by nothing but its text, where that is no element of its own.
		texts.extend((0..leaves.len()).filter(|&at| {
			let leaf = &leaves[at];
			leaf.said.role == kind::PARAGRAPH && leaf.said.name.is_empty() && leaf.children.is_empty()
		}));
		let nodes = |of: &[usize]| of.iter().map(|&at| leaves[at].node.clone()).collect::<Vec<_>>();
		let mut values: HashMap<usize, String> = HashMap::new();
		for (at, text) in texts.iter().zip(bus.texts(&nodes(&texts), MOST_TEXT)) {
			values.insert(*at, text.unwrap_or_default());
		}
		for (at, number) in numbers.iter().zip(bus.numbers(&nodes(&numbers))) {
			values.insert(*at, number.map(|number| number.to_string()).unwrap_or_default());
		}
		let mut visit = Visit {
			leaves: &leaves,
			values,
			place: &place,
			whole: target.window.whole(),
			scale: target.window.scale,
			offscreen,
			walk,
		};
		if !leaves.is_empty() {
			visit.element(0, "", false, false);
		}
		for at in (own..leaves.len()).filter(|&at| leaves[at].parent.is_none()) {
			let start = visit.walk.found.len();
			visit.element(at, "", false, false);
			// Of the others only what opened over a window: one that is no menu is another window's.
			let theirs = visit.walk.found.split_off(start);
			let known: HashSet<Node> = visit.walk.found.iter().map(|item| item.node.clone()).collect();
			visit.walk.found.extend(
				theirs
					.into_iter()
					.filter(|item| item.in_popup && !known.contains(&item.node)),
			);
		}
		Ok(visit.walk)
	}

	/// Chromium builds a page's accessibility only once something asks for its elements' attributes: asks, and waits until
	/// the page is there.
	fn open_page(&mut self, bus: &Bus, place: &Place) {
		if !place.is_chromium || !self.opened.insert(place.frame.clone()) {
			return;
		}
		bus.attributes(&place.frame);
		let deadline = Instant::now() + Duration::from_secs(4);
		let mut before = 0;
		while Instant::now() < deadline && !turn::is_over() {
			std::thread::sleep(Duration::from_millis(100));
			let leaves = self.leaves(bus, &place.frame, false, &mut Walk::default());
			let page = leaves
				.iter()
				.any(|leaf| leaf.said.role == kind::DOCUMENT_WEB && !leaf.children.is_empty());
			// It comes in parts: until no more do.
			if page && leaves.len() == before {
				return;
			}
			before = leaves.len();
		}
	}

	/// What has the keyboard's focus in a window, or would have it were the window in front.
	pub fn focused(&mut self, target: &Target) -> Result<Option<Element>, Failure> {
		let found = self.read(target, true)?.found;
		let focused = found
			.into_iter()
			.filter(|item| item.is("focused") && item.role != "Window");
		// Some apps say it of what the focus is in, too.
		Ok(focused.max_by_key(|item| item.depth))
	}

	/// What `target`'s window shows now, by the names answers use.
	pub fn snapshot(&mut self, target: &Target) -> Vec<(String, Element)> {
		let found = self.read(target, false).map(|walk| walk.found).unwrap_or_default();
		found
			.into_iter()
			.filter(Element::says)
			.map(|item| (self.references.of(&item.node, target.app.pid), item))
			.collect()
	}

	/// `item` as it is now; nothing when it is gone.
	pub fn again(&mut self, item: &Element, target: &Target) -> Option<Element> {
		let found = self.read(target, true).ok()?.found;
		found.into_iter().find(|now| now.node == item.node)
	}

	/// What a field holds now, without reading its window.
	pub fn text(&mut self, item: &Element, target: &Target) -> Option<String> {
		screenshot::refresh(target);
		self.bus()
			.ok()?
			.texts(std::slice::from_ref(&item.node), MOST_TEXT)
			.pop()?
	}

	/// The smallest element at a point of the window that `fits`.
	pub fn at(&mut self, target: &Target, point: (f64, f64), fits: impl Fn(&Element) -> bool) -> Option<Element> {
		let walk = self.read(target, false).ok()?;
		let size = |item: &Element| item.frame.width * item.frame.height;
		let there = walk
			.found
			.into_iter()
			.filter(|item| item.frame.holds(point) && fits(item));
		there.min_by(|a, b| size(a).total_cmp(&size(b)))
	}

	/// The `tree` request: the elements of a window, those whose label or value holds `label` and whose role is `role`.
	pub fn tree(&mut self, request: &Request) -> Result<Fields, Failure> {
		let target = target(request)?;
		let walk = self.read(&target, request.offscreen)?;
		let wanted = request.label.as_deref().map(str::to_lowercase);
		let holds = |text: &str| {
			wanted
				.as_ref()
				.is_none_or(|wanted| text.to_lowercase().contains(wanted))
		};
		let is_role = |item: &Element| {
			let role = request.role.as_deref();
			role.is_none_or(|role| item.role.eq_ignore_ascii_case(role))
		};
		let fits = |item: &&Element| is_role(item) && (holds(&item.label) || holds(&item.value));
		let found: Vec<_> = walk.found.iter().filter(fits).collect();
		let limit = request.limit.unwrap_or(300);
		let pid = target.app.pid;
		let rows: Vec<_> = found.iter().take(limit).map(|item| self.fields(item, pid)).collect();
		let mut answer = fields(json!({ "app": target.app.name, "window": target.window.fields(), "elements": rows }));
		if found.len() > limit {
			answer.insert("more".into(), json!(found.len() - limit));
		}
		if walk.outside > 0 {
			answer.insert("scrolledOut".into(), json!(walk.outside));
		}
		if walk.cut {
			answer.insert("cut".into(), json!(true));
		}
		if walk.is_silent {
			answer.insert("note".into(), json!(silent(&target)));
		}
		Ok(answer)
	}

	/// The one element a request names, by reference or by label and role: what is shown first, then what is scrolled out.
	pub fn find(&mut self, request: &Request, target: &Target, roles: &[&str]) -> Result<Element, Failure> {
		let name = &target.app.name;
		if let Some(reference) = &request.r#ref {
			let node = self.references.find(reference, target.app.pid);
			let found = self.read(target, true)?.found;
			let item = node.and_then(|node| found.into_iter().find(|item| item.node == node || item.presses == node));
			return item.ok_or_else(|| {
				let message = format!("{reference} is no longer in this window of {name}. Read the window again.");
				failure("gone", message)
			});
		}
		let wanted = words(request);
		for offscreen in [false, true] {
			let walk = self.read(target, offscreen)?;
			if walk.is_silent {
				return Err(failure("unsupported", silent(target)));
			}
			let matches = best(&walk.found, request, roles);
			if let [only] = matches[..] {
				return Ok(only.clone());
			}
			if !matches.is_empty() {
				let candidates: Vec<_> = matches
					.iter()
					.take(12)
					.map(|item| self.fields(item, target.app.pid))
					.collect();
				let message = format!(
					"{} elements match {wanted}. Give the ref of the one you mean.",
					matches.len()
				);
				return Err(failure("ambiguous", message).with(fields(json!({ "candidates": candidates }))));
			}
		}
		Err(failure(
			"no_match",
			format!("nothing in this window of {name} matches {wanted}"),
		))
	}
}

/// Why nothing is known of a window's elements, and what helps.
pub fn silent(target: &Target) -> String {
	let name = &target.app.name;
	format!(
		"{name} does not say what is in this window. A terminal never does: use screenshot, and type and key without naming an \
		 element. A browser or an Electron app does once it was started again after computer use was used here for the first \
		 time."
	)
}

/// Turns what the elements said into what an agent reads.
struct Visit<'a> {
	leaves: &'a [Leaf],
	values: HashMap<usize, String>,
	place: &'a Place,
	whole: Frame,
	/// Pixels per point.
	scale: f64,
	offscreen: bool,
	walk: Walk,
}

impl Visit<'_> {
	/// Takes the element at `at` and what is in it; answers the texts directly in it, for an element without a label of its
	/// own.
	fn element(&mut self, at: usize, container: &str, on_page: bool, in_popup: bool) -> Vec<String> {
		let leaf = &self.leaves[at];
		let (kind, states) = (leaf.said.role, leaf.said.states);
		let is = |state: u32| states >> state & 1 == 1;
		let above = leaf.parent.map(|parent| self.leaves[parent].said.role);
		let on_page = on_page || kind == kind::DOCUMENT_WEB;
		// Menus a page draws itself are part of it.
		let in_popup = in_popup || !on_page && is_popup(kind, above);
		let is_text = kind == kind::PARAGRAPH && self.values.contains_key(&at);
		let role = if is_text {
			"StaticText"
		} else {
			role(kind, states, above)
		};
		// Chromium counts in points, but in its pages in pixels.
		let dense = if on_page && self.place.is_chromium {
			self.scale
		} else {
			1.0
		};
		let frame = leaf.said.at.map_or(Frame::default(), |(x, y, width, height)| Frame {
			x: f64::from(x - self.place.corner.0) / dense,
			y: f64::from(y - self.place.corner.1) / dense,
			width: f64::from(width) / dense,
			height: f64::from(height) / dense,
		});
		let outside = !in_popup && !frame.is_empty() && frame.inside(&self.whole).is_empty();
		let offscreen = outside || !is(state::SHOWING);
		let is_choice = above == Some(kind::MENU) && !is(state::SHOWING);
		if leaf.parent.is_some() && offscreen && !self.offscreen && !is_choice {
			self.walk.outside += 1;
			return Vec::new();
		}
		let label = leaf.said.name.trim().to_owned();
		let mut value = self.values.remove(&at).unwrap_or_default();
		// What stands for an embedded picture or link in a text says nothing.
		value.retain(|character| character != '\u{fffc}');
		if is_toggle(kind, states) {
			let on = is(state::CHECKED) || is(state::PRESSED);
			value = if is(state::INDETERMINATE) {
				"mixed"
			} else if on {
				"1"
			} else {
				"0"
			}
			.to_owned();
		}
		let label = if is_text { value.trim().to_owned() } else { label };
		// A button's text is its label already.
		if role == "StaticText" && !container.is_empty() && label == container {
			return Vec::new();
		}
		let mut said = Vec::new();
		let mut say = |on: bool, name| said.extend(on.then_some(name));
		say(
			USABLE_ROLES.contains(&role) && !is(state::SENSITIVE) && !is(state::ENABLED),
			"disabled",
		);
		say(is(state::FOCUSED), "focused");
		say(is(state::SELECTED), "selected");
		say(is(state::EXPANDABLE) && is(state::EXPANDED), "expanded");
		say(is(state::EXPANDABLE) && !is(state::EXPANDED), "collapsed");
		say(kind == kind::PASSWORD, "password");
		if kind == kind::PASSWORD {
			value.clear();
		}
		let within = leaf
			.parent
			.map(|parent| (self.leaves[parent].node.clone(), leaf.number));
		let mut item = Element {
			presses: leaf.node.clone(),
			node: leaf.node.clone(),
			role,
			label: label.clone(),
			value,
			frame,
			states: said,
			offscreen,
			on_page,
			is_chromium: self.place.is_chromium,
			is_gtk: self.place.is_gtk,
			in_popup,
			opens: opens(kind, states, above),
			within,
			depth: leaf.depth,
		};
		let mut children = leaf.children.clone();
		// The button that opens a box is the box to a person.
		if kind == kind::COMBO_BOX
			&& let Some(inner) = children
				.iter()
				.position(|&child| self.leaves[child].said.role == kind::TOGGLE_BUTTON)
		{
			let button = children.remove(inner);
			item.presses = self.leaves[button].node.clone();
			let shown = self.texts(button);
			if item.value.is_empty() {
				item.value = shown;
			}
			children.splice(inner..inner, self.leaves[button].children.clone());
		}
		if kind == kind::COMBO_BOX && item.value.is_empty() {
			item.value = self.chosen(at).unwrap_or_default();
		}
		let (says, usable) = (item.says(), USABLE_ROLES.contains(&role));
		let place = self.walk.found.len();
		if says || usable {
			self.walk.found.push(item);
		}
		let mut texts = Vec::new();
		for child in children {
			texts.append(&mut self.element(child, &label, on_page, in_popup));
		}
		if label.is_empty() && usable && !texts.is_empty() {
			self.walk.found[place].label = texts[..texts.len().min(6)].join(" ");
		}
		match role {
			"StaticText" => vec![label],
			"Image" => texts,
			_ if says => Vec::new(),
			_ => texts,
		}
	}

	/// The name of what is chosen in a list.
	fn chosen(&self, at: usize) -> Option<String> {
		self.leaves[at].children.iter().find_map(|&child| {
			let said = &self.leaves[child].said;
			let is_chosen = said.states >> state::SELECTED & 1 == 1 && !said.name.is_empty();
			if is_chosen {
				Some(said.name.clone())
			} else {
				self.chosen(child)
			}
		})
	}

	/// The texts anywhere in an element that are shown, but for those of a list that opens from it.
	fn texts(&self, at: usize) -> String {
		let leaf = &self.leaves[at];
		if is_popup(leaf.said.role, leaf.parent.map(|parent| self.leaves[parent].said.role)) {
			return String::new();
		}
		let own = if matches!(leaf.said.role, kind::LABEL | kind::STATIC) {
			leaf.said.name.clone()
		} else {
			String::new()
		};
		let inner = leaf.children.iter().map(|&child| self.texts(child));
		let all: Vec<String> = std::iter::once(own)
			.chain(inner)
			.filter(|text| !text.is_empty())
			.collect();
		all.join(" ")
	}
}

/// Whether an element's text is what it holds.
fn holds_text(kind: u32, states: u64) -> bool {
	let is_field = matches!(
		kind,
		kind::ENTRY | kind::TEXT | kind::TERMINAL | kind::SPIN_BUTTON | kind::COMBO_BOX
	);
	is_field
		|| states >> state::EDITABLE & 1 == 1 && kind != kind::PASSWORD && !matches!(kind, kind::STATIC | kind::LABEL)
}

fn holds_number(kind: u32, _: u64) -> bool {
	matches!(kind, kind::SLIDER | kind::PROGRESS | kind::SCROLL_BAR)
}

/// Whether an element is on or off.
fn is_toggle(kind: u32, states: u64) -> bool {
	matches!(
		kind,
		kind::CHECK_BOX
			| kind::RADIO_BUTTON
			| kind::SWITCH
			| kind::TOGGLE_BUTTON
			| kind::CHECK_MENU_ITEM
			| kind::RADIO_MENU_ITEM
	) || kind == kind::BUTTON && states >> state::CHECKABLE & 1 == 1
}

/// Whether an element of this kind opened over its window: a menu that is no part of a menu bar, the list of a box.
fn is_popup(kind: u32, above: Option<u32>) -> bool {
	match kind {
		kind::POPUP_MENU => true,
		kind::MENU => !matches!(above, Some(kind::MENU_BAR | kind::MENU | kind::COMBO_BOX)),
		kind::LIST_BOX => matches!(
			above,
			Some(kind::COMBO_BOX | kind::TOGGLE_BUTTON | kind::BUTTON | kind::ENTRY | kind::TEXT)
		),
		_ => false,
	}
}

/// Whether an element of this kind in a menu bar is one of its menus.
fn holds_menu(kind: u32) -> bool {
	matches!(kind, kind::MENU | kind::MENU_ITEM | kind::BUTTON | kind::TOGGLE_BUTTON)
}

/// Whether pressing an element of this kind opens a menu.
fn opens(kind: u32, states: u64, above: Option<u32>) -> bool {
	match kind {
		_ if above == Some(kind::MENU_BAR) && holds_menu(kind) => true,
		kind::COMBO_BOX | kind::BUTTON_MENU => true,
		kind::MENU => matches!(above, Some(kind::MENU | kind::POPUP_MENU)),
		_ => states >> state::HAS_POPUP & 1 == 1 && matches!(kind, kind::BUTTON | kind::TOGGLE_BUTTON),
	}
}

/// An element's role, named as on macOS.
fn role(kind: u32, states: u64, above: Option<u32>) -> &'static str {
	let is = |state: u32| states >> state & 1 == 1;
	match kind {
		_ if above == Some(kind::MENU_BAR) && holds_menu(kind) => "MenuBarItem",
		kind::BUTTON | kind::TOGGLE_BUTTON if is(state::HAS_POPUP) => "MenuButton",
		kind::BUTTON | kind::TOGGLE_BUTTON | kind::COLUMN_HEADER => "Button",
		kind::BUTTON_MENU => "MenuButton",
		kind::MENU if matches!(above, Some(kind::MENU | kind::POPUP_MENU)) => "MenuItem",
		kind::MENU | kind::POPUP_MENU => "Menu",
		kind::MENU_ITEM | kind::CHECK_MENU_ITEM | kind::RADIO_MENU_ITEM => "MenuItem",
		kind::MENU_BAR => "MenuBar",
		kind::CHECK_BOX | kind::SWITCH => "CheckBox",
		kind::RADIO_BUTTON => "RadioButton",
		kind::COMBO_BOX if is(state::EDITABLE) => "ComboBox",
		kind::COMBO_BOX => "PopUpButton",
		kind::ENTRY | kind::TEXT if is(state::MULTI_LINE) => "TextArea",
		kind::TERMINAL => "TextArea",
		kind::ENTRY | kind::PASSWORD => "TextField",
		// A text that can't be written in is one to read.
		kind::TEXT if is(state::EDITABLE) => "TextField",
		kind::TEXT | kind::LABEL | kind::STATIC => "StaticText",
		kind::LINK => "Link",
		kind::HEADING => "Heading",
		kind::IMAGE | kind::ICON => "Image",
		kind::LIST | kind::LIST_BOX => "List",
		kind::LIST_ITEM | kind::TREE_ITEM | kind::TABLE_ROW => "Row",
		kind::TABLE_CELL => "Cell",
		kind::TABLE => "Table",
		kind::TREE | kind::TREE_TABLE => "Outline",
		kind::TAB => "Tab",
		kind::TABS => "TabGroup",
		kind::SLIDER => "Slider",
		kind::SPIN_BUTTON => "Incrementor",
		kind::PROGRESS => "ProgressIndicator",
		kind::SCROLL_BAR => "ScrollBar",
		kind::TOOL_BAR => "Toolbar",
		kind::DOCUMENT | kind::DOCUMENT_WEB => "WebArea",
		kind::FRAME | kind::DIALOG | kind::WINDOW | kind::ALERT => "Window",
		_ => "Group",
	}
}

/// How a message names what a request looks for.
fn words(request: &Request) -> String {
	let label = request.label.as_ref().map(|label| format!("\"{label}\""));
	[request.role.clone(), label]
		.into_iter()
		.flatten()
		.collect::<Vec<_>>()
		.join(" ")
}

/// The elements that fit a request best: the same label before one that starts with it, before one that holds it.
fn best<'a>(items: &'a [Element], request: &Request, roles: &[&str]) -> Vec<&'a Element> {
	let fitting: Vec<&Element> = items
		.iter()
		.filter(|item| match &request.role {
			Some(role) => item.role.eq_ignore_ascii_case(role),
			None => roles.contains(&item.role),
		})
		.collect();
	let Some(wanted) = request.label.as_deref().map(str::to_lowercase) else {
		return fitting;
	};
	let fits: [fn(&str, &str) -> bool; 3] = [|a, b| a == b, |a, b| a.starts_with(b), |a, b| a.contains(b)];
	for fit in fits {
		let matches: Vec<_> = fitting
			.iter()
			.copied()
			.filter(|item| fit(&item.label.to_lowercase(), &wanted))
			.collect();
		// A button and the picture in it are one thing to a person.
		let pressed: Vec<_> = matches
			.iter()
			.copied()
			.filter(|item| item.role != "Image" && item.role != "Cell")
			.collect();
		if !matches.is_empty() {
			return if pressed.is_empty() { matches } else { pressed };
		}
	}
	Vec::new()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn roles_are_named_as_on_a_mac() {
		let bits = |states: &[u32]| states.iter().map(|state| 1u64 << state).sum::<u64>();
		assert_eq!(role(kind::ENTRY, bits(&[state::EDITABLE]), None), "TextField");
		assert_eq!(
			role(kind::ENTRY, bits(&[state::EDITABLE, state::MULTI_LINE]), None),
			"TextArea"
		);
		assert_eq!(role(kind::TEXT, 0, None), "StaticText");
		assert_eq!(role(kind::BUTTON, bits(&[state::HAS_POPUP]), None), "MenuButton");
		assert_eq!(role(kind::MENU, 0, Some(kind::MENU_BAR)), "MenuBarItem");
		assert_eq!(role(kind::BUTTON, 0, Some(kind::MENU_BAR)), "MenuBarItem");
		assert_eq!(role(9999, 0, None), "Group");
	}

	#[test]
	fn a_menu_bars_menu_is_no_popup_and_a_boxs_list_is_one() {
		assert!(!is_popup(kind::MENU, Some(kind::MENU_BAR)));
		assert!(is_popup(kind::MENU, Some(kind::FRAME)));
		assert!(is_popup(kind::LIST_BOX, Some(kind::TOGGLE_BUTTON)));
		assert!(!is_popup(kind::LIST_BOX, Some(kind::FRAME)));
	}
}
