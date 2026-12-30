//! Sound that Rustify makes itself: the equalizer, and music files from this PC.
//! Soloist has no equalizer. While one is on, Windows hands Rustify a private copy of Soloist's sound, Soloist's own
//! output is turned down until nobody can hear it, and the shaped copy plays instead.
use crate::backend::Ev;
use crate::model::{Named, Track};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, PROPERTYKEY};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::System::Variant::{VT_BLOB, VT_I8};
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::core::{GUID, HSTRING, IUnknown, Interface, Ref, Result, implement};

pub const LOCAL: &str = "spotify:local";
pub const BANDS: [f32; 6] = [60.0, 150.0, 400.0, 1000.0, 2400.0, 15000.0];
/// What Soloist is turned down to while its copy plays: 80 dB, far below hearing. Samples are floating point, so nothing is lost.
const HUSH: f32 = 0.0001;

pub enum S {
    Eq(bool, [f32; 6]),
    /// Soloist's process, whenever it starts.
    Soloist(u32),
    Play(String, u32),
    Pause,
    Resume,
    Seek(u32),
    Volume(f32),
    /// A song from Spotify plays now.
    Stop,
}

// ---------- the equalizer ----------

/// One bell-shaped boost or cut.
#[derive(Clone, Copy, Default)]
struct Bell {
    c: [f32; 5],
    z: [[f32; 2]; 2],
}

impl Bell {
    fn new(freq: f32, db: f32, rate: f32) -> Bell {
        let w = std::f32::consts::TAU * (freq / rate).min(0.49);
        let (a, alpha) = (10f32.powf(db / 40.0), w.sin() / (2.0 * 0.9));
        let a0 = 1.0 + alpha / a;
        Bell { c: [1.0 + alpha * a, -2.0 * w.cos(), 1.0 - alpha * a, -2.0 * w.cos(), 1.0 - alpha / a].map(|x| x / a0), z: Default::default() }
    }

    fn run(&mut self, x: f32, ch: usize) -> f32 {
        let (c, z) = (&self.c, &mut self.z[ch]);
        let y = c[0] * x + z[0];
        z[0] = c[1] * x - c[3] * y + z[1];
        z[1] = c[2] * x - c[4] * y;
        y
    }
}

#[derive(Default)]
struct Shape {
    bells: Vec<Bell>,
    pre: f32,
}

impl Shape {
    fn new(on: bool, db: &[f32; 6], rate: f32) -> Shape {
        if !on {
            return Shape { bells: vec![], pre: 1.0 };
        }
        // boosts are made room for, so loud songs don't crackle
        let top = db.iter().fold(0.0f32, |a, b| a.max(*b));
        Shape { bells: BANDS.iter().zip(db).filter(|(_, d)| d.abs() > 0.05).map(|(f, d)| Bell::new(*f, *d, rate)).collect(), pre: 10f32.powf(-top / 20.0) }
    }

    fn run(&mut self, stereo: &mut [f32], gain: f32) {
        for (i, x) in stereo.iter_mut().enumerate() {
            let mut y = *x * gain * self.pre;
            for b in &mut self.bells {
                y = b.run(y, i % 2);
            }
            *x = y.clamp(-1.0, 1.0);
        }
    }
}

// ---------- Windows' side ----------

fn format(rate: u32) -> WAVEFORMATEX {
    WAVEFORMATEX { wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16, nChannels: 2, nSamplesPerSec: rate, nAvgBytesPerSec: rate * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 }
}

fn device() -> Result<IMMDevice> {
    unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)?.GetDefaultAudioEndpoint(eRender, eMultimedia) }
}

/// Where finished sound goes.
struct Out {
    client: IAudioClient,
    render: IAudioRenderClient,
    size: u32,
    rate: u32,
}

impl Out {
    fn open(rate: u32) -> Result<Out> {
        unsafe {
            let client: IAudioClient = device()?.Activate(CLSCTX_ALL, None)?;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 1_000_000, 0, &format(rate), None)?;
            let (size, render) = (client.GetBufferSize()?, client.GetService()?);
            client.Start()?;
            Ok(Out { client, render, size, rate })
        }
    }

    fn waiting(&self) -> Result<u32> {
        unsafe { self.client.GetCurrentPadding() }
    }

    fn write(&self, stereo: &[f32]) -> Result<()> {
        let n = (stereo.len() / 2) as u32;
        if n > 0 {
            unsafe {
                let p = self.render.GetBuffer(n)? as *mut f32;
                std::ptr::copy_nonoverlapping(stereo.as_ptr(), p, stereo.len());
                self.render.ReleaseBuffer(n, 0)?;
            }
        }
        Ok(())
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(isize);

impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        unsafe { SetEvent(HANDLE(self.0 as _)) }
    }
}

/// The private copy of one program's sound.
struct Copy_ {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: HANDLE,
}

impl Drop for Copy_ {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
            let _ = CloseHandle(self.event);
        }
    }
}

impl Copy_ {
    fn open(pid: u32) -> Result<Copy_> {
        unsafe {
            let mut p = AUDIOCLIENT_ACTIVATION_PARAMS { ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, ..Default::default() };
            p.Anonymous.ProcessLoopbackParams = AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: pid, ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE };
            let mut v = PROPVARIANT::default();
            (*v.Anonymous.Anonymous).vt = VT_BLOB;
            (*v.Anonymous.Anonymous).Anonymous.blob = BLOB { cbSize: size_of_val(&p) as u32, pBlobData: &mut p as *mut _ as _ };
            let event = CreateEventW(None, false, false, None)?;
            let done: IActivateAudioInterfaceCompletionHandler = Done(event.0 as isize).into();
            let op = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&v), &done);
            std::mem::forget(v); // its contents live on this stack
            let op = op?;
            WaitForSingleObject(event, 3000);
            let (mut hr, mut got) = (windows::core::HRESULT(0), None::<IUnknown>);
            op.GetActivateResult(&mut hr, &mut got)?;
            hr.ok()?;
            let client: IAudioClient = got.ok_or_else(windows::core::Error::empty)?.cast()?;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 200_000, 0, &format(48_000), None)?;
            client.SetEventHandle(event)?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Copy_ { client, capture, event })
        }
    }

    fn read(&self, out: &mut Vec<f32>) -> Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut p, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.capture.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 && !p.is_null() {
                    out.extend(std::slice::from_raw_parts(p as *const f32, n as usize * 2));
                } else {
                    out.resize(out.len() + n as usize * 2, 0.0);
                }
                self.capture.ReleaseBuffer(n)?;
            }
        }
        Ok(())
    }
}

/// Turns one program up or down, like Windows' volume mixer. True once its sound was found.
fn set_level(pid: u32, level: f32) -> Result<bool> {
    unsafe {
        let m: IAudioSessionManager2 = device()?.Activate(CLSCTX_ALL, None)?;
        let all = m.GetSessionEnumerator()?;
        let mut found = false;
        for i in 0..all.GetCount()? {
            let s: IAudioSessionControl2 = all.GetSession(i)?.cast()?;
            if s.GetProcessId() == Ok(pid) {
                let v: ISimpleAudioVolume = s.cast()?;
                // Windows remembers a program's level, so a hushed one is always put back; a level the user chose stays
                if level < 1.0 || v.GetMasterVolume()? < 0.001 {
                    v.SetMasterVolume(level, std::ptr::null())?;
                }
                found = true;
            }
        }
        Ok(found)
    }
}

// ---------- files ----------

struct File {
    uri: String,
    reader: IMFSourceReader,
    rate: u32,
    channels: u32,
    ready: VecDeque<f32>,
    over: bool,
    /// Where the sound handed out so far ends, in milliseconds.
    at: f64,
}

const FIRST_AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

impl File {
    fn open(uri: &str, ms: u32) -> Result<File> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path_of(uri).as_os_str()), None)?;
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            reader.SetCurrentMediaType(FIRST_AUDIO, None, &t)?;
            let t = reader.GetCurrentMediaType(FIRST_AUDIO)?;
            let mut f = File { uri: uri.into(), reader, rate: t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?, channels: t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?.max(1), ready: VecDeque::new(), over: false, at: 0.0 };
            if ms > 0 {
                f.seek(ms)?;
            }
            Ok(f)
        }
    }

    fn seek(&mut self, ms: u32) -> Result<()> {
        unsafe {
            let mut v = PROPVARIANT::default();
            (*v.Anonymous.Anonymous).vt = VT_I8;
            (*v.Anonymous.Anonymous).Anonymous.hVal = ms as i64 * 10_000;
            self.reader.SetCurrentPosition(&GUID::zeroed(), &v)?;
        }
        self.ready.clear();
        (self.over, self.at) = (false, ms as f64);
        Ok(())
    }

    /// Up to `n` stereo samples; fewer only at the end.
    fn take(&mut self, n: usize) -> Result<Vec<f32>> {
        while self.ready.len() < n * 2 && !self.over {
            unsafe {
                let (mut flags, mut sample) = (0, None);
                self.reader.ReadSample(FIRST_AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample))?;
                self.over = flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0;
                let Some(s) = sample else { continue };
                let b = s.ConvertToContiguousBuffer()?;
                let (mut p, mut len) = (std::ptr::null_mut(), 0);
                b.Lock(&mut p, None, Some(&mut len))?;
                for f in std::slice::from_raw_parts(p as *const f32, len as usize / 4).chunks_exact(self.channels as usize) {
                    self.ready.extend([f[0], *f.get(1).unwrap_or(&f[0])]);
                }
                b.Unlock()?;
            }
        }
        let n = (n * 2).min(self.ready.len());
        self.at += n as f64 / 2.0 / self.rate as f64 * 1000.0;
        Ok(self.ready.drain(..n).collect())
    }
}

pub fn is_local(uri: &str) -> bool {
    uri.starts_with("local:")
}

/// A file somebody added to a Spotify playlist that hasn't been found on this PC.
pub fn is_gone(uri: &str) -> bool {
    uri.starts_with("spotify:local:")
}

/// What a playlist says about a local file: `spotify:local:Artist:Album:Title:seconds`.
pub fn told(uri: &str, added: i64) -> Track {
    let mut p = uri.split(':').skip(2).map(plain);
    let mut next = || p.next().unwrap_or_default();
    let (artist, album, title, secs) = (next(), next(), next(), next());
    Track { uri: uri.into(), title, artists: vec![Named { name: artist, uri: String::new() }], album: Named { name: album, uri: String::new() }, ms: secs.parse::<u32>().unwrap_or(0).saturating_mul(1000), added, ..Default::default() }
}

/// `%C3%A4+b` as `ä b`.
fn plain(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(if b[i] == b'+' { b' ' } else { b[i] }));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The files on this PC by title, so playlists find theirs.
pub type Files = HashMap<String, Vec<Arc<Track>>>;

fn bare(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

pub fn by_title(files: &[Arc<Track>]) -> Files {
    let mut m = Files::new();
    for f in files {
        m.entry(bare(&f.title)).or_default().push(f.clone());
    }
    m
}

/// The same title and length, and the same artist where both name one.
pub fn found(files: &Files, t: &Track) -> Option<Arc<Track>> {
    let artist = |t: &Track| t.artists.first().map(|a| bare(&a.name)).filter(|a| !a.is_empty() && a != "unknownartist");
    let f = files.get(&bare(&t.title))?.iter().find(|f| f.ms.abs_diff(t.ms) <= 2500 && (artist(f).is_none() || artist(t).is_none() || artist(f) == artist(t)))?;
    Some(Arc::new(Track { added: t.added, ..(**f).clone() }))
}

fn path_of(uri: &str) -> &Path {
    Path::new(uri.strip_prefix("local:").unwrap_or(uri))
}

/// The music in these folders and the folders inside them.
pub fn scan(folders: &[String]) -> Vec<Track> {
    const TYPES: [&str; 7] = ["mp3", "m4a", "aac", "flac", "wav", "wma", "mp4"];
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let (mut dirs, mut out): (Vec<(PathBuf, u8)>, Vec<Track>) = (folders.iter().map(|f| (f.into(), 0)).collect(), vec![]);
    while let Some((d, deep)) = dirs.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let (p, Ok(kind)) = (e.path(), e.file_type()) else { continue };
            if kind.is_dir() && deep < 8 {
                dirs.push((p, deep + 1));
            } else if kind.is_file() && p.extension().is_some_and(|x| TYPES.contains(&x.to_string_lossy().to_lowercase().as_str())) {
                let added = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
                out.push(tags(&p, added));
            }
            // shortcut: 5000 files at most, raise it once the page loads them in parts
            if out.len() >= 5000 {
                return out;
            }
        }
    }
    out.sort_by_key(|t| (t.artist_line().to_lowercase(), t.album.name.to_lowercase(), t.title.to_lowercase()));
    out
}

fn tags(p: &Path, added: i64) -> Track {
    let store: Option<IPropertyStore> = unsafe { SHGetPropertyStoreFromParsingName(&HSTRING::from(p.as_os_str()), None, GPS_DEFAULT).ok() };
    let text = |k: &PROPERTYKEY| -> String { store.as_ref().and_then(|s| unsafe { s.GetValue(k) }.ok()).map(|v| v.to_string()).filter(|s| s != "VT_EMPTY").unwrap_or_default() };
    let ms = store.as_ref().and_then(|s| unsafe { s.GetValue(&PKEY_Media_Duration) }.ok()).and_then(|v| u64::try_from(&v).ok()).unwrap_or(0) / 10_000;
    let or = |s: String, d: String| if s.trim().is_empty() { d } else { s };
    let uri = format!("local:{}", p.display());
    let artist = or(text(&PKEY_Music_Artist), "Unknown artist".into());
    Track {
        title: or(text(&PKEY_Title), p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()),
        artists: vec![Named { name: artist, uri: String::new() }],
        album: Named { name: text(&PKEY_Music_AlbumTitle), uri: String::new() },
        ms: ms as u32,
        cover: format!("file:{}", p.display()),
        uri,
        added,
        ..Default::default()
    }
}

/// A file's own cover, the way Explorer shows it. `None` when it has none.
pub fn cover(path: &str, px: u32) -> Option<crate::gfx::Pixels> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let bmp = f.GetImage(SIZE { cx: px as i32, cy: px as i32 }, SIIGBF_THUMBNAILONLY).ok()?;
        let mut b = BITMAP::default();
        GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _));
        let (w, h) = (b.bmWidth, b.bmHeight.abs());
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut data = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let rows = GetDIBits(dc, bmp, 0, h as u32, Some(data.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(bmp.into());
        data.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        (rows == h && w > 0).then_some(crate::gfx::Pixels { w: w as u32, h: h as u32, data })
    }
}

// ---------- the thread that does it all ----------

/// Starts the sound thread. It sleeps until there's an equalizer to run or a file to play.
pub fn start(say: impl Fn(Ev) + Send + 'static) -> Sender<S> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut m = Mixer { rx, say: Box::new(say), eq: (false, [0.0; 6]), pid: 0, volume: 1.0, file: None, playing: false, copy: None, out: None, shape: Shape::default(), retry: Instant::now(), quiet: Instant::now() };
        while m.turn() {}
    });
    tx
}

struct Mixer {
    rx: Receiver<S>,
    say: Box<dyn Fn(Ev) + Send>,
    eq: (bool, [f32; 6]),
    pid: u32,
    volume: f32,
    file: Option<File>,
    playing: bool,
    copy: Option<Copy_>,
    out: Option<Out>,
    shape: Shape,
    retry: Instant,
    quiet: Instant,
}

impl Mixer {
    fn eq_wanted(&self) -> bool {
        self.eq.0 && self.pid != 0
    }

    fn turn(&mut self) -> bool {
        let busy = self.file.is_some() && self.playing;
        // capturing waits on Windows' own signal, a file on the clock, and otherwise on the next wish
        let wait = if self.copy.is_some() { 0 } else if busy { 15 } else if self.eq_wanted() { 1000 } else { 3_600_000 };
        match self.rx.recv_timeout(Duration::from_millis(wait)) {
            Ok(s) => self.wish(s),
            Err(RecvTimeoutError::Disconnected) => {
                self.hush(false);
                return false;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        let r = if self.file.is_some() { self.feed_file() } else { self.feed_copy() };
        if let Err(e) = r {
            // the output changed (headphones, a new default device): open everything again
            crate::backend::note(&format!("sound: {e}"));
            (self.out, self.copy, self.retry) = (None, None, Instant::now() + Duration::from_secs(1));
            std::thread::sleep(Duration::from_millis(200));
        }
        true
    }

    fn hush(&self, on: bool) {
        if self.pid != 0 {
            let _ = set_level(self.pid, if on { HUSH } else { 1.0 });
        }
    }

    fn reshape(&mut self) {
        if let Some(o) = &self.out {
            self.shape = Shape::new(self.eq.0, &self.eq.1, o.rate as f32);
        }
    }

    fn wish(&mut self, s: S) {
        let tell = |m: &Mixer| {
            if let Some(f) = &m.file {
                let waiting = m.out.as_ref().and_then(|o| Some(o.waiting().ok()? as f64 / o.rate as f64 * 1000.0)).unwrap_or(0.0);
                let ms = (f.at - waiting).max(0.0) as u32;
                (m.say)(if m.playing { Ev::Playing(f.uri.clone(), ms) } else { Ev::Paused(f.uri.clone(), ms) });
            }
        };
        match s {
            S::Eq(on, db) => {
                let was = self.eq.0;
                self.eq = (on, db);
                self.reshape();
                if was && !on {
                    self.copy = None;
                    self.hush(false);
                    if self.file.is_none() {
                        self.out = None;
                    }
                }
            }
            S::Soloist(pid) => {
                (self.pid, self.copy, self.retry) = (pid, None, Instant::now());
                if !self.eq.0 {
                    self.hush(false); // left over from a crash
                }
            }
            S::Play(uri, ms) => {
                (self.copy, self.out) = (None, None);
                match File::open(&uri, ms) {
                    Ok(f) => {
                        (self.file, self.playing) = (Some(f), true);
                        tell(self);
                    }
                    Err(e) => {
                        crate::backend::note(&format!("file: {e}"));
                        self.file = None;
                        (self.say)(Ev::Missing(uri));
                    }
                }
            }
            S::Pause | S::Resume if self.file.is_some() => {
                self.playing = matches!(s, S::Resume);
                if let Some(o) = &self.out {
                    let _ = unsafe { if self.playing { o.client.Start() } else { o.client.Stop() } };
                }
                tell(self);
            }
            S::Seek(ms) => {
                if let Some(f) = &mut self.file {
                    let _ = f.seek(ms);
                    self.out = None; // drops what was still waiting to be heard
                    tell(self);
                }
            }
            S::Volume(v) => self.volume = v,
            S::Stop if self.file.take().is_some() => (self.out, self.playing) = (None, false),
            _ => {}
        }
    }

    fn feed_file(&mut self) -> Result<()> {
        let Some(f) = &mut self.file else { return Ok(()) };
        if !self.playing {
            return Ok(());
        }
        if self.out.is_none() {
            self.out = Some(Out::open(f.rate)?);
            self.shape = Shape::new(self.eq.0, &self.eq.1, f.rate as f32);
        }
        let o = self.out.as_ref().unwrap();
        let waiting = o.waiting()?;
        let mut b = f.take((o.size - waiting) as usize)?;
        if b.is_empty() && f.over && waiting == 0 {
            let uri = self.file.take().unwrap().uri;
            (self.out, self.playing) = (None, false);
            (self.say)(Ev::Ended(uri));
            return Ok(());
        }
        self.shape.run(&mut b, self.volume * self.volume);
        o.write(&b)
    }

    fn feed_copy(&mut self) -> Result<()> {
        if !self.eq_wanted() {
            self.copy = None;
            return Ok(());
        }
        if self.copy.is_none() {
            // Soloist shows up in Windows' mixer only once it plays; without it hushed there would be an echo
            if Instant::now() < self.retry || !set_level(self.pid, HUSH)? {
                return Ok(());
            }
            self.copy = Some(Copy_::open(self.pid)?);
            self.out = None;
            self.quiet = Instant::now();
        }
        let c = self.copy.as_ref().unwrap();
        unsafe { WaitForSingleObject(c.event, 50) };
        let mut b = vec![];
        c.read(&mut b)?;
        if b.iter().any(|x| *x != 0.0) {
            self.quiet = Instant::now();
        } else if self.quiet.elapsed().as_secs() >= 3 {
            // paused: let go of the output, and look now and then
            self.out = None;
            unsafe { WaitForSingleObject(c.event, 0) };
            std::thread::sleep(Duration::from_millis(30));
            return Ok(());
        }
        if self.out.is_none() {
            let o = Out::open(48_000)?;
            o.write(&vec![0.0; 48 * 2 * 30])?; // 30 ms ahead, so a late packet isn't heard
            self.out = Some(o);
            self.reshape();
        }
        let o = self.out.as_ref().unwrap();
        self.shape.run(&mut b, 1.0 / HUSH);
        let room = (o.size - o.waiting()?) as usize * 2;
        b.truncate(room);
        o.write(&b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(s: &[f32]) -> f32 {
        (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
    }

    fn tone(hz: f32, n: usize, a: f32) -> Vec<f32> {
        (0..n).flat_map(|i| [(i as f32 / 48_000.0 * hz * std::f32::consts::TAU).sin() * a; 2]).collect()
    }

    #[test]
    fn files_in_playlists_are_found() {
        let t = told("spotify:local:J%C3%B6rg+B:An+Album:My+Song%21:200", 7);
        assert_eq!((t.title.as_str(), t.artist_line().as_str(), t.album.name.as_str(), t.ms, t.added), ("My Song!", "J\u{f6}rg B", "An Album", 200_000, 7));
        let file = |title: &str, artist: &str, ms| Arc::new(Track { uri: format!("local:{artist}"), title: title.into(), artists: vec![Named { name: artist.into(), uri: String::new() }], ms, ..Default::default() });
        let all = |f: &[Arc<Track>]| found(&by_title(f), &t).map(|t| (t.uri.clone(), t.added));
        assert_eq!(all(&[file("my song", "Other", 200_000), file("My Song", "J\u{f6}rg B", 201_400)]), Some(("local:J\u{f6}rg B".into(), 7)));
        assert_eq!(all(&[file("My Song", "Unknown artist", 200_400)]), Some(("local:Unknown artist".into(), 7)));
        assert_eq!(all(&[file("My Song", "J\u{f6}rg B", 260_000)]), None);
        assert_eq!(told("spotify:local:::%zz:x", 0).title, "%zz");
    }

    #[test]
    fn bands_change_only_their_part_of_the_sound() {
        let mut db = [0.0; 6];
        db[3] = -12.0; // 1 kHz
        for (hz, want) in [(1000.0, -12.0), (60.0, 0.0), (12_000.0, 0.0)] {
            let (mut s, mut t) = (Shape::new(true, &db, 48_000.0), tone(hz, 48_000, 0.3));
            s.run(&mut t, 1.0);
            let got = 20.0 * (level(&t[48_000..]) / (0.3 / 2f32.sqrt())).log10();
            assert!((got - want).abs() < 0.8, "{hz} Hz: {got} dB");
        }
        db[3] = 12.0; // boosting never goes past full volume
        let (mut s, mut t) = (Shape::new(true, &db, 48_000.0), tone(1000.0, 48_000, 1.0));
        s.run(&mut t, 1.0);
        assert!(level(&t[48_000..]) > 0.6 && t.iter().all(|x| x.abs() <= 1.0));
        let mut same = tone(500.0, 100, 0.5);
        Shape::new(false, &db, 48_000.0).run(&mut same, 1.0);
        assert_eq!(same, tone(500.0, 100, 0.5));
    }

    /// Plays a tone nobody can hear, for the next test to pick up.
    #[test]
    #[ignore]
    fn faint_tone() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let o = Out::open(48_000).unwrap();
            assert!(set_level(std::process::id(), HUSH).unwrap());
            let (t, start) = (tone(1000.0, 48_000 * 5, 0.5), Instant::now());
            let mut at = 0;
            while start.elapsed().as_secs() < 4 {
                let n = (o.size - o.waiting().unwrap()) as usize * 2;
                o.write(&t[at..at + n]).unwrap();
                at += n;
                std::thread::sleep(Duration::from_millis(10));
            }
            o.client.Stop().unwrap();
            // Windows remembers levels per program: put this one's back while nothing sounds
            set_level(std::process::id(), 1.0).unwrap();
        }
    }

    /// Whether Windows hands over another program's sound, how strong and how clean. Plays nothing itself.
    #[test]
    #[ignore]
    fn copy_of_another_program() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let mut child = std::process::Command::new(std::env::current_exe().unwrap()).args(["faint_tone", "--ignored"]).stdout(std::process::Stdio::null()).spawn().unwrap();
            std::thread::sleep(Duration::from_millis(900));
            let c = Copy_::open(child.id()).unwrap();
            let (mut b, t) = (vec![], Instant::now());
            while t.elapsed().as_millis() < 1500 {
                WaitForSingleObject(c.event, 100);
                c.read(&mut b).unwrap();
            }
            child.wait().unwrap();
            println!("{} samples in 1.5 s, level {:.7} (hushed would be {:.7}, full {:.3})", b.len() / 2, level(&b), 0.5 / 2f32.sqrt() * HUSH, 0.5 / 2f32.sqrt());
            let half = &b[b.len() / 2..];
            let peak = half.iter().fold(0.0f32, |a, x| a.max(x.abs()));
            // a clean sine keeps the same peak in every stretch
            let worst = half.chunks(960).filter(|c| c.len() == 960).map(|c| c.iter().fold(0.0f32, |a, x| a.max(x.abs())) / peak).fold(1.0f32, f32::min);
            println!("quietest 10 ms: {:.3} of the peak", worst);
        }
    }
}
