//! The apps' accessibility (AT-SPI), over a message bus of its own. Many questions go out at once and are answered in any
//! order: one after the other a browser's page would take seconds.

use std::collections::HashMap;
use std::time::Duration;

use futures_util::future::{join, join_all, join5};
use zbus::zvariant::{DynamicType, Type};
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant, block_on, connection::Builder};

use crate::hypr::runtime_folder;
use crate::wire::{Failure, failure};

/// How long an app may take to answer one question.
const ANSWER: Duration = Duration::from_secs(8);

/// Something an app shows, as it names it itself: the app's own address on the bus, and a path there.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Node {
	pub app: String,
	pub path: String,
}

/// What one element says of itself, everything at once.
#[derive(Clone, Debug)]
pub struct Said {
	pub role: u32,
	pub name: String,
	/// A bit for each state.
	pub states: u64,
	/// Where it is in its window: x, y, width, height; none for what has no place.
	pub at: Option<(i32, i32, i32, i32)>,
	pub children: Vec<Node>,
}

/// The states this driver reads, by their bits.
pub mod state {
	pub const CHECKED: u32 = 4;
	pub const EDITABLE: u32 = 7;
	pub const ENABLED: u32 = 8;
	pub const EXPANDABLE: u32 = 9;
	pub const EXPANDED: u32 = 10;
	pub const FOCUSED: u32 = 12;
	pub const MULTI_LINE: u32 = 17;
	pub const PRESSED: u32 = 20;
	pub const SELECTED: u32 = 23;
	pub const SENSITIVE: u32 = 24;
	pub const SHOWING: u32 = 25;
	pub const INDETERMINATE: u32 = 32;
	pub const CHECKABLE: u32 = 41;
	pub const HAS_POPUP: u32 = 42;
}

/// Places are counted from the corner of the window.
const IN_WINDOW: u32 = 1;

const REGISTRY: &str = "org.a11y.atspi.Registry";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
/// What an app answers for something that is not there.
const NOTHING: &str = "/org/a11y/atspi/null";

/// The connection to the apps.
#[derive(Clone)]
pub struct Bus {
	connection: Connection,
}

fn lost(error: impl std::fmt::Display) -> Failure {
	failure("failed", format!("the apps' accessibility can't be reached: {error}"))
}

impl Bus {
	/// Connects, and has the apps tell what they show: most do so only once somebody asked for it on this computer. Answers
	/// too whether it had to be asked for now: apps then need a moment.
	pub fn open() -> Result<(Self, bool), Failure> {
		block_on(async {
			let own = std::env::var("DBUS_SESSION_BUS_ADDRESS");
			let own = own.unwrap_or_else(|_| format!("unix:path={}/bus", runtime_folder().display()));
			let session = Builder::address(own.as_str())
				.method_timeout(ANSWER)
				.build()
				.await
				.map_err(lost)?;
			let (name, path) = ("org.a11y.Bus", "/org/a11y/bus");
			let answer = session
				.call_method(Some(name), path, Some(name), "GetAddress", &())
				.await
				.map_err(lost)?;
			let address: String = answer.body().deserialize().map_err(lost)?;
			let properties = Some("org.freedesktop.DBus.Properties");
			let which = ("org.a11y.Status", "IsEnabled");
			let on = session.call_method(Some(name), path, properties, "Get", &which).await;
			let is_on = on
				.ok()
				.and_then(|answer| answer.body().deserialize::<OwnedVariant>().ok())
				.and_then(|value| bool::try_from(value).ok());
			if is_on == Some(false) {
				let on = (which.0, which.1, Variant::from(true));
				session
					.call_method(Some(name), path, properties, "Set", &on)
					.await
					.map_err(lost)?;
			}
			let connection = Builder::address(address.as_str())
				.method_timeout(ANSWER)
				.build()
				.await
				.map_err(lost)?;
			Ok((Bus { connection }, is_on == Some(false)))
		})
	}

	async fn call<A, B>(&self, node: &Node, interface: &str, method: &str, body: &B) -> Option<A>
	where
		A: serde::de::DeserializeOwned + Type,
		B: serde::Serialize + DynamicType,
	{
		let interface = format!("org.a11y.atspi.{interface}");
		let (app, path) = (node.app.as_str(), node.path.as_str());
		let answer = self
			.connection
			.call_method(Some(app), path, Some(interface.as_str()), method, body)
			.await
			.ok()?;
		answer.body().deserialize().ok()
	}

	async fn property(&self, node: &Node, interface: &str, name: &str) -> Option<OwnedVariant> {
		let which = (format!("org.a11y.atspi.{interface}"), name);
		let (app, path) = (node.app.as_str(), node.path.as_str());
		let properties = Some("org.freedesktop.DBus.Properties");
		let answer = self
			.connection
			.call_method(Some(app), path, properties, "Get", &which)
			.await
			.ok()?;
		answer.body().deserialize().ok()
	}

	async fn text_property(&self, node: &Node, interface: &str, name: &str) -> Option<String> {
		String::try_from(self.property(node, interface, name).await?).ok()
	}

	async fn children(&self, node: &Node) -> Vec<Node> {
		let found: Option<Vec<(String, OwnedObjectPath)>> = self.call(node, "Accessible", "GetChildren", &()).await;
		let found = found.unwrap_or_default().into_iter().map(|(app, path)| Node {
			app,
			path: path.to_string(),
		});
		found
			.filter(|child| child.path != NOTHING && !child.app.is_empty())
			.collect()
	}

	async fn said(&self, node: &Node) -> Option<Said> {
		let (role, name, states, at, children) = join5(
			self.call::<u32, _>(node, "Accessible", "GetRole", &()),
			self.text_property(node, "Accessible", "Name"),
			self.call::<Vec<u32>, _>(node, "Accessible", "GetState", &()),
			self.call::<(i32, i32, i32, i32), _>(node, "Component", "GetExtents", &IN_WINDOW),
			self.children(node),
		)
		.await;
		let states = states.unwrap_or_default();
		let half = |at: usize| u64::from(states.get(at).copied().unwrap_or(0));
		Some(Said {
			role: role?,
			name: name.unwrap_or_default(),
			states: half(0) | half(1) << 32,
			at,
			children,
		})
	}

	/// What each of `nodes` says of itself; none for one that is gone.
	pub fn read(&self, nodes: &[Node]) -> Vec<Option<Said>> {
		block_on(join_all(nodes.iter().map(|node| self.said(node))))
	}

	/// The apps on the bus, each by its first element and its process.
	pub fn apps(&self) -> Vec<(Node, u32)> {
		let root = Node {
			app: REGISTRY.into(),
			path: ROOT.into(),
		};
		block_on(async {
			let apps = self.children(&root).await;
			let mut known: HashMap<&str, u32> = HashMap::new();
			let processes = join_all(apps.iter().map(|app| async {
				let (name, path) = ("org.freedesktop.DBus", "/org/freedesktop/DBus");
				let method = "GetConnectionUnixProcessID";
				let asked = self
					.connection
					.call_method(Some(name), path, Some(name), method, &app.app);
				asked.await.ok()?.body().deserialize::<u32>().ok()
			}))
			.await;
			for (app, process) in apps.iter().zip(processes) {
				known.insert(&app.app, process.unwrap_or(0));
			}
			apps.iter().map(|app| (app.clone(), known[app.app.as_str()])).collect()
		})
	}

	/// Whether the bus still answers.
	pub fn is_alive(&self) -> bool {
		let name = "org.freedesktop.DBus";
		let asked = self
			.connection
			.call_method(Some(name), "/org/freedesktop/DBus", Some(name), "GetId", &());
		block_on(asked).is_ok()
	}

	/// The windows of an app, each with its name and its size.
	pub fn frames(&self, app: &Node) -> Vec<(Node, Said)> {
		let children = block_on(self.children(app));
		let said = self.read(&children);
		children
			.into_iter()
			.zip(said)
			.filter_map(|(node, said)| Some((node, said?)))
			.collect()
	}

	/// Which kit an app is made with: `Chromium`, `Qt`, `GTK`.
	pub fn toolkit(&self, app: &Node) -> String {
		let own = Node {
			app: app.app.clone(),
			path: ROOT.into(),
		};
		block_on(self.text_property(&own, "Application", "ToolkitName")).unwrap_or_default()
	}

	/// Asks an element for its attributes: Chromium has its pages tell what they show once somebody does.
	pub fn attributes(&self, node: &Node) -> HashMap<String, String> {
		block_on(self.call(node, "Accessible", "GetAttributes", &())).unwrap_or_default()
	}

	/// What each of `nodes` holds as text, the first `most` characters.
	pub fn texts(&self, nodes: &[Node], most: i32) -> Vec<Option<String>> {
		block_on(join_all(nodes.iter().map(|node| async move {
			let count = self.property(node, "Text", "CharacterCount").await?;
			let count = i32::try_from(count).ok()?.min(most);
			if count <= 0 {
				return Some(String::new());
			}
			self.call::<String, _>(node, "Text", "GetText", &(0, count)).await
		})))
	}

	/// The number each of `nodes` stands for: a slider's, a scroll bar's.
	pub fn numbers(&self, nodes: &[Node]) -> Vec<Option<f64>> {
		block_on(join_all(nodes.iter().map(|node| async move {
			f64::try_from(self.property(node, "Value", "CurrentValue").await?).ok()
		})))
	}

	/// The least and the most a number may be.
	pub fn bounds(&self, node: &Node) -> Option<(f64, f64)> {
		let (least, most) = block_on(join(
			self.property(node, "Value", "MinimumValue"),
			self.property(node, "Value", "MaximumValue"),
		));
		Some((f64::try_from(least?).ok()?, f64::try_from(most?).ok()?))
	}

	/// Sets the number an element stands for; answers whether it took it.
	pub fn set_number(&self, node: &Node, number: f64) -> bool {
		let which = ("org.a11y.atspi.Value", "CurrentValue", Variant::from(number));
		let set = self.connection.call_method(
			Some(node.app.as_str()),
			node.path.as_str(),
			Some("org.freedesktop.DBus.Properties"),
			"Set",
			&which,
		);
		block_on(set).is_ok()
	}

	/// The names of what can be done with an element, in its order.
	pub fn actions(&self, node: &Node) -> Vec<String> {
		block_on(async {
			let count = self.property(node, "Action", "NActions").await;
			let count = count
				.and_then(|count| i32::try_from(count).ok())
				.unwrap_or(0)
				.clamp(0, 40);
			let names =
				(0..count).map(|at| async move { self.call::<String, _>(node, "Action", "GetName", &at).await });
			join_all(names)
				.await
				.into_iter()
				.map(Option::unwrap_or_default)
				.collect()
		})
	}

	/// Does the action with this number; answers whether the element says it did, or nothing where it said nothing.
	pub fn act(&self, node: &Node, action: i32) -> Option<bool> {
		block_on(self.call(node, "Action", "DoAction", &action))
	}

	/// Gives an element the focus of its window.
	pub fn focus(&self, node: &Node) -> bool {
		block_on(self.call(node, "Component", "GrabFocus", &())).unwrap_or(false)
	}

	/// Puts `text` in place of what a field holds; none where it is no such field.
	pub fn set_text(&self, node: &Node, text: &str) -> Option<bool> {
		block_on(self.call(node, "EditableText", "SetTextContents", &text))
	}

	/// Puts `text` into a field at character `at`; none where it is no such field.
	pub fn insert(&self, node: &Node, at: i32, text: &str) -> Option<bool> {
		let count = text.chars().count() as i32;
		block_on(self.call(node, "EditableText", "InsertText", &(at, text, count)))
	}

	/// Where the caret is in a field.
	pub fn caret(&self, node: &Node) -> Option<i32> {
		block_on(async { i32::try_from(self.property(node, "Text", "CaretOffset").await?).ok() })
	}

	/// Chooses the child with this number in a list; answers whether it took it.
	pub fn select(&self, list: &Node, child: i32) -> bool {
		block_on(self.call(list, "Selection", "SelectChild", &child)).unwrap_or(false)
	}

	/// Scrolls until an element is at a place of its window; answers whether its app can.
	pub fn scroll_to(&self, node: &Node, (x, y): (i32, i32)) -> bool {
		block_on(self.call(node, "Component", "ScrollToPoint", &(IN_WINDOW, x, y))).unwrap_or(false)
	}
}
