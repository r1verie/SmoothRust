//! Screen recording: sizes, rates and the clock (pure: host-tested).

pub(crate) type Rt = (i32, i32, i32, i32); // left, top, right, bottom

pub(super) const HZ: i64 = 48_000; // sound: 16-bit stereo at this rate
/// Smaller pictures are refused by some graphics cards' encoders.
const MIN_SIDE: i32 = 160;
const MAX_W: i32 = 4096; // H.264 level 5.2, what Windows' own encoder takes
const MAX_H: i32 = 2304;

/// `r` at least MIN_SIDE a side (grown around its middle) and inside `bounds`.
pub(crate) fn grow(r: Rt, bounds: Rt) -> Rt {
    let side = |a: i32, b: i32, lo: i32, hi: i32| {
        let len = (b - a).max(MIN_SIDE).min(hi - lo);
        let from = (a + (b - a - len) / 2).clamp(lo, hi - len);
        (from, from + len)
    };
    let (l, rr) = side(r.0, r.2, bounds.0, bounds.2);
    let (t, b) = side(r.1, r.3, bounds.1, bounds.3);
    (l, t, rr, b)
}

/// The part of `r` that is in `bounds`.
pub(crate) fn within(r: Rt, bounds: Rt) -> Rt {
    let (l, t) = (r.0.clamp(bounds.0, bounds.2), r.1.clamp(bounds.1, bounds.3));
    (l, t, r.2.clamp(l, bounds.2), r.3.clamp(t, bounds.3))
}

/// The video's size for a region: even sides (H.264 wants them), scaled down when it is over the encoder's limit.
pub(super) fn video_size(w: i32, h: i32) -> (i32, i32) {
    let k = (MAX_W as f64 / w as f64).min(MAX_H as f64 / h as f64).min(1.0);
    let even = |v: i32| ((v as f64 * k) as i32 & !1).max(2);
    (even(w), even(h))
}

/// Bits per second for `fps` pictures of this size: sharp text without huge files.
pub(super) fn bitrate(w: i32, h: i32, fps: i64) -> u32 {
    (w as i64 * h as i64 * fps / 10).clamp(2_000_000, 25_000_000 * fps / 30) as u32
}

const GAP: i64 = 30_000_000; // 3 s

/// Time in the recording, in 100 ns. A gap (the computer slept) is left out: nobody wants hours of a still picture.
#[derive(Default)]
pub(crate) struct Clock {
    last: i64,
    now: i64,
}

impl Clock {
    /// `real`: time since the start as the system counts it. Returns the time in the recording.
    pub(crate) fn tick(&mut self, real: i64) -> i64 {
        let d = real - self.last;
        self.last = real;
        if (0..GAP).contains(&d) {
            self.now += d;
        }
        self.now
    }

    /// The time until `real` is not in the recording: it is paused.
    pub(crate) fn skip(&mut self, real: i64) {
        self.last = real;
    }
}

/// Windows delivers no sound while nothing plays, so the hole is filled with silence: how many sound frames to add at
/// time `now` (100 ns) when `written` are there. A short lag is only what is still on its way.
pub(crate) fn silence(now: i64, written: i64) -> i64 {
    let behind = now * HZ / 10_000_000 - written;
    if behind > HZ * 70 / 1000 { behind - HZ * 20 / 1000 } else { 0 }
}

/// The computer's sound and the microphone's (16-bit) as one, as far as both reach. The rest stays for the next time.
pub(super) fn mix(mut tracks: Vec<&mut Vec<u8>>) -> Vec<u8> {
    let n = tracks.iter().map(|t| t.len()).min().unwrap_or(0) & !3;
    let mut parts = tracks.iter_mut().map(|t| t.drain(..n).collect::<Vec<u8>>());
    let mut out = parts.next().unwrap_or_default();
    for part in parts {
        for (a, b) in out.chunks_exact_mut(2).zip(part.chunks_exact(2)) {
            let sum = i16::from_le_bytes([a[0], a[1]]).saturating_add(i16::from_le_bytes([b[0], b[1]]));
            a.copy_from_slice(&sum.to_le_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: Rt = (0, 0, 1920, 1080);

    #[test]
    fn a_small_region_grows_inside_the_screen() {
        assert_eq!(grow((100, 100, 500, 400), MON), (100, 100, 500, 400));
        assert_eq!(grow((100, 100, 120, 400), MON), (30, 100, 190, 400));
        assert_eq!(grow((0, 1070, 20, 1080), MON), (0, 920, 160, 1080));
        assert_eq!(grow((-1900, 10, -1890, 20), (-1920, 0, 0, 1080)), (-1920, 0, -1760, 160));
    }

    #[test]
    fn video_sides_are_even_and_within_the_encoder() {
        assert_eq!(video_size(1920, 1080), (1920, 1080));
        assert_eq!(video_size(641, 333), (640, 332));
        assert_eq!(video_size(5120, 2880), (4096, 2304));
        assert_eq!(video_size(1440, 2560), (1296, 2304));
    }

    #[test]
    fn bitrate_follows_the_size_within_limits() {
        assert_eq!(bitrate(160, 160, 30), 2_000_000);
        assert_eq!(bitrate(1920, 1080, 30), 6_220_800);
        assert_eq!(bitrate(1920, 1080, 60), 12_441_600);
        assert_eq!(bitrate(4096, 2304, 30), 25_000_000);
        assert_eq!(bitrate(4096, 2304, 60), 50_000_000);
    }

    #[test]
    fn the_clock_leaves_sleep_out() {
        let mut c = Clock::default();
        assert_eq!(c.tick(0), 0);
        assert_eq!(c.tick(10_000_000), 10_000_000);
        assert_eq!(c.tick(36_000_000_000), 10_000_000); // an hour asleep
        assert_eq!(c.tick(36_010_000_000), 20_000_000);
    }

    #[test]
    fn the_clock_leaves_a_pause_out() {
        let mut c = Clock::default();
        assert_eq!(c.tick(10_000_000), 10_000_000);
        c.skip(12_000_000);
        c.skip(25_000_000); // shorter than what counts as sleep
        assert_eq!(c.tick(26_000_000), 11_000_000);
    }

    #[test]
    fn silence_fills_holes_but_not_the_usual_lag() {
        assert_eq!(silence(10_000_000, HZ), 0);
        assert_eq!(silence(10_000_000, HZ - 2400), 0); // 50 ms behind
        assert_eq!(silence(10_000_000, 0), HZ - 960); // nothing played for a second
        assert_eq!(silence(10_000_000, HZ * 2), 0);
    }

    #[test]
    fn two_sounds_become_one_as_far_as_both_reach() {
        let pcm = |v: &[i16]| v.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>();
        let (mut a, mut b) = (pcm(&[100, -100, 30_000, -30_000, 7, 8]), pcm(&[1, 2, 10_000, -10_000]));
        assert_eq!(mix(vec![&mut a, &mut b]), pcm(&[101, -98, i16::MAX, i16::MIN])); // too loud is cut off, not wrapped around
        assert_eq!((a, b.len()), (pcm(&[7, 8]), 0));
        let (mut a, mut none) = (pcm(&[5, 6]), Vec::new());
        assert!(mix(vec![&mut a, &mut none]).is_empty()); // the other one is still on its way
        assert_eq!((mix(vec![&mut a]), a.len()), (pcm(&[5, 6]), 0));
        assert!(mix(Vec::new()).is_empty());
    }
}
