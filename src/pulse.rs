//! What the music looks like: how loud each part of it is right now, low notes first.
use crate::sound::Copy_;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const N: usize = 40;
const SIZE: usize = 2048;

struct State {
    bands: [f32; N],
    asked: Option<Instant>,
    running: bool,
}

static NOW: Mutex<State> = Mutex::new(State { bands: [0.0; N], asked: None, running: false });

/// The levels, 0 to 1. Asking keeps the listening alive; a second after the last question it stops and costs nothing.
pub fn bands() -> [f32; N] {
    let mut s = NOW.lock().unwrap();
    s.asked = Some(Instant::now());
    if !std::mem::replace(&mut s.running, true) {
        std::thread::spawn(listen);
    }
    s.bands
}

/// For the demo, which makes no sound.
pub fn made_up() -> [f32; N] {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| (d.as_millis() % 1_000_000) as f32 / 1000.0);
    std::array::from_fn(|i| {
        let x = i as f32;
        let beat = 1.0 - (t * 2.0).fract();
        ((0.55 - x / N as f32 * 0.4) * (0.45 + 0.55 * beat) + 0.22 * (t * 3.1 + x * 0.55).sin() + 0.12 * (t * 5.3 - x * 0.9).sin()).clamp(0.02, 1.0)
    })
}

fn listen() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    // the player is Rustify's child, so this hears songs, files and the equalizer alike, and no other program
    let mut copy = Copy_::open(std::process::id()).ok();
    let (mut heard, mut meter) = (vec![0.0f32; SIZE], Meter::default());
    let mut fresh = vec![];
    loop {
        std::thread::sleep(Duration::from_millis(30));
        fresh.clear();
        if copy.as_ref().is_some_and(|c| c.read(&mut fresh).is_err()) {
            copy = None; // the output changed; the next time the page opens it listens again
        }
        heard.extend(fresh.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5));
        if fresh.is_empty() {
            heard.resize(heard.len() + 1440, 0.0);
        }
        heard.drain(..heard.len() - SIZE);
        let b = meter.read(&heard);
        let mut s = NOW.lock().unwrap();
        s.bands = b;
        if s.asked.is_none_or(|t| t.elapsed().as_millis() > 1000) {
            (s.running, s.bands) = (false, [0.0; N]);
            return;
        }
    }
}

struct Meter {
    out: [f32; N],
    /// The loudest lately, so quiet songs and a low volume move just as much.
    top: f32,
}

impl Default for Meter {
    fn default() -> Meter {
        Meter { out: [0.0; N], top: 0.0 }
    }
}

impl Meter {
    fn read(&mut self, heard: &[f32]) -> [f32; N] {
        let n = SIZE as f32;
        let mut v: Vec<(f32, f32)> = heard.iter().enumerate().map(|(i, x)| (x * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos()), 0.0)).collect();
        fft(&mut v);
        let edge = |i: usize| 45.0 * (11_000.0f32 / 45.0).powf(i as f32 / N as f32) / 48_000.0 * n;
        let raw: [f32; N] = std::array::from_fn(|i| {
            let (a, b) = (edge(i), edge(i + 1));
            let bins = &v[a as usize..(b.ceil() as usize).max(a as usize + 1)];
            // high notes carry far less power, so they're lifted
            bins.iter().map(|c| c.0.hypot(c.1)).fold(0.0, f32::max) / n * (1.0 + i as f32 * 0.12)
        });
        self.top = raw.iter().copied().fold(self.top * 0.995, f32::max);
        for (o, r) in self.out.iter_mut().zip(raw) {
            let to = if self.top > 1e-6 { (r / self.top).sqrt() } else { 0.0 };
            *o += (to - *o) * if to > *o { 0.6 } else { 0.2 };
        }
        self.out
    }
}

/// The usual radix-2 transform, in place.
fn fft(v: &mut [(f32, f32)]) {
    let n = v.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            v.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let step = -std::f32::consts::TAU / len as f32;
        for k in 0..len / 2 {
            let (s, c) = (step * k as f32).sin_cos();
            for a in (k..n).step_by(len) {
                let (p, q) = (v[a], v[a + len / 2]);
                let t = (q.0 * c - q.1 * s, q.0 * s + q.1 * c);
                v[a] = (p.0 + t.0, p.1 + t.1);
                v[a + len / 2] = (p.0 - t.0, p.1 - t.1);
            }
        }
        len *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, a: f32) -> Vec<f32> {
        (0..SIZE).map(|i| a * (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin()).collect()
    }

    #[test]
    fn low_and_high_notes_land_in_their_place() {
        let top = |hz: f32, a: f32| {
            let mut m = Meter::default();
            let b = (0..20).fold([0.0; N], |_, _| m.read(&tone(hz, a)));
            let (i, v) = b.iter().enumerate().fold((0, 0.0), |m, (i, v)| if *v > m.1 { (i, *v) } else { m });
            assert!(v > 0.95, "{hz} Hz only reaches {v}");
            i
        };
        let (low, mid, high) = (top(80.0, 0.3), top(1000.0, 0.3), top(8000.0, 0.3));
        assert!(low < 8 && (18..26).contains(&mid) && high > 32, "{low} {mid} {high}");
        assert_eq!(mid, top(1000.0, 0.003), "a quiet song moves as much as a loud one");
        assert!(Meter::default().read(&[0.0; SIZE]).iter().all(|v| *v == 0.0), "silence stands still");
    }

    #[test]
    #[ignore] // plays a tone far below hearing on the real output
    fn a_child_is_heard() {
        let exe = std::env::current_exe().unwrap();
        let mut p = std::process::Command::new(exe).args(["faint_tone", "--ignored"]).spawn().unwrap();
        let end = Instant::now() + Duration::from_secs(4);
        let mut most = 0.0f32;
        while Instant::now() < end && most < 0.9 {
            most = bands().into_iter().fold(most, f32::max);
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = p.wait();
        assert!(most > 0.9, "heard nothing: {most}");
        std::thread::sleep(Duration::from_millis(1300));
        assert!(!NOW.lock().unwrap().running, "it stops when nobody looks");
    }
}
