//! The window: no system frame, sleeps until something happens, draws at the screen's own pace while something moves.
use crate::app::*;
use crate::backend::{Cmd, Ev};
use crate::gfx::*;
use crate::player::Status;
use crate::model::*;
use crate::ui::*;
use crate::{demo, smtc, views};
use std::cell::RefCell;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

const WAKE: u32 = WM_APP + 1;
const SHOW: u32 = WM_APP + 2;
const TRAY: u32 = WM_APP + 3;
const CLASS: PCWSTR = w!("RustifyWindow");

struct State {
    app: App,
    ui: Ui,
    rx: Receiver<Ev>,
    smtc: Option<smtc::Controls>,
    hot: Vec<Rect>,
    /// The window has round corners right now.
    round: bool,
    /// Frames still owed: a click changes things after they were drawn, so it always gets a second one.
    due: u8,
    last: Instant,
    moving: bool,
    high: u16,
    title: String,
    before_full: Option<(WINDOW_STYLE, RECT)>,
    /// The big window's place, and whether it was maximised.
    before_mini: Option<(RECT, bool)>,
    /// Hidden or minimised, and what isn't needed then is gone.
    rested: bool,
    /// Held as long as this is the only copy.
    lock: HANDLE,
    over: Option<Over>,
    /// Since when this copy has been on screen over the one before the update.
    arrived: Option<Instant>,
}

/// The new version is being started.
struct Over {
    since: Instant,
    /// Set by the new copy when it's on screen.
    there: Option<HANDLE>,
}

thread_local!(static S: RefCell<Option<State>> = const { RefCell::new(None) });

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    S.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn fail(s: &str) {
    let t: Vec<u16> = s.encode_utf16().chain([0]).collect();
    unsafe { MessageBoxW(None, PCWSTR(t.as_ptr()), w!("Rustify"), MB_ICONERROR) };
}

impl State {
    fn frame(&mut self) -> windows::core::Result<()> {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32();
        self.last = now;
        self.ui.span = dt.min(0.15);
        // the first frame after a rest counts as one refresh, not as the whole rest
        let dt = if self.ui.more { dt.min(0.05) } else { 1.0 / 60.0 };
        self.due = self.due.saturating_sub(1);
        self.app.now = unix_now();
        self.news();
        self.keys();
        self.ui.still = self.app.set.still;
        self.ui.begin(dt);
        self.hot = views::draw(&mut self.app, &mut self.ui);
        let acted = !self.app.acts.is_empty();
        self.app.run(&mut self.ui);
        if acted {
            self.due = 2;
        }
        self.ui.end()
    }

    /// While minimised nothing is drawn, but songs follow each other and the media keys work.
    fn doze(&mut self) {
        self.news();
        self.app.run(&mut self.ui);
        self.last = Instant::now();
    }

    /// What the backend reports, and what was pressed on the keyboard's media keys or in LyricDrop.
    fn news(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            self.app.on(e, &mut self.ui);
        }
        for p in smtc::take() {
            let a = match p {
                smtc::Press::Play if !self.app.p.playing => Act::Toggle,
                smtc::Press::Pause if self.app.p.playing => Act::Toggle,
                smtc::Press::Next => Act::Next,
                smtc::Press::Prev => Act::Prev,
                smtc::Press::Seek(ms) => Act::Seek(ms),
                _ => continue,
            };
            self.app.acts.push(a);
        }
    }

    /// Typing goes to the focused box; without one, Spotify's shortcuts apply.
    fn keys(&mut self) {
        if self.app.veil.is_some() {
            return;
        }
        let (app, i) = (&mut self.app, &mut self.ui.i);
        if app.field.focus {
            if app.field.edit(i, paste, copy) {
                app.drop_open = true;
                app.typed();
            }
        } else if app.key.focus {
            app.key.edit(i, paste, copy);
            if i.keys.contains(&Key::Enter) && !app.key.text.is_empty() {
                app.acts.push(Act::SetUp);
            }
        } else if app.lib_find.focus {
            app.lib_find.edit(i, paste, copy);
            if i.keys.contains(&Key::Esc) {
                app.lib_find = Field::default();
            }
        } else if app.list_find.focus {
            app.list_find.edit(i, paste, copy);
            if i.keys.contains(&Key::Esc) {
                app.list_find = Field::default();
            }
        } else if app.box_a.focus || app.box_b.focus {
            let f = if app.box_a.focus { &mut app.box_a } else { &mut app.box_b };
            f.edit(i, paste, copy);
        } else {
            for k in &i.keys {
                let a = match k {
                    Key::Space => Act::Toggle,
                    Key::Right if i.ctrl => Act::Next,
                    Key::Left if i.ctrl => Act::Prev,
                    Key::Up if i.ctrl => Act::Volume(app.set.volume + 0.1),
                    Key::Down if i.ctrl => Act::Volume(app.set.volume - 0.1),
                    Key::Char('S') => Act::Shuffle,
                    Key::Char('R') => Act::Repeat,
                    Key::Char('A') => Act::SelectAll,
                    Key::Esc if !app.sel.songs.is_empty() && app.menu.is_none() && app.sheet.is_none() => {
                        app.sel = Default::default();
                        continue;
                    }
                    Key::Esc if app.stage && !app.full && app.menu.is_none() && app.sheet.is_none() => Act::Stage,
                    Key::Esc if app.full && app.menu.is_none() && app.sheet.is_none() => Act::Full,
                    _ => continue,
                };
                app.acts.push(a);
            }
        }
        for k in &i.keys {
            match k {
                Key::Char('L' | 'K') => {
                    app.unfocus();
                    (app.field.focus, app.drop_open) = (true, true);
                    (app.field.anchor, app.field.caret) = (0, app.field.text.len());
                }
                Key::Char('F') if matches!(app.route(), Route::Page(u) if !u.contains(":artist:") && !u.contains(":album:") && !u.contains(":user:")) => {
                    app.unfocus();
                    app.list_find.focus = true;
                }
                Key::Char('+') => app.acts.push(Act::Zoom(app.set.zoom + 0.05)),
                Key::Char('-') => app.acts.push(Act::Zoom(app.set.zoom - 0.05)),
                Key::Char('0') => app.acts.push(Act::Zoom(1.05)),
                _ => {}
            }
        }
    }
}

// ---------- checking the look without showing a window ----------

/// `--shot out.png [--view playlist] [--size 1354x827] [--scale 1.052] [--at x,y]` draws the demo into a file.
/// With `--real` it draws the library in RUSTIFY_DATA instead, a page of it with `--view spotify:...`.
pub fn shot(args: &[String]) -> Result<()> {
    let opt = |k: &str, d: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned().unwrap_or(d.to_owned());
    let pair = |s: String, by: char| -> (f32, f32) { s.split_once(by).map_or((-1.0, -1.0), |(a, b)| (a.parse().unwrap_or(-1.0), b.parse().unwrap_or(-1.0))) };
    let (w, h) = pair(opt("--size", "1354x827"), 'x');
    let mut g = Gfx::new()?;
    g.scale = opt("--scale", "1.052").parse().unwrap_or(1.0);
    g.attach_offscreen(w as u32, h as u32)?;
    let real = args.iter().any(|a| a == "--real");
    let mut st = state(g, !real, || {});
    st.app.set.classic = !args.iter().any(|a| a == "--new");
    st.app.set.blur = opt("--blur", "0.5").parse().unwrap_or(0.5);
    if args.iter().any(|a| a == "--ai") {
        (st.app.set.slop, st.app.ai_page) = (true, true); // as if everything on the page were
    }
    st.app.set.loud = args.iter().any(|a| a == "--loud");
    if args.iter().any(|a| a == "--loud") {
        st.app.set.volume = 1.4;
    }
    st.app.set.loops = args.iter().any(|a| a == "--loop");
    st.app.part = opt("--part", "0").parse().unwrap_or(0);
    st.app.set.lib_open = opt("--lib", "open") == "open";
    st.app.set.right = opt("--right", "1").parse().unwrap_or(1);
    let (x, y) = pair(opt("--at", ""), ',');
    (st.ui.i.x, st.ui.i.y, st.ui.i.inside) = (x, y, x >= 0.0);
    let view = opt("--view", "playlist");
    let scroll: f32 = opt("--scroll", "0").parse().unwrap_or(0.0);
    let beside: f32 = opt("--beside", "0").parse().unwrap_or(0.0);
    let mut veil_at = None;
    for n in 0..opt("--frames", "70").parse().unwrap_or(70) {
        std::thread::sleep(Duration::from_millis(if real { 200 } else { 4 })); // real pages come over the network
        match n {
            10 => {
                let u = |s: &str| Act::Go(Route::Page(format!("spotify:{s}")));
                let acts = &mut st.app.acts;
                match view.as_str() {
                    "playlist" => acts.push(u("playlist:demo0")),
                    "album" => acts.push(u("album:demo2")),
                    "artist" => acts.push(u("artist:demo1")),
                    "week" => acts.push(Act::Go(Route::Stats(Some(crate::stats::monday(crate::stats::today()) - 7)))),
                    "liked" => acts.push(Act::Go(Route::Page(LIKED.into()))),
                    "setup" => {
                        acts.push(Act::Go(Route::Setup));
                        st.app.player = match opt("--player", "").as_str() {
                            "key" => Status::NeedKey,
                            "pair" => Status::Pair,
                            _ => Status::Working("Starting the player"),
                        };
                    }
                    "nostats" => {
                        st.app.stats = Default::default();
                        acts.push(Act::Go(Route::Stats(None)));
                    }
                    "stats" => acts.push(Act::Go(Route::Stats(None))),
                    "account" => acts.push(Act::Go(Route::Account)),
                    "browse" => acts.push(Act::Go(Route::Browse)),
                    "settings" => {
                        if !real {
                            (st.app.set.eq, st.app.set.eq_on) = ([5.0, 2.0, -1.5, 0.0, 2.5, 4.0], true);
                        }
                        acts.push(Act::Go(Route::Settings));
                    }
                    "pick" => {
                        let t = st.app.tracks_of("spotify:playlist:demo0").map_or(vec![], |t| t.0[..1].to_vec());
                        st.app.acts.push(Act::Open(Sheet::Pick(600.0, 200.0, t)));
                    }
                    "new" => acts.push(Act::Open(Sheet::New(vec![]))),
                    "folder" => {
                        acts.push(u("playlist:demo0"));
                        acts.push(Act::Fold("folder:1".into()));
                    }
                    "chosen" | "queue" => {
                        acts.push(u("playlist:demo0"));
                        let t = st.app.tracks_of("spotify:playlist:demo0").map_or(vec![], |t| t.0);
                        if view == "queue" {
                            st.app.acts.push(Act::Queue(t[3..6].to_vec()));
                        }
                    }
                    "jam" => acts.push(Act::Jam(opt("--start", "yes") == "yes")),
                    "veil" => {
                        acts.push(u("playlist:demo0"));
                        let f = [Fold::Closing, Fold::Waiting, Fold::Done, Fold::Opening][opt("--part", "0").parse::<usize>().unwrap_or(0)];
                        veil_at = Some((f, opt("--ms", "200").parse().unwrap_or(200)));
                    }
                    "banner" => {
                        acts.push(u("playlist:demo0"));
                        let mut n = crate::update::News::default();
                        n.version = "9.9.9".into();
                        st.app.news = Some((n, crate::update::Step::Out));
                    }
                    "custom" => st.app.lib_drag = Some("spotify:playlist:demo6".into()),
                    "sort" => st.app.sort_menu = Some((300.0, 180.0, true)),
                    "search" => acts.push(Act::Go(Route::Search(opt("--find", "ar")))),
                    "lyrics" => acts.push(Act::Go(Route::Lyrics)),
                    "spare" => acts.push(Act::Go(Route::Spare)),
                    "stage" => {
                        st.app.set.pulse = opt("--pulse", "4").parse().unwrap_or(4);
                        st.app.set.stage = opt("--beside", "1").parse().unwrap_or(1);
                        st.app.stage = true;
                    }
                    "full" => st.app.full = true,
                    "mini" => st.app.mini = true,
                    "login" => (st.app.demo, st.app.need_login) = (false, true),
                    "drop" => {
                        st.app.field.set("ar");
                        (st.app.field.focus, st.app.drop_open) = (true, true);
                        st.app.typed();
                    }
                    page if page.contains(':') => acts.push(Act::Go(Route::Page(page.into()))),
                    _ => {}
                }
                if !real && opt("--play", "yes") == "yes" {
                    acts_play(&mut st.app);
                }
            }
            25 if !real => {
                st.app.acts.push(Act::Seek(74_000));
                if view == "chosen" {
                    st.app.act(Act::SelectAll, &mut st.ui);
                    st.app.sel.songs = st.app.sel.songs[1..4].to_vec();
                }
            }
            45 => match opt("--menu", "").as_str() {
                "yes" => st.ui.i.right = true,
                "click" => (st.ui.i.pressed, st.ui.i.released) = (true, true),
                _ => {}
            },
            n if n.to_string() == opt("--fold", "") => st.app.acts.push(Act::LibOpen),
            n if n.to_string() == opt("--next", "") => st.app.acts.push(Act::Next), // to see one song give way to the next
            31 if beside > 0.0 => st.ui.scroll_to(crate::ui::id("now"), beside),
            30 if scroll > 0.0 => {
                let k = id(("main", st.app.here));
                st.ui.scroll_to(k, scroll);
            }
            _ => {}
        }
        if real {
            // these pictures get shown around
            let app = &mut st.app;
            app.lib.face.clear();
            let me = std::mem::replace(&mut app.lib.user, "You".into());
            app.lib.items.iter_mut().filter(|i| i.owner == me).for_each(|i| i.owner = "You".into());
            for p in app.pages.values_mut() {
                if let Page::List(l) = p
                    && l.owner.uri == app.lib.me
                {
                    l.owner.name = "You".into();
                }
            }
        }
        if let Some((fold, ms)) = veil_at {
            st.app.veil = Some(Veil { since: Instant::now() - Duration::from_millis(ms), ..Veil::new(fold, env!("CARGO_PKG_VERSION")) });
        }
        st.ui.more = false;
        st.frame()?;
    }
    st.ui.g.save_png(&opt("--shot", "shot.png"))
}

fn acts_play(app: &mut App) {
    app.toast = None;
    if let Some((tracks, ctx)) = app.tracks_of("spotify:playlist:demo0") {
        app.acts.push(Act::PlayFrom { tracks, at: 2, ctx });
    }
}

fn state(g: Gfx, demo: bool, wake: impl Fn() + Send + Sync + Clone + 'static) -> State {
    let (tx, cmds) = channel::<Cmd>();
    let (ev, rx) = channel::<Ev>();
    std::thread::spawn(move || if demo { demo::run(cmds, ev, wake) } else { crate::backend::run(cmds, ev, wake) });
    State {
        app: App::new(Box::new(move |c| drop(tx.send(c))), demo),
        ui: Ui::new(g),
        rx,
        smtc: None,
        hot: vec![],
        round: false,
        due: 2,
        last: Instant::now(),
        moving: false,
        high: 0,
        title: String::new(),
        before_full: None,
        before_mini: None,
        rested: false,
        lock: HANDLE::default(),
        over: None,
        arrived: None,
    }
}

// ---------- the real window ----------

/// `away` puts the window outside every screen and never takes the focus, for testing while someone uses the PC.
/// `again` is the start right after an update: the old program may take a moment to go.
/// Windows gives a window without a frame its shadow only if a bit of frame is left. The picture hides that bit.
fn shade(hwnd: HWND, on: bool) {
    let _ = unsafe { DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cyBottomHeight: on as i32, ..Default::default() }) };
}

pub fn run(demo: bool, away: bool, again: bool) -> Result<()> {
    unsafe {
        // LyricDrop looks for a player with "Spotify" in its id; the demo stays out of its way
        SetCurrentProcessExplicitAppUserModelID(if demo || away { w!("Rustify.Demo") } else { w!("Rustify.Spotify") })?;
        let name = if demo { w!("RustifyDemo") } else if away { w!("RustifyAway") } else { w!("Rustify") };
        let one = || -> Result<_> { Ok((CreateMutexW(None, false, name)?, GetLastError() == ERROR_ALREADY_EXISTS)) };
        let mut lock = one()?;
        for _ in 0..100 {
            if !again || !lock.1 {
                break;
            }
            let _ = CloseHandle(lock.0);
            std::thread::sleep(Duration::from_millis(100));
            lock = one()?;
        }
        if lock.1 {
            if let Ok(h) = FindWindowW(CLASS, name) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = PostMessageW(Some(h), SHOW, WPARAM(0), LPARAM(0));
            }
            return Ok(());
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: inst,
            hIcon: LoadIconW(Some(inst), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, CLASS, name, WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 1360, 840, None, None, Some(inst), None)?;
        let dark = 1i32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        shade(hwnd, true);

        let addr = hwnd.0 as isize;
        let wake = move || {
            let _ = PostMessageW(Some(HWND(addr as _)), WAKE, WPARAM(0), LPARAM(0));
        };
        let mut st = state(Gfx::new()?, demo, wake);
        let dpi = GetDpiForWindow(hwnd) as f32 / 96.0;
        st.ui.g.scale = dpi * st.app.set.zoom;
        // where it was last time, if that place still is on a screen
        let place = st.app.set.window.filter(|[x, y, ..]| !MonitorFromPoint(POINT { x: x + 100, y: y + 20 }, MONITOR_DEFAULTTONULL).is_invalid());
        let maximized = st.app.set.maximized;
        if let Some([x, y, w, h]) = place {
            let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        // makes Windows apply our frameless layout before anything is shown
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r)?;
        st.ui.g.attach(hwnd, r.right as u32, r.bottom as u32)?;
        st.smtc = smtc::Controls::new(hwnd, wake).map_err(|e| crate::backend::note(&format!("media controls: {e}"))).ok();
        st.lock = lock.0;
        let go_on = std::mem::take(&mut st.app.set.go_on);
        if go_on {
            st.app.changed();
        }
        if again {
            // the copy before the update still shows this very picture
            st.app.veil = Some(Veil::new(Fold::Arrived, env!("CARGO_PKG_VERSION")));
            st.app.soon = go_on;
            st.arrived = Some(Instant::now());
            animated(hwnd, false);
        }
        st.frame()?; // the first picture exists before the window appears
        S.with(|s| *s.borrow_mut() = Some(st));
        if away {
            let _ = SetWindowPos(hwnd, None, -6000, 0, 1370, 835, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let _ = ShowWindow(hwnd, if away { SW_SHOWNOACTIVATE } else if maximized { SW_SHOWMAXIMIZED } else { SW_SHOW });
        with(|s| {
            if let Some(v) = &mut s.app.veil {
                v.since = Instant::now();
                s.arrived = Some(v.since);
            }
        });

        let mut msg = MSG::default();
        loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    // graphics and media objects go while Windows' services still run; then nothing is left to wait for
                    drop(S.with(|s| s.take()));
                    std::process::exit(0);
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let asleep = asleep(hwnd);
            let wait = with(|s| if (s.due > 0 || s.ui.more) && !asleep { 0.0 } else if s.over.is_some() { 0.05 } else if asleep { if s.app.p.playing { 5.0 } else { f32::MAX } } else { s.ui.wake - s.last.elapsed().as_secs_f32() }).unwrap_or(0.0);
            if wait > 0.001 {
                let ms = if wait > 1e6 { INFINITE } else { (wait * 1000.0).ceil() as u32 };
                if MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) != WAIT_TIMEOUT {
                    continue;
                }
            }
            tick(hwnd)?;
        }
    }
}

/// Draws one frame, then does what it asked of the window.
unsafe fn tick(hwnd: HWND) -> Result<()> {
    unsafe {
        leaving(hwnd);
        arriving(hwnd);
        let asleep = asleep(hwnd);
        let zoomed = IsZoomed(hwnd).as_bool();
        let Some((acts, cursor, title)) = with(|s| -> Result<_> {
            s.app.zoomed = zoomed;
            if asleep {
                if !std::mem::replace(&mut s.rested, true) {
                    s.ui.g.rest();
                }
                s.doze();
            } else if let Err(e) = {
                s.rested = false;
                s.frame()
            } {
                // the graphics card went away (driver update, sleep): build everything again
                if ![0x887A0005u32, 0x887A0007, 0x8899000C].contains(&(e.code().0 as u32)) {
                    return Err(e);
                }
                let (scale, (w, h)) = (s.ui.g.scale, s.ui.g.size);
                s.ui.g.detach();
                let mut g = Gfx::new()?;
                g.scale = scale;
                g.attach(hwnd, w, h)?;
                s.ui.g = g;
                s.due = 2;
            }
            let round = s.ui.g.window > 0.0 && s.ui.g.sees_through();
            if s.round != round {
                // Windows' shadow is square and would show behind round corners
                s.round = round;
                shade(hwnd, !round);
            }
            let mut title = None;
            if let Some(t) = &s.app.p.cur {
                if let Some(c) = &mut s.smtc {
                    if let Err(e) = c.update(t, s.app.p.playing, s.app.p.pos()) {
                        crate::backend::note(&format!("media controls: {e}"));
                    }
                    if let Some((uri, b)) = s.app.art.take() {
                        let _ = c.art(&uri, &b);
                    }
                }
                let want = if s.app.p.playing { format!("{} - {}", t.artist_line(), t.title) } else { "Rustify".into() };
                if want != s.title {
                    s.title = want.clone();
                    title = Some(want);
                }
            }
            Ok((std::mem::take(&mut s.app.win), s.ui.cursor, title))
        })
        .transpose()?
        else {
            return Ok(());
        };
        if let Some(t) = title {
            let t: Vec<u16> = t.encode_utf16().chain([0]).collect();
            let _ = SetWindowTextW(hwnd, PCWSTR(t.as_ptr()));
        }
        let mut p = POINT::default();
        let mut r = RECT::default();
        let _ = GetCursorPos(&mut p);
        let _ = ScreenToClient(hwnd, &mut p);
        let _ = GetClientRect(hwnd, &mut r);
        if with(|s| s.ui.i.inside).unwrap_or(false) && PtInRect(&r, p).as_bool() {
            set_cursor(cursor);
        }
        for a in acts {
            match a {
                Act::Minimize => drop(ShowWindow(hwnd, SW_MINIMIZE)),
                Act::Maximize => drop(ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE })),
                Act::Shut => drop(PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))),
                Act::Quit => {
                    with(|s| s.app.quitting = true);
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                Act::Copy(s) => {
                    copy(&s);
                    with(|st| {
                        st.app.say("Link copied to clipboard");
                        st.due = 2;
                    });
                }
                Act::Full => full(hwnd),
                Act::Mini => mini(hwnd),
                Act::HandOver => hand_over(hwnd),
                Act::Web(url) => {
                    let url: Vec<u16> = url.encode_utf16().chain([0]).collect();
                    ShellExecuteW(None, w!("open"), PCWSTR(url.as_ptr()), None, None, SW_SHOWNORMAL);
                }
                Act::Zoom(_) => {
                    let dpi = GetDpiForWindow(hwnd) as f32 / 96.0;
                    with(|s| {
                        s.ui.g.scale = dpi * s.app.set.zoom;
                        s.due = 2;
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }
}

unsafe fn set_cursor(c: Cursor) {
    unsafe {
        let name = match c {
            Cursor::Arrow => IDC_ARROW,
            Cursor::Hand => IDC_HAND,
            Cursor::Text => IDC_IBEAM,
            Cursor::Size => IDC_SIZEWE,
        };
        SetCursor(LoadCursorW(None, name).ok());
    }
}

unsafe fn full(hwnd: HWND) {
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32);
        let mut now = RECT::default();
        let _ = GetWindowRect(hwnd, &mut now);
        let Some(back) = with(|s| {
            s.app.full = !s.app.full;
            s.due = 2;
            if s.app.full {
                s.before_full = Some((style, now));
                None
            } else {
                s.before_full.take()
            }
        }) else {
            return;
        };
        let (style, r) = back.unwrap_or_else(|| {
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut m);
            (WINDOW_STYLE((style.0 & !WS_OVERLAPPEDWINDOW.0) | WS_POPUP.0), m.rcMonitor)
        });
        SetWindowLongPtrW(hwnd, GWL_STYLE, style.0 as isize);
        let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_FRAMECHANGED);
    }
}

/// Makes the window the small one that stays on top, or the normal one again.
unsafe fn mini(hwnd: HWND) {
    unsafe {
        if with(|s| s.app.full) == Some(true) {
            full(hwnd);
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let mut now = RECT::default();
        if with(|s| s.app.mini) == Some(true) {
            let _ = GetWindowRect(hwnd, &mut now);
            let back = with(|s| {
                (s.app.mini, s.due) = (false, 2);
                s.app.set.mini = Some([now.left, now.top, now.right - now.left, now.bottom - now.top]);
                s.app.changed();
                s.before_mini.take()
            });
            SetWindowLongPtrW(hwnd, GWL_STYLE, (style | WS_MAXIMIZEBOX.0) as isize);
            if let Some((r, big)) = back.flatten() {
                let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
                if big {
                    let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                }
            }
            return;
        }
        let big = IsZoomed(hwnd).as_bool();
        if big {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut m);
        let _ = GetWindowRect(hwnd, &mut now);
        let hidden = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL).is_invalid(); // being tested outside every screen
        let last = with(|s| {
            (s.app.mini, s.due) = (true, 2);
            s.before_mini = Some((now, big));
            let (w, h) = ((300.0 * s.ui.g.scale) as i32, (420.0 * s.ui.g.scale) as i32);
            (s.app.set.mini, if hidden { [now.left, now.top, w, h] } else { [m.rcWork.right - w - 24, m.rcWork.bottom - h - 24, w, h] })
        });
        let Some((last, corner)) = last else { return };
        // where it was last time, unless that screen is gone
        let seen = |r: &[i32; 4]| !MonitorFromRect(&RECT { left: r[0], top: r[1], right: r[0] + r[2], bottom: r[1] + r[3] }, MONITOR_DEFAULTTONULL).is_invalid();
        let r = last.filter(seen).unwrap_or(corner);
        SetWindowLongPtrW(hwnd, GWL_STYLE, (style & !(WS_MAXIMIZEBOX.0 | WS_MAXIMIZE.0)) as isize);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), r[0], r[1], r[2], r[3], SWP_FRAMECHANGED);
    }
}

/// Nobody can see the window, so nothing is drawn.
unsafe fn asleep(hwnd: HWND) -> bool {
    unsafe { IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() }
}

static TASKBAR: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });

/// Puts Rustify's icon next to the clock, or takes it away. Says whether that worked: without it nobody could get the window back.
unsafe fn tray(hwnd: HWND, on: bool) -> bool {
    unsafe {
        let mut n = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP, uCallbackMessage: TRAY, ..Default::default() };
        if on {
            let inst = GetModuleHandleW(None).unwrap_or_default();
            n.hIcon = LoadIconW(Some(inst.into()), PCWSTR(1 as _)).unwrap_or_default();
            for (a, b) in n.szTip.iter_mut().zip("Rustify".encode_utf16()) {
                *a = b;
            }
            Shell_NotifyIconW(NIM_DELETE, &n).ok().ok();
        }
        Shell_NotifyIconW(if on { NIM_ADD } else { NIM_DELETE }, &n).as_bool()
    }
}

unsafe fn tray_menu(hwnd: HWND) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let playing = with(|s| s.app.p.playing) == Some(true);
        for (i, t) in [w!("Open Rustify"), if playing { w!("Pause") } else { w!("Play") }, w!("Next"), w!("Previous"), w!("Quit")].into_iter().enumerate() {
            let _ = AppendMenuW(m, MF_STRING, i + 1, t);
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd); // otherwise the menu stays open after a click elsewhere
        let hit = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, hwnd, None).0;
        let _ = DestroyMenu(m);
        let act = match hit {
            1 => return drop(PostMessageW(Some(hwnd), SHOW, WPARAM(0), LPARAM(0))),
            2 => Act::Toggle,
            3 => Act::Next,
            4 => Act::Prev,
            5 => Act::Quit,
            _ => return,
        };
        with(|s| s.app.acts.push(act));
        let _ = PostMessageW(Some(hwnd), WAKE, WPARAM(0), LPARAM(0));
    }
}

/// Writes the window's place and everything else that is to be there next time.
unsafe fn remember(hwnd: HWND) {
    unsafe {
        let mut pl = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let _ = GetWindowPlacement(hwnd, &mut pl);
        let mut r = RECT::default();
        let _ = GetWindowRect(hwnd, &mut r);
        if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            r = pl.rcNormalPosition;
        }
        let zoomed = IsZoomed(hwnd).as_bool();
        with(|s| {
            if !s.app.full {
                s.app.set.window = Some([r.left, r.top, r.right - r.left, r.bottom - r.top]);
                s.app.set.maximized = zoomed;
            }
            if !s.app.demo {
                s.app.gather();
                save("settings.json", &s.app.set); // straight to disk: the program ends right after this
                save("tints.json", &s.app.tints);
                save("stats.json", &s.app.stats);
            }
        });
    }
}

// ---------- an update takes over ----------

const TAKEN: PCWSTR = w!("Rustify.TakenOver");

/// The curtain is closed. Everything is saved and Soloist ends, then the new version starts and finds both.
unsafe fn hand_over(hwnd: HWND) {
    unsafe {
        with(|s| s.app.set.go_on = s.app.p.playing);
        remember(hwnd);
        with(|s| {
            s.app.handed = true;
            s.app.p.playing = false;
            s.app.send(Cmd::End);
            s.over = Some(Over { since: Instant::now(), there: None });
        });
    }
}

/// The old copy: starts the new one once Soloist is gone, and leaves when that one is on screen.
unsafe fn leaving(hwnd: HWND) {
    unsafe {
        let quit = with(|s| {
            let Some(o) = &mut s.over else { return false };
            let secs = o.since.elapsed().as_secs_f32();
            let Some(there) = o.there else {
                if s.app.silent || secs > 1.5 {
                    o.there = Some(CreateEventW(None, true, false, TAKEN).unwrap_or_default());
                    o.since = Instant::now();
                    let _ = CloseHandle(std::mem::take(&mut s.lock)); // only one copy may hold it
                    let args = std::env::args().skip(1).filter(|a| a != "--restart" && a != "--update").chain(["--restart".to_owned()]);
                    if let Err(e) = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(args).spawn()) {
                        crate::backend::note(&format!("starting the new version: {e}"));
                        return true;
                    }
                }
                return false;
            };
            // shortcut: a new version that never shows up isn't taken back; Rustify.old still lies beside it then
            secs > 20.0 || !there.is_invalid() && WaitForSingleObject(there, 0) == WAIT_OBJECT_0
        });
        if quit == Some(true) {
            with(|s| s.over = None);
            animated(hwnd, false);
            let _ = ShowWindow(hwnd, SW_HIDE);
            PostQuitMessage(0);
        }
    }
}

/// The new copy: once its picture has been on screen for a few refreshes, the old one may go.
unsafe fn arriving(hwnd: HWND) {
    unsafe {
        if with(|s| s.arrived.take_if(|t| t.elapsed().as_millis() > 120).is_some()) == Some(true) {
            if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, TAKEN) {
                let _ = SetEvent(e);
                let _ = CloseHandle(e);
            }
            animated(hwnd, true);
        }
    }
}

/// Windows' own way of letting windows grow in and fade out.
unsafe fn animated(hwnd: HWND, on: bool) {
    let off = !on as i32;
    let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const _ as _, 4) };
}

fn xy(l: LPARAM) -> (i32, i32) {
    (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32)
}

unsafe extern "system" fn wndproc(hwnd: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let done = LRESULT(0);
        let at = |s: &mut State| {
            let (x, y) = xy(lp);
            (s.ui.i.x, s.ui.i.y) = (x as f32 / s.ui.g.scale, y as f32 / s.ui.g.scale);
            s.ui.i.shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            s.ui.i.ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            s.ui.i.inside = true;
            s.due = s.due.max(1);
        };
        match m {
            WM_NCCALCSIZE if wp.0 != 0 => {
                // our picture covers the whole window, so Windows has no edge left to draw a line on
                if IsZoomed(hwnd).as_bool() && GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0 {
                    let r = &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                    let dpi = GetDpiForWindow(hwnd);
                    let d = GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    (r.left, r.top, r.right, r.bottom) = (r.left + d, r.top + d, r.right - d, r.bottom - d);
                }
                return done;
            }
            WM_NCHITTEST => {
                let (x, y) = xy(lp);
                let mut p = POINT { x, y };
                let _ = ScreenToClient(hwnd, &mut p);
                let mut c = RECT::default();
                let _ = GetClientRect(hwnd, &mut c);
                let zoomed = IsZoomed(hwnd).as_bool();
                let hit = with(|s| {
                    if s.app.full {
                        return HTCLIENT;
                    }
                    let e = if zoomed { 0 } else { (5.0 * s.ui.g.scale) as i32 };
                    let (l, r, t, b) = (p.x < e, p.x >= c.right - e, p.y < e, p.y >= c.bottom - e);
                    let (x, y) = (p.x as f32 / s.ui.g.scale, p.y as f32 / s.ui.g.scale);
                    match (l, r, t, b) {
                        (true, _, true, _) => HTTOPLEFT,
                        (_, true, true, _) => HTTOPRIGHT,
                        (true, _, _, true) => HTBOTTOMLEFT,
                        (_, true, _, true) => HTBOTTOMRIGHT,
                        (true, ..) => HTLEFT,
                        (_, true, ..) => HTRIGHT,
                        (_, _, true, _) => HTTOP,
                        (.., true) => HTBOTTOM,
                        _ if (y < 64.0 || s.app.mini) && !s.hot.iter().any(|r| r.has(x, y)) && s.ui.drag.is_none() => HTCAPTION,
                        _ => HTCLIENT,
                    }
                });
                return LRESULT(hit.unwrap_or(HTCLIENT) as isize);
            }
            WM_NCLBUTTONDOWN => {
                with(|s| {
                    s.app.menu = None;
                    s.app.unfocus();
                    s.due = 1;
                });
            }
            WM_MOUSEMOVE => {
                with(at);
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                return done;
            }
            WM_MOUSELEAVE => {
                with(|s| {
                    s.ui.i.inside = false;
                    s.due = s.due.max(1);
                });
                return done;
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                SetCapture(hwnd);
                with(|s| {
                    at(s);
                    (s.ui.i.down, s.ui.i.pressed, s.due) = (true, true, 2);
                    s.ui.i.double = m == WM_LBUTTONDBLCLK;
                });
                return done;
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                with(|s| {
                    at(s);
                    (s.ui.i.down, s.ui.i.released, s.due) = (false, true, 2);
                });
                return done;
            }
            WM_RBUTTONUP => {
                with(|s| {
                    at(s);
                    (s.ui.i.right, s.due) = (true, 2);
                });
                return done;
            }
            WM_XBUTTONUP => {
                with(|s| {
                    s.app.acts.push(if wp.0 >> 16 == 1 { Act::Back } else { Act::Forward });
                    s.due = 2;
                });
                return LRESULT(1);
            }
            WM_MOUSEWHEEL => {
                with(|s| {
                    s.ui.i.wheel += (wp.0 >> 16) as i16 as f32 / 120.0;
                    s.due = s.due.max(1);
                });
                return done;
            }
            WM_SETCURSOR if lp.0 as u32 & 0xffff == HTCLIENT => {
                set_cursor(with(|s| s.ui.cursor).unwrap_or_default());
                return LRESULT(1);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let (ctrl, alt) = (GetKeyState(VK_CONTROL.0 as i32) < 0, GetKeyState(VK_MENU.0 as i32) < 0);
                let vk = VIRTUAL_KEY(wp.0 as u16);
                let hit = with(|s| {
                    s.ui.i.ctrl = ctrl;
                    s.ui.i.shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                    if alt && (vk == VK_LEFT || vk == VK_RIGHT) {
                        s.app.acts.push(if vk == VK_LEFT { Act::Back } else { Act::Forward });
                        s.due = 2;
                        return true;
                    }
                    let k = match vk {
                        _ if alt => return false,
                        VK_LEFT => Key::Left,
                        VK_RIGHT => Key::Right,
                        VK_UP => Key::Up,
                        VK_DOWN => Key::Down,
                        VK_HOME => Key::Home,
                        VK_END => Key::End,
                        VK_BACK => Key::Back,
                        VK_DELETE => Key::Del,
                        VK_RETURN => Key::Enter,
                        VK_ESCAPE => Key::Esc,
                        VK_SPACE => Key::Space,
                        VK_OEM_PLUS | VK_ADD if ctrl => Key::Char('+'),
                        VK_OEM_MINUS | VK_SUBTRACT if ctrl => Key::Char('-'),
                        VIRTUAL_KEY(c @ (0x30 | 0x41..=0x5A)) if ctrl => Key::Char(c as u8 as char),
                        _ => return false,
                    };
                    s.ui.i.keys.push(k);
                    s.due = 2;
                    true
                });
                if hit == Some(true) {
                    return done;
                }
            }
            WM_CHAR => {
                with(|s| {
                    let u = wp.0 as u16;
                    if (0xD800..0xDC00).contains(&u) {
                        s.high = u;
                    } else {
                        let pair = [std::mem::take(&mut s.high), u];
                        s.ui.i.text.push_str(&String::from_utf16_lossy(if pair[0] == 0 { &pair[1..] } else { &pair }));
                        s.due = 2;
                    }
                });
                return done;
            }
            WM_SIZE => {
                let (w, h) = ((lp.0 & 0xffff) as u32, (lp.0 >> 16 & 0xffff) as u32);
                with(|s| {
                    s.app.maximized = wp.0 as u32 == SIZE_MAXIMIZED;
                    let _ = s.ui.g.resize(w, h);
                    s.due = 2;
                });
                if w > 0 {
                    let _ = tick(hwnd); // redrawn right here, so the edge never runs ahead of the picture
                }
                return done;
            }
            WM_DPICHANGED => {
                let dpi = (wp.0 & 0xffff) as f32 / 96.0;
                with(|s| s.ui.g.scale = dpi * s.app.set.zoom);
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                return done;
            }
            WM_GETMINMAXINFO => {
                let k = GetDpiForWindow(hwnd) as f32 / 96.0;
                let (w, h) = if with(|s| s.app.mini) == Some(true) { (240.0, 240.0) } else { (800.0, 600.0) };
                (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (w * k) as i32, y: (h * k) as i32 };
                return done;
            }
            // while Windows moves the window it runs its own loop, so a timer keeps the picture going
            WM_ENTERSIZEMOVE => {
                with(|s| s.moving = true);
                SetTimer(Some(hwnd), 1, 15, None);
            }
            WM_EXITSIZEMOVE => {
                with(|s| s.moving = false);
                let _ = KillTimer(Some(hwnd), 1);
            }
            WM_TIMER => {
                if with(|s| s.moving && (s.ui.more || s.due > 0 || s.last.elapsed().as_secs_f32() > s.ui.wake)) == Some(true) {
                    let _ = tick(hwnd);
                }
                return done;
            }
            WAKE => {
                if asleep(hwnd) {
                    let _ = tick(hwnd);
                }
                with(|s| s.due = s.due.max(1));
                return done;
            }
            SHOW => {
                if !IsWindowVisible(hwnd).as_bool() {
                    tray(hwnd, false);
                    let _ = ShowWindow(hwnd, SW_SHOW);
                    with(|s| s.due = 2);
                }
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                if !MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL).is_invalid() {
                    let _ = SetForegroundWindow(hwnd); // not while being tested outside every screen
                }
                return done;
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                with(|s| s.due = s.due.max(1));
                return done;
            }
            WM_CLOSE if with(|s| s.app.set.tray && !s.app.quitting && s.app.signed_in) == Some(true) && tray(hwnd, true) => {
                with(|s| s.app.store());
                let _ = ShowWindow(hwnd, SW_HIDE);
                return done;
            }
            TRAY => {
                match lp.0 as u32 & 0xffff {
                    WM_LBUTTONUP => drop(PostMessageW(Some(hwnd), SHOW, WPARAM(0), LPARAM(0))),
                    WM_RBUTTONUP => tray_menu(hwnd),
                    _ => {}
                }
                return done;
            }
            // Explorer restarted and forgot its icons
            _ if m == *TASKBAR && !IsWindowVisible(hwnd).as_bool() => drop(tray(hwnd, true)),
            // everything was saved when the curtain closed, and the new copy may have changed it since
            WM_CLOSE | WM_ENDSESSION if with(|s| s.app.handed) == Some(true) => {
                PostQuitMessage(0);
                return done;
            }
            WM_CLOSE | WM_ENDSESSION => {
                tray(hwnd, false);
                if with(|s| s.app.mini) == Some(true) {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    mini(hwnd); // the big window's place is the one to remember
                }
                remember(hwnd);
                let _ = ShowWindow(hwnd, SW_HIDE);
                PostQuitMessage(0);
                return done;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, m, wp, lp)
    }
}

// ---------- clipboard ----------

fn paste() -> String {
    unsafe {
        if OpenClipboard(None).is_err() {
            return String::new();
        }
        let mut out = String::new();
        if let Ok(h) = GetClipboardData(CF_UNICODETEXT.0 as u32) {
            let p = GlobalLock(HGLOBAL(h.0)) as *const u16;
            if !p.is_null() {
                let max = GlobalSize(HGLOBAL(h.0)) / 2;
                let s = std::slice::from_raw_parts(p, max);
                out = String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(max)]);
                let _ = GlobalUnlock(HGLOBAL(h.0));
            }
        }
        let _ = CloseClipboard();
        out
    }
}

fn copy(s: &str) {
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let t: Vec<u16> = s.encode_utf16().chain([0]).collect();
        if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, t.len() * 2) {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(t.as_ptr(), p, t.len());
                let _ = GlobalUnlock(h);
                let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(h.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Thousands of random clicks, scrolls and keys on a copy that only draws into memory: nothing may crash or crawl.
    #[test]
    #[ignore] // needs a taskbar to put the icon on
    fn closing_hides_and_quitting_quits() {
        unsafe {
            let inst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            let name = w!("RustifyTest");
            RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: inst, lpszClassName: name, ..Default::default() });
            let hwnd = CreateWindowExW(WS_EX_NOACTIVATE, name, name, WS_POPUP, -6000, 0, 900, 600, None, None, Some(inst), None).unwrap();
            let mut st = state(Gfx::new().unwrap(), true, || {});
            st.ui.g.attach(hwnd, 900, 600).unwrap();
            (st.app.signed_in, st.app.set.tray) = (true, true);
            S.with(|s| *s.borrow_mut() = Some(st));
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            assert!(!asleep(hwnd));
            SendMessageW(hwnd, WM_CLOSE, None, None);
            assert!(asleep(hwnd), "the X only hides it");
            tick(hwnd).unwrap(); // goes on working without drawing
            SendMessageW(hwnd, SHOW, None, None);
            assert!(!asleep(hwnd), "the icon brings it back");
            with(|s| s.app.acts.push(Act::Quit));
            tick(hwnd).unwrap();
            let (mut m, mut quit) = (MSG::default(), false);
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                quit |= m.message == WM_QUIT;
                DispatchMessageW(&m);
            }
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                quit |= m.message == WM_QUIT;
            }
            assert!(quit, "quitting really quits");
            drop(S.with(|s| s.take()));
        }
    }

    /// Both halves of an update, one after the other: closing once Update was clicked, and opening in the new copy.
    #[test]
    fn the_curtain_closes_hands_over_once_and_opens() {
        let mut st = state(Gfx::new().unwrap(), true, || {});
        st.ui.g.attach_offscreen(1000, 700).unwrap();
        st.app.news = Some((crate::update::News::made_up("9.9.9"), crate::update::Step::Out));
        st.frame().unwrap();
        st.app.acts.push(Act::Update);
        let t = Instant::now();
        let mut handed = 0;
        while t.elapsed().as_secs_f32() < 4.0 && handed == 0 {
            st.frame().unwrap();
            handed += st.app.win.drain(..).filter(|a| matches!(a, Act::HandOver)).count();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!((handed, st.app.veil.as_ref().map(|v| (v.fold, v.version.as_str()))), (1, Some((Fold::Waiting, "9.9.9"))));
        // it stays closed, asks only once, and nothing under it can be clicked
        let here = st.app.here;
        for _ in 0..20 {
            (st.ui.i.x, st.ui.i.y, st.ui.i.inside, st.ui.i.pressed, st.ui.i.released) = (60.0, 200.0, true, true, true);
            st.ui.i.keys.push(Key::Space);
            st.frame().unwrap();
        }
        assert!(st.app.win.is_empty() && st.app.here == here);

        st.app.veil = Some(Veil::new(Fold::Arrived, "9.9.9"));
        let t = Instant::now();
        while st.app.veil.is_some() {
            st.frame().unwrap();
            assert!(t.elapsed().as_secs() < 4);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(t.elapsed().as_secs_f32() > 2.0 && st.app.win.is_empty());
    }

    #[test]
    fn media_keys_work_while_minimised() {
        let mut st = state(Gfx::new().unwrap(), true, || {});
        let until = |st: &mut State, f: &dyn Fn(&App) -> bool| {
            for _ in 0..200 {
                st.doze();
                if f(&st.app) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("nothing happened");
        };
        until(&mut st, &|a| a.signed_in);
        st.app.acts.push(Act::Go(Route::Page("spotify:playlist:demo0".into())));
        until(&mut st, &|a| a.tracks_of("spotify:playlist:demo0").is_some());
        acts_play(&mut st.app);
        until(&mut st, &|a| a.p.playing);
        let song = |a: &App| a.p.cur.as_ref().unwrap().uri.clone();
        let first = song(&st.app);
        smtc::press(smtc::Press::Next);
        until(&mut st, &|a| song(a) != first);
        smtc::press(smtc::Press::Pause);
        until(&mut st, &|a| !a.p.playing);
        smtc::press(smtc::Press::Prev);
        until(&mut st, &|a| song(a) == first);
    }

    #[test]
    fn hovering_never_moves_the_panels() {
        hovering(false)
    }

    #[test]
    fn hovering_never_moves_the_classic_panels() {
        hovering(true)
    }

    /// What opened a menu closes it again, in both looks.
    #[test]
    fn a_second_click_closes_the_menu() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let mut st = state(Gfx::new().unwrap(), true, || {});
        st.ui.g.attach_offscreen(1370, 835).unwrap();
        for (classic, x, y) in [(true, 38.0, 33.0), (false, 70.0, 30.0)] {
            st.app.set.classic = classic;
            (st.ui.i.x, st.ui.i.y, st.ui.i.inside) = (x, y, true);
            for n in 0..6 {
                st.app.taps.clear(); // these are slow clicks
                for _ in 0..3 {
                    st.frame().unwrap();
                }
                (st.ui.i.down, st.ui.i.pressed) = (true, true);
                st.frame().unwrap();
                (st.ui.i.down, st.ui.i.released) = (false, true);
                st.frame().unwrap();
                st.frame().unwrap();
                assert_eq!(st.app.menu.is_some(), n % 2 == 0, "classic {classic}, click {n}");
            }
        }
    }

    /// Pictures of a few turns, in study/shots/v.
    #[test]
    #[ignore]
    fn quiet_pictures() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        for (name, classic, w, h, turns) in [("s1", false, 1370, 835, 5), ("s2", true, 1370, 835, 3), ("s3", false, 840, 640, 2), ("s4", true, 1370, 835, 60)] {
            let mut st = state(Gfx::new().unwrap(), true, || {});
            st.ui.g.attach_offscreen(w, h).unwrap();
            st.app.set.classic = classic;
            st.app.set.right = 0;
            st.app.acts.push(Act::Go(Route::Spare));
            (0..60).for_each(|_| st.frame().unwrap());
            let t = Instant::now();
            let mut n = 7;
            while t.elapsed().as_secs() < 14 {
                let g = st.app.spare.as_mut().unwrap();
                if g.turns.len() < turns * 2 && g.mine() && g.waiting == 0 {
                    let m = g.now().moves();
                    n = n * 31 % 9973 + 7;
                    g.play(m[n % m.len()]);
                } else if g.waiting == 0 && (g.turns.len() >= turns * 2 || g.over().is_some()) {
                    break;
                }
                st.frame().unwrap();
                std::thread::sleep(Duration::from_millis(3));
            }
            // pick one up, to see where it can go
            let g = st.app.spare.as_mut().unwrap();
            g.chosen = g.now().moves().iter().map(|m| m.from).max_by_key(|f| g.now().moves().iter().filter(|m| m.from == *f).count());
            (st.ui.i.x, st.ui.i.y, st.ui.i.inside) = (w as f32 - 40.0, 20.0, true);
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(8));
                st.frame().unwrap();
            }
            st.ui.g.save_png(&format!("study/shots/v/{name}.png")).unwrap();
        }
    }

    /// Many quick clicks on the logo, in both looks. Then a move by clicking and one by pulling, each answered.
    #[test]
    fn quick_clicks_lead_there() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let mut st = state(Gfx::new().unwrap(), true, || {});
        st.ui.g.attach_offscreen(1370, 835).unwrap();
        for (classic, x, y) in [(true, 38.0, 33.0), (false, 70.0, 30.0)] {
            st.app.set.classic = classic;
            st.app.acts.push(Act::Go(Route::Home));
            st.frame().unwrap();
            (st.ui.i.x, st.ui.i.y, st.ui.i.inside) = (x, y, true);
            for n in 0..7 {
                assert!(*st.app.route() != Route::Spare, "classic {classic}, after {n}");
                st.frame().unwrap();
                (st.ui.i.down, st.ui.i.pressed) = (true, true);
                st.frame().unwrap();
                (st.ui.i.down, st.ui.i.released) = (false, true);
                st.frame().unwrap();
                st.frame().unwrap();
            }
            assert!(*st.app.route() == Route::Spare && st.app.menu.is_none(), "classic {classic}");
            (0..40).for_each(|_| st.frame().unwrap());
            for (from, to, pull) in [(52u8, 36u8, false), (62, 45, true)] {
                let g = st.app.spare.as_ref().unwrap();
                if g.turns.len() > 3 {
                    break; // the second look finds the first one's game
                }
                let (n, at) = (g.turns.len(), |i: u8| rect(g.inside.x + (i % 8) as f32 * g.inside.w / 8.0, g.inside.y + (i / 8) as f32 * g.inside.h / 8.0, g.inside.w / 8.0, g.inside.h / 8.0));
                let (a, b) = (at(from), at(to));
                for (p, down, up) in if pull { vec![(a, true, false), (b, false, false), (b, false, true)] } else { vec![(a, true, false), (a, false, true), (b, true, false), (b, false, true)] } {
                    (st.ui.i.x, st.ui.i.y) = (p.cx(), p.cy());
                    st.frame().unwrap();
                    (st.ui.i.pressed, st.ui.i.released) = (down, up);
                    st.frame().unwrap();
                }
                let t = Instant::now();
                while st.app.spare.as_ref().unwrap().turns.len() < n + 2 {
                    assert!(t.elapsed().as_secs() < 20, "no answer to {from}-{to}");
                    st.frame().unwrap();
                    std::thread::sleep(Duration::from_millis(3));
                }
                assert_eq!(st.app.spare.as_ref().unwrap().turns[n].m.to, to);
            }
        }
    }

    fn hovering(classic: bool) {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let mut st = state(Gfx::new().unwrap(), true, || {});
        st.ui.g.attach_offscreen(1370, 835).unwrap();
        st.app.set.classic = classic;
        for (lib, right) in [(true, 1), (false, 1), (false, 0), (true, 0)] {
            (st.app.set.lib_open, st.app.set.right) = (lib, right);
            // until they have slid into place
            let (mut still, mut same) = ((0.0, 0.0), 0);
            while same < 30 {
                std::thread::sleep(Duration::from_millis(2));
                st.frame().unwrap();
                same = if st.app.panels == still { same + 1 } else { 0 };
                still = st.app.panels;
            }
            st.ui.i.inside = true;
            for n in 0..1300 {
                (st.ui.i.x, st.ui.i.y) = ((n % 50) as f32 * 26.0 + 8.0, (n / 50) as f32 * 31.0 + 8.0);
                st.frame().unwrap();
                assert_eq!(st.app.panels, still, "library open {lib}, right {right}, mouse at {},{}", st.ui.i.x, st.ui.i.y);
            }
            st.ui.i.inside = false;
        }
    }

    #[test]
    fn random_use() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let mut st = state(Gfx::new().unwrap(), true, || {});
        let mut seed = 0x9E3779B97F4A7C15u64;
        let mut roll = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let (mut times, mut seen) = (vec![], std::collections::HashSet::new());
        for (w, h) in [(1370u32, 835u32), (840, 610), (2560, 1400)] {
            st.ui.g.attach_offscreen(w, h).unwrap();
            for n in 0..2500 {
                let i = &mut st.ui.i;
                i.inside = true;
                if n % 4 == 0 {
                    (i.x, i.y) = (roll(w as u64) as f32, roll(h as u64) as f32);
                }
                match n % 4 {
                    1 => (i.down, i.pressed, i.double) = (true, true, roll(6) == 0),
                    2 => (i.down, i.released) = (false, true),
                    3 => match roll(12) {
                        0 => i.right = true,
                        1..=5 => i.wheel = roll(9) as f32 - 5.0,
                        6 => i.text = ["a", "ne", "é", "x y"][roll(4) as usize].into(),
                        7 => i.keys = vec![[Key::Back, Key::Enter, Key::Down, Key::Up, Key::Esc, Key::Left, Key::End, Key::Space, Key::Char('L'), Key::Char('A')][roll(10) as usize]],
                        8 if roll(3) == 0 => st.app.acts.push(Act::Seek(170_000)),
                        _ => {}
                    },
                    _ => {}
                }
                let t = Instant::now();
                st.frame().unwrap();
                times.push(t.elapsed().as_secs_f32() * 1000.0);
                st.app.win.clear(); // no real window, no real clipboard
                st.app.full = n % 500 > 480;
                if n % 250 == 0 {
                    // both looks take turns, and the new one's stage opens now and then
                    st.app.set.classic = n % 500 == 250;
                    (st.app.stage, st.app.set.stage, st.app.set.pulse) = (n % 1000 == 500, (n / 500 % 3) as u8, (n / 500 % 5) as u8);
                }
                st.app.mini = (460..470).contains(&(n % 500));
                seen.insert(std::mem::discriminant(st.app.route()));
            }
        }
        times.sort_by(f32::total_cmp);
        let at = |p: f32| times[(times.len() as f32 * p) as usize];
        println!("{} frames: half under {:.2} ms, 99% under {:.2} ms, worst {:.1} ms; {} kinds of page", times.len(), at(0.5), at(0.99), times.last().unwrap(), seen.len());
        assert!(seen.len() >= 5, "too few pages reached");
        // GitHub's build machines have no graphics card, so their speed says nothing about a real PC's.
        if std::env::var_os("CI").is_none() {
            assert!(at(0.99) < 16.0, "too slow for 60 frames a second");
        }
    }
}
