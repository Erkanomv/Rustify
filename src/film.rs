//! The short silent videos some songs come with. One is read once, small and soft, and then plays from memory,
//! which costs next to nothing.
use std::path::Path;
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{HSTRING, Result};

pub struct Film {
    pub w: usize,
    pub h: usize,
    /// Opaque BGRA, PER_SECOND of them for each second.
    pub frames: Vec<Vec<u8>>,
}

pub const PER_SECOND: f32 = 15.0;
/// Nothing longer than this is a loop.
const MOST: usize = 12 * PER_SECOND as usize;
/// About as many points as a picture keeps. It's blurred, so more wouldn't show.
const AREA: f32 = 72.0 * 128.0;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// `blur` as in the settings. A sharper one keeps more points, up to four times as many.
pub fn read(path: &Path, blur: f32) -> Result<Film> {
    let more = (4.0 - 6.0 * blur).clamp(1.0, 4.0);
    let reach = (6.0 * blur * more.sqrt()).round() as i32;
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let _end = Ended; // dropped after the reader
        let mut how = None;
        MFCreateAttributes(&mut how, 2)?;
        let how = how.ok_or_else(windows::core::Error::empty)?;
        how.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        how.SetUINT32(&MF_LOW_LATENCY, 1)?; // or it holds dozens of large frames ready
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &how)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(VIDEO, true)?;
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(VIDEO, None, &t)?;
        let t = reader.GetCurrentMediaType(VIDEO)?;
        let size = t.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (sw, sh) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
        let upside_down = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).is_ok_and(|s| (s as i32) < 0);
        let k = (AREA * more / (sw.max(1) * sh.max(1)) as f32).sqrt().min(1.0);
        let (w, h) = (((sw as f32 * k) as usize).max(1), ((sh as f32 * k) as usize).max(1));
        let mut film = Film { w, h, frames: vec![] };
        while film.frames.len() < MOST {
            let (mut flags, mut at, mut sample) = (0, 0, None);
            reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample))?;
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
                break;
            }
            let Some(s) = sample else { continue };
            if (at as f32 / 1e7) * PER_SECOND + 0.01 < film.frames.len() as f32 {
                continue;
            }
            let b = s.ConvertToContiguousBuffer()?;
            let (mut p, mut len) = (std::ptr::null_mut(), 0);
            b.Lock(&mut p, None, Some(&mut len))?;
            if len as usize >= sw * sh * 4 {
                film.frames.push(soften(&shrink(std::slice::from_raw_parts(p, sw * sh * 4), (sw, sh), (w, h), upside_down), w, h, reach));
            }
            b.Unlock()?;
        }
        Ok(film)
    }
}

/// Windows' video code goes back to sleep, with its threads and buffers.
struct Ended;
impl Drop for Ended {
    fn drop(&mut self) {
        let _ = unsafe { MFShutdown() };
    }
}

/// Every point is the average of the part of the picture it stands for.
fn shrink(from: &[u8], (sw, sh): (usize, usize), (w, h): (usize, usize), upside_down: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let (mut sum, mut n) = ([0u32; 3], 0);
            for sy in (y * sh / h..((y + 1) * sh / h).max(y * sh / h + 1)).step_by(2) {
                let row = if upside_down { sh - 1 - sy } else { sy } * sw;
                for sx in (x * sw / w..((x + 1) * sw / w).max(x * sw / w + 1)).step_by(2) {
                    let i = (row + sx) * 4;
                    (0..3).for_each(|c| sum[c] += from[i + c] as u32);
                    n += 1;
                }
            }
            out.extend([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255]);
        }
    }
    out
}

/// Three averages in a row look like a real blur.
fn soften(p: &[u8], w: usize, h: usize, reach: i32) -> Vec<u8> {
    let mut p = p.to_vec();
    for (step, long, lines, next) in [(4, w, h, w * 4), (w * 4, h, w, 4)] {
        let mut row = vec![0i32; long];
        for _ in 0..3 {
            for l in 0..lines {
                for c in 0..3 {
                    let at = |i: usize| l * next + i * step + c;
                    (0..long).for_each(|i| row[i] = p[at(i)] as i32);
                    let edge = |i: i32| row[i.clamp(0, long as i32 - 1) as usize];
                    let mut sum: i32 = (-reach..=reach).map(edge).sum();
                    for i in 0..long {
                        p[at(i)] = (sum / (2 * reach + 1)) as u8;
                        sum += edge(i as i32 + reach + 1) - edge(i as i32 - reach);
                    }
                }
            }
        }
    }
    p
}

impl Film {
    /// The picture `t` seconds in, passing over to the next one, and to the first after the last.
    pub fn at(&self, t: f32) -> Vec<u8> {
        let x = t * PER_SECOND % self.frames.len() as f32;
        let (i, k) = (x as usize % self.frames.len(), ((x.fract()) * 256.0) as u32);
        let (a, b) = (&self.frames[i], &self.frames[(i + 1) % self.frames.len()]);
        a.iter().zip(b).map(|(a, b)| ((*a as u32 * (256 - k) + *b as u32 * k) >> 8) as u8).collect()
    }

    /// For the demo, which has no videos: a light that wanders in a circle.
    pub fn made_up() -> Film {
        let (w, h) = (72, 128);
        let frame = |n: usize| {
            let (s, c) = (n as f32 / 60.0 * std::f32::consts::TAU).sin_cos();
            (0..w * h)
                .flat_map(|i| {
                    let d = ((i % w) as f32 - 36.0 - 18.0 * c).hypot((i / w) as f32 - 64.0 - 22.0 * s);
                    let l = (1.0 - d / 60.0).max(0.1);
                    [(90.0 * l) as u8, (110.0 * l) as u8, (240.0 * l) as u8, 255]
                })
                .collect()
        };
        Film { w, h, frames: (0..60).map(frame).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_film_shrinks_softens_and_starts_over() {
        // the left half white, the first row red
        let from: Vec<u8> = (0..40 * 40).flat_map(|i| if i < 40 { [0, 0, 255, 0] } else if i % 40 < 20 { [255; 4] } else { [0; 4] }).collect();
        let small = shrink(&from, (40, 40), (10, 10), false);
        assert_eq!((small.len(), &small[40..44], &small[76..80]), (400, &[255, 255, 255, 255][..], &[0, 0, 0, 255][..]));
        assert_eq!(shrink(&from, (40, 40), (10, 10), true)[..4], [255, 255, 255, 255]);
        let soft = soften(&small, 10, 10, 2);
        let row: Vec<u8> = (0..10).map(|x| soft[(50 + x) * 4]).collect();
        assert!(row.windows(2).all(|p| p[0] >= p[1]) && row[4] < 255 && row[5] > 0, "{row:?}");
        let f = Film { w: 1, h: 1, frames: vec![vec![0, 0, 0, 255], vec![200, 0, 0, 255]] };
        let b = |t: f32| f.at(t / PER_SECOND)[0];
        assert_eq!((b(0.0), b(0.5), b(1.0), b(1.5), b(2.0)), (0, 100, 200, 100, 0));
    }

    /// Reads the loops saved on this PC one after the other. The memory it takes is watched from outside.
    #[test]
    #[ignore]
    fn saved_loops() {
        let mut all: Vec<_> = std::fs::read_dir("app/data/img").unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "mp4")).collect();
        all.sort();
        for p in all.iter().take(6) {
            let t = std::time::Instant::now();
            let f = read(p, 0.5).unwrap();
            println!("{} KB, {} x {}, {} frames in {} ms", p.metadata().unwrap().len() / 1024, f.w, f.h, f.frames.len(), t.elapsed().as_millis());
            assert!(f.frames.len() > 10 && f.frames.iter().all(|x| x.len() == f.w * f.h * 4));
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
}
