//! Windows' media controls: the media keys, the volume pop-up, and LyricDrop all read and steer Rustify through these.
use crate::model::Track;
use std::sync::Mutex;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::*;
use windows::Storage::Streams::{IRandomAccessStream, RandomAccessStreamReference};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::{BSOS_DEFAULT, CreateRandomAccessStreamOverStream, ISystemMediaTransportControlsInterop};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{HSTRING, Result, factory};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Press {
    Play,
    Pause,
    Next,
    Prev,
    Seek(u32),
}

static PRESSED: Mutex<Vec<Press>> = Mutex::new(vec![]);

pub fn press(p: Press) {
    PRESSED.lock().unwrap().push(p);
}

pub fn take() -> Vec<Press> {
    std::mem::take(&mut PRESSED.lock().unwrap())
}

pub struct Controls {
    c: SystemMediaTransportControls,
    shown: (String, bool, u32), // song, playing, position last told to Windows
    told: std::time::Instant,
}

fn span(ms: u32) -> TimeSpan {
    TimeSpan { Duration: ms as i64 * 10_000 }
}

impl Controls {
    pub fn new(hwnd: HWND, wake: impl Fn() + Send + Clone + 'static) -> Result<Controls> {
        let c: SystemMediaTransportControls = unsafe { factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?.GetForWindow(hwnd)? };
        c.SetIsEnabled(true)?;
        c.SetIsPlayEnabled(true)?;
        c.SetIsPauseEnabled(true)?;
        c.SetIsNextEnabled(true)?;
        c.SetIsPreviousEnabled(true)?;
        let w = wake.clone();
        c.ButtonPressed(&TypedEventHandler::new(move |_, e: windows::core::Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
            let p = match e.ok()?.Button()? {
                SystemMediaTransportControlsButton::Play => Press::Play,
                SystemMediaTransportControlsButton::Pause => Press::Pause,
                SystemMediaTransportControlsButton::Next => Press::Next,
                SystemMediaTransportControlsButton::Previous => Press::Prev,
                _ => return Ok(()),
            };
            press(p);
            w();
            Ok(())
        }))?;
        c.PlaybackPositionChangeRequested(&TypedEventHandler::new(move |_, e: windows::core::Ref<PlaybackPositionChangeRequestedEventArgs>| {
            press(Press::Seek((e.ok()?.RequestedPlaybackPosition()?.Duration / 10_000).max(0) as u32));
            wake();
            Ok(())
        }))?;
        Ok(Controls { c, shown: Default::default(), told: std::time::Instant::now() })
    }

    /// Tells Windows what's playing, only when something changed or five seconds passed.
    pub fn update(&mut self, t: &Track, playing: bool, pos: u32) -> Result<()> {
        let new_song = self.shown.0 != t.uri;
        let expected = self.shown.2 + if self.shown.1 { self.told.elapsed().as_millis() as u32 } else { 0 };
        let jumped = expected.abs_diff(pos) > 250;
        if new_song {
            let d = self.c.DisplayUpdater()?;
            d.ClearAll()?;
            d.SetType(MediaPlaybackType::Music)?;
            let m = d.MusicProperties()?;
            m.SetTitle(&HSTRING::from(&t.title))?;
            m.SetArtist(&HSTRING::from(t.artist_line()))?;
            m.SetAlbumTitle(&HSTRING::from(&t.album.name))?;
            d.Update()?;
        }
        if new_song || self.shown.1 != playing {
            self.c.SetPlaybackStatus(if playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })?;
        }
        if new_song || jumped || self.shown.1 != playing || (playing && self.told.elapsed().as_secs() >= 5) {
            let l = SystemMediaTransportControlsTimelineProperties::new()?;
            l.SetEndTime(span(t.ms))?;
            l.SetMaxSeekTime(span(t.ms))?;
            l.SetPosition(span(pos))?;
            self.c.UpdateTimelineProperties(&l)?;
            self.shown = (t.uri.clone(), playing, pos);
            self.told = std::time::Instant::now();
        }
        Ok(())
    }

    pub fn art(&mut self, uri: &str, bytes: &[u8]) -> Result<()> {
        if self.shown.0 != uri {
            return Ok(());
        }
        let s = unsafe { SHCreateMemStream(Some(bytes)) }.ok_or_else(windows::core::Error::empty)?;
        let s: IRandomAccessStream = unsafe { CreateRandomAccessStreamOverStream(&s, BSOS_DEFAULT)? };
        let d = self.c.DisplayUpdater()?;
        d.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(&s)?)?;
        d.Update()
    }
}
