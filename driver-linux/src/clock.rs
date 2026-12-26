//! The computer's clock in microseconds, the one Hyprland says by when a picture came.

/// The time now.
pub fn micros() -> u64 {
	let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
	unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
	now.tv_sec as u64 * 1_000_000 + now.tv_nsec as u64 / 1000
}
