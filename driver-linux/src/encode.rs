//! Video by the processor (OpenH264, built into this driver), so that no graphics card and no package has to be there. One
//! picture in, the same picture out: no picture refers to a later one and nothing waits for the next.

use std::ffi::{c_int, c_void};
use std::ptr::null_mut;

use openh264_sys2::*;

/// A codec, by the name viewers ask for it and its number in a picture's header.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Codec {
	H264 = 1,
}

impl Codec {
	pub fn named(name: &str) -> Option<Self> {
		(name == "h264").then_some(Codec::H264)
	}

	pub fn name(self) -> &'static str {
		"h264"
	}
}

/// The pictures per second the encoder is told to expect.
const PICTURES: f32 = 60.0;

/// The most pixels the encoder takes: what H.264's level 5.2 holds.
pub const MOST_PIXELS: usize = 36_864 * 256;

/// The most threads that encode one picture: more win nothing.
const THREADS: usize = 8;

/// An encoder at work.
pub struct Encoder {
	raw: *mut ISVCEncoder,
	width: usize,
	height: usize,
	/// The picture's colours, as the encoder takes them: all of one, then all of the other.
	colours: Vec<u8>,
}

unsafe impl Send for Encoder {}

/// Calls a function of the encoder; answers whether it did it.
macro_rules! call {
	($raw:expr, $name:ident $(, $argument:expr)*) => {{
		let raw = $raw;
		match unsafe { (**raw).$name } {
			Some(function) => (unsafe { function(raw $(, $argument)*) }) == 0,
			None => false,
		}
	}};
}

impl Encoder {
	/// Starts an encoder for `width` by `height` pixels and `rate` bits per second.
	pub fn start(_: Codec, (width, height): (usize, usize), rate: u32) -> Result<Self, String> {
		let mut raw = null_mut();
		if unsafe { source::APILoader::WelsCreateSVCEncoder(&mut raw) } != 0 || raw.is_null() {
			return Err("OpenH264 does not start".into());
		}
		// Owned from here on: whatever fails, it is given back.
		let encoder = Encoder {
			raw,
			width,
			height,
			colours: vec![0; width * height / 2],
		};
		let mut quiet = WELS_LOG_QUIET;
		call!(
			raw,
			SetOption,
			ENCODER_OPTION_TRACE_LEVEL,
			(&raw mut quiet).cast::<c_void>()
		);
		let mut about = SEncParamExt::default();
		call!(raw, GetDefaultParams, &mut about);
		about.iUsageType = SCREEN_CONTENT_REAL_TIME;
		about.iPicWidth = width as c_int;
		about.iPicHeight = height as c_int;
		about.iTargetBitrate = rate as c_int;
		about.iMaxBitrate = UNSPECIFIED_BIT_RATE as c_int;
		about.iRCMode = RC_BITRATE_MODE;
		about.fMaxFrameRate = PICTURES;
		about.iTemporalLayerNum = 1;
		about.iSpatialLayerNum = 1;
		// Fast over small: a picture late is worse than one with a few more bits.
		about.iComplexityMode = LOW_COMPLEXITY;
		// Key frames come when they are asked for.
		about.uiIntraPeriod = 0;
		about.iNumRefFrame = 1;
		about.eSpsPpsIdStrategy = CONSTANT_ID;
		about.iEntropyCodingModeFlag = 1;
		about.bEnableFrameSkip = true;
		about.bEnableLongTermReference = false;
		// Its pictures of a screen need it.
		about.bEnableSceneChangeDetect = true;
		about.bEnableBackgroundDetection = false;
		about.bEnableAdaptiveQuant = false;
		about.bEnableDenoise = false;
		let threads = std::thread::available_parallelism().map_or(1, |count| count.get() / 2);
		let threads = threads.clamp(1, THREADS);
		about.iMultipleThreadIdc = threads as u16;
		let layer = &mut about.sSpatialLayers[0];
		layer.iVideoWidth = width as c_int;
		layer.iVideoHeight = height as c_int;
		layer.fFrameRate = PICTURES;
		layer.iSpatialBitrate = rate as c_int;
		layer.iMaxSpatialBitrate = UNSPECIFIED_BIT_RATE as c_int;
		layer.uiProfileIdc = PRO_HIGH;
		layer.uiLevelIdc = LEVEL_5_2;
		layer.sSliceArgument.uiSliceMode = SM_FIXEDSLCNUM_SLICE;
		layer.sSliceArgument.uiSliceNum = threads as u32;
		// BT.709 in video's range; stills are sRGB, and the video has to say the same, or the two differ in colour where they
		// meet.
		layer.bVideoSignalTypePresent = true;
		layer.uiVideoFormat = VF_UNDEF as u8;
		layer.bFullRange = false;
		layer.bColorDescriptionPresent = true;
		layer.uiColorPrimaries = CP_BT709 as u8;
		layer.uiTransferCharacteristics = TRC_IEC61966_2_1 as u8;
		layer.uiColorMatrix = CM_BT709 as u8;
		if !call!(raw, InitializeExt, &about) {
			return Err(format!("OpenH264 takes no pictures of {width} by {height}"));
		}
		Ok(encoder)
	}

	/// Changes the bits per second it aims for.
	pub fn set_rate(&self, rate: u32) {
		let mut about = SBitrateInfo {
			iLayer: SPATIAL_LAYER_ALL,
			iBitrate: rate as c_int,
		};
		call!(
			self.raw,
			SetOption,
			ENCODER_OPTION_BITRATE,
			(&raw mut about).cast::<c_void>()
		);
	}

	/// Encodes `frame`, a picture in NV12 taken at `time` microseconds, as a key frame with `key`: its Annex B bytes, or
	/// nothing when the encoder left it out to keep its rate.
	pub fn encode(&mut self, frame: &[u8], time: u64, key: bool) -> Result<Option<Vec<u8>>, String> {
		let (bright, mixed) = frame.split_at(self.width * self.height);
		let (blue, red) = self.colours.split_at_mut(self.width * self.height / 4);
		for ((pair, blue), red) in mixed.as_chunks::<2>().0.iter().zip(&mut *blue).zip(&mut *red) {
			[*blue, *red] = *pair;
		}
		if key {
			call!(self.raw, ForceIntraFrame, true);
		}
		let half = (self.width / 2) as c_int;
		let picture = SSourcePicture {
			iColorFormat: videoFormatI420,
			iStride: [self.width as c_int, half, half, 0],
			// The encoder only reads them.
			pData: [
				bright.as_ptr().cast_mut(),
				blue.as_mut_ptr(),
				red.as_mut_ptr(),
				null_mut(),
			],
			iPicWidth: self.width as c_int,
			iPicHeight: self.height as c_int,
			uiTimeStamp: (time / 1000) as i64,
			..Default::default()
		};
		let mut coded = SFrameBSInfo::default();
		if !call!(self.raw, EncodeFrame, &picture, &mut coded) {
			return Err("the picture could not be encoded".into());
		}
		let mut data = Vec::with_capacity(coded.iFrameSizeInBytes.max(0) as usize);
		for layer in &coded.sLayerInfo[..coded.iLayerNum.max(0) as usize] {
			unsafe {
				let units = std::slice::from_raw_parts(layer.pNalLengthInByte, layer.iNalCount.max(0) as usize);
				let length = units.iter().map(|length| *length as usize).sum();
				data.extend_from_slice(std::slice::from_raw_parts(layer.pBsBuf, length));
			}
		}
		Ok(Some(data).filter(|data| !data.is_empty() && coded.eFrameType != videoFrameTypeSkip))
	}
}

impl Drop for Encoder {
	fn drop(&mut self) {
		call!(self.raw, Uninitialize);
		unsafe { source::APILoader::WelsDestroySVCEncoder(self.raw) };
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// The kinds of the units in Annex B `data`.
	fn units(data: &[u8]) -> Vec<u8> {
		let starts = data.windows(4).filter(|bytes| bytes[..3] == [0, 0, 1]);
		starts.map(|bytes| bytes[3] & 0x1f).collect()
	}

	#[test]
	fn a_key_frame_brings_its_parameters_and_comes_when_asked_for() {
		let (width, height) = (640, 360);
		let mut encoder = Encoder::start(Codec::H264, (width, height), 5_000_000).unwrap();
		let mut frame = vec![128; width * height * 3 / 2];
		let first = encoder.encode(&frame, 0, true).unwrap().unwrap();
		assert_eq!(units(&first)[..2], [7, 8], "the parameter sets first");
		assert!(units(&first).contains(&5));
		frame[..width * 20].fill(40);
		let second = encoder.encode(&frame, 16_000, false).unwrap().unwrap();
		assert!(units(&second).iter().all(|kind| *kind == 1), "{:?}", units(&second));
		let third = encoder.encode(&frame, 32_000, true).unwrap().unwrap();
		assert!(units(&third).contains(&5) && units(&third).contains(&7));
	}

	#[test]
	fn the_largest_picture_is_taken() {
		assert!(Encoder::start(Codec::H264, (4096, 2304), 5_000_000).is_ok());
		assert_eq!(4096 * 2304, MOST_PIXELS);
	}
}
