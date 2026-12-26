//! Pictures as PNG: a window's for agents, and what stands still on a screen.

use crate::pixels::Pixels;
use crate::wire::{Failure, failure};

/// `picture` as PNG, packed quickly rather than small.
pub fn png(picture: &Pixels) -> Result<Vec<u8>, Failure> {
	let mut bytes = Vec::with_capacity(picture.bytes.len() / 8);
	let mut encoder = png::Encoder::new(&mut bytes, picture.width as u32, picture.height as u32);
	encoder.set_color(png::ColorType::Rgb);
	encoder.set_depth(png::BitDepth::Eight);
	encoder.set_compression(png::Compression::Fast);
	let pixels = picture.bytes.as_chunks::<4>().0;
	let plain: Vec<u8> = pixels
		.iter()
		.flat_map(|[blue, green, red, _]| [*red, *green, *blue])
		.collect();
	encoder
		.write_header()
		.and_then(|mut writer| writer.write_image_data(&plain))
		.map_err(|error| failure("failed", format!("no PNG: {error}")))?;
	Ok(bytes)
}
