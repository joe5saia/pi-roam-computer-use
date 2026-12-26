//! Pictures from Hyprland (ext-image-copy-capture): of a display with its pointer, or of one window, covered or not. Each
//! has a connection of its own, so that nobody waits for another's.

use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
	ext_foreign_toplevel_handle_v1::{self, ExtForeignToplevelHandleV1},
	ext_foreign_toplevel_list_v1::{self, ExtForeignToplevelListV1},
};
use wayland_protocols::ext::image_capture_source::v1::client::{
	ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
	ext_image_capture_source_v1::ExtImageCaptureSourceV1,
	ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
	ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1},
	ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
	ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
};

use crate::changes::{Rect, differing};
use crate::hypr;
use crate::pixels::Pixels;
use crate::wire::{Failure, failure};

/// What of the desktop is pictured.
pub enum What<'a> {
	/// A display, by its name.
	Display(&'a str),
	/// A window, by the number Hyprland gives it for good.
	Window(&'a str),
}

/// What the events said.
#[derive(Default)]
struct Heard {
	outputs: Vec<(wl_output::WlOutput, String)>,
	windows: Vec<(ExtForeignToplevelHandleV1, String)>,
	size: (u32, u32),
	formats: Vec<wl_shm::Format>,
	/// The size and formats are said whole.
	is_told: bool,
	/// Nothing more comes of this source.
	is_over: bool,
	frame: Frame,
	/// When the newest picture was made, by the computer's clock in microseconds.
	at: u64,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Frame {
	#[default]
	None,
	Asked,
	Ready,
	Failed,
}

/// The memory Hyprland writes a picture to.
struct Memory {
	bytes: NonNull<u8>,
	length: usize,
	buffer: wl_buffer::WlBuffer,
	format: wl_shm::Format,
	size: (u32, u32),
	_file: OwnedFd,
}

unsafe impl Send for Memory {}

impl Drop for Memory {
	fn drop(&mut self) {
		self.buffer.destroy();
		unsafe { libc::munmap(self.bytes.as_ptr().cast(), self.length) };
	}
}

impl Memory {
	fn read(&self) -> &[u8] {
		unsafe { std::slice::from_raw_parts(self.bytes.as_ptr(), self.length) }
	}
}

/// Why there is no new picture.
pub enum Missing {
	/// Nothing changed in the time given.
	Quiet,
	/// The source is another now, or gone.
	Lost,
}

/// A source being pictured.
pub struct Grab {
	queue: EventQueue<Heard>,
	heard: Heard,
	shm: wl_shm::WlShm,
	session: ExtImageCopyCaptureSessionV1,
	frame: Option<ExtImageCopyCaptureFrameV1>,
	memory: Memory,
	/// The newest picture.
	pub shown: Pixels,
	/// When it came, by the computer's clock in microseconds.
	pub at: u64,
	/// Nothing has come yet: the first picture is new everywhere.
	is_first: bool,
}

/// How long Hyprland may take to say what it offers.
const OFFERS: Duration = Duration::from_secs(3);

fn lost(why: impl std::fmt::Display) -> Failure {
	failure("failed", format!("Hyprland gives no picture: {why}"))
}

/// A connection to Hyprland, and what it offers.
pub fn connect<State>() -> Result<(Connection, GlobalList, EventQueue<State>), Failure>
where
	State: Dispatch<wl_registry::WlRegistry, GlobalListContents> + 'static,
{
	let session = hypr::session()?;
	let stream = std::os::unix::net::UnixStream::connect(&session.wayland).map_err(lost)?;
	let connection = Connection::from_socket(stream).map_err(lost)?;
	let (globals, queue) = registry_queue_init::<State>(&connection).map_err(lost)?;
	Ok((connection, globals, queue))
}

/// Waits up to `patience` for events of `queue` and hands them to `state`; answers whether the connection still stands.
pub fn attend<State: 'static>(queue: &mut EventQueue<State>, state: &mut State, patience: Duration) -> bool {
	match queue.dispatch_pending(state) {
		Ok(0) => {}
		Ok(_) => return true,
		Err(_) => return false,
	}
	if queue.flush().is_err() {
		return false;
	}
	let Some(guard) = queue.prepare_read() else {
		return queue.dispatch_pending(state).is_ok();
	};
	let mut poll = libc::pollfd {
		fd: guard.connection_fd().as_raw_fd(),
		events: libc::POLLIN,
		revents: 0,
	};
	// Rounded up: a wait of less than a millisecond is one.
	let most = patience.as_micros().div_ceil(1000).min(60_000) as i32;
	if unsafe { libc::poll(&mut poll, 1, most) } <= 0 {
		return true;
	}
	guard.read().is_ok() && queue.dispatch_pending(state).is_ok()
}

impl Grab {
	/// Starts picturing `what`, the pointer in it with `pointer`.
	pub fn start(what: &What, pointer: bool) -> Result<Self, Failure> {
		let (_, globals, mut queue) = connect::<Heard>()?;
		let handle = queue.handle();
		let mut heard = Heard::default();
		let shm: wl_shm::WlShm = globals.bind(&handle, 1..=1, ()).map_err(lost)?;
		let manager: ExtImageCopyCaptureManagerV1 = globals.bind(&handle, 1..=1, ()).map_err(lost)?;
		let source: ExtImageCaptureSourceV1 = match what {
			What::Display(name) => {
				for global in globals.contents().clone_list() {
					if global.interface == wl_output::WlOutput::interface().name && global.version >= 4 {
						let output = globals.registry().bind(global.name, 4, &handle, ());
						heard.outputs.push((output, String::new()));
					}
				}
				let sources: ExtOutputImageCaptureSourceManagerV1 = globals.bind(&handle, 1..=1, ()).map_err(lost)?;
				queue.roundtrip(&mut heard).map_err(lost)?;
				let output = heard.outputs.iter().find(|(_, own)| own == name);
				let (output, _) = output.ok_or_else(|| failure("no_display", "the display is gone"))?;
				sources.create_source(output, &handle, ())
			}
			What::Window(number) => {
				let _list: ExtForeignToplevelListV1 = globals.bind(&handle, 1..=1, ()).map_err(lost)?;
				let sources: ExtForeignToplevelImageCaptureSourceManagerV1 =
					globals.bind(&handle, 1..=1, ()).map_err(lost)?;
				queue.roundtrip(&mut heard).map_err(lost)?;
				let window = heard.windows.iter().find(|(_, own)| own == number);
				let (window, _) = window.ok_or_else(|| failure("no_window", "the window is gone"))?;
				sources.create_source(window, &handle, ())
			}
		};
		let options = if pointer {
			Options::PaintCursors
		} else {
			Options::empty()
		};
		let session = manager.create_session(&source, options, &handle, ());
		let deadline = Instant::now() + OFFERS;
		while !heard.is_told {
			if heard.is_over || Instant::now() > deadline || !attend(&mut queue, &mut heard, OFFERS) {
				return Err(lost("it can't be captured now"));
			}
		}
		let memory = memory(&shm, &handle, &heard)?;
		let (width, height) = memory.size;
		Ok(Grab {
			queue,
			heard,
			shm,
			session,
			frame: None,
			memory,
			shown: Pixels::new(width as usize, height as usize),
			at: 0,
			is_first: true,
		})
	}

	/// Asks for the next picture, unless it is asked for.
	fn ask(&mut self) -> Result<(), Failure> {
		if self.heard.frame == Frame::Asked {
			return Ok(());
		}
		if (self.heard.size, true) != (self.memory.size, self.heard.formats.contains(&self.memory.format)) {
			self.memory = memory(&self.shm, &self.queue.handle(), &self.heard)?;
			let (width, height) = self.memory.size;
			self.shown = Pixels::new(width as usize, height as usize);
			self.is_first = true;
		}
		if let Some(last) = self.frame.take() {
			last.destroy();
		}
		let frame = self.session.create_frame(&self.queue.handle(), ());
		frame.attach_buffer(&self.memory.buffer);
		frame.damage_buffer(0, 0, self.memory.size.0 as i32, self.memory.size.1 as i32);
		frame.capture();
		self.frame = Some(frame);
		self.heard.frame = Frame::Asked;
		Ok(())
	}

	/// Waits up to `patience` for the next picture; answers where it is new.
	pub fn next(&mut self, patience: Duration) -> Result<Vec<Rect>, Missing> {
		let size = self.memory.size;
		self.ask().map_err(|_| Missing::Lost)?;
		// The picture starts over at another size: who shares it has to know.
		if self.memory.size != size {
			return Err(Missing::Lost);
		}
		let deadline = Instant::now() + patience;
		loop {
			if self.heard.is_over || self.heard.frame == Frame::Failed {
				self.heard.frame = Frame::None;
				return Err(Missing::Lost);
			}
			if self.heard.frame == Frame::Ready {
				self.heard.frame = Frame::None;
				self.at = self.at.max(self.heard.at);
				return Ok(self.take());
			}
			let left = deadline.saturating_duration_since(Instant::now());
			if left.is_zero() {
				return Err(Missing::Quiet);
			}
			if !attend(&mut self.queue, &mut self.heard, left) {
				return Err(Missing::Lost);
			}
		}
	}

	/// Takes over what is new in the picture that came: Hyprland does not say where, so all of it is compared.
	fn take(&mut self) -> Vec<Rect> {
		let own;
		let new = match plain(self.memory.format) {
			Some(convert) => {
				own = self
					.memory
					.read()
					.as_chunks::<4>()
					.0
					.iter()
					.flat_map(|pixel| convert(u32::from_le_bytes(*pixel)))
					.collect::<Vec<u8>>();
				&own[..]
			}
			None => self.memory.read(),
		};
		let whole = self.shown.whole();
		let places = if std::mem::take(&mut self.is_first) {
			vec![whole]
		} else {
			differing(new, &self.shown.bytes, self.shown.width * 4, &[whole])
		};
		let stride = self.shown.width * 4;
		for place in &places {
			for row in place.top as usize..place.bottom as usize {
				let from = row * stride + place.left as usize * 4;
				let to = from + place.width() as usize * 4;
				self.shown.bytes[from..to].copy_from_slice(&new[from..to]);
			}
		}
		places
	}
}

impl Drop for Grab {
	fn drop(&mut self) {
		if let Some(frame) = self.frame.take() {
			frame.destroy();
		}
		self.session.destroy();
		let _ = self.queue.flush();
	}
}

/// How a pixel of `format` becomes blue, green, red and nothing; none where it is that already.
fn plain(format: wl_shm::Format) -> Option<fn(u32) -> [u8; 4]> {
	// Of 10 bits the upper 8.
	match format {
		wl_shm::Format::Xbgr8888 | wl_shm::Format::Abgr8888 => Some(|pixel| {
			let [red, green, blue, _] = pixel.to_le_bytes();
			[blue, green, red, 0]
		}),
		wl_shm::Format::Xbgr2101010 | wl_shm::Format::Abgr2101010 => {
			Some(|pixel| [(pixel >> 22) as u8, (pixel >> 12) as u8, (pixel >> 2) as u8, 0])
		}
		wl_shm::Format::Xrgb2101010 | wl_shm::Format::Argb2101010 => {
			Some(|pixel| [(pixel >> 2) as u8, (pixel >> 12) as u8, (pixel >> 22) as u8, 0])
		}
		_ => None,
	}
}

/// The formats this driver reads, the quickest first.
const FORMATS: [wl_shm::Format; 8] = [
	wl_shm::Format::Xrgb8888,
	wl_shm::Format::Argb8888,
	wl_shm::Format::Xbgr8888,
	wl_shm::Format::Abgr8888,
	wl_shm::Format::Xbgr2101010,
	wl_shm::Format::Abgr2101010,
	wl_shm::Format::Xrgb2101010,
	wl_shm::Format::Argb2101010,
];

/// Memory for a picture as Hyprland offers it now.
fn memory(shm: &wl_shm::WlShm, handle: &QueueHandle<Heard>, heard: &Heard) -> Result<Memory, Failure> {
	let format = FORMATS.into_iter().find(|format| heard.formats.contains(format));
	let format = format.ok_or_else(|| {
		lost(format!(
			"its pixels are {:?}, which this driver can't read",
			heard.formats
		))
	})?;
	let (width, height) = heard.size;
	let length = width as usize * height as usize * 4;
	if length == 0 || length > 1 << 30 {
		return Err(lost(format!("it is {width} by {height}")));
	}
	unsafe {
		let file = libc::memfd_create(c"computer-use".as_ptr(), libc::MFD_CLOEXEC);
		if file < 0 {
			return Err(lost(std::io::Error::last_os_error()));
		}
		let file = OwnedFd::from_raw_fd(file);
		if libc::ftruncate(file.as_raw_fd(), length as i64) != 0 {
			return Err(lost(std::io::Error::last_os_error()));
		}
		let (may, shared) = (libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED);
		let bytes = libc::mmap(std::ptr::null_mut(), length, may, shared, file.as_raw_fd(), 0);
		let bytes = NonNull::new(bytes.cast::<u8>()).filter(|_| bytes != libc::MAP_FAILED);
		let bytes = bytes.ok_or_else(|| lost(std::io::Error::last_os_error()))?;
		let pool = shm.create_pool(file.as_fd(), length as i32, handle, ());
		let buffer = pool.create_buffer(0, width as i32, height as i32, width as i32 * 4, format, handle, ());
		pool.destroy();
		Ok(Memory {
			bytes,
			length,
			buffer,
			format,
			size: heard.size,
			_file: file,
		})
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

impl Dispatch<wl_output::WlOutput, ()> for Heard {
	fn event(
		heard: &mut Self,
		output: &wl_output::WlOutput,
		event: wl_output::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		if let wl_output::Event::Name { name } = event
			&& let Some(own) = heard.outputs.iter_mut().find(|(own, _)| own == output)
		{
			own.1 = name;
		}
	}
}

impl Dispatch<ExtForeignToplevelListV1, ()> for Heard {
	fn event(
		heard: &mut Self,
		_: &ExtForeignToplevelListV1,
		event: ext_foreign_toplevel_list_v1::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
			heard.windows.push((toplevel, String::new()));
		}
	}

	event_created_child!(Heard, ExtForeignToplevelListV1, [
		ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ()),
	]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for Heard {
	fn event(
		heard: &mut Self,
		window: &ExtForeignToplevelHandleV1,
		event: ext_foreign_toplevel_handle_v1::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		if let ext_foreign_toplevel_handle_v1::Event::Identifier { identifier } = event
			&& let Some(own) = heard.windows.iter_mut().find(|(own, _)| own == window)
		{
			own.1 = identifier;
		}
	}
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for Heard {
	fn event(
		heard: &mut Self,
		_: &ExtImageCopyCaptureSessionV1,
		event: ext_image_copy_capture_session_v1::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		use ext_image_copy_capture_session_v1::Event;
		match event {
			Event::BufferSize { width, height } => heard.size = (width, height),
			Event::ShmFormat { format } => {
				// Said anew with each change.
				if heard.is_told {
					heard.formats.clear();
					heard.is_told = false;
				}
				if let WEnum::Value(format) = format {
					heard.formats.push(format);
				}
			}
			Event::Done => heard.is_told = true,
			Event::Stopped => heard.is_over = true,
			_ => {}
		}
	}
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for Heard {
	fn event(
		heard: &mut Self,
		_: &ExtImageCopyCaptureFrameV1,
		event: ext_image_copy_capture_frame_v1::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		use ext_image_copy_capture_frame_v1::Event;
		match event {
			Event::PresentationTime {
				tv_sec_hi,
				tv_sec_lo,
				tv_nsec,
			} => {
				let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
				heard.at = seconds * 1_000_000 + u64::from(tv_nsec) / 1000;
			}
			Event::Ready => heard.frame = Frame::Ready,
			Event::Failed { .. } => heard.frame = Frame::Failed,
			_ => {}
		}
	}
}

delegate_noop!(Heard: ignore wl_shm::WlShm);
delegate_noop!(Heard: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Heard: ignore wl_buffer::WlBuffer);
delegate_noop!(Heard: ignore ExtImageCopyCaptureManagerV1);
delegate_noop!(Heard: ignore ExtImageCaptureSourceV1);
delegate_noop!(Heard: ignore ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Heard: ignore ExtForeignToplevelImageCaptureSourceManagerV1);

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_format_becomes_blue_green_red() {
		let read = |format, pixel| plain(format).unwrap()(pixel);
		assert_eq!(read(wl_shm::Format::Xbgr8888, 0xff33_2211), [0x33, 0x22, 0x11, 0]);
		let ten = |red: u32, green: u32, blue: u32| red | green << 10 | blue << 20;
		assert_eq!(read(wl_shm::Format::Xbgr2101010, ten(1023, 512, 4)), [1, 128, 255, 0]);
		assert_eq!(read(wl_shm::Format::Xrgb2101010, ten(4, 512, 1023)), [1, 128, 255, 0]);
	}
}
