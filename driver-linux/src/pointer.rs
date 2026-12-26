//! Where the pointer is on a display, for viewers whose fingers move one of their own. Hyprland does not say what it looks
//! like: it counts as an arrow.

use crate::hypr;
use crate::queue::Area;

/// Where the pointer is on the desktop, in points.
pub fn place() -> Option<(f64, f64)> {
	let at = hypr::json("cursorpos").ok()?;
	Some((at["x"].as_f64()?, at["y"].as_f64()?))
}

/// The pointer's place over `area`, 0 to 65535 each way, and its shape; nothing while it is elsewhere.
pub fn look(area: &Area) -> Option<([u16; 2], &'static str)> {
	let (x, y) = place()?;
	let part = |at: f64, from: i32, to: i32| {
		let part = (at - f64::from(from)) / f64::from((to - from - 1).max(1));
		(0.0..=1.01)
			.contains(&part)
			.then(|| (part * 65535.0).round().min(65535.0) as u16)
	};
	Some(([part(x, area[0], area[2])?, part(y, area[1], area[3])?], "arrow"))
}
