//! The displays of this computer, as Hyprland lays them out.

use serde_json::{Value, json};

use crate::hypr;
use crate::queue::Area;

/// A display in use.
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
	/// Its number in answers, Hyprland's own.
	pub id: u32,
	/// Its name to Hyprland: `DP-1`.
	pub output: String,
	/// What a person calls it.
	pub name: String,
	/// Its place on the desktop, in points.
	pub area: Area,
	/// Its size in pixels, as it is seen: turned where it is turned.
	pub size: (i64, i64),
	pub is_main: bool,
	/// It is switched off to save power.
	pub is_asleep: bool,
}

/// The displays in use, first the one with the window in front.
pub fn displays() -> Vec<Display> {
	let mut found: Vec<Display> = hypr::json("monitors")
		.ok()
		.and_then(|all| all.as_array().map(|all| all.iter().filter_map(display).collect()))
		.unwrap_or_default();
	found.sort_by_key(|display| !display.is_main);
	found
}

fn display(about: &Value) -> Option<Display> {
	if about["disabled"] == true || about["mirrorOf"].as_str().is_some_and(|other| other != "none") {
		return None;
	}
	let number = |name: &str| about[name].as_i64();
	let (mut width, mut height) = (number("width")?, number("height")?);
	// 1, 3, 5 and 7 are quarter turns.
	if number("transform")? % 2 == 1 {
		(width, height) = (height, width);
	}
	let scale = about["scale"].as_f64().filter(|scale| *scale > 0.0)?;
	let points = |pixels: i64| (pixels as f64 / scale).round() as i32;
	let (left, top) = (number("x")? as i32, number("y")? as i32);
	let output = about["name"].as_str()?.to_owned();
	let model = about["model"].as_str().unwrap_or("").trim();
	Some(Display {
		id: number("id")?.try_into().ok()?,
		name: if model.is_empty() {
			output.clone()
		} else {
			format!("{model} ({output})")
		},
		output,
		area: [left, top, left + points(width), top + points(height)],
		size: (width, height),
		is_main: about["focused"] == true,
		is_asleep: about["dpmsStatus"] == false,
	})
}

/// Switches the displays on that sleep: a screen that is looked at from afar shows nothing else.
pub fn wake() {
	if displays().iter().any(|display| display.is_asleep) {
		let _ = hypr::run("hl.dispatch(hl.dsp.dpms({ action = \"enable\" }))");
	}
}

/// What the `view` request says of `display`.
pub fn described(display: &Display) -> Value {
	json!({
		"display": display.id, "name": display.name, "width": display.size.0, "height": display.size.1,
		"main": display.is_main,
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_display_is_as_large_as_it_is_seen() {
		let about = json!({ "id": 1, "name": "DP-3", "model": "", "width": 2560, "height": 1440, "x": 1920, "y": -100,
			"scale": 1.25, "transform": 1, "focused": true, "dpmsStatus": true, "disabled": false, "mirrorOf": "none" });
		let found = display(&about).unwrap();
		assert_eq!(found.area, [1920, -100, 1920 + 1152, -100 + 2048]);
		assert_eq!((found.size, found.name.as_str()), ((1440, 2560), "DP-3"));
	}
}
