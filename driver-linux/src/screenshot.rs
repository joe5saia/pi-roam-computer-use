//! Pictures of single windows, also of covered ones and those of other workspaces, as Hyprland draws them: never of the
//! whole screen.

use std::time::{Duration, Instant};

use serde_json::json;

use crate::apps::{Frame, Target, Window, again, target};
use crate::changes::Rect;
use crate::grab::{Grab, Missing, What};
use crate::pixels::{Pixels, Scaler};
use crate::png::png;
use crate::system::desktop_shown;
use crate::turn;
use crate::wire::{Answer, Failure, Request, failure, fields};

/// The longest edge a model takes without scaling a picture down itself.
const LONGEST_EDGE: u32 = 1568;

/// The `screenshot` request.
pub fn screenshot(request: &Request) -> Result<Answer, Failure> {
	picture(&target(request)?, request)
}

/// A picture of a target's window as PNG, one pixel per point unless that is too large; of `region`, sharper.
pub fn picture(target: &Target, request: &Request) -> Result<Answer, Failure> {
	let window = &again(target)?;
	let whole = window.whole();
	let part = match request.region.as_deref() {
		None => whole,
		Some(&[x, y, width, height]) => Frame { x, y, width, height }.inside(&whole),
		Some(_) => return Err(failure("bad_request", "a region is x, y, width, height")),
	};
	if part.width < 1.0 || part.height < 1.0 {
		return Err(failure("bad_request", "the region is outside the window"));
	}
	let shown = print(window)?;
	let dense = shown.width as f64 / whole.width.max(1.0);
	let most = f64::from(request.size.unwrap_or(LONGEST_EDGE).clamp(64, 4096));
	// A part of a window is asked for to see it better: as sharp as the screen.
	let sharpest = if request.region.is_none() && request.size.is_none() {
		1.0
	} else {
		dense
	};
	let scale = sharpest.min(most / part.width.max(part.height));
	let cut = shown.part(&pixels(&part, dense, &shown));
	let size = [part.width, part.height].map(|points| ((points * scale).round() as usize).max(1));
	// Never larger than what there is.
	let size = (size[0].min(cut.width), size[1].min(cut.height));
	let mut scaled = Pixels::new(size.0, size.1);
	let all = scaled.whole();
	Scaler::new((cut.width, cut.height), size).scale(&cut, &mut scaled, &all);
	let described = json!({
		"window": window.fields(), "mimeType": "image/png", "width": size.0, "height": size.1,
		"region": part.numbers(), "pixelsPerPoint": size.0 as f64 / part.width,
	});
	Ok(Answer {
		fields: fields(described),
		bytes: Some(png(&scaled)?),
	})
}

/// The pixels of `picture` that show `part` of a window, `dense` pixels to a point.
fn pixels(part: &Frame, dense: f64, picture: &Pixels) -> Rect {
	let edge = |points: f64, most: usize| (points * dense).round().clamp(0.0, most as f64) as i32;
	let (left, top) = (edge(part.x, picture.width - 1), edge(part.y, picture.height - 1));
	let right = edge(part.x + part.width, picture.width).max(left + 1);
	let bottom = edge(part.y + part.height, picture.height).max(top + 1);
	Rect::new(left, top, right, bottom)
}

/// How long Hyprland may take to draw a window.
const DRAWS: Duration = Duration::from_secs(4);

/// The whole window, as it looks now.
fn print(window: &Window) -> Result<Pixels, Failure> {
	let mut grab = Grab::start(&What::Window(&window.stable), false)?;
	let deadline = Instant::now() + DRAWS;
	loop {
		turn::go_on()?;
		match grab.next(Duration::from_millis(100)) {
			Ok(_) => return Ok(std::mem::take(&mut grab.shown)),
			Err(Missing::Quiet) if Instant::now() < deadline => {}
			Err(Missing::Quiet) => {
				let why = "Hyprland gave no picture of this window: its display may be off.";
				return Err(failure("failed", why));
			}
			Err(Missing::Lost) if Instant::now() < deadline => {
				std::thread::sleep(Duration::from_millis(50));
				grab = Grab::start(&What::Window(&window.stable), false)?;
			}
			Err(Missing::Lost) => return Err(failure("failed", "Hyprland gave no picture of this window")),
		}
	}
}

/// Has an app on a workspace that is not shown bring its window up to date: many draw, and say what they show, only as often
/// as Hyprland asks them for a picture, and it asks for none of such a window but to capture it.
pub fn refresh(target: &Target) {
	if !target.window.on_screen && print(&target.window).is_ok() {
		std::thread::sleep(Duration::from_millis(40));
	}
}

/// The window as it looks now, only to tell whether it changes; nothing where there is no picture of it.
pub fn glance(target: &Target) -> Option<Vec<u8>> {
	let picture = desktop_shown().then(|| print(&target.window).ok());
	picture.flatten().map(|picture| picture.bytes)
}

/// Whether the window looks other than `before` within half a second.
pub fn changes(target: &Target, before: &[u8]) -> bool {
	let deadline = Instant::now() + Duration::from_millis(500);
	loop {
		std::thread::sleep(Duration::from_millis(60));
		if glance(target).is_some_and(|now| now != before) {
			return true;
		}
		if Instant::now() > deadline {
			return false;
		}
	}
}
