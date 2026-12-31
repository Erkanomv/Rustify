//! Every screen, described once per frame.
use crate::app::*;
use crate::gfx::*;
use crate::model::*;
use crate::player::Status;
use crate::update::Step;
use crate::words::PAUSE;
use crate::sound::{BANDS, LOCAL, is_gone, is_local};
use crate::ui::*;
use std::sync::Arc;

mod fresh;
mod spare;
pub mod veil;

const TOP: f32 = 64.0;
const BAR: f32 = 88.0;
const GAP: f32 = 8.0;

/// Draws one frame. Returns the areas of the title bar that react to clicks, so the rest can drag the window.
pub fn draw(app: &mut App, ui: &mut Ui) -> Vec<Rect> {
    let (w, h) = (ui.g.size.0 as f32 / ui.g.scale, ui.g.size.1 as f32 / ui.g.scale);
    if app.restart_soon && !app.mini && !app.full && let Some((n, Step::Ready)) = &app.news {
        app.veil = Some(Veil::new(Fold::Closing, &n.version));
        app.restart_soon = false;
    }
    veil::step(app, ui);
    let Some(v) = &app.veil else { return screen(app, ui, w, h) };
    // nothing under the curtain reacts, and once it's closed nothing under it is drawn
    let keep = std::mem::take(&mut ui.i);
    if veil::shut(v, v.since.elapsed().as_secs_f32(), app.set.still) < 1.0 {
        screen(app, ui, w, h);
    } else {
        looks(app, ui);
    }
    ui.i = keep;
    veil::draw(app, ui, w, h);
    vec![]
}

/// The window's shape, the look and the fonts, as set.
fn looks(app: &App, ui: &mut Ui) {
    // its panels stand 8 inside and are 18 round, so both curves share a centre
    ui.g.window = if app.set.classic || app.full || app.zoomed { 0.0 } else { 26.0 };
    ui.fresh = !app.set.classic;
    ui.g.soft_look = ui.fresh;
    ui.g.set_blur(app.set.blur);
    ui.g.set_fonts(&app.set.font, if app.set.lyrics_font.is_empty() { &app.set.font } else { &app.set.lyrics_font }, app.set.lyrics_weight);
}

fn screen(app: &mut App, ui: &mut Ui, w: f32, h: f32) -> Vec<Rect> {
    looks(app, ui);
    if app.need_login && !app.demo {
        login(app, ui, w, h);
        return caption(app, ui, w, 32.0);
    }
    swap(app, ui);
    if ui.i.pressed {
        app.shut = None;
    }
    if app.mini {
        let hot = mini(app, ui, w, h);
        toast(app, ui, w, h);
        return hot;
    }
    if ui.fresh {
        return fresh::draw(app, ui, w, h);
    }
    if app.full && app.p.cur.is_some() {
        full(app, ui, w, h);
        bar(app, ui, rect(0.0, h - BAR, w, BAR));
        toast(app, ui, w, h);
        menu(app, ui, w, h);
        sheet(app, ui, w, h);
        return vec![];
    }
    let strip = if news(app).is_some() { 48.0 } else { 0.0 };
    let body = rect(GAP, TOP + strip, w - 2.0 * GAP, h - TOP - BAR - strip);
    let lyrics = *app.route() == Route::Lyrics;

    let (lib_w, unfold, right_w, slide) = widths(app, ui, body.w);
    let lib = rect(body.x, body.y, 72.0 + (lib_w - 72.0) * unfold, body.h);
    let right_x = body.right() + GAP - if right_w > 0.0 { (right_w + GAP) * slide } else { 0.0 };
    let main = rect(lib.right() + GAP, body.y, right_x - GAP - lib.right() - GAP, body.h);

    app.panels = (lib.right(), right_x);
    if lib.w < lib_w {
        // sliding: the open panel keeps its layout and is uncovered bit by bit
        ui.push(lib);
        library(app, ui, rect(lib.x, lib.y, lib_w, lib.h), 1.0);
        ui.pop();
        ui.g.corners(lib, 8.0, BLACK);
    } else {
        library(app, ui, lib, 1.0);
    }
    if lyrics { lyrics_page(app, ui, main) } else { main_view(app, ui, main) }
    if right_w > 0.0 {
        let r = rect(right_x, body.y, right_w, body.h);
        match app.right_was {
            2 => queue(app, ui, r, false),
            3 => friends(app, ui, r),
            4 => fresh::words_panel(app, ui, r),
            _ => now_playing(app, ui, r),
        }
        resizer(app, ui, rect(main.right(), body.y, GAP, body.h), 1);
    }
    if lib_w > 72.0 {
        resizer(app, ui, rect(lib.right(), body.y, GAP, body.h), 0);
    }
    bar(app, ui, rect(0.0, h - BAR, w, BAR));
    let hot = top_bar(app, ui, w);
    if strip > 0.0 {
        banner(app, ui, rect(GAP, TOP, w - 2.0 * GAP, strip - GAP));
    }
    if app.sel.here != app.here {
        app.sel = Default::default();
    }
    dragged(app, ui);
    toast(app, ui, w, h);
    menu(app, ui, w, h);
    sort_menu(app, ui);
    sheet(app, ui, w, h);
    hot
}

/// How wide the library and the right panel are when open, each with how far it's open.
fn widths(app: &mut App, ui: &mut Ui, all: f32) -> (f32, f32, f32, f32) {
    // the panels give way in Spotify's order: the right one goes first, then the library folds to icons
    if app.set.right > 0 {
        app.right_was = app.set.right;
    }
    let slide = ui.ease(id("right open"), if app.set.right > 0 { 1.0 } else { 0.0 }, 18.0);
    let unfold = ui.ease(id("lib open"), if app.set.lib_open { 1.0 } else { 0.0 }, 18.0);
    let mut lib_w = if unfold > 0.0 { app.set.lib_w } else { 72.0 };
    let room = |l: f32, r: f32| all - l - GAP - if r > 0.0 { r + GAP } else { 0.0 };
    // the page gets 520 as long as the right panel keeps 300, and never less than 416
    let fit = |l: f32| if slide > 0.0 { (room(l, 0.0) - GAP - 520.0).max(300.0).min(app.set.right_w) } else { 0.0 };
    let mut right_w = fit(lib_w);
    if room(lib_w, right_w) < 416.0 {
        lib_w = 72.0;
        right_w = fit(lib_w);
    }
    if room(lib_w, right_w) < 416.0 {
        right_w = 0.0;
    }
    (lib_w, unfold, right_w, slide)
}

fn dragged(app: &mut App, ui: &mut Ui) {
    if app.lib_drag.is_some() || !app.song_drag.is_empty() {
        // what is dragged travels with the cursor
        let name = match &app.lib_drag {
            Some(u) if u == LIKED => "Liked Songs".to_owned(),
            Some(u) if u == LOCAL => "Local files".into(),
            Some(u) => app.lib.items.iter().find(|i| i.uri == *u).map_or(String::new(), |i| i.title.clone()),
            None if app.song_drag.len() == 1 => app.song_drag[0].title.clone(),
            None => songs(app.song_drag.len()),
        };
        let gw = (ui.g.width(&name, 14.0, W::Regular) + 24.0).min(260.0);
        let g = rect(ui.i.x + 14.0, ui.i.y + 10.0, gw, 32.0);
        ui.g.shadow(g, 4.0, 16.0, 6.0, 0.5);
        ui.g.round(g, 4.0, Color(0x3e3e3e, 1.0));
        ui.g.text(&name, 14.0, W::Regular, g.x + 12.0, g.cy(), gw - 24.0, WHITE);
        if !ui.i.down {
            app.song_drag.clear();
        }
    }
}

/// The newer version to tell about, unless its banner was closed.
fn news(app: &App) -> Option<(String, Step)> {
    app.news.as_ref().filter(|n| n.1 != Step::Out || n.0.version != app.set.skip).map(|n| (n.0.version.clone(), n.1))
}

fn banner(app: &mut App, ui: &mut Ui, r: Rect) {
    let Some((v, step)) = news(app) else { return };
    ui.g.round(r, 8.0, RUST.mix(BLACK, 0.72));
    let (text, go) = match step {
        Step::Out => (format!("Rustify {v} is out"), Some(("Update", Act::Update))),
        Step::Getting if app.restart_soon => (format!("Getting Rustify {v}. It restarts by itself in a moment."), None),
        Step::Getting => (format!("Getting Rustify {v}. The music keeps playing."), None),
        Step::Ready => (format!("Rustify {v} is installed. It starts with the next restart."), Some(("Restart now", Act::Restart))),
        Step::Failed => ("The update didn't arrive. Check your connection.".into(), Some(("Try again", Act::Update))),
    };
    let mut right = r.right() - 12.0;
    if step == Step::Getting {
        let got = crate::update::GOT.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
        let got = ui.ease(id("news got"), got, 8.0);
        ui.g.arc(right - 14.0, r.cy(), 9.0, 0.0, std::f32::consts::TAU, 2.5, WHITE.a(0.18));
        if got > 0.01 {
            ui.g.arc(right - 14.0, r.cy(), 9.0, 0.0, std::f32::consts::TAU * got, 2.5, RUST);
        }
        ui.wake_in(1.0 / 20.0); // the download doesn't call
        right -= 32.0;
    }
    if step == Step::Out {
        if ui.icon_btn(id("news x"), "close", right - 12.0, r.cy(), 12.0, SUB, "Not now").click {
            app.acts.push(Act::Later);
        }
        right -= 36.0;
    }
    if let Some((label, act)) = go {
        let bw = ui.g.width(label, 13.0, W::Bold) + 28.0;
        let b = rect(right - bw, r.cy() - 14.0, bw, 28.0);
        let h = ui.button(id("news go"), b);
        ui.g.round(b, 14.0, if h.over { Color(0xff9560, 1.0) } else { RUST });
        ui.g.text_mid(label, 13.0, W::Bold, b.cx(), b.cy(), BLACK);
        if h.click {
            app.acts.push(act);
        }
        right = b.x - 16.0;
    }
    if step != Step::Getting && step != Step::Failed {
        let lw = ui.g.width("What's new", 13.0, W::Regular);
        if ui.link(id("news what"), "What's new", 13.0, W::Regular, right - lw, r.cy(), lw + 4.0, SUB).0.click {
            app.acts.push(Act::Web("https://github.com/Erkanomv/Rustify/releases/latest"));
        }
        right -= lw + 16.0;
    }
    ui.g.text(&text, 14.0, W::Bold, r.x + 16.0, r.cy(), right - r.x - 16.0, WHITE);
}

/// Full screen: the cover large and centred on its own colour, or the lyrics when they're open.
// ---------- one song giving way to the next ----------

/// The covers that pass softly from one song to the next.
const COVERS: [&str; 4] = ["bar cover", "now cover", "full cover", "mini cover"];

fn swap(app: &mut App, ui: &mut Ui) {
    let Some(t) = app.p.cur.clone() else { return };
    if app.swap.now.as_ref().is_none_or(|n| n.uri != t.uri) {
        app.swap.old = app.swap.now.replace(t);
        app.swap.at = std::time::Instant::now();
        let from = if app.swap.old.is_some() { 0.0 } else { 1.0 };
        ui.settle(id("swap text"), from);
        for c in COVERS {
            ui.settle(id((c, "swap")), from);
        }
    }
    if app.swap.at.elapsed().as_secs_f32() > 2.5 {
        app.swap.old = None;
    }
    app.swap.text = ui.ease(id("swap text"), 1.0, 11.0);
}

/// How far a cover has changed over. It waits for the new picture, so there's never an empty frame in between.
fn swapped(app: &App, ui: &mut Ui, name: &'static str, t: &Track, r: Rect) -> f32 {
    if app.swap.old.as_ref().is_none_or(|o| o.cover == t.cover) {
        return 1.0;
    }
    let here = ui.ready(&t.cover, r) || app.swap.at.elapsed().as_secs_f32() > 1.2;
    if !here {
        ui.wake_in(0.3);
    }
    ui.ease(id((name, "swap")), if here { 1.0 } else { 0.0 }, 8.0)
}

fn swap_cover(app: &App, ui: &mut Ui, name: &'static str, t: &Track, r: Rect, radius: f32) -> f32 {
    let v = swapped(app, ui, name, t, r);
    if let Some(o) = app.swap.old.as_ref().filter(|_| v < 1.0) {
        ui.pic(&o.cover, r, radius, 1.0);
    }
    if v > 0.0 {
        ui.pic(&t.cover, r, radius, v);
    }
    v
}

/// The old song with how visible its name still is, how visible the new one is, and how far below its place that stands.
fn swap_names(app: &App) -> (Option<(Arc<Track>, f32)>, f32, f32) {
    let v = app.swap.text;
    match &app.swap.old {
        Some(o) if v < 1.0 => {
            let a = ((v - 0.35) / 0.65).max(0.0);
            ((v < 0.4).then(|| (o.clone(), 1.0 - v / 0.4)), a, (1.0 - a) * 5.0)
        }
        _ => (None, 1.0, 0.0),
    }
}

/// The small window that stays on top. Returns the part of it that isn't for dragging.
fn mini(app: &mut App, ui: &mut Ui, w: f32, h: f32) -> Vec<Rect> {
    const FOOT: f32 = 122.0;
    ui.g.fill(rect(0.0, 0.0, w, h), BASE);
    let s = (h - FOOT - 8.0).min(w - 16.0);
    let top = h - FOOT;
    // too low for a cover above the names: it goes beside them
    let low = s < 72.0;
    let c = if low { rect(12.0, top + 7.0, 44.0, 44.0) } else { rect((w - s) / 2.0, 8.0 + ((h - FOOT - 8.0 - s) / 2.0).max(0.0), s, s) };
    let x = if low { 68.0 } else { 12.0 };
    let tw = w - x - 12.0 - 68.0;
    if let Some(t) = app.p.cur.clone() {
        swap_cover(app, ui, "mini cover", &t, c, if low { 6.0 } else { ui.look(6.0, 18.0) });
        let (old, a, dy) = swap_names(app);
        if let Some((o, a)) = old {
            ui.g.text(&o.title, 14.0, W::Bold, x, top + 20.0, tw, WHITE.a(a));
            ui.g.text(&o.artist_line(), 12.0, W::Regular, x, top + 38.0, tw, SUB.a(a));
        }
        ui.g.text(&t.title, 14.0, W::Bold, x, top + 20.0 + dy, tw, WHITE.a(a));
        ui.g.text(&t.artist_line(), 12.0, W::Regular, x, top + 38.0 + dy, tw, SUB.a(a));
        let on = app.liked.contains(&t.uri);
        if !is_local(&t.uri) && tick_btn(ui, id("mini like"), w - 56.0, top + 28.0, 16.0, on, if on { "Remove from Liked Songs" } else { "Save to Liked Songs" }) {
            app.acts.push(Act::Like(t));
        }
    } else {
        ui.g.text_mid("Nothing playing", 14.0, W::Bold, c.cx(), c.cy(), SUB);
    }
    if ui.icon_btn(id("mini off"), "mini", w - 24.0, top + 28.0, 16.0, SUB, "Back to the big window").click {
        app.acts.push(Act::Mini);
    }
    seek(app, ui, rect(12.0, top + 56.0, w - 24.0, 4.0));
    transport(app, ui, w / 2.0, top + 90.0, true);
    vec![rect(0.0, top, w, FOOT)]
}

fn full(app: &mut App, ui: &mut Ui, w: f32, h: f32) {
    let r = rect(0.0, 0.0, w, h - BAR);
    if *app.route() == Route::Lyrics {
        return lyrics_page(app, ui, r);
    }
    let Some(t) = app.p.cur.clone() else { return };
    behind(app, ui, rect(0.0, 0.0, w, h), &t, false);
    let s = (h - BAR - 220.0).min(w * 0.6).max(160.0);
    let p = Rect::centered(w / 2.0, (h - BAR - 80.0) / 2.0, s, s);
    let was = app.swap.old.clone().filter(|o| o.cover != t.cover);
    let v = swapped(app, ui, "full cover", &t, p);
    match was.filter(|_| v < 1.0) {
        Some(o) => {
            ui.g.shadow(p, 8.0, 60.0, 8.0, 0.5);
            ui.pic(&o.cover, p, 8.0, 1.0);
        }
        None => ui.g.shadow(p, 8.0, 60.0, 8.0, 0.5),
    }
    ui.pic(&t.cover, p, 8.0, v);
    let (old, a, dy) = swap_names(app);
    for (t, a, dy) in old.map(|(o, a)| (o, a, 0.0)).into_iter().chain([(t, a, dy)]) {
        ui.g.text_mid(&t.title, 32.0, W::Black, w / 2.0, p.bottom() + 40.0 + dy, WHITE.a(a));
        ui.g.text_mid(&t.artist_line(), 16.0, W::Regular, w / 2.0, p.bottom() + 74.0 + dy, WHITE.a(0.7 * a));
    }
}

fn resizer(app: &mut App, ui: &mut Ui, r: Rect, which: u8) {
    let key = id(("resize", which));
    let h = ui.hit(key, r);
    if h.over && ui.i.pressed {
        ui.drag = Some(key);
    }
    let on = ui.drag == Some(key);
    if h.over || on {
        ui.cursor = Cursor::Size;
        ui.g.fill(rect(r.cx() - 0.5, r.y + 8.0, 1.0, r.h - 16.0), if on { WHITE } else { Color(0x7c7c7c, 1.0) });
    }
    if on {
        if which == 0 {
            app.set.lib_w = (ui.i.x - GAP).clamp(280.0, 420.0)
        } else {
            app.set.right_w = (ui.g.size.0 as f32 / ui.g.scale - GAP - ui.i.x).clamp(280.0, 420.0)
        }
    }
}

// ---------- the top ----------

/// The new look's window buttons: three round lights, which say what they do when the mouse is near.
fn lights(app: &mut App, ui: &mut Ui, w: f32) -> Vec<Rect> {
    // as far from the side as from the top, in line with the search field
    let (h, all) = (56.0, rect(w - 92.0, 0.0, 92.0, 56.0));
    let near = ui.over(all);
    let t = ui.ease(id("lights"), near as u8 as f32, 20.0);
    let items = [(Act::Minimize, 0xfebc2e), (Act::Maximize, 0x28c840), (Act::Shut, 0xff5f57)];
    for (i, (act, c)) in items.into_iter().enumerate() {
        // easier to hit than they look, and the last one reaches into the corner
        let r = rect(all.x + 9.0 + i as f32 * 22.0, 0.0, if i == 2 { 39.0 } else { 22.0 }, h);
        let (cx, cy) = (all.x + 20.0 + i as f32 * 22.0, h / 2.0);
        let hit = ui.hit(id(("cap", i)), r);
        ui.g.circle(cx, cy, 7.0, Color(c, 1.0).mix(BLACK, if hit.held { 0.25 } else { 0.0 }));
        if t > 0.0 {
            let c = BLACK.a(0.6 * t);
            let e = if i == 2 { 2.4 } else { 3.2 };
            if i == 2 {
                ui.g.line(&[(cx - e, cy - e), (cx + e, cy + e)], 1.4, c);
                ui.g.line(&[(cx - e, cy + e), (cx + e, cy - e)], 1.4, c);
            } else {
                ui.g.line(&[(cx - e, cy), (cx + e, cy)], 1.4, c);
            }
            if i == 1 && !app.maximized {
                ui.g.line(&[(cx, cy - e), (cx, cy + e)], 1.4, c);
            }
        }
        if hit.click {
            app.acts.push(act);
        }
    }
    vec![all]
}

fn caption(app: &mut App, ui: &mut Ui, w: f32, h: f32) -> Vec<Rect> {
    if ui.fresh {
        return lights(app, ui, w);
    }
    let mut hot = vec![];
    let items = [("min", Act::Minimize), (if app.maximized { "restore" } else { "max" }, Act::Maximize), ("x", Act::Shut)];
    for (i, (icon, act)) in items.into_iter().enumerate() {
        let r = rect(w - 134.4 + i as f32 * 44.8, 0.0, 44.8, h);
        let hit = ui.hit(id(("cap", i)), r);
        if hit.over {
            ui.g.fill(r, if i == 2 { Color(0xe81123, 1.0) } else { Color(0xffffff, 0.12) });
        }
        ui.g.icon(icon, Rect::centered(r.cx(), r.cy(), 16.0, 16.0), if hit.over { WHITE } else { SUB });
        if hit.click {
            app.acts.push(act);
        }
        hot.push(r);
    }
    hot
}

fn top_bar(app: &mut App, ui: &mut Ui, w: f32) -> Vec<Rect> {
    let cy = 32.0;
    let mut hot = caption(app, ui, w, TOP);
    if ui.icon_btn(id("dots"), "dots", 36.0, cy, 24.0, WHITE, "").click && !spare::tap(app) {
        let items = app_menu(app);
        app.acts.push(Act::Menu(20.0, 52.0, items));
    }
    let back = app.here > 0;
    let fwd = app.here + 1 < app.history.len();
    let off = Color(0x535353, 1.0);
    if ui.icon_btn(id("back"), "back", 83.0, cy, 18.0, if back { SUB } else { off }, if back { "Go back" } else { "" }).click && back {
        app.acts.push(Act::Back);
    }
    if ui.icon_btn(id("fwd"), "fwd", 116.0, cy, 18.0, if fwd { SUB } else { off }, if fwd { "Go forward" } else { "" }).click && fwd {
        app.acts.push(Act::Forward);
    }
    hot.extend([rect(16.0, 12.0, 120.0, 40.0)]);

    // home and search sit in the middle of the window, 474 wide, and shrink when it's tight
    let sw = 474.0f32.min(w - 2.0 * 234.0);
    let x0 = (w - sw - 56.0) / 2.0;
    let home = rect(x0, 8.0, 48.0, 48.0);
    let hh = ui.button(id("home"), home);
    let t = ui.ease(id("home"), if hh.over { 1.0 } else { 0.0 }, 22.0);
    ui.g.circle(home.cx(), cy, 24.0 * (1.0 + 0.04 * t), RAISED.mix(HILITE, t));
    let on = *app.route() == Route::Home;
    ui.g.icon(if on { "home_on" } else { "home" }, Rect::centered(home.cx(), cy, 24.0, 24.0), if on { WHITE } else { SUB.mix(WHITE, t) });
    if hh.over {
        ui.tip(id("home"), "Home", home);
    }
    if hh.click {
        app.acts.push(Act::Go(Route::Home));
    }

    let s = rect(x0 + 56.0, 8.0, sw, 48.0);
    search_box(app, ui, s);
    hot.push(rect(x0, 8.0, sw + 56.0, 48.0));

    // account
    let ax = w - 134.4 - 39.6;
    let a = Rect::centered(ax, cy, 48.0, 48.0);
    let ah = ui.button(id("me"), a);
    ui.g.circle(ax, cy, 24.0, if ah.over { HILITE } else { RAISED });
    if app.lib.face.is_empty() {
        ui.g.circle(ax, cy, 16.0, Color(0x535353, 1.0));
        let who = app.lib.user.chars().next().unwrap_or('R').to_uppercase().to_string();
        ui.g.text_mid(&who, 14.0, W::Bold, ax, cy, WHITE);
    } else {
        ui.pic(&app.lib.face.clone(), Rect::centered(ax, cy, 32.0, 32.0), 16.0, 1.0);
    }
    if ah.over {
        let name = app.lib.user.clone();
        ui.tip(id("me"), &name, a);
    }
    if ah.click {
        app.acts.push(me_menu(app, ax - 172.0, 60.0));
    }
    hot.push(a);
    let fx = ax - 48.0;
    if fx - 20.0 > s.right() {
        let on = app.set.right == 3;
        if ui.icon_btn(id("friends"), "people", fx, cy, 20.0, if on { RUST } else { SUB }, "Friend activity").click {
            app.acts.push(Act::Right(3));
        }
        hot.push(Rect::centered(fx, cy, 36.0, 36.0));
        let nx = fx - 40.0;
        if nx - 20.0 > s.right() && app.signed_in {
            let on = matches!(app.route(), Route::Page(u) if u == NEW);
            if ui.icon_btn(id("new releases"), "bell", nx, cy, 18.0, if on { RUST } else { SUB }, "New releases").click {
                app.acts.push(Act::Go(Route::Page(NEW.into())));
            }
            hot.push(Rect::centered(nx, cy, 36.0, 36.0));
        }
    }

    if app.drop_open && app.field.focus {
        search_drop(app, ui, s);
    }
    hot
}

/// The box at the top to search everything with.
fn search_box(app: &mut App, ui: &mut Ui, s: Rect) {
    // the new look has Browse on the left, and only while that's folded in the field
    let fold = ui.fresh && app.panels.0 < 100.0 && s.w > 180.0;
    let (cy, sw, small) = (s.cy(), if ui.fresh { 0.0 } else { s.w }, ui.fresh);
    let (is, ts, tx) = if small { (16.0, 14.0, s.x + 40.0) } else { (24.0, 16.0, s.x + 48.0) };
    let h = ui.hit(id("search"), s);
    if h.over {
        ui.cursor = Cursor::Text;
    }
    let t = ui.ease(id("search"), if h.over || app.field.focus { 1.0 } else { 0.0 }, 22.0);
    ui.g.round(s, 24.0, RAISED.mix(HILITE, t));
    if app.field.focus {
        ui.g.outline(s, 24.0, if small { 1.5 } else { 2.0 }, WHITE);
    } else if h.over {
        ui.g.outline(s, 24.0, 1.0, Color(0x7c7c7c, 0.6));
    }
    let si = ui.button(id("search go"), rect(s.x + 8.0, cy - 16.0, 32.0, 32.0));
    ui.g.icon("search", Rect::centered(s.x + if small { 21.0 } else { 24.0 }, cy, is, is), SUB.mix(WHITE, t));
    let browse = rect(s.right() - 41.0, cy - 12.0, 24.0, 24.0);
    if sw > 300.0 {
        ui.g.fill(rect(browse.x - 12.5, cy - 12.0, 1.0, 24.0), Color(0x7c7c7c, 1.0));
        let on = *app.route() == Route::Browse;
        if ui.icon_btn(id("browse"), "browse", browse.cx(), cy, 24.0, if on { WHITE } else { SUB }, "Browse").click {
            app.acts.push(Act::Go(Route::Browse));
        }
    }
    if fold {
        let on = *app.route() == Route::Browse;
        if ui.icon_btn(id("browse"), "browse", s.right() - 22.0, cy, 17.0, if on { RUST } else { SUB }, "Browse").click {
            app.acts.push(Act::Go(Route::Browse));
        }
    }
    let end = s.right() - if fold { 28.0 } else { 0.0 };
    let edge = if small { end - 14.0 } else { browse.x - 20.0 } - if app.field.text.is_empty() { 0.0 } else if small { 22.0 } else { 34.0 };
    if app.field.text.is_empty() {
        ui.g.text(if small { "Search" } else { "Songs, artists, albums, playlists" }, ts, W::Regular, tx, cy, edge - tx, if app.field.focus { Color(0x7c7c7c, 1.0) } else { SUB });
    } else if ui.icon_btn(id("clear"), "close", if small { end - 20.0 } else { browse.x - 36.0 }, cy, if small { 13.0 } else { 20.0 }, SUB, "Clear search field").click {
        app.field.set("");
        app.field.focus = true;
        app.drop_open = true;
    }
    let shift = field_text(ui, &app.field, ts, tx, cy, edge - tx);
    if (h.over && ui.i.pressed && !si.over && ui.i.x < edge) || (si.over && ui.i.pressed) {
        app.field.focus = true;
        app.drop_open = true;
        app.lib_find.focus = false;
        let i = caret_at(ui, &app.field.text, ts, ui.i.x - tx + shift);
        app.field.caret = i;
        if !ui.i.shift {
            app.field.anchor = i;
        }
        if ui.i.double {
            (app.field.anchor, app.field.caret) = (0, app.field.text.len());
        }
    }
}

fn item(label: &str, icon: &'static str, act: Act) -> (String, &'static str, Act) {
    (label.into(), icon, act)
}

fn app_menu(app: &App) -> Vec<(String, &'static str, Act)> {
    let mut items = vec![];
    if app.signed_in {
        items.extend([
            item("New playlist", "plus", Act::Open(Sheet::New(vec![]))),
            item("New folder", "folder", Act::Open(Sheet::Folder(None))),
            item("Listen together", "friends", Act::Jam(false)),
            line(),
            item("Bigger", "zoom_in", Act::Zoom(app.set.zoom + 0.05)),
            item("Smaller", "zoom_out", Act::Zoom(app.set.zoom - 0.05)),
            item("Full screen", "full", Act::Full),
            item("Mini player", "mini", Act::Mini),
            item("Sleep timer", "moon", fresh::sleep_menu(app, 16.0, 60.0)),
            line(),
            item("Settings", "gear", Act::Go(Route::Settings)),
            item("Log out", "person", Act::Logout),
        ]);
    }
    items.push(item("Quit", "x", Act::Quit));
    items
}

fn me_menu(app: &App, x: f32, y: f32) -> Act {
    Act::Menu(x, y, vec![
        item("Account", "", Act::Go(Route::Account)),
        item("Profile", "", Act::Go(Route::Page(app.lib.me.clone()))),
        item("Listening stats", "", Act::Go(Route::Stats(None))),
        item("Friend activity", "", Act::Right(3)),
        item("Settings", "", Act::Go(Route::Settings)),
        line(),
        item("Log out", "", Act::Logout),
    ])
}

fn line() -> (String, &'static str, Act) {
    (String::new(), "", Act::Line)
}

fn caret_at(ui: &mut Ui, s: &str, size: f32, x: f32) -> usize {
    let mut best = (f32::MAX, 0);
    for i in s.char_indices().map(|c| c.0).chain([s.len()]) {
        let d = (ui.g.width(&s[..i], size, W::Regular) - x).abs();
        if d < best.0 {
            best = (d, i);
        }
    }
    best.1
}

/// Draws an input's text with its selection and caret, scrolled so the caret stays in view. Returns the scroll.
fn field_text(ui: &mut Ui, f: &Field, size: f32, x: f32, cy: f32, w: f32) -> f32 {
    let caret = ui.g.width(&f.text[..f.caret], size, W::Regular);
    let shift = (caret - w + 2.0).max(0.0);
    ui.push(rect(x - 1.0, cy - size, w + 2.0, size * 2.0));
    let (a, b) = f.selection();
    if f.focus && a != b {
        let (xa, xb) = (ui.g.width(&f.text[..a], size, W::Regular), ui.g.width(&f.text[..b], size, W::Regular));
        ui.g.fill(rect(x - shift + xa, cy - 11.0, xb - xa, 22.0), Color(0x3d6bd6, 1.0));
    }
    ui.g.text(&f.text, size, W::Regular, x - shift, cy, 4000.0, WHITE);
    if f.focus {
        ui.g.fill(rect(x - shift + caret, cy - 10.0, 1.0, 20.0), WHITE);
    }
    ui.pop();
    shift
}

/// One entry of the search dropdown: what it shows, and what choosing it does.
struct Entry {
    card: Option<Card>,
    text: String,
    act: Act,
    explicit: bool,
    track: Option<Arc<Track>>,
}

fn drop_entries(app: &App) -> Vec<Entry> {
    let q = app.field.text.trim().to_lowercase();
    let open = |c: &Card| Act::Go(Route::Page(c.uri.clone()));
    if q.is_empty() {
        return app.set.searches.iter().map(|c| Entry { text: c.title.clone(), act: open(c), card: Some(c.clone()), explicit: false, track: None }).collect();
    }
    let mut out = vec![Entry { card: None, text: q.clone(), act: Act::Go(Route::Search(q.clone())), explicit: false, track: None }];
    // what's in the library is there without asking anybody
    let own = app.lib.items.iter().filter(|i| i.title.to_lowercase().split(' ').any(|w| w.starts_with(&q)) || i.title.to_lowercase().starts_with(&q)).take(2);
    out.extend(own.map(|i| {
        let sub = match i.kind {
            Kind::Artist => "Artist".to_owned(),
            Kind::Album => format!("Album • {}", i.owner),
            _ => format!("Playlist • {}", i.owner),
        };
        let c = Card { uri: i.uri.clone(), title: i.title.clone(), sub, cover: i.cover.clone(), round: i.kind == Kind::Artist };
        Entry { text: i.title.clone(), act: open(&c), card: Some(c), explicit: false, track: None }
    }));
    let mine: Vec<String> = out.iter().filter_map(|e| e.card.as_ref().map(|c| c.uri.clone())).collect();
    // the newest answer that fits what's typed, so results stay on screen while the next ones load
    let best = app.found.get(&q).or_else(|| (1..q.len()).rev().filter(|i| q.is_char_boundary(*i)).find_map(|i| app.found.get(&q[..i])));
    if let Some(f) = best {
        let songs = f.tracks.iter().take(4).enumerate().map(|(i, t)| Entry {
            text: t.title.clone(),
            card: Some(Card { uri: t.uri.clone(), title: t.title.clone(), sub: format!("Song • {}", t.artist_line()), cover: t.cover.clone(), round: false }),
            act: Act::PlayFrom { tracks: f.tracks.clone(), at: i, ctx: Named { name: q.clone(), uri: String::new() } },
            explicit: t.explicit,
            track: Some(t.clone()),
        });
        let card = |c: &Card, what: &str| Entry { text: c.title.clone(), act: open(c), card: Some(Card { sub: if c.round { what.into() } else { format!("{what} • {}", c.sub) }, ..c.clone() }), explicit: false, track: None };
        let other = |c: &&Card| !mine.contains(&c.uri);
        out.extend(f.artists.iter().take(1).filter(other).map(|c| card(c, "Artist")));
        out.extend(songs);
        out.extend(f.albums.iter().filter(other).take(2).map(|c| card(c, "Album")));
        out.extend(f.playlists.iter().filter(other).take(1).map(|c| card(c, "Playlist")));
    }
    out
}

fn search_drop(app: &mut App, ui: &mut Ui, s: Rect) {
    let entries = drop_entries(app);
    let recent = app.field.text.trim().is_empty();
    if entries.is_empty() {
        if ui.i.keys.contains(&Key::Esc) || (ui.i.pressed && !s.has(ui.i.x, ui.i.y)) {
            (app.drop_open, app.field.focus) = (false, false);
        }
        return;
    }
    let row = 59.0;
    let head = if recent { 44.0 } else { 36.0 };
    let foot = if recent { 60.0 } else { 8.0 };
    let win_h = ui.g.size.1 as f32 / ui.g.scale;
    let content = head + entries.len() as f32 * row + foot;
    let r = rect(s.x, 60.0, s.w, content.min(win_h - BAR - 80.0));
    ui.cover(r.grow(4.0));
    ui.g.shadow(r, 8.0, 24.0, 16.0, 0.5);
    ui.g.round(r, 8.0, HILITE);
    ui.push(r);
    let key = id("drop");
    let y0 = r.y - ui.scroll(key, r, content);
    if recent {
        ui.g.text("Recent searches", 16.0, W::Bold, r.x + 16.0, y0 + 24.0, 300.0, WHITE);
    } else {
        ui.g.outline(rect(r.x + 12.0, y0 + 8.0, 20.0, 20.0), 3.0, 1.0, SUB);
        ui.g.icon("up", rect(r.x + 16.0, y0 + 12.0, 12.0, 12.0), SUB);
        ui.g.outline(rect(r.x + 40.0, y0 + 8.0, 20.0, 20.0), 3.0, 1.0, SUB);
        ui.g.icon("down", rect(r.x + 44.0, y0 + 12.0, 12.0, 12.0), SUB);
        ui.g.text("Navigate", 12.0, W::Regular, r.x + 68.0, y0 + 18.0, 100.0, SUB);
        let sx = r.right() - 12.0 - ui.g.width("Search", 12.0, W::Regular);
        ui.g.text("Search", 12.0, W::Regular, sx, y0 + 18.0, 80.0, SUB);
        let ew = ui.g.width("Enter", 12.0, W::Regular) + 10.0;
        ui.g.outline(rect(sx - ew - 8.0, y0 + 8.0, ew, 20.0), 3.0, 1.0, SUB);
        ui.g.text("Enter", 12.0, W::Regular, sx - ew - 3.0, y0 + 18.0, 80.0, SUB);
    }
    for k in std::mem::take(&mut ui.i.keys) {
        match k {
            Key::Down => app.pick = (app.pick + 1).min(entries.len()),
            Key::Up => app.pick = app.pick.saturating_sub(1),
            Key::Enter => {
                let q = app.field.text.trim().to_lowercase();
                if app.pick > 0 {
                    choose(app, &entries[(app.pick - 1).min(entries.len() - 1)]);
                } else if !q.is_empty() {
                    app.acts.push(Act::Go(Route::Search(q)));
                }
            }
            Key::Esc => (app.drop_open, app.field.focus) = (false, false),
            _ => {}
        }
    }
    for (i, e) in entries.iter().enumerate() {
        let rr = rect(r.x + 8.0, y0 + head + i as f32 * row, r.w - 16.0, row - 2.0);
        if !ui.visible(rr) {
            continue;
        }
        let forget = rect(rr.right() - 36.0, rr.y, 36.0, rr.h);
        let x = recent && ui.over(rr);
        let h = ui.button(id(("drop", i)), if x { rect(rr.x, rr.y, rr.w - 36.0, rr.h) } else { rr });
        if h.over || x || app.pick == i + 1 {
            ui.g.round(rr, ui.look(4.0, 10.0), Color(0xffffff, 0.10));
        }
        let (px, cy) = (rr.x + 8.0, rr.cy());
        if let Some(c) = &e.card {
            let (pr, rad, hot) = (rect(px, cy - 24.0, 48.0, 48.0), if c.round { 24.0 } else { 4.0 }, h.over || x);
            let cur = if e.track.is_some() { app.is_cur(&c.uri) } else { app.p.ctx.uri == c.uri && app.p.cur.is_some() };
            if app.is_slop(&c.uri) || e.track.as_ref().is_some_and(|t| app.slop_song(t)) {
                ui.blur(id(("drop", i, &c.uri)), hot);
            }
            ui.pic(&c.cover, pr, rad, 1.0);
            if hot {
                ui.g.round(pr, rad, BLACK.a(0.5));
                ui.g.icon(if cur && app.p.playing { "pause" } else { "play" }, Rect::centered(pr.cx(), pr.cy(), 20.0, 20.0), WHITE);
                if ui.button(id(("drop play", i)), pr).click {
                    app.acts.push(if cur { Act::Toggle } else if e.track.is_some() { e.act.clone() } else { Act::PlayList(c.uri.clone()) });
                }
            }
            if let Some(t) = &e.track {
                save_btn(app, ui, id(("drop save", i)), rr.right() - 60.0, cy, 16.0, t, hot);
                if (hot && ui.icon_btn(id(("drop more", i)), "dots", rr.right() - 24.0, cy, 20.0, SUB, "").click) || h.right {
                    track_menu(app, t, ui.i.x, ui.i.y, "");
                }
            } else if h.right {
                app.acts.push(thing_menu(app, &c.uri, ui.i.x, ui.i.y));
            }
            ui.g.text(&c.title, 16.0, W::Regular, px + 60.0, cy - 11.0, rr.w - 156.0, if cur { RUST } else { WHITE });
            let mut sx = px + 60.0;
            if e.explicit {
                explicit(ui, sx, cy + 12.0);
                sx += 20.0;
            }
            ui.g.text(&c.sub, 14.0, W::Regular, sx, cy + 12.0, rr.right() - 84.0 - sx, SUB);
            ui.clear();
            if x && ui.icon_btn(id(("forget", i)), "close", forget.cx(), cy, 14.0, SUB, "").click {
                app.acts.push(Act::Forget(c.uri.clone()));
            }
        } else {
            ui.g.circle(px + 24.0, cy, 24.0, Color(0x232323, 1.0));
            ui.g.icon("search", Rect::centered(px + 24.0, cy, 24.0, 24.0), SUB);
            ui.g.text(&e.text, 16.0, W::Regular, px + 60.0, cy, rr.w - 80.0, WHITE);
        }
        if h.over
            && let Some(Act::Go(Route::Page(u))) = Some(&e.act)
        {
            app.fetch(u);
        }
        if h.click {
            choose(app, e);
        }
    }
    if recent {
        let y = y0 + head + entries.len() as f32 * row + 28.0;
        let w = ui.g.width("Clear recent searches", 14.0, W::Bold) + 32.0;
        let b = rect(r.x + 16.0, y - 16.0, w, 32.0);
        let h = ui.button(id("clear recents"), b);
        ui.g.outline(b, 16.0, 1.0, if h.over { WHITE } else { Color(0x7c7c7c, 1.0) });
        ui.g.text("Clear recent searches", 14.0, W::Bold, b.x + 16.0, y, 300.0, WHITE);
        if h.click {
            app.acts.push(Act::ClearSearches);
        }
    }
    ui.scrollbar(key, r, content);
    ui.pop();
    ui.top = false;
    // a click anywhere else closes it
    if ui.i.pressed && !r.has(ui.i.x, ui.i.y) && !s.has(ui.i.x, ui.i.y) {
        (app.drop_open, app.field.focus) = (false, false);
    }
}

fn choose(app: &mut App, e: &Entry) {
    if let (Some(c), Act::Go(_)) = (&e.card, &e.act) {
        app.remember(c.clone());
    }
    app.acts.push(e.act.clone());
    (app.drop_open, app.field.focus) = (false, false);
}

// ---------- the library ----------

fn lib_items(app: &App, filter: u8, find: &str) -> Vec<LibItem> {
    let q = find.trim().to_lowercase();
    let mut v = app.lib.items.clone();
    if !v.is_empty() {
        v.insert(0, LibItem { uri: LIKED.into(), title: "Liked Songs".into(), kind: Kind::Liked, owner: songs(app.liked.len()), pinned: true, ..Default::default() });
        if app.set.local_on {
            v.push(LibItem { uri: LOCAL.into(), title: "Local files".into(), owner: "On this PC".into(), added: i64::MAX, ..Default::default() });
        }
    }
    v.retain(|i| match filter {
        1 => matches!(i.kind, Kind::Playlist | Kind::Liked | Kind::Folder),
        2 => i.kind == Kind::Artist,
        3 => i.kind == Kind::Album,
        _ => true,
    });
    v.retain(|i| q.is_empty() || i.title.to_lowercase().contains(&q) || i.owner.to_lowercase().contains(&q));
    match app.set.lib_sort {
        0 => {
            // a folder is as recent as the last playlist played from it
            let of: std::collections::HashMap<&str, &str> = app.lib.items.iter().filter(|i| !i.within.is_empty()).map(|i| (i.uri.as_str(), i.within.as_str())).collect();
            let at = |u: &str| app.set.recent.iter().position(|r| r == u || of.get(r.as_str()) == Some(&u)).unwrap_or(usize::MAX);
            v.sort_by_cached_key(|i| (at(&i.uri), std::cmp::Reverse(i.added)));
        }
        1 => v.sort_by_key(|i| std::cmp::Reverse(i.added)),
        2 => v.sort_by_cached_key(|i| i.title.to_lowercase()),
        4 => {
            // what was added since comes first
            let at: std::collections::HashMap<&str, usize> = app.set.order.iter().enumerate().map(|(i, u)| (u.as_str(), i + 1)).collect();
            v.sort_by_key(|i| (at.get(i.uri.as_str()).copied().unwrap_or(0), std::cmp::Reverse(i.added)));
        }
        _ => v.sort_by_cached_key(|i| (i.owner.to_lowercase(), i.title.to_lowercase())),
    }
    v.sort_by_key(|i| (!i.pinned, app.set.lib_sort != 4 && i.kind != Kind::Liked)); // pinned ones stay on top
    v
}

/// What can be done with a playlist, album or artist, wherever it's shown.
fn thing_menu(app: &App, uri: &str, x: f32, y: f32) -> Act {
    if uri.starts_with("folder:") {
        return Act::Menu(x, y, vec![
            item("Rename", "pen", Act::Open(Sheet::RenameFolder(uri.into()))),
            item("Remove folder, keep playlists", "bin", Act::Folder(FolderEdit::Drop(uri.into()))),
            line(),
            item("New playlist", "plus", Act::Open(Sheet::New(vec![]))),
            item("New folder", "folder", Act::Open(Sheet::Folder(None))),
        ]);
    }
    let mut m = vec![];
    let it = app.lib.items.iter().find(|i| i.uri == uri);
    let (kept, pinned) = (it.is_some(), it.is_some_and(|i| i.pinned));
    let own = uri == LIKED || uri == LOCAL;
    let mine = it.is_some_and(|i| i.mine && i.kind == Kind::Playlist);
    let kind = uri.split(':').nth(1).unwrap_or_default();
    let title = it.map_or(String::new(), |i| i.title.clone());
    if kind != "artist" && kind != "user" {
        m.push(item("Add to queue", "queue", Act::QueueAll(uri.into())));
    }
    if mine {
        m.push(line());
        m.push(item("Edit details", "pen", Act::Open(Sheet::Rename(uri.into()))));
        m.push(item("Delete", "bin", Act::Open(Sheet::Delete(uri.into(), title))));
        m.push(line());
        let public = it.is_some_and(|i| i.public);
        m.push(if public { item("Make private", "lock", Act::Public(uri.into(), false)) } else { item("Make public", "globe", Act::Public(uri.into(), true)) });
        m.push(item("New playlist", "plus", Act::Open(Sheet::New(vec![]))));
        m.push(line());
    }
    if kept {
        m.push(if pinned { item("Unpin", "pin", Act::Pin(uri.into(), false)) } else { item("Pin to the top", "pin", Act::Pin(uri.into(), true)) });
    }
    if let Some(i) = it.filter(|i| i.kind == Kind::Playlist) {
        let mut to = vec![item("New folder", "plus", Act::Open(Sheet::Folder(Some(uri.into()))))];
        if !i.within.is_empty() {
            to.push(item("Take out of its folder", "x", Act::Folder(FolderEdit::Put(uri.into(), String::new()))));
        }
        let folders = app.lib.items.iter().filter(|f| f.kind == Kind::Folder && f.uri != i.within);
        to.extend(folders.take(12).map(|f| item(&f.title, "folder", Act::Folder(FolderEdit::Put(uri.into(), f.uri.clone())))));
        m.push(item("Move to a folder", "folder", Act::Menu(x, y, to)));
    }
    if !mine && !own && kind != "user" {
        let (add, drop) = if kind == "artist" { ("Follow", "Unfollow") } else { ("Add to Your Library", "Remove from Your Library") };
        m.push(if kept { item(drop, "check_line", Act::Keep(uri.into(), false)) } else { item(add, "add", Act::Keep(uri.into(), true)) });
    }
    if !own && kind != "user" {
        if !mine {
            m.push(line());
        }
        m.push(item("Similar music", "radio", Act::Radio(uri.into())));
    }
    if uri == LOCAL {
        m.push(item("Choose folders", "gear", Act::Go(Route::Settings)));
    }
    if !own {
        m.push(item("Copy link", "share", Act::Copy(web_link(uri))));
    }
    Act::Menu(x, y, m)
}

fn lib_cover(ui: &mut Ui, i: &LibItem, r: Rect, a: f32) {
    lib_cover_in(ui, i, r, 4.0, a)
}

fn lib_cover_in(ui: &mut Ui, i: &LibItem, r: Rect, q: f32, a: f32) {
    if i.kind == Kind::Folder {
        ui.g.round(r, q, HILITE.a(a));
        return ui.g.icon("folder", Rect::centered(r.cx(), r.cy(), r.w * 0.45, r.w * 0.45), SUB.a(a));
    }
    if i.kind == Kind::Liked { liked_cover(ui, r, q) } else if i.uri == LOCAL { local_cover(ui, r, q) } else { ui.pic(&i.cover, r, if i.kind == Kind::Artist { r.w / 2.0 } else { q }, a) }
}

/// The Liked Songs tile: purple to mint, with a heart.
fn liked_cover(ui: &mut Ui, r: Rect, q: f32) {
    ui.g.blend(r, q, (r.x, r.y), (r.right(), r.bottom()), &[(0.0, Color(0x8c2f14, 1.0)), (0.5, Color(0xd9602b, 1.0)), (1.0, Color(0xf7bf85, 1.0))]);
    let s = r.w * 0.42;
    ui.g.icon("heart", Rect::centered(r.cx(), r.cy(), s, s), WHITE);
}

fn local_cover(ui: &mut Ui, r: Rect, q: f32) {
    ui.g.blend(r, q, (r.x, r.y), (r.right(), r.bottom()), &[(0.0, Color(0x1f3d3a, 1.0)), (1.0, Color(0x3f8f7f, 1.0))]);
    ui.g.icon("folder", Rect::centered(r.cx(), r.cy(), r.w * 0.45, r.w * 0.45), WHITE);
}

fn cover_of(ui: &mut Ui, l: &List, r: Rect) {
    let q = ui.look(4.0, 12.0);
    if l.kind == Kind::Liked { liked_cover(ui, r, q) } else if l.uri == LOCAL { local_cover(ui, r, q) } else { ui.pic(&l.cover, r, q, 1.0) }
}

fn library(app: &mut App, ui: &mut Ui, r: Rect, wide: f32) {
    if !ui.fresh {
        ui.g.round(r, 8.0, BASE);
    }
    let open = r.w > 72.0;
    let mut items = lib_items(app, app.lib_filter, &app.lib_find.text);
    if app.lib_filter < 2 && app.lib_find.text.trim().is_empty() {
        items = nested(items, &app.set.open);
    }
    let active = match app.route() {
        Route::Page(u) => u.clone(),
        _ => String::new(),
    };
    // icons and covers stand in one column, 36 from the edge, whether it's open or folded
    // folded, the new look only keeps the icon that opens it
    let head = if ui.fresh { 60.0 + 94.0 * wide } else { 154.0 };
    let mid = wide < 1.0 && open && ui.fresh;
    let list = rect(r.x, r.y + head, r.w, r.h - head);
    if open {
        let cy = r.y + 34.0;
        let title = rect(r.x + 20.0, cy - 16.0, 140.0, 32.0);
        let h = ui.button(id("lib fold"), title);
        let t = ui.ease(id("lib fold"), h.over as u8 as f32, 22.0);
        ui.g.icon("library", Rect::centered(r.x + 36.0, cy, 24.0, 24.0), SUB.mix(WHITE, t));
        if mid {
            ui.push(rect(r.x, r.y, r.w, head));
            ui.g.fade(rect(r.x, r.y, r.w, head), wide);
        }
        ui.g.text("Your Library", 16.0, W::Bold, r.x + 60.0, cy, 140.0, WHITE);
        if h.over {
            ui.tip(id("lib fold"), "Collapse Your Library", title);
        }
        if h.click {
            app.acts.push(Act::LibOpen);
        }
        if ui.icon_btn(id("lib new"), "plus", r.right() - 32.0, cy, 16.0, SUB, "New playlist").click {
            app.acts.push(Act::Open(Sheet::New(vec![])));
        }
        let mut x = r.x + 16.0;
        let labels = [(1u8, "Playlists"), (2, "Artists"), (3, "Albums")];
        if app.lib_filter > 0 {
            let c = rect(x, r.y + 65.6, 32.0, 32.0);
            let h = ui.button(id("lib all"), c);
            ui.g.circle(c.cx(), c.cy(), 16.0, Color(0xffffff, if h.over { 0.15 } else { 0.10 }));
            ui.g.icon("close", Rect::centered(c.cx(), c.cy(), 12.0, 12.0), WHITE);
            if h.click {
                app.lib_filter = 0;
            }
            x += 40.0;
        }
        for (n, label) in labels {
            if app.lib_filter == 0 || app.lib_filter == n {
                let (h, w) = ui.chip(id(("lib chip", n)), label, x, r.y + 81.6, app.lib_filter == n, None, false);
                if h.click {
                    app.lib_filter = if app.lib_filter == n { 0 } else { n };
                }
                x += w + 8.0;
            }
        }
        // search inside the library
        let cy = r.y + 125.0;
        let was = app.lib_find.focus;
        let t = find_box(ui, &mut app.lib_find, "lib find", r.x + 20.0, cy, r.w - 65.0, "Search in Your Library");
        app.field.focus &= was || !app.lib_find.focus;
        // how it's sorted and shown
        let by = SORTS[app.set.lib_sort as usize % 5];
        let look = ["list", "compact", "grid"][app.set.lib_view as usize % 3];
        let bw = ui.g.width(by, 14.0, W::Regular) + 28.0;
        let b = rect(r.right() - 24.0 - bw, cy - 16.0, bw + 8.0, 32.0);
        let h = ui.button(id("lib sort"), b);
        let c = if h.over { WHITE } else { SUB };
        ui.g.icon(look, Rect::centered(r.right() - 32.0, cy, 16.0, 16.0), c);
        if t < 0.9 {
            ui.g.text(by, 14.0, W::Regular, b.x, cy, bw, c.a(1.0 - t));
        }
        if h.click && app.shut != Some(id("lib sort")) {
            app.sort_menu = Some((b.right(), b.bottom() + 4.0, true));
        }
        if mid {
            ui.g.unfade();
            ui.pop();
        }
    } else {
        if ui.icon_btn(id("lib open"), "library", r.cx(), r.y + 34.0, 24.0, SUB, "Open Your Library").click {
            app.acts.push(Act::LibOpen);
        }
        if !ui.fresh && ui.icon_btn(id("lib new"), "plus", r.cx(), r.y + 81.6, 16.0, SUB, "New playlist").click {
            app.acts.push(Act::Open(Sheet::New(vec![])));
        }
        if !ui.fresh && ui.icon_btn(id("lib find"), "search", r.cx(), r.y + 125.0, 16.0, SUB, "Search in Your Library").click {
            app.acts.push(Act::LibOpen);
            app.lib_find.focus = true;
        }
    }
    ui.push(list);
    let key = id("library");
    if open && app.set.lib_view == 2 {
        let n = (((r.w - 16.0) / 110.0).floor()).max(2.0);
        let cw = (r.w - 16.0) / n;
        let ch = cw + 40.0;
        let content = (items.len() as f32 / n).ceil() * ch + 8.0;
        let y0 = list.y - ui.scroll(key, list, content);
        for (i, it) in items.iter().enumerate() {
            let c = rect(r.x + 8.0 + (i % n as usize) as f32 * cw, y0 + (i / n as usize) as f32 * ch, cw, ch);
            if !ui.visible(c) {
                continue;
            }
            let h = ui.button(id(("lib", &it.uri)), c);
            if h.over || it.uri == active {
                ui.g.round(c, 6.0, WHITE.a(if h.over { 0.10 } else { 0.07 }));
            }
            lib_cover(ui, it, rect(c.x + 8.0, c.y + 8.0, cw - 16.0, cw - 16.0), 1.0);
            let playing = app.p.ctx.uri == it.uri && app.p.cur.is_some();
            ui.g.text(&it.title, 13.0, W::Regular, c.x + 8.0, c.y + cw + 8.0, cw - 16.0, if playing { RUST } else { WHITE });
            lib_hit(app, ui, it, h, false);
            drop_songs(app, ui, it, c, list);
        }
        let n = n as usize;
        let row = ((ui.i.y - y0) / ch).floor().max(0.0) as usize;
        let col = ((ui.i.x - r.x - 8.0) / cw + 0.5).floor().clamp(0.0, n as f32) as usize;
        let (fx, fy) = ((ui.i.x - r.x - 8.0) / cw, (ui.i.y - y0) / ch);
        let on = (row * n + fx.max(0.0) as usize, (fx.fract() - 0.5).abs() < 0.3 && (fy.fract() - 0.4).abs() < 0.3);
        reorder(app, ui, &items, list, key, row * n + col, on, |i| rect(r.x + 8.0 + (i % n) as f32 * cw, y0 + (i / n) as f32 * ch, cw, ch), |g| {
            // behind the last one of a row rather than in front of the next row's first
            let (gc, gr) = if g % n == 0 && g > 0 && col == n { (n, g / n - 1) } else { (g % n, g / n) };
            rect(r.x + 7.0 + gc as f32 * cw, y0 + gr as f32 * ch + 8.0, 2.0, cw - 16.0)
        });
        ui.scrollbar(key, list, content);
        ui.pop();
        ui.g.corners(r, 8.0, BLACK);
        return;
    }
    let small = open && app.set.lib_view == 1;
    let rh = if small { 34.0 } else { 64.0 };
    let content = items.len() as f32 * rh + 8.0;
    let y0 = list.y - ui.scroll(key, list, content);
    for (i, it) in items.iter().enumerate() {
        let rr = rect(r.x + 4.0, y0 + i as f32 * rh, r.w - 8.0, rh);
        if !ui.visible(rr) {
            continue;
        }
        let h = ui.button(id(("lib", &it.uri)), rr);
        drop_songs(app, ui, it, rr, list);
        let deep = if open { it.depth as f32 * 16.0 } else { 0.0 };
        let fold = open && it.kind == Kind::Folder;
        if fold {
            let caret = if app.set.open.contains(&it.uri) { "fold" } else { "unfold" };
            ui.g.icon(caret, Rect::centered(rr.right() - 18.0, rr.cy(), 14.0, 14.0), if h.over { WHITE } else { SUB });
        }
        let on = it.uri == active;
        let bg = if h.held { 0.04 } else { [0.0, 0.07, 0.10, 0.14][on as usize * 2 + h.over as usize] };
        if bg > 0.0 {
            ui.g.round(rr, 6.0, WHITE.a(bg));
        }
        if app.is_slop(&it.uri) {
            ui.blur(id(("lib", &it.uri)), h.over);
        }
        if small {
            let playing = app.p.ctx.uri == it.uri && app.p.cur.is_some();
            let w = ui.g.text(&it.title, 14.0, W::Regular, rr.x + 10.0 + deep, rr.cy(), rr.w * 0.62 - deep, if playing { RUST } else { WHITE });
            let sub = if it.kind == Kind::Artist { "Artist" } else { &it.owner };
            ui.g.text(&format!(" • {sub}"), 14.0, W::Regular, rr.x + 10.0 + deep + w, rr.cy(), rr.w - deep - w - 44.0, SUB);
            ui.clear();
            if playing && app.p.playing {
                ui.g.icon("vol2", Rect::centered(rr.right() - 14.0, rr.cy(), 14.0, 14.0), RUST);
            } else if it.pinned {
                ui.g.icon("pin", Rect::centered(rr.right() - 14.0, rr.cy(), 11.0, 11.0), RUST);
            }
            lib_hit(app, ui, it, h, false);
            continue;
        }
        let c = rect(rr.x + 8.0 + deep, rr.y + 8.0, 48.0, 48.0);
        lib_cover(ui, it, c, 1.0);
        let playing = app.p.ctx.uri == it.uri && app.p.cur.is_some();
        if open {
            let tx = c.right() + 12.0;
            let tw = rr.right() - tx - if fold || playing && app.p.playing { 32.0 } else { 8.0 };
            ui.g.text(&it.title, 16.0, W::Regular, tx, rr.y + 21.0, tw, if playing { RUST } else { WHITE });
            let what = match it.kind {
                Kind::Artist => "Artist".to_string(),
                Kind::Album => format!("Album • {}", it.owner),
                Kind::Liked | Kind::Playlist => format!("Playlist • {}", it.owner),
                Kind::Folder => format!("Folder • {}", it.owner),
            };
            let mut sx = tx;
            if it.pinned {
                ui.g.icon("pin", rect(tx, rr.y + 38.0, 12.0, 12.0), RUST);
                sx += 16.0;
            }
            ui.g.text(&what, 14.0, W::Regular, sx, rr.y + 44.5, tw - (sx - tx), SUB);
            ui.clear();
            if playing && app.p.playing {
                ui.g.icon("vol2", Rect::centered(rr.right() - 18.0, rr.cy(), 16.0, 16.0), RUST);
            }
            if h.over && !fold {
                ui.g.round(c, 4.0, BLACK.a(0.5));
                let now = playing && app.p.playing;
                ui.g.icon(if now { "pause" } else { "play" }, Rect::centered(c.cx(), c.cy(), 24.0, 24.0), WHITE);
            }
        } else if h.over {
            ui.tip(id(("lib tip", i)), &it.title, rect(rr.x + 60.0, rr.y + 30.0, 48.0, 48.0));
        }
        ui.clear();
        lib_hit(app, ui, it, h, open && c.has(ui.i.x, ui.i.y));
    }
    let f = ((ui.i.y - y0) / rh).max(0.0);
    let on = (f as usize, (f.fract() - 0.5).abs() < 0.25);
    let row = |i: usize| rect(r.x + 4.0, y0 + i as f32 * rh, r.w - 8.0, rh);
    reorder(app, ui, &items, list, key, (f + 0.5) as usize, on, row, |g| rect(r.x + 10.0, y0 + g as f32 * rh - 1.0, r.w - 20.0, 2.0));
    ui.scrollbar(key, list, content);
    ui.pop();
    ui.g.corners(r, 8.0, BLACK);
}

const SORTS: [&str; 5] = ["Recents", "Recently added", "A to Z", "Creator", "Custom order"];

/// While an entry is dragged: a line where it would land. Letting go puts it there. `gap` is the place under the cursor.
/// Songs dragged over a playlist of one's own go into it when they're let go.
fn drop_songs(app: &mut App, ui: &mut Ui, it: &LibItem, r: Rect, list: Rect) {
    let takes = it.kind == Kind::Liked || it.mine && it.kind == Kind::Playlist;
    if app.song_drag.is_empty() || !takes || !r.has(ui.i.x, ui.i.y) || !list.has(ui.i.x, ui.i.y) {
        return;
    }
    ui.g.outline(r, 6.0, 2.0, RUST);
    if !ui.i.down {
        let t = std::mem::take(&mut app.song_drag);
        app.acts.push(if it.kind == Kind::Liked { Act::LikeAll(t, true) } else { Act::AddTo(it.uri.clone(), t) });
        ui.more = true;
    }
}

/// Moves the dragged entry between two others, or into a folder when it's held over the middle of one. `on` is the entry under the
/// cursor and whether it's the middle of it.
#[allow(clippy::too_many_arguments)]
fn reorder(app: &mut App, ui: &mut Ui, items: &[LibItem], list: Rect, key: u64, gap: usize, on: (usize, bool), place: impl Fn(usize) -> Rect, line: impl Fn(usize) -> Rect) {
    let Some(uri) = app.lib_drag.clone() else { return };
    ui.cursor = Cursor::Arrow;
    if ui.i.down {
        let push = ((list.y + 36.0 - ui.i.y).max(0.0) - (ui.i.y - list.bottom() + 36.0).max(0.0)).clamp(-60.0, 60.0);
        if push != 0.0 {
            ui.nudge(key, -push * 12.0 * ui.dt);
        }
    }
    let Some(from) = items.iter().position(|i| i.uri == uri) else { return app.lib_drag = None };
    // pinned ones stay among themselves
    let pins = items.iter().filter(|i| i.pinned).count();
    let gap = if items[from].pinned { gap.min(pins) } else { gap.clamp(pins, items.len()) };
    let it = &items[from];
    let listed = it.kind == Kind::Playlist && it.uri != LOCAL && !it.pinned;
    let over = items.get(on.0).filter(|f| listed && on.1 && f.kind == Kind::Folder && list.has(ui.i.x, ui.i.y));
    if let Some(f) = over {
        ui.g.outline(place(on.0), 6.0, 2.0, RUST);
        if !ui.i.down {
            app.lib_drag = None;
            ui.more = true;
            if f.uri != it.within {
                app.acts.push(Act::Folder(FolderEdit::Put(uri, f.uri.clone())));
            }
        }
        return;
    }
    // the folder this gap lies in
    let of = |i: usize| items.get(i).filter(|i| i.depth > 0).map_or("", |i| i.within.as_str());
    let here = if it.depth > 0 && gap > 0 && of(gap - 1) == it.within { &it.within } else { of(gap) }.to_owned();
    let within = if it.depth > 0 { it.within.clone() } else { String::new() };
    let moves = gap != from && gap != from + 1;
    if moves {
        ui.g.round(line(gap), 1.0, RUST);
    }
    if !ui.i.down {
        app.lib_drag = None;
        if moves {
            let all = lib_items(app, 0, "").into_iter().map(|i| i.uri).collect();
            app.set.order = moved(all, &uri, items.get(gap).map(|i| i.uri.as_str()), gap.checked_sub(1).map(|i| items[i].uri.as_str()));
            app.set.lib_sort = 4;
            app.changed();
            if listed && here != within {
                app.acts.push(Act::Folder(FolderEdit::Put(uri, here)));
            }
        }
        ui.more = true;
    }
}

fn lib_hit(app: &mut App, ui: &mut Ui, it: &LibItem, h: Hit, on_cover: bool) {
    if h.held && ui.drag.is_none() && app.lib_find.text.is_empty() && (ui.i.x - ui.from.0).hypot(ui.i.y - ui.from.1) > 6.0 {
        ui.drag = Some(id(("lib", &it.uri)));
        app.lib_drag = Some(it.uri.clone());
    }
    if app.lib_drag.is_some() {
        return; // letting go isn't a click
    }
    if it.kind == Kind::Folder {
        if h.click {
            app.acts.push(Act::Fold(it.uri.clone()));
        }
        if h.right {
            app.acts.push(thing_menu(app, &it.uri, ui.i.x, ui.i.y));
        }
        return;
    }
    if h.over {
        app.fetch(&it.uri); // by the time it's clicked, it's there
    }
    if h.double && !on_cover {
        app.acts.push(Act::PlayList(it.uri.clone()));
    } else if h.click {
        app.acts.push(if on_cover { Act::PlayList(it.uri.clone()) } else { Act::Go(Route::Page(it.uri.clone())) });
    }
    if h.right {
        app.acts.push(thing_menu(app, &it.uri, ui.i.x, ui.i.y));
    }
}

/// How the library is sorted and shown.
fn sort_menu(app: &mut App, ui: &mut Ui) {
    let out = app.sort_menu.is_none();
    let Some((right, y, new)) = app.sort_menu.or(app.sort_was.map(|(x, y)| (x, y, false))) else { return };
    let seen = if new { ui.appear(id("sort in"), true) } else { ui.ease(id("sort in"), !out as u8 as f32, 22.0) };
    if out && seen < 0.02 {
        app.sort_was = None;
        return;
    }
    ui.ghost = out;
    app.sort_was = Some((right, y));
    let r = rect((right - 216.0).max(8.0), y - 8.0 * (1.0 - seen), 216.0, 308.0);
    ui.cover(r);
    if seen < 1.0 {
        ui.g.fade(r.grow(48.0), seen);
    }
    ui.g.shadow(r, 6.0, 24.0, 16.0, 0.5);
    ui.g.round(r, 6.0, Color(0x282828, 1.0));
    ui.g.text("Sort by", 12.0, W::Bold, r.x + 16.0, r.y + 20.0, 180.0, SUB);
    let (mut sort, mut view) = (app.set.lib_sort, app.set.lib_view);
    for (i, label) in SORTS.into_iter().enumerate() {
        let rr = rect(r.x + 4.0, r.y + 34.0 + i as f32 * 36.0, r.w - 8.0, 36.0);
        let h = ui.button(id(("sort", i)), rr);
        if h.over {
            ui.g.round(rr, ui.look(4.0, 10.0), WHITE.a(0.10));
        }
        let on = sort == i as u8;
        ui.g.text(label, 14.0, W::Regular, rr.x + 12.0, rr.cy(), 160.0, if on { RUST } else { WHITE });
        if on {
            ui.g.icon("tick", Rect::centered(rr.right() - 18.0, rr.cy(), 14.0, 14.0), RUST);
        }
        if h.click {
            sort = i as u8;
        }
    }
    ui.g.text("Show as", 12.0, W::Bold, r.x + 16.0, r.y + 232.0, 180.0, SUB);
    for (i, (icon, tip)) in [("list", "List"), ("compact", "Compact"), ("grid", "Grid")].into_iter().enumerate() {
        let rr = rect(r.x + 12.0 + i as f32 * 65.0, r.y + 248.0, 62.0, 44.0);
        let h = ui.button(id(("look", i)), rr);
        let on = view == i as u8;
        if h.over || on {
            ui.g.round(rr, 4.0, WHITE.a(0.10));
        }
        ui.g.icon(icon, Rect::centered(rr.cx(), rr.cy(), 16.0, 16.0), if on { RUST } else { WHITE });
        if h.over {
            ui.tip(id(("look", i)), tip, rr);
        }
        if h.click {
            view = i as u8;
        }
    }
    if seen < 1.0 {
        ui.g.unfade();
    }
    ui.top = false;
    if (sort, view) != (app.set.lib_sort, app.set.lib_view) {
        if sort == 4 && app.set.order.is_empty() {
            app.set.order = lib_items(app, 0, "").into_iter().map(|i| i.uri).collect(); // starts out as it is
        }
        (app.set.lib_sort, app.set.lib_view) = (sort, view);
        app.changed();
        ui.scroll_to(id("library"), 0.0);
    }
    ui.ghost = false;
    if out {
        return;
    }
    let away = (ui.i.pressed || ui.i.right) && !r.has(ui.i.x, ui.i.y) && !new;
    if away {
        ui.more = true;
        app.shut = Some(id("lib sort"));
    }
    app.sort_menu = (!away && !ui.i.keys.contains(&Key::Esc)).then_some((right, y, false));
}

// ---------- the main page ----------

const LIST_SORTS: [&str; 7] = ["Custom order", "Title", "Artist", "Album", "Date added", "Length", "Plays"];

fn main_view(app: &mut App, ui: &mut Ui, r: Rect) {
    if !ui.fresh {
        ui.g.round(r, 8.0, BASE);
    }
    ui.push(r);
    // a new page comes up quickly instead of popping in
    let key = main_key(app);
    let new = std::mem::replace(&mut app.seen, key) != key;
    let seen = 0.25 + 0.75 * ui.appear(id("page in"), new);
    if seen < 1.0 {
        ui.g.fade(r, seen);
    }
    match app.route().clone() {
        Route::Home => home(app, ui, r),
        Route::Browse => browse(app, ui, r),
        Route::Search(q) => results(app, ui, r, &q),
        Route::Shelf(u, i) => shelf_page(app, ui, r, &u, i),
        Route::Page(u) => match app.pages.get(&u).cloned() {
            Some(Page::List(l)) => list_page(app, ui, r, &l),
            Some(Page::Artist(a)) => artist_page(app, ui, r, &a),
            Some(Page::Shelves(n, s)) => shelves_page(app, ui, r, &n, &s),
            None if app.failed.contains(&u) => {
                ui.g.text_mid("This page couldn't be loaded", 24.0, W::Bold, r.cx(), r.cy() - 44.0, WHITE);
                ui.g.text_mid("Check your connection, then try again.", 16.0, W::Regular, r.cx(), r.cy() - 10.0, SUB);
                if ui.chip(id("retry"), "Try again", r.cx() - 44.0, r.cy() + 34.0, false, None, true).0.click {
                    app.acts.push(Act::Retry(u));
                }
            }
            None => pending(app, ui, r, &u),
        },
        Route::Setup => setup(app, ui, r),
        Route::Spare => spare::draw(app, ui, r),
        Route::Settings => settings(app, ui, r),
        Route::Account => account(app, ui, r),
        Route::Stats(week) => stats(app, ui, r, week),
        Route::Lyrics => {}
    }
    if seen < 1.0 {
        ui.g.unfade();
    }
    ui.pop();
    if !ui.fresh {
        ui.g.corners(r, 8.0, BLACK);
    }
}

fn pad(w: f32) -> f32 {
    (6.3 + 0.0172 * w).clamp(16.0, 32.0)
}

fn main_key(app: &App) -> u64 {
    id(("main", app.here))
}

/// While a page nobody has opened before is on its way: its name and cover, which the library already knows.
fn pending(app: &mut App, ui: &mut Ui, r: Rect, uri: &str) {
    let Some(i) = lib_items(app, 0, "").into_iter().find(|i| i.uri == uri) else { return };
    let l = List { uri: uri.into(), kind: i.kind, label: if i.kind == Kind::Album { "Album" } else { "Playlist" }.into(), title: i.title, owner: Named { name: i.owner, uri: String::new() }, cover: i.cover, ..Default::default() };
    if i.kind != Kind::Artist {
        list_page(app, ui, r, &l);
    }
}

/// The big heading: as large as fits on one line, from 96 down to 32, then wrapped to two.
fn heading(ui: &mut Ui, s: &str, x: f32, bottom: f32, w: f32) -> f32 {
    let fresh = ui.fresh;
    for size in [96.0, 72.0, 48.0, 32.0].into_iter().filter(|s| !fresh || *s < 72.0) {
        if ui.g.block(s, size, W::Black, 4000.0, 1).w <= w {
            let t = ui.g.block(s, size, W::Black, w + 4.0, 1);
            ui.g.draw_block(&t, x - size * 0.03, bottom - t.h, WHITE);
            return t.h;
        }
    }
    let t = ui.g.block(s, 32.0, W::Black, w, 2);
    ui.g.draw_block(&t, x, bottom - t.h, WHITE);
    t.h
}

fn tone(app: &App, cover: &str, kind: Kind) -> Color {
    Color(if kind == Kind::Liked { 0x8a3a1c } else { app.tints.get(cover).copied().unwrap_or(0x535353) }, 1.0)
}

fn list_cover(app: &mut App, ui: &mut Ui, l: &List, c: Rect) {
    cover_of(ui, l, c);
    if l.mine {
        // one's own playlist: its picture opens its details
        let h = ui.button(id("edit list"), c);
        if h.over {
            ui.g.round(c, ui.look(4.0, 12.0), BLACK.a(0.55));
            ui.g.icon("pen", Rect::centered(c.cx(), c.cy(), 40.0, 40.0), WHITE);
        }
        if h.click {
            app.acts.push(Act::Open(Sheet::Rename(l.uri.clone())));
        }
    }
}

fn list_label(app: &App, l: &List) -> String {
    if l.uri == LIKED {
        return "Playlist".into();
    }
    match app.lib.items.iter().find(|i| l.mine && i.uri == l.uri) {
        Some(i) if i.public => "Public Playlist".into(),
        Some(_) => "Private Playlist".into(),
        None => l.label.clone(),
    }
}

fn list_head(app: &mut App, ui: &mut Ui, r: Rect, l: &List, y: f32, cs: f32, tint: Color) {
    let p = pad(r.w);
    let head = 48.0 + cs + p;
    let deep = tint.mix(BLACK, 0.62);
    ui.g.gradient(rect(r.x, y, r.w, head), &[(0.0, tint), (1.0, tint.mix(BLACK, 0.42))]);
    ui.g.gradient(rect(r.x, y + head, r.w, 173.0), &[(0.0, deep.mix(BASE, 0.3)), (1.0, BASE)]);
    let c = rect(r.x + p, y + 48.0, cs, cs);
    ui.g.shadow(c, 4.0, 60.0, 4.0, 0.5);
    if app.is_slop(&l.owner.uri) {
        ui.blur(id(("head", &l.uri)), ui.over(rect(r.x, y, r.w, head)));
    }
    list_cover(app, ui, l, c);
    let tx = c.right() + p;
    let tw = r.right() - p - tx;
    // who, when, how many
    let my = c.bottom() - 12.0;
    let mut x = tx;
    if !app.lib.face.is_empty() && l.owner.uri == app.lib.me {
        ui.pic(&app.lib.face.clone(), Rect::centered(x + 12.0, my, 24.0, 24.0), 12.0, 1.0);
        x += 30.0;
    }
    if !l.owner.name.is_empty() {
        let (h, w) = ui.link(id("owner"), &l.owner.name, 14.0, W::Bold, x, my, tw * 0.6, WHITE);
        if h.click && !l.owner.uri.is_empty() {
            app.acts.push(Act::Go(Route::Page(l.owner.uri.clone())));
        }
        x += w;
    }
    let mut info = vec![];
    if !l.year.is_empty() {
        info.push(l.year.clone());
    }
    let n = l.total.max(l.tracks.len());
    if n > 0 {
        let ms: u64 = l.tracks.iter().map(|t| t.ms as u64).sum();
        info.push(if l.tracks.len() == n { format!("{}, {}", songs(n), long_time(ms)) } else { songs(n) });
    }
    let mut s = info.join(" • ");
    if !s.is_empty() && !l.owner.name.is_empty() {
        s = format!(" • {s}");
    }
    ui.g.text(&s, 14.0, W::Regular, x, my, r.right() - p - x, WHITE.a(0.7));
    let mut b = c.bottom() - 26.0;
    if !l.desc.is_empty() && cs > 150.0 {
        ui.g.text(&l.desc, 14.0, W::Regular, tx, b - 9.0, tw, WHITE.a(0.7));
        b -= 26.0;
    }
    let hh = heading(ui, &l.title, tx, b, tw);
    ui.g.text(&list_label(app, l), 14.0, W::Regular, tx, b - hh - 8.0, tw, WHITE);
    ui.clear();
}

fn list_page(app: &mut App, ui: &mut Ui, r: Rect, l: &List) {
    let p = pad(r.w);
    let cs = (0.247 * r.w - 20.5).clamp(128.0, 232.0);
    let head = 48.0 + cs + p;
    let chips = if l.mine { 48.0 } else { 0.0 };
    // the new look goes without column names
    let names = if ui.fresh { 4.0 } else { 57.0 };
    let rows_at = head + 96.0 + chips + names;
    let songlist = app.shown(l);
    let tracks: &[Arc<Track>] = &songlist;
    let own = l.mine && l.kind == Kind::Playlist && app.list_find.text.trim().is_empty();
    let ideas: Vec<Arc<Track>> = if own { app.ideas.get(&l.uri).map_or(vec![], |v| v.iter().take(IDEAS).cloned().collect()) } else { vec![] };
    let ideas_at = rows_at + tracks.len().max(1) as f32 * 56.0 + 40.0;
    let content = if ideas.is_empty() { rows_at + tracks.len() as f32 * 56.0 + 64.0 } else { ideas_at + 72.0 + ideas.len() as f32 * 56.0 + 48.0 };
    let key = main_key(app);
    let off = ui.scroll(key, r, content);
    let y = r.y - off;
    if own && off + r.h > ideas_at - 400.0 {
        app.fetch_ideas(l);
    }
    let tint = tone(app, &l.cover, l.kind);
    let deep = tint.mix(BLACK, 0.62);
    let playing = app.p.ctx.uri == l.uri && app.p.playing;

    if off < head + 240.0 {
        if ui.fresh { fresh::list_head(app, ui, r, l, y, cs, tint) } else { list_head(app, ui, r, l, y, cs, tint) }
        let cy = y + head + 48.0;
        actions(app, ui, r, cy, p, &l.uri, playing, &l.title);
        if l.kind != Kind::Album {
            let now = app.sort_of(&l.uri);
            let label = LIST_SORTS[now.0 as usize % 7];
            let right = r.right() - p;
            let bw = ui.g.width(label, 14.0, W::Regular) + 24.0;
            let b = rect(right - bw - 4.0, cy - 16.0, bw + 8.0, 32.0);
            let h = ui.button(id("list sort"), b);
            let c = if h.over { WHITE } else { SUB };
            ui.g.text(label, 14.0, W::Regular, right - bw, cy, bw, c);
            ui.g.icon("list", Rect::centered(right - 8.0, cy, 16.0, 16.0), c);
            if h.click {
                let items = LIST_SORTS.into_iter().enumerate().map(|(i, s)| {
                    let i = i as u8;
                    let (icon, to) = if i != now.0 { ("", (i, false)) } else if i == 0 { ("tick", now) } else { (if now.1 { "down" } else { "up" }, (i, !now.1)) };
                    item(s, icon, Act::SortList(l.uri.clone(), to))
                });
                app.acts.push(Act::Menu(right - 224.0, cy + 20.0, items.collect()));
            }
            find_box(ui, &mut app.list_find, "list find", b.x - 8.0, cy, -(r.w * 0.3).clamp(140.0, 220.0), "Search in this playlist");
        }
        if l.mine {
            let cy = cy + 60.0;
            let (h, w) = ui.chip(id("list add"), "Add songs", r.x + p, cy, false, Some("plus"), true);
            if h.click {
                app.unfocus();
                (app.field.focus, app.drop_open) = (true, true);
            }
            if ui.chip(id("list details"), "Edit details", r.x + p + w + 8.0, cy, false, Some("pen"), true).0.click {
                app.acts.push(Act::Open(Sheet::Rename(l.uri.clone())));
            }
        }
    }

    let row = rect(r.x + p, 0.0, r.w - 2.0 * p, 56.0);
    let list = l.kind != Kind::Album;
    let cols = Cols::new(row, list && r.w >= 560.0, list && r.w >= if app.set.counts { 960.0 } else { 860.0 }, if list { app.set.counts && r.w >= 640.0 } else { true });
    let first = ((off - rows_at) / 56.0).floor().max(0.0) as usize;
    let count = (r.h / 56.0) as usize + 3;
    let ctx = Named { name: l.title.clone(), uri: l.uri.clone() };
    for i in first..(first + count).min(tracks.len()) {
        let rr = rect(row.x, y + rows_at + i as f32 * 56.0, row.w, 56.0);
        track_row(app, ui, rr, &cols, tracks, i, i + 1, &ctx);
    }
    if !ideas.is_empty() && off + r.h > ideas_at {
        let iy = y + ideas_at;
        ui.g.text("Recommended", 24.0, W::Bold, row.x, iy + 14.0, row.w - 100.0, WHITE);
        ui.g.text("Based on what's in this playlist", 14.0, W::Regular, row.x, iy + 42.0, row.w - 100.0, SUB);
        let lw = ui.g.width("Refresh", 14.0, W::Bold);
        if ui.link(id("ideas new"), "Refresh", 14.0, W::Bold, row.right() - lw, iy + 28.0, lw + 1.0, SUB).0.click {
            app.acts.push(Act::Refresh(l.uri.clone()));
        }
        let from = Named { name: format!("Recommended for {}", l.title), uri: format!("ideas:{}", l.uri) };
        for (i, t) in ideas.iter().enumerate() {
            let rr = rect(row.x, iy + 72.0 + i as f32 * 56.0, row.w, 56.0);
            if !ui.visible(rr) {
                continue;
            }
            small_row(app, ui, rect(rr.x, rr.y, rr.w - 84.0, 56.0), &ideas, i, t, &from);
            if ui.chip(id(("idea", &t.uri)), "Add", rr.right() - 60.0, rr.cy(), false, None, true).0.click {
                app.acts.push(Act::AddTo(l.uri.clone(), vec![t.clone()]));
                if let Some(v) = app.ideas.get_mut(&l.uri) {
                    v.retain(|x| x.uri != t.uri);
                }
            }
        }
    }
    if tracks.is_empty() && !l.tracks.is_empty() {
        let s = format!("Nothing in here matches \u{201c}{}\u{201d}", app.list_find.text.trim());
        ui.g.text(&s, 16.0, W::Regular, r.x + p, y + rows_at + 28.0, row.w, SUB);
    }
    if l.tracks.is_empty() && l.total == 0 && l.kind != Kind::Album && app.pages.contains_key(&l.uri) {
        ui.g.text(if l.uri == LOCAL { "No music found. Choose your folders in Settings." } else { "Songs you add will show up here" }, 16.0, W::Regular, r.x + p, y + rows_at + 28.0, row.w, SUB);
    }

    // past the header a bar with the name stays on top, and the column names stick under it
    let stick = ((off - head + 64.0) / 40.0).clamp(0.0, 1.0);
    let hy = (y + head + 96.0 + chips).max(r.y + 64.0);
    if stick > 0.0 {
        ui.g.fill(rect(r.x, r.y, r.w, 64.0), deep.mix(BASE, 0.2).a(stick));
        if off > head + 20.0 {
            sticky(app, ui, r, p, &l.uri, &l.title, playing);
        }
        if off > head + 32.0 + chips && !ui.fresh {
            ui.g.fill(rect(r.x, hy, r.w, 37.0), Color(0x1a1a1a, 1.0));
        }
    }
    if !ui.fresh {
        let sort = (l.kind != Kind::Album).then(|| app.sort_of(&l.uri));
        if let Some(s) = cols.header(ui, hy + 18.0, sort) {
            app.acts.push(Act::SortList(l.uri.clone(), s));
        }
        ui.g.fill(rect(row.x, hy + 36.0, row.w, 1.0), Color(0xffffff, 0.10));
    }
    ui.scrollbar(key, rect(r.x, r.y + 64.0, r.w, r.h - 64.0), content - 64.0);
}

fn sticky(app: &mut App, ui: &mut Ui, r: Rect, p: f32, uri: &str, title: &str, playing: bool) {
    if ui.play_btn(id("sticky play"), r.x + p + 24.0, r.y + 32.0, 48.0, playing, RUST, 1.0).click {
        app.acts.push(Act::PlayList(uri.into()));
    }
    ui.g.text(title, 24.0, W::Bold, r.x + p + 56.0, r.y + 32.0, r.w - 2.0 * p - 72.0, WHITE);
}

/// Play, shuffle and more, under a page's header.
fn actions(app: &mut App, ui: &mut Ui, r: Rect, cy: f32, p: f32, uri: &str, playing: bool, name: &str) {
    if uri.contains(":user:") {
        // people can't be played: following them, and the menu
        let mut x = r.x + p;
        let followed = match app.pages.get(uri) {
            Some(Page::Artist(a)) => a.followed,
            _ => None,
        };
        if let Some(on) = followed {
            let (h, w) = ui.chip(id("page keep"), if on { "Following" } else { "Follow" }, x, cy, false, None, true);
            ui.g.outline(rect(x, cy - 16.0, w, 32.0), 16.0, 1.0, WHITE.a(if h.over { 0.9 } else { 0.4 }));
            if h.click {
                app.acts.push(Act::Keep(uri.into(), !on));
            }
            x += w + p;
        }
        if ui.icon_btn(id("page more"), "dots", x + 14.0, cy, 28.0, SUB, &format!("More options for {name}")).click {
            app.acts.push(thing_menu(app, uri, x + 14.0, cy + 20.0));
        }
        return;
    }
    if ui.play_btn(id("page play"), r.x + p + 28.0, cy, 56.0, playing, RUST, 1.0).click {
        app.acts.push(Act::PlayList(uri.into()));
    }
    let x = r.x + p + 56.0 + p + 16.0;
    let on = app.set.shuffle;
    if ui.icon_btn(id("page shuffle"), "shuffle", x, cy, 32.0, if on { RUST } else { SUB }, &format!("{} shuffle for {name}", if on { "Disable" } else { "Enable" })).click {
        app.acts.push(Act::Shuffle);
    }
    if on {
        ui.g.circle(x, cy + 22.0, 2.0, RUST);
    }
    let mut x = x + 32.0 + p;
    let mine = app.lib.items.iter().any(|i| i.uri == uri && i.mine);
    if uri != LIKED && uri != LOCAL && !mine {
        let on = app.kept(uri);
        if uri.contains(":artist:") {
            let (h, w) = ui.chip(id("page keep"), if on { "Following" } else { "Follow" }, x - 16.0, cy, false, None, true);
            ui.g.outline(rect(x - 16.0, cy - 16.0, w, 32.0), 16.0, 1.0, WHITE.a(if h.over { 0.9 } else { 0.4 }));
            if h.click {
                app.acts.push(Act::Keep(uri.into(), !on));
            }
            x += w + p;
        } else {
            if tick_btn(ui, id("page keep"), x, cy, 28.0, on, if on { "Remove from Your Library" } else { "Add to Your Library" }) {
                app.acts.push(Act::Keep(uri.into(), !on));
            }
            x += 32.0 + p;
        }
    }
    if ui.icon_btn(id("page more"), "dots", x, cy, 28.0, SUB, &format!("More options for {name}")).click {
        app.acts.push(thing_menu(app, uri, x, cy + 20.0));
    }
}

fn web_link(uri: &str) -> String {
    uri.replacen("spotify:", "https://open.spotify.com/", 1).replace(':', "/")
}

/// Where the columns of a song list sit: number, title, album, date, time.
struct Cols {
    row: Rect,
    title: (f32, f32),
    album: Option<(f32, f32)>,
    added: Option<(f32, f32)>,
    /// Where the play counts end.
    plays: Option<f32>,
}

impl Cols {
    fn new(row: Rect, album: bool, added: bool, plays: bool) -> Cols {
        let x = row.x + 48.0;
        let free = row.right() - 16.0 - 120.0 - 16.0 - x - if plays { 116.0 } else { 0.0 };
        let plays = plays.then_some(row.right() - 142.0);
        match (album, added) {
            (true, true) => {
                let u = (free - 32.0) / 13.0;
                Cols { row, title: (x, u * 6.0), album: Some((x + u * 6.0 + 16.0, u * 4.0)), added: Some((x + u * 10.0 + 32.0, u * 3.0)), plays }
            }
            (true, false) => {
                let u = (free - 16.0) / 3.0;
                Cols { row, title: (x, u * 2.0), album: Some((x + u * 2.0 + 16.0, u)), added: None, plays }
            }
            _ => Cols { row, title: (x, free), album: None, added: None, plays },
        }
    }

    /// Where songs can be sorted, their order is given, and a click on a name returns the new one.
    fn header(&self, ui: &mut Ui, cy: f32, sort: Option<Sort>) -> Option<Sort> {
        ui.g.text_mid("#", 16.0, W::Regular, self.row.x + 25.0, cy, SUB);
        let (by, back) = sort.unwrap_or_default();
        let mut to = None;
        let mut name = |ui: &mut Ui, s: &str, x: f32, column: u8, on: bool| {
            let w = if s.is_empty() { 16.0 } else { ui.g.width(s, 14.0, W::Regular) };
            let over = sort.is_some() && {
                let h = ui.button(id(("column", column)), rect(x - 4.0, cy - 16.0, w + if on { 28.0 } else { 8.0 }, 32.0));
                if h.click {
                    to = Some(next_sort((by, back), column));
                }
                h.over
            };
            let c = if over { WHITE } else { SUB };
            if s.is_empty() { ui.g.icon("clock", Rect::centered(x + 8.0, cy, 16.0, 16.0), c) } else { _ = ui.g.text(s, 14.0, W::Regular, x, cy, w + 4.0, c) }
            if on {
                ui.g.icon(if back { "down" } else { "up" }, Rect::centered(x + w + 13.0, cy, 12.0, 12.0), RUST);
            }
        };
        name(ui, if by == 2 { "Artist" } else { "Title" }, self.title.0, 1, by == 1 || by == 2);
        if let Some((x, _)) = self.album {
            name(ui, "Album", x, 3, by == 3);
        }
        if let Some((x, _)) = self.added {
            name(ui, "Date added", x, 4, by == 4);
        }
        if let Some(end) = self.plays {
            let w = ui.g.width("Plays", 14.0, W::Regular) + if by == 6 { 20.0 } else { 0.0 };
            name(ui, "Plays", end - w, 6, by == 6);
        }
        name(ui, "", self.row.right() - 64.0, 5, by == 5);
        to
    }
}

fn explicit(ui: &mut Ui, x: f32, cy: f32) {
    ui.g.round(rect(x, cy - 8.0, 16.0, 16.0), 2.0, Color(0xffffff, 0.10));
    ui.g.text_mid("E", 11.0, W::Bold, x + 8.0, cy, WHITE);
}

/// The little moving bars that mark the playing song.
fn bars(ui: &mut Ui, cx: f32, cy: f32, on: bool) {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| (d.as_millis() % 100_000) as f32 / 1000.0);
    for i in 0..4 {
        let f = i as f32;
        let h = if on { 4.0 + 9.0 * ((t * (5.0 + f * 1.7) + f * 1.9).sin() * 0.5 + 0.5) } else { 3.0 };
        ui.g.fill(rect(cx - 7.0 + f * 4.0, cy + 7.0 - h, 2.5, h), RUST);
    }
    if on {
        ui.wake_in(1.0 / 30.0);
    }
}

/// The artists of a song, each one its own link.
fn artist_links(app: &mut App, ui: &mut Ui, key: u64, t: &Track, size: f32, x: f32, cy: f32, w: f32, c: Color) {
    let end = x + w;
    let mut x = x;
    for (i, a) in t.artists.iter().enumerate() {
        if i > 0 {
            if end - x < 34.0 {
                if end - x > 6.0 {
                    ui.g.text("…", size, W::Regular, x, cy, 20.0, c);
                }
                return;
            }
            x += ui.g.text(", ", size, W::Regular, x, cy, 20.0, c);
        }
        let (h, w) = ui.link(id((key, i)), &a.name, size, W::Regular, x, cy, end - x, c);
        if h.over {
            app.fetch(&a.uri);
        }
        if h.click {
            app.acts.push(Act::Go(Route::Page(a.uri.clone())));
        }
        x += w;
    }
}

/// How often everyone played a song, the way Spotify writes it. Nothing while it isn't known.
fn heard(t: &Track) -> Option<String> {
    t.plays.map(|n| if n == 0 { "< 1,000".into() } else { grouped(n) })
}

fn track_row(app: &mut App, ui: &mut Ui, r: Rect, cols: &Cols, tracks: &[Arc<Track>], i: usize, n: usize, ctx: &Named) {
    let t = &tracks[i];
    if !ui.visible(r) {
        return;
    }
    let key = id(("row", &ctx.uri, i));
    let h = ui.hit(key, r);
    let cur = app.is_cur(&t.uri);
    let chosen = app.sel.has(&ctx.uri, t);
    let lit = ui.ease(id((key, "lit")), if chosen && h.over { 0.28 } else if chosen { 0.22 } else if h.over { 0.10 } else { 0.0 }, if h.over { 40.0 } else { 16.0 });
    if lit > 0.0 {
        ui.g.round(r, ui.look(4.0, 14.0), WHITE.a(lit));
    }
    if cur && ui.fresh {
        ui.g.round(r, 14.0, RUST.a(0.10));
    }
    let movable = !is_local(&t.uri) && !is_gone(&t.uri);
    if h.held && ui.drag.is_none() && movable && (ui.i.x - ui.from.0).hypot(ui.i.y - ui.from.1) > 6.0 {
        ui.drag = Some(key);
        app.song_drag = if chosen { app.sel.sorted(tracks) } else { vec![t.clone()] };
        app.song_drag.retain(|t| !is_local(&t.uri) && !is_gone(&t.uri));
    }
    if h.click && app.song_drag.is_empty() {
        app.sel.click(&ctx.uri, app.here, tracks, i, ui.i.ctrl, ui.i.shift);
        ui.more = true;
    }
    let cy = r.cy();
    let ix = r.x + 24.0;
    let play = Act::PlayFrom { tracks: vec![], at: i, ctx: ctx.clone() };
    let mut start = None;
    if h.over {
        let ph = ui.button(id((key, "play")), Rect::centered(ix, cy, 24.0, 32.0));
        ui.g.icon(if cur && app.p.playing { "pause" } else { "play" }, Rect::centered(ix, cy, 16.0, 16.0), WHITE);
        if ph.click {
            start = Some(if cur { Act::Toggle } else { play.clone() });
        }
    } else if cur && app.p.playing {
        bars(ui, ix, cy, true);
    } else {
        ui.g.text_mid(&n.to_string(), 16.0, W::Regular, ix, cy, if cur { RUST } else { SUB });
    }
    let (mut x, w) = cols.title;
    let gone = is_gone(&t.uri) || !app.set.allows(t);
    if app.slop_song(t) {
        ui.blur(key, ui.over(r));
    }
    let mut end = x + w;
    if let Some((x, s)) = cols.plays.zip(heard(t)) {
        ui.g.text_right(&s, 14.0, W::Regular, x, cy, if h.over { WHITE } else { SUB });
    } else if ctx.uri.contains(":stats") {
        end -= 84.0; // how often it was played stands there
    }
    if !ctx.uri.contains(":album:") {
        ui.pic(&t.cover, rect(x, cy - 20.0, 40.0, 40.0), 4.0, 1.0);
        x += 52.0;
    }
    ui.g.text(&t.title, 16.0, W::Regular, x, cy - 10.0, end - x, if cur { RUST } else if gone { WHITE.a(0.4) } else { WHITE });
    let mut ax = x;
    if t.explicit {
        explicit(ui, ax, cy + 11.5);
        ax += 20.0;
    }
    let hc = if h.over { WHITE } else { SUB };
    artist_links(app, ui, id((key, "a")), t, 14.0, ax, cy + 11.5, end - ax, hc);
    if let Some((x, w)) = cols.album {
        let (lh, _) = ui.link(id((key, "al")), &t.album.name, 14.0, W::Regular, x, cy, w, hc);
        if lh.over {
            app.fetch(&t.album.uri);
        }
        if lh.click {
            app.acts.push(Act::Go(Route::Page(t.album.uri.clone())));
        }
    }
    ui.clear();
    if let Some((x, w)) = cols.added {
        ui.g.text(&date_added(t.added, app.now), 14.0, W::Regular, x, cy, w, SUB);
    }
    ui.g.text_right(&clock(t.ms), 14.0, W::Regular, r.right() - 45.0, cy, SUB);
    save_btn(app, ui, id((key, "like")), r.right() - 111.0, cy, 16.0, t, h.over);
    let at = if h.over && !gone && ui.icon_btn(id((key, "more")), "dots", r.right() - 25.0, cy, 20.0, SUB, "").click {
        Some((ui.i.x - 180.0, ui.i.y + 8.0))
    } else {
        (h.right && !gone).then_some((ui.i.x, ui.i.y))
    };
    if let Some((x, y)) = at {
        if chosen && app.sel.songs.len() > 1 {
            songs_menu(app, app.sel.sorted(tracks), x, y, &ctx.uri);
        } else {
            app.sel.click(&ctx.uri, app.here, tracks, i, false, false);
            track_menu(app, t, x, y, &ctx.uri);
        }
    }
    if h.double && !ui.i.ctrl && !ui.i.shift {
        start = Some(play);
    }
    if let Some(a) = start {
        app.acts.push(match a {
            Act::PlayFrom { at, ctx, .. } => Act::PlayFrom { tracks: tracks.to_vec(), at, ctx },
            a => a,
        });
    }
}

/// A rust-coloured tick for what's saved, a plus for what isn't.
fn tick_btn(ui: &mut Ui, key: u64, cx: f32, cy: f32, size: f32, on: bool, tip: &str) -> bool {
    if on {
        let h = ui.icon_btn(key, "check_bg", cx, cy, size, RUST, tip);
        ui.g.icon("check", Rect::centered(cx, cy, size, size), BLACK);
        h.click
    } else {
        ui.icon_btn(key, "add", cx, cy, size, SUB, tip).click
    }
}

/// Opens the list of playlists a song can go to, Liked Songs first.
fn save_btn(app: &mut App, ui: &mut Ui, key: u64, cx: f32, cy: f32, size: f32, t: &Arc<Track>, show: bool) {
    let on = app.saved(&t.uri);
    if (on || show) && !is_local(&t.uri) && !is_gone(&t.uri) && tick_btn(ui, key, cx, cy, size, on, if on { "Change playlists" } else { "Add to a playlist" }) {
        app.acts.push(Act::Open(Sheet::Pick(cx, cy, vec![t.clone()])));
    }
}

/// What can be done with several songs at once.
fn songs_menu(app: &mut App, mut t: Vec<Arc<Track>>, x: f32, y: f32, from: &str) {
    t.retain(|t| !is_gone(&t.uri));
    let mut m = vec![];
    // files on the PC can only be queued
    let real: Vec<_> = t.iter().filter(|t| !is_local(&t.uri)).cloned().collect();
    if !real.is_empty() {
        m.push(item(&format!("Add {} to playlist", songs(real.len())), "plus", Act::Open(Sheet::Pick(x, y, real.clone()))));
        if app.lib.items.iter().any(|i| i.uri == from && i.mine) {
            m.push(item("Remove from this playlist", "bin", Act::TakeFrom(from.into(), real.clone())));
        }
        let liked = real.iter().all(|t| app.liked.contains(&t.uri));
        m.push(if liked { item("Remove from Liked Songs", "check_line", Act::LikeAll(real, false)) } else { item("Save to Liked Songs", "heart", Act::LikeAll(real, true)) });
    }
    m.push(item("Add to queue", "queue", Act::Queue(t)));
    app.acts.push(Act::Menu(x, y, m));
}

fn track_menu(app: &mut App, t: &Arc<Track>, x: f32, y: f32, from: &str) {
    if is_local(&t.uri) {
        return app.acts.push(Act::Menu(x, y, vec![item("Add to queue", "queue", Act::Queue(vec![t.clone()]))]));
    }
    let liked = app.liked.contains(&t.uri);
    let mut m = vec![item("Add to playlist", "plus", Act::Open(Sheet::Pick(x, y, vec![t.clone()])))];
    if app.lib.items.iter().any(|i| i.uri == from && i.mine) {
        m.push(item("Remove from this playlist", "bin", Act::TakeFrom(from.into(), vec![t.clone()])));
    }
    m.push(if liked { item("Remove from Liked Songs", "check_line", Act::Like(t.clone())) } else { item("Save to Liked Songs", "heart", Act::Like(t.clone())) });
    m.push(item("Add to queue", "queue", Act::Queue(vec![t.clone()])));
    m.push(line());
    m.push(item("Similar music", "radio", Act::Radio(t.uri.clone())));
    for a in t.artists.iter().filter(|a| !a.uri.is_empty()).take(4) {
        let label = if t.artists.len() == 1 { "Go to artist".into() } else { format!("Go to {}", a.name) };
        m.push(item(&label, "person", Act::Go(Route::Page(a.uri.clone()))));
    }
    if !t.album.uri.is_empty() {
        m.push(item("Go to album", "disc", Act::Go(Route::Page(t.album.uri.clone()))));
    }
    m.push(item("Credits", "info", Act::Open(Sheet::Credits(t.clone()))));
    m.push(line());
    m.push(item("Copy link", "share", Act::Copy(web_link(&t.uri))));
    app.acts.push(Act::Menu(x, y, m));
}

// ---------- getting the player running ----------

fn setup(app: &mut App, ui: &mut Ui, r: Rect) {
    let w = (r.w - 64.0).min(560.0);
    let x = r.cx() - w / 2.0;
    let mut y = r.y + ((r.h - 440.0) / 2.0).max(32.0);
    let ready = app.player == Status::Ready;
    let paired = matches!(app.player, Status::Pair | Status::Ready);
    ui.g.text("Turn on the sound", 32.0, W::Black, x, y + 20.0, w, WHITE);
    let t = ui.g.block("Rustify plays music through Soloist, Spotify's own background player. You set it up once.", 16.0, W::Regular, w, 0);
    ui.g.draw_block(&t, x, y + 48.0, SUB);
    y += 64.0 + t.h + 16.0;
    let mut step = |ui: &mut Ui, n: &str, title: &str, text: &str, on: bool, done: bool| -> f32 {
        let c = if on || done { WHITE } else { Color(0x7c7c7c, 1.0) };
        ui.g.circle(x + 16.0, y + 16.0, 16.0, if done { RUST } else { HILITE });
        if done { ui.g.icon("check", rect(x + 6.0, y + 6.0, 20.0, 20.0), BLACK) } else { ui.g.text_mid(n, 14.0, W::Bold, x + 16.0, y + 16.0, c) }
        ui.g.text(title, 16.0, W::Bold, x + 48.0, y + 16.0, w - 48.0, c);
        let t = ui.g.block(text, 14.0, W::Regular, w - 48.0, 0);
        ui.g.draw_block(&t, x + 48.0, y + 32.0, SUB);
        let top = y + 32.0 + t.h + 12.0;
        y = top + if on && n != "3" { 60.0 } else { 8.0 };
        top
    };
    let busy = matches!(app.player, Status::Working(_));
    let ask = !paired && !busy;
    let b = step(ui, "1", "Get your key", "Log in on Spotify's page, accept its terms if you agree, and create a Soloist key. It's yours alone, so don't share it.", ask, paired || busy);
    if ask {
        let (h, _) = ui.chip(id("get key"), "Open Spotify's key page", x + 48.0, b + 16.0, true, None, true);
        if h.click {
            app.acts.push(Act::Web("https://developer.spotify.com/dashboard/soloist"));
        }
    }
    let b = step(ui, "2", "Paste it here", "Rustify then downloads Soloist from Spotify and starts it.", !paired, paired);
    if ask {
        let f = rect(x + 48.0, b, w - 48.0 - 100.0, 40.0);
        let h = ui.hit(id("key"), f);
        if h.over {
            ui.cursor = Cursor::Text;
        }
        ui.g.round(f, 4.0, HILITE);
        ui.g.outline(f, 4.0, if app.key.focus { 2.0 } else { 1.0 }, if app.key.focus { WHITE } else { Color(0x7c7c7c, 1.0) });
        if app.key.text.is_empty() {
            ui.g.text("Soloist key", 14.0, W::Regular, f.x + 12.0, f.cy(), f.w, Color(0x8a8a8a, 1.0));
        }
        // dots, like any secret
        let n = |i: usize| app.key.text[..i].chars().count() * '\u{2022}'.len_utf8();
        let dots = Field { text: "\u{2022}".repeat(app.key.text.chars().count()), caret: n(app.key.caret), anchor: n(app.key.anchor), focus: app.key.focus };
        field_text(ui, &dots, 14.0, f.x + 12.0, f.cy(), f.w - 24.0);
        if ui.i.pressed {
            app.key.focus = h.over;
            if h.over {
                (app.field.focus, app.lib_find.focus) = (false, false);
            }
        }
        let on = !app.key.text.is_empty();
        if ui.chip(id("set up"), "Set up", f.right() + 12.0, f.cy(), on, None, true).0.click && on {
            app.acts.push(Act::SetUp);
        }
    } else if let Status::Working(s) = app.player {
        ui.g.text(s, 14.0, W::Bold, x + 48.0, b + 14.0, w, WHITE);
    }
    let b = step(ui, "3", "Choose Rustify in Spotify", "Open the Spotify app, click the devices button at the bottom right, and pick Rustify. After this one time you don't need the Spotify app any more.", app.player == Status::Pair, ready);
    if app.player == Status::Pair || app.player == Status::Working("Starting the player") {
        let (h, _) = ui.chip(id("other key"), "Use another key", x + 48.0, b + 16.0, false, None, true);
        if h.click {
            app.acts.push(Act::ForgetKey);
        }
    }
}

/// 1234567 as 1,234,567.
fn grouped(n: u64) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

// ---------- cards ----------

/// How many cards fit across, and how wide each one is.
fn card_grid(w: f32) -> (usize, f32) {
    let n = ((w + 24.0) / (158.0 + 24.0)).floor().clamp(2.0, 9.0);
    (n as usize, (w - 24.0 * (n - 1.0)) / n)
}

const CARD_TEXT: f32 = 84.0;

fn card(app: &mut App, ui: &mut Ui, x: f32, y: f32, w: f32, c: &Card, slot: u64) {
    let full = rect(x - 12.0, y - 12.0, w + 24.0, w + CARD_TEXT + 12.0);
    if !ui.visible(full) {
        return;
    }
    let key = id((slot, &c.uri));
    let img = rect(x, y, w, w);
    let radius = if c.round { w / 2.0 } else { ui.look(6.0, 10.0) };
    let t = ui.ease(key, if ui.over(full) { 1.0 } else { 0.0 }, 16.0);
    let bw = 48.0;
    let (bx, by) = (img.right() - 8.0 - bw / 2.0, img.bottom() - 8.0 - bw / 2.0 + 8.0 * (1.0 - t));
    let on_play = t > 0.5 && Rect::centered(bx, by, bw, bw).has(ui.i.x, ui.i.y);
    let h = ui.button(id((key, "card")), full);
    if t > 0.0 {
        ui.g.round(full, ui.look(6.0, 22.0), Color(0xffffff, if h.held { 0.05 } else { 0.10 } * t));
    }
    ui.g.shadow(img, radius, 24.0, 8.0, 0.5);
    if app.is_slop(&c.uri) {
        ui.blur(key, ui.over(full));
    }
    ui.pic(&c.cover, img, radius, 1.0);
    ui.g.text(&c.title, 16.0, W::Regular, x, y + w + 19.0, w, WHITE);
    let sub = ui.g.block(&c.sub, 14.0, W::Regular, w, 2);
    ui.g.draw_block(&sub, x, y + w + 33.0, SUB);
    ui.clear();
    let playing = app.p.ctx.uri == c.uri && app.p.playing;
    let a = if playing { 1.0 } else { t };
    if a > 0.0 {
        ui.g.shadow(Rect::centered(bx, by, bw, bw), bw / 2.0, 8.0, 8.0, 0.3 * a);
        ui.play_btn(id((key, "play")), bx, by, bw, playing, RUST, a);
    }
    if h.over {
        app.fetch(&c.uri);
    }
    if h.right {
        app.acts.push(thing_menu(app, &c.uri, ui.i.x, ui.i.y));
    }
    // the button lies on the card, so the card decides which of the two was meant
    if ui.i.released && ui.over(full) && (h.click || on_play) {
        app.acts.push(if on_play { Act::PlayList(c.uri.clone()) } else { Act::Go(Route::Page(c.uri.clone())) });
    }
}

/// A titled row of cards. Returns its height.
fn shelf(app: &mut App, ui: &mut Ui, x: f32, y: f32, w: f32, s: &Shelf, all: Option<Route>) -> f32 {
    let (n, cw) = card_grid(w);
    let height = 44.0 + cw + CARD_TEXT + 24.0;
    if s.cards.is_empty() {
        return 0.0;
    }
    if !ui.visible(rect(x, y, w, height)) {
        return height;
    }
    ui.g.text(&s.title, 24.0, W::Bold, x, y + 14.0, w - 90.0, WHITE);
    if let Some(r) = all
        && s.cards.len() > n
    {
        let lw = ui.g.width("Show all", 14.0, W::Bold);
        if ui.link(id(("all", &s.title)), "Show all", 14.0, W::Bold, x + w - lw, y + 17.0, 100.0, SUB).0.click {
            app.acts.push(Act::Go(r));
        }
    }
    let slot = id(&s.title);
    for (i, c) in s.cards.iter().take(n).enumerate() {
        card(app, ui, x + i as f32 * (cw + 24.0), y + 44.0, cw, c, slot);
    }
    height
}

fn shelves_page(app: &mut App, ui: &mut Ui, r: Rect, n: &Named, shelves: &[Shelf]) {
    let p = pad(r.w);
    let w = r.w - 2.0 * p;
    let content = 112.0 + shelves.len() as f32 * (44.0 + card_grid(w).1 + CARD_TEXT + 24.0) + 32.0;
    let key = main_key(app);
    let y = r.y - ui.scroll(key, r, content);
    ui.g.text(&n.name, 40.0, W::Black, r.x + p, y + 64.0, w, WHITE);
    if shelves.is_empty() {
        ui.g.text("Nothing here that Rustify can play", 16.0, W::Regular, r.x + p, y + 124.0, w, SUB);
    }
    let mut sy = y + 112.0;
    for (i, s) in shelves.iter().enumerate() {
        sy += shelf(app, ui, r.x + p, sy, w, s, Some(Route::Shelf(n.uri.clone(), i)));
    }
    ui.scrollbar(key, r, content);
}

fn shelf_page(app: &mut App, ui: &mut Ui, r: Rect, uri: &str, i: usize) {
    let shelves = match app.pages.get(uri) {
        Some(Page::Artist(a)) => a.shelves.clone(),
        Some(Page::Shelves(_, s)) => s.clone(),
        _ => home_shelves(app),
    };
    let Some(s) = shelves.get(i) else { return };
    let p = pad(r.w);
    let (n, cw) = card_grid(r.w - 2.0 * p);
    let step = cw + CARD_TEXT + 24.0;
    let content = 104.0 + s.cards.len().div_ceil(n) as f32 * step + 32.0;
    let key = main_key(app);
    let y = r.y - ui.scroll(key, r, content);
    ui.g.text(&s.title, 32.0, W::Bold, r.x + p, y + 64.0, r.w - 2.0 * p, WHITE);
    for (i, c) in s.cards.iter().enumerate() {
        card(app, ui, r.x + p + (i % n) as f32 * (cw + 24.0), y + 104.0 + (i / n) as f32 * step, cw, c, 7);
    }
    ui.scrollbar(key, r, content);
}

// ---------- home ----------

fn as_card(i: &LibItem) -> Card {
    let sub = match i.kind {
        Kind::Artist => "Artist".into(),
        Kind::Playlist | Kind::Liked if i.owner == "Spotify" => "By Spotify".into(),
        Kind::Playlist | Kind::Liked => format!("By {}", i.owner),
        Kind::Album | Kind::Folder => i.owner.clone(),
    };
    Card { uri: i.uri.clone(), title: i.title.clone(), sub, cover: i.cover.clone(), round: i.kind == Kind::Artist }
}

fn home_shelves(app: &App) -> Vec<Shelf> {
    if !app.home.is_empty() {
        return app.home.clone();
    }
    let of = |f: &dyn Fn(&&LibItem) -> bool| app.lib.items.iter().filter(f).map(as_card).collect::<Vec<_>>();
    let recent = app.set.recent.iter().filter_map(|u| app.lib.items.iter().find(|i| i.uri == *u)).map(as_card).collect();
    let mut v = vec![
        Shelf { title: format!("Picked for {}", app.lib.user), cards: of(&|i| i.kind == Kind::Playlist && i.owner == "Spotify") },
        Shelf { title: "Recently played".into(), cards: recent },
        Shelf { title: "Your playlists".into(), cards: of(&|i| i.kind == Kind::Playlist && i.owner != "Spotify") },
        Shelf { title: "Your artists".into(), cards: of(&|i| i.kind == Kind::Artist) },
        Shelf { title: "Your albums".into(), cards: of(&|i| i.kind == Kind::Album) },
    ];
    v.retain(|s| !s.cards.is_empty());
    v
}

fn home(app: &mut App, ui: &mut Ui, r: Rect) {
    let p = (r.w * 0.042).clamp(16.0, 40.0);
    let shelves = home_shelves(app);
    let w = r.w - 2.0 * p;
    // up to eight quick tiles: what was played last, then the rest of the library
    let mut tiles = lib_items(app, 0, "");
    tiles.retain(|t| t.kind != Kind::Folder);
    tiles.sort_by_key(|t| app.set.recent.iter().position(|u| *u == t.uri).unwrap_or(usize::MAX));
    tiles.truncate(8);
    let cols = if w >= 900.0 { 4 } else { 2 };
    let rows = tiles.len().div_ceil(cols);
    let (_, cw) = card_grid(w);
    let tiles_h = 24.0 + rows as f32 * 56.0 + 24.0;
    let content = tiles_h + shelves.len() as f32 * (44.0 + cw + CARD_TEXT + 24.0) + 32.0;
    let key = main_key(app);
    let y = r.y - ui.scroll(key, r, content);
    let tint = tiles.first().map_or(Color(0x535353, 1.0), |t| tone(app, &t.cover, t.kind));
    ui.g.gradient(rect(r.x, y, r.w, 332.0), &[(0.0, tint.mix(BASE, 0.55)), (1.0, BASE)]);

    let tw = (w - 8.0 * (cols - 1) as f32) / cols as f32;
    for (i, t) in tiles.iter().enumerate() {
        let tr = rect(r.x + p + (i % cols) as f32 * (tw + 8.0), y + 24.0 + (i / cols) as f32 * 56.0, tw, 48.0);
        let k = id(("tile", i));
        let hot = ui.over(tr);
        let e = ui.ease(k, if hot { 1.0 } else { 0.0 }, 18.0);
        let play = Rect::centered(tr.right() - 28.0, tr.cy(), 32.0, 32.0);
        let on_play = play.has(ui.i.x, ui.i.y);
        let h = ui.button(id((k, 1)), tr);
        ui.g.round(tr, ui.look(4.0, 14.0), Color(0xffffff, 0.07 + 0.10 * e));
        if app.is_slop(&t.uri) {
            ui.blur(k, hot);
        }
        let gap = ui.look(0.0, 4.0);
        lib_cover_in(ui, t, rect(tr.x + gap, tr.y + gap, 48.0 - 2.0 * gap, 48.0 - 2.0 * gap), ui.look(4.0, 10.0), 1.0);
        let playing = app.p.ctx.uri == t.uri && app.p.playing;
        ui.g.text(&t.title, 14.0, W::Bold, tr.x + 56.0, tr.cy(), tw - 64.0 - if hot || playing { 44.0 } else { 0.0 }, WHITE);
        ui.clear();
        if e > 0.0 {
            ui.play_btn(id((k, 2)), play.cx(), play.cy(), 32.0, playing, RUST, e);
        } else if playing {
            bars(ui, play.cx(), play.cy(), true);
        }
        if h.over {
            app.fetch(&t.uri);
        }
        if ui.i.released && hot && h.click | on_play {
            app.acts.push(if on_play { Act::PlayList(t.uri.clone()) } else { Act::Go(Route::Page(t.uri.clone())) });
        }
    }
    let mut sy = y + tiles_h;
    for (i, s) in shelves.iter().enumerate() {
        sy += shelf(app, ui, r.x + p, sy, w, s, Some(Route::Shelf(String::new(), i)));
    }
    ui.scrollbar(key, r, content);
}

// ---------- artist ----------

fn artist_page(app: &mut App, ui: &mut Ui, r: Rect, a: &Artist) {
    let slop = app.is_slop(&a.uri);
    let was = std::mem::replace(&mut app.ai_page, slop);
    artist_body(app, ui, r, a);
    app.ai_page = was;
}

fn artist_body(app: &mut App, ui: &mut Ui, r: Rect, a: &Artist) {
    let p = pad(r.w);
    let cs = (0.247 * r.w - 20.5).clamp(128.0, 232.0);
    let head = 48.0 + cs + p;
    let w = r.w - 2.0 * p;
    let open = app.expanded.contains(&a.uri);
    let n = if open { a.top.len() } else { a.top.len().min(5) };
    let (_, cw) = card_grid(w);
    let shelf_h = 44.0 + cw + CARD_TEXT + 24.0;
    let pop_h = if a.top.is_empty() { 0.0 } else { 44.0 + n as f32 * 56.0 + 56.0 };
    let about = if a.bio.is_empty() { 0.0 } else { 44.0 + 260.0 + 40.0 };
    let content = head + 104.0 + pop_h + a.shelves.len() as f32 * shelf_h + about + 48.0;
    let key = main_key(app);
    let off = ui.scroll(key, r, content);
    let y = r.y - off;
    let tint = tone(app, &a.cover, Kind::Artist);
    let deep = tint.mix(BLACK, 0.62);
    let playing = app.p.ctx.uri == a.uri && app.p.playing;
    let mut tx = r.x + p;
    let top = rect(r.x, y, r.w, head);
    ui.g.gradient(top, &[(0.0, tint), (1.0, tint.mix(BLACK, 0.42))]);
    if app.ai_page {
        ui.blur(id(("head", &a.uri)), ui.over(top));
    }
    if a.header.is_empty() {
        let c = rect(tx, y + 48.0, cs, cs);
        ui.g.shadow(c, cs / 2.0, 60.0, 4.0, 0.5);
        ui.pic(&a.cover, c, cs / 2.0, 1.0);
        tx = c.right() + p;
    } else if ui.visible(top) {
        ui.wide(&a.header, top, 1.0);
        ui.g.gradient(top, &[(0.0, BLACK.a(0.2)), (0.45, BLACK.a(0.4)), (1.0, BLACK.a(0.75))]);
    }
    ui.g.gradient(rect(r.x, y + head, r.w, 173.0), &[(0.0, deep.mix(BASE, 0.3)), (1.0, BASE)]);
    let low = y + 48.0 + cs;
    let mut under = low - 14.0;
    let label = if a.label.is_empty() { "Artist" } else { &a.label };
    let about = if a.listeners > 0 {
        format!("{} monthly listeners", grouped(a.listeners))
    } else if a.followers > 0 {
        format!("{label} • {} follower{}", grouped(a.followers), if a.followers == 1 { "" } else { "s" })
    } else {
        label.into()
    };
    ui.g.text(&about, 14.0, W::Regular, tx, under, 420.0, WHITE);
    under -= 16.0;
    let hh = heading(ui, &a.name, tx, under, r.right() - p - tx);
    if a.verified {
        let vy = under - hh - 12.0;
        seal(ui, tx + 10.0, vy, 20.0);
        ui.g.text("Verified artist", 14.0, W::Regular, tx + 28.0, vy, 200.0, WHITE);
    }
    ui.clear();
    actions(app, ui, r, y + head + 48.0, p, &a.uri, playing, &a.name);
    let mut sy = y + head + 110.0;
    if !a.top.is_empty() {
        ui.g.text("Popular", 24.0, W::Bold, r.x + p, sy + 14.0, w, WHITE);
        sy += 44.0;
        let row = rect(r.x + p, 0.0, w, 56.0);
        let cols = Cols::new(row, false, false, true);
        let ctx = Named { name: a.name.clone(), uri: a.uri.clone() };
        for i in 0..n {
            track_row(app, ui, rect(row.x, sy, w, 56.0), &cols, &a.top, i, i + 1, &ctx);
            sy += 56.0;
        }
        if a.top.len() > 5 {
            let (h, _) = ui.link(id("see more"), if open { "Show less" } else { "See more" }, 14.0, W::Bold, r.x + p + 16.0, sy + 24.0, 200.0, SUB);
            if h.click {
                if !app.expanded.remove(&a.uri) {
                    app.expanded.insert(a.uri.clone());
                }
            }
        }
        sy += 56.0;
    }
    for (i, s) in a.shelves.iter().enumerate() {
        sy += shelf(app, ui, r.x + p, sy, w, s, Some(Route::Shelf(a.uri.clone(), i)));
    }
    if !a.bio.is_empty() {
        ui.g.text("About", 24.0, W::Bold, r.x + p, sy + 14.0, w, WHITE);
        let b = rect(r.x + p, sy + 44.0, w, 260.0);
        ui.pic(&a.cover, b, 8.0, 0.45);
        let t = ui.g.block(&a.bio, 16.0, W::Regular, (w - 64.0).min(640.0), 3);
        ui.g.draw_block(&t, b.x + 32.0, b.bottom() - 32.0 - t.h, WHITE);
    }
    let stick = ((off - head + 64.0) / 40.0).clamp(0.0, 1.0);
    if stick > 0.0 {
        ui.g.fill(rect(r.x, r.y, r.w, 64.0), deep.mix(BASE, 0.2).a(stick));
        if off > head + 20.0 {
            sticky(app, ui, r, p, &a.uri, &a.name, playing);
        }
    }
    ui.scrollbar(key, rect(r.x, r.y + 64.0, r.w, r.h - 64.0), content - 64.0);
}

// ---------- search ----------

fn browse(app: &mut App, ui: &mut Ui, r: Rect) {
    let p = pad(r.w);
    let w = r.w - 2.0 * p;
    let tiles = if app.tiles.is_empty() { GENRES.iter().map(|(n, c)| Tile { title: n.to_string(), color: *c, ..Default::default() }).collect() } else { app.tiles.clone() };
    let n = ((w + 16.0) / (240.0 + 16.0)).floor().max(2.0);
    let (cw, ch) = ((w - 16.0 * (n - 1.0)) / n, 112.0);
    let content = 116.0 + (tiles.len() as f32 / n).ceil() * (ch + 16.0) + 32.0;
    let key = main_key(app);
    let y = r.y - ui.scroll(key, r, content);
    ui.g.text("Browse", 32.0, W::Black, r.x + p, y + 72.0, w, WHITE);
    for (i, g) in tiles.iter().enumerate() {
        let (cx, cy) = (i % n as usize, i / n as usize);
        let t = rect(r.x + p + cx as f32 * (cw + 16.0), y + 116.0 + cy as f32 * (ch + 16.0), cw, ch);
        if !ui.visible(t) {
            continue;
        }
        let h = ui.button(id(("genre", i)), t);
        let e = ui.ease(id(("genre e", i)), if h.over { 1.0 } else { 0.0 }, 16.0);
        let c = Color(g.color, 1.0).mix(BLACK, 0.12 - 0.12 * e);
        ui.g.round(t, 8.0, c);
        if !g.cover.is_empty() {
            // the picture fills the right end and melts into the tile's colour
            let pic = rect(t.right() - ch, t.y, ch, ch);
            ui.pic(&g.cover, pic, 8.0, 1.0);
            ui.g.blend(rect(pic.x - 1.0, t.y, ch * 0.7, ch), 0.0, (pic.x, 0.0), (pic.x + ch * 0.7, 0.0), &[(0.0, c), (1.0, c.a(0.0))]);
        }
        let tb = ui.g.block(&g.title, 18.0, W::Bold, cw - 16.0 - if g.cover.is_empty() { 16.0 } else { ch * 0.75 }, 3);
        ui.g.draw_block(&tb, t.x + 16.0, t.cy() - tb.h / 2.0, WHITE);
        if h.click {
            app.acts.push(Act::Go(if g.uri.is_empty() { Route::Search(g.title.to_lowercase()) } else { Route::Page(g.uri.clone()) }));
        }
    }
    ui.scrollbar(key, r, content);
}

fn results(app: &mut App, ui: &mut Ui, r: Rect, q: &str) {
    let p = pad(r.w);
    let w = r.w - 2.0 * p;
    let x = r.x + p;
    let Some(f) = app.found.get(q).cloned() else { return };
    let key = id((main_key(app), app.search_tab));
    let shelves = [("Artists", 2u8, &f.artists), ("Albums", 3, &f.albums), ("Playlists", 4, &f.playlists), ("Profiles", 5, &f.people)];
    let (n, cw) = card_grid(w);
    let step = 44.0 + cw + CARD_TEXT + 24.0;
    let row = rect(x, 0.0, w, 56.0);
    let ctx = Named { name: q.into(), uri: format!("search:{q}") };
    // side by side, or one under the other where song names would have no room
    let stacked = w < 620.0;
    let content = match app.search_tab {
        0 => 108.0 + if stacked { 594.0 } else { 300.0 } + shelves.iter().filter(|s| !s.2.is_empty()).count() as f32 * step + 32.0,
        1 => 64.0 + 44.0 + f.tracks.len() as f32 * 56.0 + 32.0,
        t => 80.0 + shelves[t as usize - 2].2.len().div_ceil(n) as f32 * (cw + CARD_TEXT + 24.0) + 32.0,
    };
    let y = r.y - ui.scroll(key, r, content);
    let none = f.tracks.is_empty() && shelves.iter().all(|s| s.2.is_empty());
    if none {
        ui.g.text_mid(&format!("No results found for \"{q}\""), 24.0, W::Bold, r.cx(), r.y + 200.0, WHITE);
        ui.g.text_mid("Check the spelling, or try fewer or different words.", 16.0, W::Regular, r.cx(), r.y + 236.0, WHITE);
        return;
    }
    match app.search_tab {
        0 => {
            let sy = y + 100.0;
            let half = if stacked { w } else { (w - 24.0) / 2.0 };
            // the artist leads when the search is their name, otherwise the first song does
            let lead = f.artists.iter().find(|a| a.title.to_lowercase() == q).or(if f.tracks.is_empty() { f.artists.first() } else { None }).cloned();
            ui.g.text("Top result", 24.0, W::Bold, x, sy + 14.0, half, WHITE);
            let b = rect(x, sy + 44.0, half, 226.0);
            let hot = ui.over(b);
            let t = ui.ease(id("top"), if hot { 1.0 } else { 0.0 }, 16.0);
            let h = ui.button(id("top hit"), b);
            ui.g.round(b, 8.0, Color(0x181818, 1.0).mix(Color(0x282828, 1.0), t));
            let c = rect(b.x + 20.0, b.y + 20.0, 92.0, 92.0);
            let (title, sub, cover, round, act, play) = match (&lead, f.tracks.first()) {
                (Some(a), _) => (a.title.clone(), if a.round { "Artist".to_string() } else { a.sub.clone() }, a.cover.clone(), a.round, Act::Go(Route::Page(a.uri.clone())), Act::PlayList(a.uri.clone())),
                (None, Some(t)) => {
                    let p = Act::PlayFrom { tracks: f.tracks.clone(), at: 0, ctx: ctx.clone() };
                    (t.title.clone(), format!("Song • {}", t.artist_line()), t.cover.clone(), false, Act::Go(Route::Page(t.album.uri.clone())), p)
                }
                _ => return,
            };
            let rad = if round { 46.0 } else { 4.0 };
            ui.g.shadow(c, rad, 24.0, 8.0, 0.5);
            ui.pic(&cover, c, rad, 1.0);
            ui.g.text(&title, 32.0, W::Bold, c.x, b.y + 153.0, half - 40.0, WHITE);
            ui.g.text(&sub, 14.0, W::Regular, c.x, b.y + 183.0, half - 110.0, SUB);
            let pb = Rect::centered(b.right() - 44.0, b.bottom() - 44.0 + 8.0 * (1.0 - t), 48.0, 48.0);
            if t > 0.0 {
                ui.play_btn(id("top play"), pb.cx(), pb.cy(), 48.0, false, RUST, t);
            }
            if hot && ui.i.released {
                if pb.has(ui.i.x, ui.i.y) { app.acts.push(play) } else if h.click { app.acts.push(act) }
            }
            let (sx, sy) = if stacked { (x, sy + 294.0) } else { (x + half + 24.0, sy) };
            if ui.link(id("songs"), "Songs", 24.0, W::Bold, sx, sy + 14.0, half, WHITE).0.click {
                app.search_tab = 1;
            }
            for (i, t) in f.tracks.iter().take(4).enumerate() {
                small_row(app, ui, rect(sx, sy + 44.0 + i as f32 * 56.0, half, 56.0), &f.tracks, i, t, &ctx);
            }
            let mut sy = sy + 300.0;
            for (name, _, cards) in shelves {
                sy += shelf(app, ui, x, sy, w, &Shelf { title: name.into(), cards: cards.clone() }, None);
            }
        }
        1 => {
            let cols = Cols::new(row, r.w >= 560.0, false, app.set.counts && r.w >= 640.0);
            for i in 0..f.tracks.len() {
                track_row(app, ui, rect(x, y + 108.0 + i as f32 * 56.0, w, 56.0), &cols, &f.tracks, i, i + 1, &ctx);
            }
            cols.header(ui, y + 82.0, None);
            ui.g.fill(rect(x, y + 100.0, w, 1.0), Color(0xffffff, 0.10));
        }
        t => {
            for (i, c) in shelves[t as usize - 2].2.iter().enumerate() {
                card(app, ui, x + (i % n) as f32 * (cw + 24.0), y + 80.0 + (i / n) as f32 * (cw + CARD_TEXT + 24.0), cw, c, 9);
            }
        }
    }
    // the filters stay put while the results scroll under them
    ui.g.fill(rect(r.x, r.y, r.w, 64.0), BASE);
    let mut cx = x;
    for (i, label) in ["All", "Songs", "Artists", "Albums", "Playlists", "Profiles"].into_iter().enumerate() {
        let (h, w) = ui.chip(id(("tab", i)), label, cx, r.y + 32.0, app.search_tab == i as u8, None, false);
        if h.click {
            app.search_tab = i as u8;
        }
        cx += w + 8.0;
    }
    ui.scrollbar(key, rect(r.x, r.y + 64.0, r.w, r.h - 64.0), content - 64.0);
}

/// A compact song row: cover with a play button on it, title, artists, time.
fn small_row(app: &mut App, ui: &mut Ui, r: Rect, tracks: &[Arc<Track>], i: usize, t: &Arc<Track>, ctx: &Named) {
    let key = id(("small", &ctx.uri, i));
    let h = ui.hit(key, r);
    let cur = app.is_cur(&t.uri);
    if h.over {
        ui.g.round(r, ui.look(4.0, 14.0), Color(0xffffff, 0.10));
    }
    let c = rect(r.x + 8.0, r.y + 8.0, 40.0, 40.0);
    if app.slop_song(t) {
        ui.blur(key, h.over);
    }
    ui.pic(&t.cover, c, 4.0, 1.0);
    let mut go = h.double;
    if h.over {
        ui.g.round(c, 4.0, BLACK.a(0.5));
        ui.g.icon(if cur && app.p.playing { "pause" } else { "play" }, Rect::centered(c.cx(), c.cy(), 16.0, 16.0), WHITE);
        go |= ui.button(id((key, "p")), c).click;
    }
    let plays = heard(t).filter(|_| app.set.counts && r.w >= 460.0);
    let w = r.w - 60.0 - 126.0 - if plays.is_some() { 104.0 } else { 0.0 };
    if let Some(s) = plays {
        ui.g.text_right(&s, 14.0, W::Regular, r.right() - 132.0, r.cy(), SUB);
    }
    ui.g.text(&t.title, 16.0, W::Regular, r.x + 60.0, r.cy() - 10.0, w, if cur { RUST } else { WHITE });
    let mut x = r.x + 60.0;
    if t.explicit {
        explicit(ui, x, r.cy() + 11.5);
        x += 20.0;
    }
    artist_links(app, ui, id((key, "a")), t, 14.0, x, r.cy() + 11.5, r.x + 60.0 + w - x, if h.over { WHITE } else { SUB });
    ui.clear();
    ui.g.text_right(&clock(t.ms), 14.0, W::Regular, r.right() - 45.0, r.cy(), SUB);
    save_btn(app, ui, id((key, "l")), r.right() - 104.0, r.cy(), 16.0, t, h.over);
    if (h.over && ui.icon_btn(id((key, "m")), "dots", r.right() - 25.0, r.cy(), 20.0, SUB, "").click) || h.right {
        track_menu(app, t, ui.i.x, ui.i.y, "");
    }
    if go {
        app.acts.push(if cur { Act::Toggle } else { Act::PlayFrom { tracks: tracks.to_vec(), at: i, ctx: ctx.clone() } });
    }
}

// ---------- the right side ----------

fn now_playing(app: &mut App, ui: &mut Ui, r: Rect) {
    ui.g.round(r, 8.0, BASE);
    let Some(t) = app.p.cur.clone() else {
        ui.g.text_mid("Play a song to see it here", 16.0, W::Bold, r.cx(), r.cy(), SUB);
        return;
    };
    ui.push(r);
    let key = id("now");
    let gap = ui.look(16.0, 8.0);
    let y = r.y - ui.scroll(key, r, app.now_h);
    let c = rect(r.x + gap, y + 64.0, r.w - 2.0 * gap, r.w - 2.0 * gap);
    ui.g.shadow(c, ui.look(8.0, 10.0), 24.0, 8.0, 0.5);
    let v = swap_cover(app, ui, "now cover", &t, c, ui.look(8.0, 10.0));
    let x = r.x + ui.look(16.0, 24.0); // in line with what the cards say
    let cw = r.right() - x - (x - r.x);
    let ty = c.bottom() + 30.0;
    let (old, a, dy) = swap_names(app);
    if let Some((o, a)) = old {
        ui.g.text(&o.title, 24.0, W::Bold, x, ty, cw - 40.0, WHITE.a(a));
        ui.g.text(&o.artist_line(), 16.0, W::Regular, x, ty + 26.0, cw - 40.0, SUB.a(a));
    }
    let (h, _) = ui.link(id("now title"), &t.title, 24.0, W::Bold, x, ty + dy, cw - 40.0, WHITE.a(a));
    if h.click {
        app.acts.push(Act::Go(Route::Page(t.album.uri.clone())));
    }
    artist_links(app, ui, id("now artists"), &t, 16.0, x, ty + 26.0 + dy, cw - 40.0, SUB.a(a));
    save_btn(app, ui, id("now like"), x + cw - 12.0, ty + 12.0, 22.0, &t, true);
    let mut cy = c.bottom() + 84.0;
    let (x, cw) = (c.x, c.w);

    // the lyrics page itself shows them larger
    let lines = app.lyrics.get(&t.uri).filter(|l| !l.is_empty() && *app.route() != Route::Lyrics).cloned();
    let lh = ui.ease(id("now lyrics"), if lines.is_some() { 280.0 + gap } else { 0.0 }, 11.0);
    if lh > gap {
        let was = app.swap.old.as_ref().map_or(BASE, |o| tone(app, &o.cover, Kind::Playlist));
        let bg = was.mix(tone(app, &t.cover, Kind::Playlist), v).mix(BLACK, 0.35);
        if ui.visible(rect(x, cy, cw, lh)) {
            lyrics_card(app, ui, &t, lines.as_deref().map_or(&[], |l| l), rect(x, cy, cw, lh - gap), bg, a);
        }
    }
    cy += lh;

    cy += about_artist(app, ui, &t, x, cy, cw);
    cy += credits_card(app, ui, &t, x, cy, cw);

    let next = app.p.queue.front().cloned().or_else(|| app.p.upcoming(1).first().map(|x| x.1.clone()));
    if let Some(n) = next {
        let b = rect(x, cy, cw, 124.0);
        ui.g.round(b, ui.look(8.0, 10.0), RAISED);
        ui.g.text("Next in queue", 16.0, W::Bold, x + 16.0, cy + 28.0, 200.0, WHITE);
        let lw = ui.g.width("Open queue", 14.0, W::Bold);
        if ui.link(id("open queue"), "Open queue", 14.0, W::Bold, b.right() - 16.0 - lw, cy + 28.0, 120.0, SUB).0.click {
            app.acts.push(Act::Right(2));
        }
        let e = ui.look(8.0, 4.0);
        let rr = rect(b.x + e, b.bottom() - e - 64.0, b.w - 2.0 * e, 64.0);
        let h = ui.button(id("next row"), rr);
        if h.over {
            ui.g.round(rr, 4.0, Color(0xffffff, 0.10));
        }
        ui.pic(&n.cover, rect(rr.x + 8.0, rr.y + 8.0, 48.0, 48.0), 4.0, a);
        ui.g.text(&n.title, 16.0, W::Regular, rr.x + 68.0, rr.cy() - 10.0, rr.w - 80.0, WHITE.a(a));
        ui.g.text(&n.artist_line(), 14.0, W::Regular, rr.x + 68.0, rr.cy() + 12.0, rr.w - 80.0, SUB.a(a));
        if h.click {
            app.acts.push(Act::Next);
        }
        cy += 124.0 + gap;
    }
    let tall = cy - y;
    ui.more |= (tall - app.now_h).abs() > 0.5;
    app.now_h = tall;
    now_head(app, ui, r, &t, r.y - y);
    ui.scrollbar(key, rect(r.x, r.y + 64.0, r.w, r.h - 64.0), tall - 64.0);
    ui.pop();
    ui.g.corners(r, 8.0, BLACK);
}

/// Where the song plays from. Stays on top while the rest scrolls below it; the buttons come with the mouse.
fn now_head(app: &mut App, ui: &mut Ui, r: Rect, t: &Arc<Track>, off: f32) {
    let (x, cy) = (r.x + ui.look(16.0, 24.0), r.y + 32.0);
    let bar = rect(r.x, r.y, r.w, 64.0);
    let name = if app.p.ctx.name.is_empty() { t.album.name.clone() } else { app.p.ctx.name.clone() };
    if off > 0.0 {
        ui.g.fill(bar, BASE);
        ui.g.gradient(rect(r.x, bar.bottom(), r.w, 12.0), &[(0.0, BLACK.a(0.4 * (off / 40.0).min(1.0))), (1.0, BLACK.a(0.0))]);
    }
    let e = ui.ease(id("now head"), if ui.over(r) { 1.0 } else { 0.0 }, 16.0);
    {
        if ui.icon_btn(id("hide now"), "panel", x + 8.0, cy, 16.0, SUB, "Hide Now Playing view").click {
            app.acts.push(Act::Right(1));
        }
    }
    if e > 0.0 {
        if ui.icon_btn(id("now more"), "dots", r.right() - 60.0, cy, 18.0, SUB.a(e), "More options").click {
            track_menu(app, t, r.right() - 240.0, r.y + 52.0, "");
        }
        if ui.icon_btn(id("now full"), "full", r.right() - 26.0, cy, 16.0, SUB.a(e), "Full screen").click {
            app.acts.push(Act::Full);
        }
    }
    let (h, _) = ui.link(id("now ctx"), &name, 16.0, W::Bold, x + 26.0, cy, r.w - 120.0, WHITE);
    if h.click && app.p.ctx.uri.starts_with("spotify:") {
        app.acts.push(Act::Go(Route::Page(app.p.ctx.uri.clone())));
    }
}

/// A few lines around the one being sung. Only redrawn when the next line starts, and while the lines glide to it.
fn lyrics_card(app: &mut App, ui: &mut Ui, t: &Track, l: &[Line], b: Rect, bg: Color, a: f32) {
    const HEAD: f32 = 54.0;
    let h = ui.button(id("show lyrics"), b);
    ui.g.round(b, ui.look(8.0, 10.0), bg);
    ui.push(b);
    let pos = app.p.pos();
    let at = l.iter().rposition(|x| x.ms <= pos);
    wake_for_line(app, ui, l);
    // the line before stays in sight, the one being sung stands second
    let (first, key) = (at.unwrap_or(0).saturating_sub(1) as f32, id(("now line", &t.uri)));
    let mut p = ui.ease(key, first, 12.0);
    if (p - first).abs() > 3.0 {
        ui.settle(key, first);
        p = first;
    }
    let sung = at.map_or(-9.0, |at| at as f32 + p - first);
    ui.g.glide(true); // the same letters at rest and in motion
    let mut y = b.y + HEAD + 8.0;
    for (i, l) in l.iter().enumerate().skip(p as usize) {
        if y > b.bottom() {
            break;
        }
        let near = (1.0 - (i as f32 - sung).abs()).max(0.0);
        if l.text == PAUSE {
            if i == p as usize {
                y -= p.fract() * 41.0;
            }
            // here a dot lights up when its third begins: three pictures instead of sixty a second
            let third = (l.end - l.ms).max(3) / 3;
            let n = if at == Some(i) { (pos - l.ms) / third + 1 } else { 0 };
            let f = ui.ease(id((key, i, "dots")), n.min(3) as f32 / 3.0, 5.0);
            dots(ui, b.x + 21.0, y + 14.0, 24.0, f, (0.45 + 0.55 * near) * a);
            if (1..3).contains(&n) && app.p.playing {
                ui.wake_in((l.ms + n * third - pos) as f32 / 1000.0);
            }
            y += 41.0;
            continue;
        }
        let tb = ui.g.block(&l.text, 22.0, W::Words, b.w - 32.0, 0);
        if i == p as usize {
            y -= p.fract() * (tb.h + 14.0);
        }
        ui.g.draw_block(&tb, b.x + 16.0, y, WHITE.a((0.45 + 0.55 * near) * a));
        y += tb.h + 14.0; // more than between the rows of one line, so it's clear where a new one starts
    }
    ui.g.glide(false);
    // lines come and go softly instead of being cut off
    ui.g.fill(rect(b.x, b.y, b.w, HEAD - 6.0), bg);
    ui.g.gradient(rect(b.x, b.y + HEAD - 6.0, b.w, 14.0), &[(0.0, bg), (1.0, bg.a(0.0))]);
    ui.g.gradient(rect(b.x, b.bottom() - 64.0, b.w, 64.0), &[(0.0, bg.a(0.0)), (0.9, bg), (1.0, bg)]);
    ui.g.text("Lyrics preview", 16.0, W::Bold, b.x + 16.0, b.y + 28.0, 200.0, WHITE);
    let e = ui.ease(id("lyrics hint"), if h.over { 1.0 } else { 0.0 }, 16.0);
    ui.g.circle(b.right() - 30.0, b.y + 28.0, 14.0, BLACK.a(0.2 + 0.25 * e));
    ui.g.icon("full", Rect::centered(b.right() - 30.0, b.y + 28.0, 12.0, 12.0), WHITE.a(0.7 + 0.3 * e));
    ui.pop();
    ui.g.corners(b, ui.look(8.0, 10.0), BASE);
    if h.over {
        ui.tip(id("show lyrics"), "Show lyrics", Rect::centered(b.right() - 30.0, b.y + 28.0, 28.0, 28.0));
    }
    if h.click {
        app.acts.push(Act::Go(Route::Lyrics));
    }
}

/// 0 while something is missing, then quickly up to 1 once it's there.
fn unfold(ui: &mut Ui, name: &'static str, have: bool) -> f32 {
    if !have {
        ui.settle(id(name), 0.0);
        return 0.0;
    }
    ui.ease(id(name), 1.0, 10.0)
}

/// Who sings: a picture, how many listen, the start of their story, and a button to follow them. Returns the room it takes.
fn about_artist(app: &mut App, ui: &mut Ui, t: &Track, x: f32, y: f32, w: f32) -> f32 {
    let who = t.artists.first().map(|a| a.uri.clone()).filter(|u| u.contains(":artist:"));
    if let Some(u) = &who {
        app.fetch(u);
    }
    let a = match who.and_then(|u| app.pages.get(&u)) {
        Some(Page::Artist(a)) => Some(Artist { top: vec![], shelves: vec![], ..a.clone() }),
        _ => None,
    };
    let open = unfold(ui, "about", a.is_some());
    let Some(a) = a else { return 0.0 };
    let ph = (w * 0.665).round();
    let bio = (!a.bio.is_empty()).then(|| ui.g.block(&a.bio, 14.0, W::Regular, w - 32.0, 3));
    let b = rect(x, y, w, (ph + 96.0 + bio.as_ref().map_or(0.0, |b| b.h + 14.0)) * open);
    if !ui.visible(b) {
        return b.h + ui.look(16.0, 8.0) * open;
    }
    ui.push(b);
    let h = ui.button(id("about card"), b);
    ui.g.fill(b, RAISED);
    let top = rect(x, y, w, ph);
    ui.push(top);
    if a.header.is_empty() || !ui.wide(&a.header, top, 1.0) {
        ui.pic(&a.cover, rect(x, y - (w - ph) * 0.25, w, w), 0.0, 1.0);
    }
    ui.pop();
    ui.g.gradient(rect(x, y, w, 90.0), &[(0.0, BLACK.a(0.6)), (1.0, BLACK.a(0.0))]);
    ui.g.text("About the artist", 16.0, W::Bold, x + 16.0, y + 28.0, w - 32.0, WHITE);
    let nw = ui.g.text(&a.name, 16.0, W::Bold, x + 16.0, y + ph + 28.0, w - 60.0, WHITE);
    if a.verified {
        seal(ui, x + 16.0 + nw + 16.0, y + ph + 28.0, 18.0);
    }
    let fy = y + ph + 66.0;
    let fw = follow(app, ui, &a.uri, x + w - 16.0, fy);
    let count = if a.listeners > 0 { format!("{} monthly listeners", grouped(a.listeners)) } else if a.followers > 0 { format!("{} followers", grouped(a.followers)) } else { "Artist".into() };
    ui.g.text(&count, 16.0, W::Regular, x + 16.0, fy, w - 44.0 - fw, SUB);
    if let Some(t) = &bio {
        ui.g.draw_block(t, x + 16.0, y + ph + 94.0, SUB);
    }
    if h.click {
        app.acts.push(Act::Go(Route::Page(a.uri.clone())));
    }
    ui.pop();
    ui.g.corners(b, ui.look(8.0, 10.0), BASE);
    b.h + ui.look(16.0, 8.0) * open
}

fn credits_card(app: &mut App, ui: &mut Ui, t: &Arc<Track>, x: f32, y: f32, w: f32) -> f32 {
    app.fetch_credits(&t.uri);
    let c: Vec<Credit> = app.credits.get(&t.uri).map_or(vec![], |c| c.iter().take(3).cloned().collect());
    let open = unfold(ui, "credits", !c.is_empty());
    if c.is_empty() {
        return 0.0;
    }
    let b = rect(x, y, w, (56.0 + c.len() as f32 * CREDIT + 8.0) * open);
    if !ui.visible(b) {
        return b.h + ui.look(16.0, 8.0) * open;
    }
    ui.g.round(b, ui.look(8.0, 10.0), RAISED);
    ui.push(b);
    ui.g.text("Credits", 16.0, W::Bold, x + 16.0, y + 30.0, 200.0, WHITE);
    let lw = ui.g.width("Show all", 14.0, W::Bold);
    if ui.link(id("all credits"), "Show all", 14.0, W::Bold, b.right() - 16.0 - lw, y + 30.0, 120.0, SUB).0.click {
        app.acts.push(Act::Open(Sheet::Credits(t.clone())));
    }
    for (i, c) in c.iter().enumerate() {
        credit_row(app, ui, c, x + 16.0, y + 56.0 + i as f32 * CREDIT + 28.0, w - 32.0);
    }
    ui.pop();
    b.h + ui.look(16.0, 8.0) * open
}

const CREDIT: f32 = 60.0;

/// Someone's name above their jobs, and a button to follow them if they have a page.
fn credit_row(app: &mut App, ui: &mut Ui, c: &Credit, x: f32, cy: f32, mut w: f32) {
    if !c.uri.is_empty() {
        if c.roles.contains("Artist") {
            w -= follow(app, ui, &c.uri, x + w, cy) + 12.0;
        }
        if ui.link(id(("credit", &c.name)), &c.name, 16.0, W::Regular, x, cy - 11.0, w, WHITE).0.click {
            app.acts.push(Act::Close);
            app.acts.push(Act::Go(Route::Page(c.uri.clone())));
        }
    } else {
        ui.g.text(&c.name, 16.0, W::Regular, x, cy - 11.0, w, WHITE);
    }
    ui.g.text(&c.roles, 14.0, W::Regular, x, cy + 12.0, w, SUB);
}

/// The outlined follow button, ending at `right`. Returns its width.
fn follow(app: &mut App, ui: &mut Ui, uri: &str, right: f32, cy: f32) -> f32 {
    let on = app.kept(uri);
    let label = if on { "Following" } else { "Follow" };
    let b = { let w = ui.g.width(label, 14.0, W::Bold) + 34.0; rect(right - w, cy - 17.0, w, 34.0) };
    let h = ui.button(id(("follow", uri)), b);
    ui.g.outline(b, 17.0, 1.0, WHITE.a(if h.over { 1.0 } else { 0.45 }));
    ui.g.text_mid(label, 14.0, W::Bold, b.cx(), cy, WHITE);
    if h.click {
        app.acts.push(Act::Keep(uri.to_owned(), !on));
    }
    b.w
}

/// The sign of artists whose page Spotify has checked.
fn seal(ui: &mut Ui, cx: f32, cy: f32, size: f32) {
    ui.g.icon("seal", Rect::centered(cx, cy, size, size), RUST);
    ui.g.icon("tick", Rect::centered(cx, cy, size * 0.56, size * 0.56), BLACK);
}

/// What the people the account follows listen to.
fn friends(app: &mut App, ui: &mut Ui, r: Rect) {
    const ROW: f32 = 84.0;
    app.fetch_friends();
    ui.wake_in(60.0);
    ui.g.round(r, 8.0, BASE);
    let x = r.x + 16.0;
    ui.g.text("Friend activity", 16.0, W::Bold, x, r.y + 32.0, 200.0, WHITE);
    if ui.icon_btn(id("close friends"), "close", r.right() - 28.0, r.y + 32.0, 16.0, SUB, "Close").click {
        app.acts.push(Act::Right(3));
    }
    let view = rect(r.x, r.y + 64.0, r.w, r.h - 64.0);
    let all = app.friends.clone().unwrap_or_default();
    if all.is_empty() {
        let s = if app.friends.is_some() { "Follow people on Spotify to see here what they listen to." } else { "Looking for your friends..." };
        let t = ui.g.block(s, 14.0, W::Regular, r.w - 32.0, 0);
        ui.g.draw_block(&t, x, view.y + 8.0, SUB);
        return;
    }
    ui.push(view);
    let key = id("friends list");
    let content = all.len() as f32 * ROW + 96.0;
    let mut y = view.y - ui.scroll(key, view, content);
    for f in &all {
        let rr = rect(r.x + 8.0, y, r.w - 16.0, ROW - 4.0);
        y += ROW;
        if !ui.visible(rr) {
            continue;
        }
        let k = id(("friend", &f.uri));
        if ui.hit(k, rr).over {
            ui.g.round(rr, ui.look(4.0, 10.0), Color(0xffffff, 0.07));
        }
        let c = rect(rr.x + 8.0, rr.y + 8.0, 40.0, 40.0);
        if f.pic.is_empty() {
            ui.g.circle(c.cx(), c.cy(), 20.0, HILITE);
            ui.g.icon("person", Rect::centered(c.cx(), c.cy(), 20.0, 20.0), SUB);
        } else {
            ui.pic(&f.pic, c, 20.0, 1.0);
        }
        let (tx, tw) = (c.right() + 12.0, rr.w - 72.0);
        // a song that began a few minutes ago is most likely still on
        let now = f.song.is_some() && app.now - f.at < 300;
        if now {
            ui.g.circle(c.right() - 5.0, c.bottom() - 5.0, 7.0, BASE);
            ui.g.circle(c.right() - 5.0, c.bottom() - 5.0, 4.5, RUST);
        }
        if ui.link(id((k, "who")), &f.name, 14.0, W::Bold, tx, rr.y + 17.0, tw - 84.0, WHITE).0.click {
            app.acts.push(Act::Go(Route::Page(f.uri.clone())));
        }
        if let Some((song, by, from)) = &f.song {
            ui.g.text_right(&if now { "Now".into() } else { date_added(f.at, app.now) }, 12.0, W::Regular, rr.right() - 8.0, rr.y + 17.0, if now { RUST } else { SUB });
            if ui.link(id((k, "song")), &format!("{} • {by}", song.name), 14.0, W::Regular, tx, rr.y + 38.0, tw, SUB).0.click {
                app.acts.push(Act::PlayUri(song.uri.clone()));
            }
            if !from.name.is_empty() {
                ui.g.icon("note", Rect::centered(tx + 7.0, rr.y + 60.0, 14.0, 14.0), SUB);
                if ui.link(id((k, "from")), &from.name, 13.0, W::Regular, tx + 20.0, rr.y + 60.0, tw - 20.0, SUB).0.click && from.uri.starts_with("spotify:") {
                    app.acts.push(Act::Go(Route::Page(from.uri.clone())));
                }
            }
        } else if f.recent.is_empty() {
            ui.g.text("Doesn't share what they play", 14.0, W::Regular, tx, rr.y + 38.0, tw, Color(0x7c7c7c, 1.0));
        } else {
            ui.g.text(&f.recent, 14.0, W::Regular, tx, rr.y + 38.0, tw, SUB);
            ui.g.text("Recently played artists", 13.0, W::Regular, tx, rr.y + 60.0, tw, Color(0x7c7c7c, 1.0));
        }
    }
    let t = ui.g.block("Songs show up for friends who share their activity. Spotify doesn't pass everyone on to PC apps.", 13.0, W::Regular, r.w - 32.0, 0);
    ui.g.draw_block(&t, x, y + 16.0, Color(0x7c7c7c, 1.0));
    ui.scrollbar(key, view, content);
    ui.pop();
    ui.g.corners(r, 8.0, BLACK);
}

/// The weeks as Spotify's phone app shows them: minutes, the top artist and song, everything in order, and the weeks before.
fn stats(app: &mut App, ui: &mut Ui, r: Rect, week: Option<i32>) {
    let p = pad(r.w);
    let (x, w) = (r.x + p, r.w - 2.0 * p);
    let key = main_key(app);
    let this = crate::stats::monday(crate::stats::today());
    let monday = week.unwrap_or(this);
    let wk = app.stats.week(monday).cloned().unwrap_or_default();
    let past: Vec<(i32, Option<(Arc<Track>, u32)>, u64)> = app.stats.weeks.iter().rev().filter(|w| w.monday < monday).map(|w| (w.monday, w.top().first().map(|s| (s.track.clone(), s.plays)), w.ms())).collect();
    let content = app.stats_h;
    let start = r.y - ui.scroll(key, r, content);
    let mut y = start + 32.0;
    ui.g.text("Listening stats", 32.0, W::Black, x, y + 20.0, w, WHITE);
    y += 72.0;
    ui.g.text(if monday == this { "This week" } else { "Week in review" }, 24.0, W::Bold, x, y, w, WHITE);
    let nw = ui.g.text(&crate::stats::week_name(monday), 14.0, W::Regular, x, y + 26.0, w, SUB);
    let live = app.stats.known_to > 0;
    if live && monday == this {
        ui.g.circle(x + nw + 18.0, y + 26.0, 4.0, RUST);
        ui.g.text("Live from all your devices", 14.0, W::Regular, x + nw + 30.0, y + 26.0, w, SUB);
    }
    y += 52.0;

    let (songs, artists) = (wk.top(), wk.artists());
    // three cards, or how to fill them
    if app.stats.real == 0 && songs.is_empty() {
        y += real_numbers(app, ui, x, y, w) + 32.0;
    }
    if !songs.is_empty() {
        let cw = (w - 32.0) / 3.0;
        let side = (cw - 32.0).min(208.0);
        let ch = side + 92.0;
        let card = |ui: &mut Ui, i: usize, head: &str| {
            let b = rect(x + i as f32 * (cw + 16.0), y, cw, ch);
            let h = ui.hit(id(("stat", i)), b);
            ui.g.round(b, 8.0, if h.over && i > 0 { HILITE } else { RAISED });
            ui.g.text(head, 14.0, W::Regular, b.x + 16.0, b.y + 24.0, cw - 32.0, SUB);
            (b, h.click)
        };
        let (b, _) = card(ui, 0, if cw < 150.0 { "Minutes" } else { "Minutes listened" });
        ui.g.text(&grouped(wk.ms() / 60_000), 56.0, W::Black, b.x + 14.0, b.y + 68.0, cw - 28.0, WHITE);
        let most = wk.days.iter().copied().max().unwrap_or(0).max(1) as f32;
        let (slot, foot) = ((cw - 32.0) / 7.0, b.bottom() - 34.0);
        let tall = (foot - b.y - 116.0).max(20.0);
        for (i, ms) in wk.days.iter().enumerate() {
            let day = monday + i as i32;
            let cx = b.x + 16.0 + slot * (i as f32 + 0.5);
            let h = (tall * *ms as f32 / most).max(3.0);
            let bw = (slot * 0.62).min(26.0);
            let c = if day == crate::stats::today() { RUST } else if *ms > 0 { WHITE.a(0.75) } else { WHITE.a(0.15) };
            ui.g.round(rect(cx - bw / 2.0, foot - h, bw, h), (bw / 2.0).min(h / 2.0).min(4.0), c);
            ui.g.text_mid(["M", "T", "W", "T", "F", "S", "S"][i], 12.0, W::Regular, cx, foot + 16.0, SUB);
            let area = rect(cx - slot / 2.0, foot - tall, slot, tall + 28.0);
            if ui.over(area) {
                ui.tip(id(("day", i)), &minutes(*ms), area);
            }
        }
        let (b, click) = card(ui, 1, "Top artist");
        if let Some((a, _)) = artists.first() {
            let s = if ui.g.width(&a.name, 22.0, W::Bold) > cw - 32.0 { 16.0 } else { 22.0 };
            ui.g.text(&a.name, s, W::Bold, b.x + 16.0, b.y + 52.0, cw - 32.0, WHITE);
            let c = rect(b.cx() - side / 2.0, b.y + 76.0, side, side);
            artist_pic(app, ui, a, c);
            if click && !a.uri.is_empty() {
                app.acts.push(Act::Go(Route::Page(a.uri.clone())));
            }
        }
        let (b, click) = card(ui, 2, "Top song");
        if let Some(s) = songs.first() {
            let z = if ui.g.width(&s.track.title, 22.0, W::Bold) > cw - 32.0 { 16.0 } else { 22.0 };
            ui.g.text(&s.track.title, z, W::Bold, b.x + 16.0, b.y + 52.0, cw - 32.0, WHITE);
            ui.pic(&s.track.cover, rect(b.cx() - side / 2.0, b.y + 76.0, side, side), 4.0, 1.0);
            if click && !s.track.album.uri.is_empty() {
                app.acts.push(Act::Go(Route::Page(s.track.album.uri.clone())));
            }
        }
        y += ch + 40.0;
    }

    if songs.is_empty() {
        ui.g.text("Songs you play for half a minute or longer show up here.", 16.0, W::Regular, x, y, w, SUB);
        y += 48.0;
    } else {
        let mut hx = x;
        for (s, c) in [("You listened to ".into(), WHITE), (format!("{} song{}", grouped(wk.count as u64), if wk.count == 1 { "" } else { "s" }), RUST), (if monday == this { " this week" } else { " that week" }.into(), WHITE)] {
            hx += ui.g.text(s.trim(), 24.0, W::Bold, hx, y, w, c) + 7.0;
        }
        y += 32.0;
        let name = format!("stats:{monday}");
        let open = app.expanded.contains(&name);
        let list: Vec<Arc<Track>> = songs.iter().take(if open { 50 } else { 5 }).map(|s| s.track.clone()).collect();
        let cols = Cols::new(rect(x, 0.0, w, 56.0), false, false, false);
        let ctx = Named { name: "Listening stats".into(), uri: format!("rustify:artist:stats{monday}") };
        for i in 0..list.len() {
            let row = rect(x, y, w, 56.0);
            track_row(app, ui, row, &cols, &list, i, i + 1, &ctx);
            if ui.visible(row) {
                let n = songs[i].plays;
                ui.g.text_right(&format!("{n} play{}", if n == 1 { "" } else { "s" }), 14.0, W::Regular, row.right() - 150.0, row.cy(), SUB);
            }
            y += 56.0;
        }
        if songs.len() > 5 {
            if ui.link(id("more stats"), if open { "Show less" } else { "See more" }, 14.0, W::Bold, x + 16.0, y + 24.0, 200.0, SUB).0.click && !app.expanded.remove(&name) {
                app.expanded.insert(name);
            }
            y += 40.0;
        }
        y += 40.0;
        // the artists behind them
        let (n, aw) = card_grid(w);
        let cards = artists.iter().take(n).filter(|a| !a.0.uri.is_empty()).map(|(a, ms)| {
            app.fetch(&a.uri);
            let cover = match app.pages.get(&a.uri) {
                Some(Page::Artist(p)) => p.cover.clone(),
                _ => String::new(),
            };
            Card { uri: a.uri.clone(), title: a.name.clone(), sub: minutes(*ms), cover, round: true }
        });
        let s = Shelf { title: "Top artists".into(), cards: cards.collect() };
        if aw > 0.0 {
            y += shelf(app, ui, x, y, w, &s, None) + 16.0;
        }
    }

    if !past.is_empty() {
        ui.g.text(if monday == this { "Past weeks" } else { "Weeks before" }, 24.0, W::Bold, x, y + 14.0, w, WHITE);
        y += 44.0;
        for (m, top, ms) in &past {
            let b = rect(x, y, w, 80.0);
            y += 92.0;
            if !ui.visible(b) {
                continue;
            }
            let h = ui.button(id(("week", m)), b);
            ui.g.round(b, 8.0, if h.over { HILITE } else { RAISED });
            if let Some((t, _)) = top {
                ui.pic(&t.cover, rect(b.x + 12.0, b.y + 12.0, 56.0, 56.0), 4.0, 1.0);
            }
            // the first week usually began before the counting did
            let from = if app.stats.since > *m { format!("From {} on", crate::stats::day_name(app.stats.since)) } else { String::new() };
            let sub = if !from.is_empty() { from } else { top.as_ref().map_or(String::new(), |(t, n)| format!("{} • {n} play{}", t.title, if *n == 1 { "" } else { "s" })) };
            ui.g.text(&crate::stats::week_name(*m), 16.0, W::Bold, b.x + 84.0, b.cy() - 11.0, w - 230.0, WHITE);
            ui.g.text(&sub, 14.0, W::Regular, b.x + 84.0, b.cy() + 12.0, w - 230.0, SUB);
            ui.g.text_right(&minutes(*ms), 14.0, W::Regular, b.right() - 48.0, b.cy(), SUB);
            ui.g.icon("chevron", Rect::centered(b.right() - 24.0, b.cy(), 16.0, 16.0), SUB);
            if h.click {
                app.acts.push(Act::Go(Route::Stats(Some(*m))));
            }
        }
    }
    if app.stats.real == 0 && !songs.is_empty() {
        y += real_numbers(app, ui, x, y + 12.0, w) + 36.0;
    }
    let since = if app.stats.real > 0 {
        let to = crate::stats::day_name(crate::stats::local_day(app.stats.real));
        if ui.link(id("newer log"), "Read a newer file", 14.0, W::Bold, x, y + 8.0, 200.0, SUB).0.click {
            app.acts.push(Act::History);
        }
        y += 32.0;
        format!("Spotify's own log of every device until {to}. After that, {}", if live { "Spotify's log of recent plays, with the minutes worked out from when each song began." } else { "what you play in Rustify on this PC, until you read a newer file." })
    } else if live {
        format!("Your plays since {} come from Spotify's own log, on every device, once a minute. It says when each song began, and the minutes are worked out from that.", crate::stats::day_name(app.stats.since))
    } else if app.stats.weeks.is_empty() { "Rustify starts counting with the next song you play.".into() } else { format!("Counted by Rustify on this PC since {}. Your phone also counts what you play elsewhere.", crate::stats::day_name(app.stats.since)) };
    let t = ui.g.block(&since, 13.0, W::Regular, w, 0);
    ui.g.draw_block(&t, x, y + 8.0, Color(0x7c7c7c, 1.0));
    y += t.h + 48.0;
    let tall = y - start;
    ui.more |= (tall - app.stats_h).abs() > 0.5;
    app.stats_h = tall;
    ui.scrollbar(key, r, tall);
}

/// Tells how to get the plays Spotify has written down itself. Returns the height.
fn real_numbers(app: &mut App, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
    let t = ui.g.block("Spotify keeps a log of every song you ever played, to the millisecond. Ask for your extended streaming history, and when Spotify's email comes, open the ZIP here. The file stays on this PC.", 14.0, W::Regular, w - 48.0, 0);
    let b = rect(x, y, w, 64.0 + t.h + 72.0);
    ui.g.round(b, 8.0, RAISED);
    ui.g.text("Add your older weeks", 20.0, W::Bold, x + 24.0, y + 34.0, w - 48.0, WHITE);
    ui.g.draw_block(&t, x + 24.0, y + 56.0, SUB);
    let cy = b.bottom() - 36.0;
    let (h, bw) = ui.chip(id("ask log"), "Ask Spotify for it", x + 24.0, cy, true, None, true);
    if h.click {
        app.acts.push(Act::Web("https://www.spotify.com/account/privacy/"));
    }
    if ui.chip(id("open log"), "Open the ZIP", x + 36.0 + bw, cy, false, None, true).0.click {
        app.acts.push(Act::History);
    }
    b.h
}

fn minutes(ms: u64) -> String {
    match ms / 60_000 {
        1 => "1 minute".into(),
        n => format!("{} minutes", grouped(n)),
    }
}

/// An artist's round picture, fetched with their page.
fn artist_pic(app: &mut App, ui: &mut Ui, a: &Named, c: Rect) {
    if !a.uri.is_empty() {
        app.fetch(&a.uri);
    }
    let cover = match app.pages.get(&a.uri) {
        Some(Page::Artist(p)) => p.cover.clone(),
        _ => String::new(),
    };
    if cover.is_empty() {
        ui.g.circle(c.cx(), c.cy(), c.w / 2.0, HILITE);
    } else {
        ui.pic(&cover, c, c.w / 2.0, 1.0);
    }
}

/// `stage`: it stands on the stage instead of in its own panel.
fn queue(app: &mut App, ui: &mut Ui, r: Rect, stage: bool) {
    if !stage {
        ui.g.round(r, 8.0, BASE);
    }
    let x = r.x + 16.0;
    ui.g.text("Queue", 16.0, W::Bold, x, r.y + 32.0, 200.0, WHITE);
    if !stage && ui.icon_btn(id("close queue"), "close", r.right() - 28.0, r.y + 32.0, 16.0, SUB, "Close").click {
        app.acts.push(Act::Right(2));
    }
    let view = rect(r.x, r.y + 64.0, r.w, r.h - 64.0);
    ui.push(view);
    let up = app.p.upcoming(60);
    let hand: Vec<_> = app.p.queue.iter().cloned().collect();
    let content = 40.0 + 72.0 + if hand.is_empty() { 0.0 } else { 40.0 + hand.len() as f32 * 64.0 + 8.0 } + 40.0 + up.len() as f32 * 64.0 + 16.0;
    let key = id("queue");
    let mut y = view.y - ui.scroll(key, view, content);
    let row = |app: &mut App, ui: &mut Ui, y: f32, t: &Arc<Track>, k: u64, act: Act, drop: Option<Act>| {
        let rr = rect(r.x + 8.0, y, r.w - 16.0, 64.0);
        if !ui.visible(rr) {
            return;
        }
        let h = ui.hit(k, rr);
        if h.over {
            ui.g.round(rr, ui.look(4.0, 10.0), Color(0xffffff, 0.10));
        }
        let c = rect(rr.x + 8.0, rr.y + 8.0, 48.0, 48.0);
        if app.slop_song(t) {
            ui.blur(k, h.over);
        }
        ui.pic(&t.cover, c, 4.0, 1.0);
        if h.over {
            ui.g.round(c, 4.0, BLACK.a(0.5));
            ui.g.icon("play", Rect::centered(c.cx(), c.cy(), 20.0, 20.0), WHITE);
        }
        let green = app.is_cur(&t.uri) && matches!(act, Act::Toggle);
        ui.g.text(&t.title, 16.0, W::Regular, rr.x + 68.0, rr.cy() - 10.0, rr.w - 110.0, if green { RUST } else { WHITE });
        ui.g.text(&t.artist_line(), 14.0, W::Regular, rr.x + 68.0, rr.cy() + 12.0, rr.w - 110.0, SUB);
        ui.clear();
        if let Some(d) = drop
            && h.over
            && ui.icon_btn(id((k, "x")), "close", rr.right() - 24.0, rr.cy(), 14.0, SUB, "Remove").click
        {
            return app.acts.push(d);
        }
        if h.double || (h.click && c.has(ui.i.x, ui.i.y)) {
            app.acts.push(act);
        }
        if h.right {
            track_menu(app, t, ui.i.x, ui.i.y, "");
        }
    };
    ui.g.text("Now playing", 16.0, W::Bold, x, y + 16.0, 300.0, WHITE);
    y += 36.0;
    if let Some(t) = app.p.cur.clone() {
        row(app, ui, y, &t, id(("q now", stage)), Act::Toggle, None);
    }
    y += 76.0;
    if !hand.is_empty() {
        ui.g.text("Next in queue", 16.0, W::Bold, x, y + 16.0, 300.0, WHITE);
        let lw = ui.g.width("Clear", 14.0, W::Bold);
        if ui.link(id("q clear"), "Clear", 14.0, W::Bold, r.right() - 16.0 - lw, y + 16.0, lw + 1.0, SUB).0.click {
            app.acts.push(Act::ClearQueue);
        }
        y += 40.0;
        let top = y;
        for (i, t) in hand.iter().enumerate() {
            let k = id(("q hand", stage, i));
            row(app, ui, y, t, k, Act::PlayQueued(i), Some(Act::Unqueue(i)));
            if ui.i.down && ui.drag.is_none() && rect(r.x + 8.0, y, r.w - 16.0, 64.0).has(ui.from.0, ui.from.1) && view.has(ui.from.0, ui.from.1) && (ui.i.y - ui.from.1).abs() > 6.0 {
                ui.drag = Some(k);
            }
            if ui.drag == Some(k) {
                // the line shows where the song would go
                let to = (((ui.i.y - top) / 64.0 + 0.5).floor().max(0.0) as usize).min(hand.len());
                ui.g.round(rect(r.x + 8.0, y, r.w - 16.0, 64.0), ui.look(4.0, 10.0), WHITE.a(0.10));
                if to != i && to != i + 1 {
                    ui.g.round(rect(r.x + 16.0, top + to as f32 * 64.0 - 1.0, r.w - 32.0, 2.0), 1.0, RUST);
                    if !ui.i.down {
                        app.acts.push(Act::MoveQueue(i, to));
                    }
                }
                ui.more |= !ui.i.down;
            }
            y += 64.0;
        }
        y += 8.0;
    }
    if !up.is_empty() {
        let from = app.p.ctx.name.clone();
        ui.g.text(&format!("Next from: {from}"), 16.0, W::Bold, x, y + 16.0, r.w - 32.0, WHITE);
        y += 40.0;
        for (i, t) in &up {
            row(app, ui, y, t, id(("q up", stage, i)), Act::JumpQueue(*i), None);
            y += 64.0;
        }
    }
    ui.scrollbar(key, view, content);
    ui.pop();
    if !stage {
        ui.g.corners(r, 8.0, BLACK);
    }
}

// ---------- lyrics ----------

/// The next line lights up exactly when it is sung.
fn wake_for_line(app: &App, ui: &mut Ui, l: &[Line]) {
    let pos = app.p.pos();
    if app.p.playing
        && let Some(n) = l.iter().find(|x| x.ms > pos)
    {
        ui.wake_in((n.ms - pos) as f32 / 1000.0);
    }
}

/// What's behind the lyrics and the full-screen cover: the song's cover, large and soft, or its loop.
/// The last song's stays until the next one's is ready, so nothing flashes in between.
fn behind(app: &mut App, ui: &mut Ui, r: Rect, t: &Arc<Track>, moves: bool) {
    let blur = app.set.lyrics_blur;
    let px = if app.set.blur < 0.3 { 640 } else { 160 };
    let run = moves && app.p.playing && blur;
    let drift = ui.turning(id("drift"), 60.0, 0.17, run);
    let to = Ground { pic: if blur && !t.cover.is_empty() { pic_key(&t.cover, px) } else { String::new() }, flat: tone(app, &t.cover, Kind::Playlist).mix(BLACK, 0.45) };
    let mut ready = true;
    if !to.pic.is_empty() && !ui.g.has_soft(&to.pic) {
        ready = false;
        if ui.g.has_pic(&to.pic) {
            ui.more = true;
        } else {
            ui.want.push((t.cover.clone(), px));
        }
    }
    let mut f = ui.ease(id("ground"), 1.0, 4.5);
    let (now, old) = &mut app.ground;
    match now {
        None => {
            // the page opens with the colour, and the cover comes in over it
            *now = Some(if ready { to } else { Ground { pic: String::new(), flat: to.flat } });
        }
        Some(n) if n.pic == to.pic => *n = to,
        // a change that has begun is finished first
        Some(n) if ready && f >= 1.0 => {
            *old = Some(std::mem::replace(n, to));
            ui.settle(id("ground"), 0.0);
            f = 0.0;
            ui.more = true;
        }
        _ => {}
    }
    // the photo is larger than the page and wanders; at its smallest it still covers every corner
    let s = r.w.max(r.h);
    let (big, dx, dy) = (1.3 + 0.05 * drift.sin(), 0.11 * drift.cos(), 0.11 * (2.0 * drift).sin());
    let at = Rect::centered(r.cx() + dx * s, r.cy() + dy * s, s * big, s * big);
    let lay = |ui: &mut Ui, g: &Ground, a: f32| {
        if g.pic.is_empty() || !ui.g.soft_pic(&g.pic, at, a) {
            ui.g.fill(r, g.flat.a(a));
        }
    };
    let shade = |g: &Ground| if g.pic.is_empty() { 0.0 } else { 0.57 };
    let Some(n) = app.ground.0.clone() else { return };
    let mut dark = shade(&n);
    if let Some(o) = app.ground.1.clone() {
        lay(ui, &o, 1.0);
        lay(ui, &n, f);
        dark = shade(&o) + (dark - shade(&o)) * f;
        if f >= 1.0 {
            app.ground.1 = None;
        }
    } else {
        lay(ui, &n, 1.0);
    }
    dark += (0.57 - dark) * reel(app, ui, r, t, blur && app.set.loops, run);
    if dark > 0.0 {
        ui.g.fill(r, BLACK.a(dark));
    }
}

/// The song's loop over its cover. Returns how much of it shows.
fn reel(app: &mut App, ui: &mut Ui, r: Rect, t: &Arc<Track>, on: bool, run: bool) -> f32 {
    if on && app.film.asked != t.uri {
        app.film.asked = t.uri.clone();
        app.send(crate::backend::Cmd::Film(t.uri.clone(), app.set.blur));
    }
    let mine = on && app.film.now.as_ref().is_some_and(|n| n.0 == t.uri);
    if mine && app.film.next.as_ref().is_some_and(|n| n.0 == t.uri) {
        app.film.now = app.film.next.take(); // the same one, blurred differently
    }
    let a = ui.ease(id("reel"), mine as u8 as f32, 4.5);
    if a <= 0.0 && !mine {
        app.film.now = app.film.next.take().filter(|n| n.0 == t.uri);
        app.film.at = 0.0;
        ui.more |= app.film.now.is_some();
        return 0.0;
    }
    if run {
        app.film.at += ui.span;
        ui.wake_in(1.0 / 24.0);
    }
    let Some((_, f)) = &app.film.now else { return 0.0 };
    ui.g.film_pic(&f.at(app.film.at), (f.w, f.h), r, a);
    a
}

/// Notices that another song plays. Returns how far the change is and the song before, while it still shows.
fn turned(app: &mut App, ui: &mut Ui, t: &Arc<Track>) -> (f32, Option<Arc<Track>>) {
    let turn = &mut app.turn;
    if turn.now.as_ref().is_none_or(|n| n.uri != t.uri) {
        // only while the page is being looked at: opening it later isn't a change
        let here = turn.seen.filter(|s| s.0.elapsed().as_secs_f32() < 1.0);
        turn.old = turn.now.replace(t.clone()).filter(|_| here.is_some());
        (turn.old_ms, turn.since) = (here.map_or(0, |h| h.1), Some(std::time::Instant::now()));
        app.look = (0.0, None);
        let l = app.lyrics.get(&t.uri).cloned();
        ui.settle(id(("lyrics", &t.uri, "fresh")), l.is_none() as u8 as f32);
    }
    app.turn.seen = Some((std::time::Instant::now(), app.p.pos()));
    let f = app.turn.since.map_or(1.0, |s| (s.elapsed().as_secs_f32() / 0.65).min(1.0));
    if f >= 1.0 {
        app.turn.old = None;
    }
    ui.more |= app.turn.old.is_some();
    (f, app.turn.old.clone())
}

/// The lines in `area`, the old song's going out while the new one's come in.
fn words(app: &mut App, ui: &mut Ui, r: Rect, area: Rect, t: &Arc<Track>, old: Option<&Arc<Track>>, f: f32) {
    let out = 1.0 - (1.0 - f).powi(3);
    if let Some(o) = old
        && f < 0.4
        && let Some(l) = app.lyrics.get(&o.uri).filter(|l| !l.is_empty()).cloned()
    {
        ui.g.fade(r, 1.0 - f / 0.4);
        let ms = app.turn.old_ms;
        sung(app, ui, rect(area.x, area.y - 30.0 * out, area.w, area.h), o, &l, Some(ms));
        ui.g.unfade();
    }
    let l = app.lyrics.get(&t.uri).cloned();
    // lines that arrive late come in softly as well
    let late = ui.ease(id(("lyrics", &t.uri, "fresh")), l.is_none() as u8 as f32, 9.0);
    let a = if old.is_some() { ((f - 0.25) / 0.75).max(0.0) } else { 1.0 } * (1.0 - late);
    if let Some(l) = l.filter(|_| a > 0.0) {
        if a < 1.0 {
            ui.g.fade(r, a);
        }
        let area = if old.is_some() { rect(area.x, area.y + 30.0 * (1.0 - out), area.w, area.h) } else { area };
        if l.is_empty() {
            ui.g.text("No lyrics for this one", 28.0, W::Bold, area.x, area.cy(), area.w, WHITE.a(0.6));
        } else {
            sung(app, ui, area, t, &l, None);
        }
        if a < 1.0 {
            ui.g.unfade();
        }
    }
}

/// The lyrics: the cover on the left, the lines on the right. When the song changes, one glides out while the next glides in.
fn lyrics_page(app: &mut App, ui: &mut Ui, r: Rect) {
    ui.g.round(r, 8.0, BASE);
    let Some(t) = app.p.cur.clone() else {
        return ui.g.text_mid("Play a song to read along", 20.0, W::Bold, r.cx(), r.cy(), SUB);
    };
    let (f, old) = turned(app, ui, &t);
    let out = 1.0 - (1.0 - f).powi(3); // quick at first, then settling
    ui.push(r);
    behind(app, ui, r, &t, true);
    // with room to spare, the cover stands beside the lines
    let wide = r.w >= 860.0;
    let mut x = r.x + (r.w * 0.06).clamp(24.0, 64.0);
    if wide {
        let s = (r.w * 0.30).min(r.h * 0.55).min(420.0);
        let c = rect(x, r.cy() - s / 2.0 - 36.0, s, s);
        let side = |app: &mut App, ui: &mut Ui, t: &Arc<Track>, k: f32, now: bool| {
            let c = Rect::centered(c.cx(), c.cy(), s * k, s * k);
            ui.g.shadow(rect(x, r.cy() - s / 2.0 - 36.0, s, s), 10.0, 60.0, 12.0, 0.45);
            ui.pic(&t.cover, c, 10.0, 1.0);
            let y = r.cy() + s / 2.0 - 36.0;
            ui.g.text(&t.title, 24.0, W::Bold, x, y + 36.0, s, WHITE);
            if now {
                artist_links(app, ui, id("ly artists"), t, 16.0, x, y + 64.0, s, WHITE.a(0.65));
            } else {
                ui.g.text(&t.artist_line(), 16.0, W::Regular, x, y + 64.0, s, WHITE.a(0.65));
            }
        };
        match &old {
            Some(o) if o.cover == t.cover => side(app, ui, &t, 1.0, true), // the same album: only the words change
            Some(o) => {
                ui.g.fade(r, 1.0 - out);
                side(app, ui, o, 1.0 - 0.06 * out, false);
                ui.g.unfade();
                ui.g.fade(r, out);
                side(app, ui, &t, 0.94 + 0.06 * out, true);
                ui.g.unfade();
            }
            None => side(app, ui, &t, 1.0, true),
        }
        x = c.right() + (r.w * 0.06).clamp(32.0, 80.0);
    }
    let area = rect(x, r.y, (r.right() - 40.0 - x).min(860.0), r.h);
    words(app, ui, r, area, &t, old.as_ref(), f);
    ui.pop();
    if !app.full {
        ui.g.corners(r, 8.0, BLACK);
    }
}

/// The three dots of a pause. One after the other they grow and light up, `f` says how far it is.
fn dots(ui: &mut Ui, x: f32, cy: f32, size: f32, f: f32, a: f32) {
    for d in 0..3 {
        let on = (f * 3.0 - d as f32).clamp(0.0, 1.0);
        let on = on * on * (3.0 - 2.0 * on);
        ui.g.circle(x + size * d as f32 * 0.5, cy, size * (0.11 + 0.05 * on), WHITE.a(a * (0.3 + 0.7 * on)));
    }
}

/// Lines that follow the song; each is a button to its moment. Where the timing is known, words fill as they're sung.
/// `left` is where a song that's gone had got to: its lines only stand there.
fn sung(app: &mut App, ui: &mut Ui, r: Rect, t: &Arc<Track>, l: &[Line], left: Option<u32>) {
    let pos = left.unwrap_or_else(|| app.p.pos());
    let live = left.is_none();
    let at = l.iter().rposition(|x| x.ms <= pos);
    let size = app.set.lyrics_size * (r.w / 620.0).clamp(0.7, 1.15);
    let gap = size * 0.72;
    if live {
        wake_for_line(app, ui, l);
    }
    let mut ys = vec![0.0];
    for x in l {
        let h = if x.text == PAUSE { size * 1.2 } else { ui.g.block(&x.text, size, W::Words, r.w, 0).h };
        ys.push(ys.last().unwrap() + h + gap);
    }
    let on = ys[at.unwrap_or(0)];
    // the wheel looks around; a few seconds later it returns to the song
    let page = rect(r.x - 40.0, r.y, r.w + 80.0, r.h);
    if live && ui.over(page) && ui.i.wheel != 0.0 {
        app.look.0 = (app.look.0 - std::mem::take(&mut ui.i.wheel) * 110.0).clamp(-on, ys[l.len()] - on);
        app.look.1 = Some(std::time::Instant::now());
    }
    let looking = live && app.look.1.is_some_and(|t| t.elapsed().as_secs_f32() < 3.5);
    if looking {
        ui.wake_in(0.5);
    } else if live {
        app.look = (0.0, None);
    }
    let key = id(("lyrics", &t.uri, r.w as i32));
    let goal = on + if live { app.look.0 } else { 0.0 };
    let anchor = r.y + r.h * 0.36;
    let mut moving = false;
    let mut tops = vec![f32::NAN; l.len()];
    for (i, top) in tops.iter_mut().enumerate() {
        let (slot, stop) = (id((key, i, "at")), anchor + ys[i] - goal);
        if stop > r.bottom() + r.h * 0.5 || stop + ys[i + 1] - ys[i] < r.y - r.h * 0.5 {
            ui.settle(slot, goal);
            continue;
        }
        // the lines further down set off a little later, so the page flows instead of jumping as one block
        let late = i.saturating_sub(at.unwrap_or(0)).min(7) as f32;
        *top = anchor + ys[i] - ui.ease(slot, goal, if looking { 16.0 } else { 8.0 - 0.45 * late });
    }
    if ui.fresh && live {
        // one highlight that glides from line to line and takes on the size of each
        let n = at.unwrap_or(0);
        let (wide, tall) = if l[n].text == PAUSE { (size * 1.4, size * 1.2) } else { let b = ui.g.block(&l[n].text, size, W::Words, r.w, 0); (b.w, b.h) };
        let y = ui.ease(id((key, "pill y")), ys[n], 9.0) - ys[n] + if tops[n].is_nan() { r.bottom() * 2.0 } else { tops[n] };
        let (pw, ph) = (ui.ease(id((key, "pill w")), wide, 9.0), ui.ease(id((key, "pill h")), tall, 9.0));
        let a = ui.ease(id((key, "pill")), at.is_some() as u8 as f32, 6.0);
        let b = rect(r.x - size * 0.5, y - size * 0.22, pw + size, ph + size * 0.44);
        let edge = ((b.cy() - r.y) / 70.0).min((r.bottom() - b.cy()) / 110.0).clamp(0.0, 1.0);
        if a * edge > 0.0 {
            ui.g.round(b, size * 0.8, WHITE.a(0.09 * a * edge));
        }
    }
    // one way of drawing for lines that rest and lines that move, or the letters change their shape whenever they stop
    ui.g.glide(true);
    for (i, x) in l.iter().enumerate() {
        let far = i.abs_diff(at.unwrap_or(0));
        let tall = ys[i + 1] - ys[i] - gap;
        let y = tops[i];
        let lr = rect(r.x, y, r.w, tall);
        if y.is_nan() || !ui.visible(lr.grow(8.0)) {
            continue;
        }
        let h = if live { ui.button(id((key, i, "go")), lr) } else { Hit::default() };
        let now = at == Some(i);
        let dim = if looking { 0.55 } else { (0.56 - 0.09 * far as f32).max(0.12) };
        let a = ui.ease(id((key, i, "a")), if now { 1.0 } else if h.over { 0.85 } else { dim }, 8.0);
        // it goes out softly at both ends of the page
        let edge = ((lr.cy() - r.y) / 70.0).min((r.bottom() - lr.cy()) / 110.0).clamp(0.0, 1.0);
        if x.text == PAUSE {
            let next = l.get(i + 1).map_or(t.ms, |n| n.ms);
            let f = if now { (pos - x.ms) as f32 / (next.saturating_sub(x.ms)).max(1) as f32 } else { 0.0 };
            dots(ui, r.x + size * 0.2, lr.cy(), size, f, edge * a);
            moving |= now;
        } else {
            let tb = ui.g.block(&x.text, size, W::Words, r.w, 0);
            let wait = ui.ease(id((key, i, "b")), if now { 0.45 } else { dim }, 8.0);
            if now && !x.words.is_empty() {
                // the space behind a word belongs to it, so the light never leaps from one to the next
                let k = x.words.iter().rposition(|w| w.0 <= pos).map_or((0, 0, 0.0), |n| {
                    let (w, next) = (x.words[n], x.words.get(n + 1));
                    let f = (pos - w.0) as f32 / (w.1.saturating_sub(w.0)).max(1) as f32;
                    (w.2, next.map_or(w.3, |n| n.2.max(w.3)), f.min(1.0))
                });
                ui.g.draw_sung(&tb, r.x, y, k, WHITE.a(a * edge), WHITE.a(wait * edge));
                moving |= pos < x.words.last().unwrap().1;
            } else {
                ui.g.draw_block(&tb, r.x, y, WHITE.a(a * edge));
            }
        }
        if h.click {
            app.look = (0.0, None);
            app.acts.push(Act::Seek(x.ms));
        }
    }
    ui.g.glide(false);
    if live && moving && app.p.playing {
        ui.wake_in(0.016); // 60 pictures a second is smooth enough, also on faster screens
    }
}


/// Shuffle, back, play, forward, repeat.
fn transport(app: &mut App, ui: &mut Ui, mid: f32, cy: f32, wide: bool) {
    let has = app.p.cur.is_some();
    let dim = Color(0x4d4d4d, 1.0);
    let base = if has { SUB } else { dim };
    let sh = app.set.shuffle;
    if wide && ui.icon_btn(id("shuffle"), "shuffle", mid - 88.0, cy, 16.0, if sh { RUST } else { base }, if sh { "Disable shuffle" } else { "Enable shuffle" }).click {
        app.acts.push(Act::Shuffle);
    }
    if ui.icon_btn(id("prev"), "prev", mid - 48.0, cy, 16.0, base, "Previous").click && has {
        app.acts.push(Act::Prev);
    }
    let (d, tone) = if ui.fresh { (42.0, RUST) } else { (32.0, WHITE) };
    let ph = ui.play_btn(id("play"), mid, cy, d, app.p.playing, if has { tone } else { dim }, 1.0);
    if ph.over {
        ui.tip(id("play"), if app.p.playing { "Pause" } else { "Play" }, Rect::centered(mid, cy, 32.0, 32.0));
    }
    if ph.click && has {
        app.acts.push(Act::Toggle);
    }
    if ui.icon_btn(id("next"), "next", mid + 48.0, cy, 16.0, base, "Next").click && has {
        app.acts.push(Act::Next);
    }
    let rp = app.set.repeat;
    let tip = ["Enable repeat", "Enable repeat one", "Disable repeat"][rp as usize % 3];
    if wide && ui.icon_btn(id("repeat"), if rp == 2 { "repeat1" } else { "repeat" }, mid + 88.0, cy, 16.0, if rp > 0 { RUST } else { base }, tip).click {
        app.acts.push(Act::Repeat);
    }
    for (on, x) in [(sh, mid - 88.0), (rp > 0, mid + 88.0)] {
        if on && wide {
            ui.g.circle(x, cy + 14.0, 2.0, RUST);
        }
    }

    if app.p.playing {
        ui.wake_in(0.25);
    }
}

/// The line that shows where the song is, to click and drag. Returns the time under it and the song's length.
fn seek(app: &mut App, ui: &mut Ui, track: Rect) -> Option<(u32, u32)> {
    let (pos, len) = (app.p.pos(), app.p.cur.as_ref().map_or(0, |t| t.ms));
    let has = app.p.cur.is_some();
    let (hot, drag) = if has { ui.slide(id("seek"), track, 8.0) } else { (false, None) };
    let f = drag.unwrap_or(if len > 0 { pos as f32 / len as f32 } else { 0.0 });
    if ui.fresh { fresh::time_line(ui, track, f, hot, app.p.playing) } else { slider(ui, track, f, hot) }
    if let Some(d) = drag
        && ui.i.released
    {
        app.acts.push(Act::Seek((d * len as f32) as u32));
    }
    has.then(|| (drag.map_or(pos, |d| (d * len as f32) as u32), len))
}

fn bar(app: &mut App, ui: &mut Ui, r: Rect) {
    let mid = r.w / 2.0;
    if let Some(t) = app.p.cur.clone() {
        let c = rect(16.0, r.y + 16.0, 56.0, 56.0);
        let h = ui.button(id("bar cover"), c);
        swap_cover(app, ui, "bar cover", &t, c, 4.0);
        if h.click {
            app.acts.push(Act::Right(1));
        }
        let maxw = (r.w * 0.3 - 88.0 - 40.0).max(60.0);
        let (old, a, dy) = swap_names(app);
        if let Some((o, a)) = old {
            ui.g.text(&o.title, 14.0, W::Regular, 88.0, c.cy() - 9.0, maxw, WHITE.a(a));
            ui.g.text(&o.artist_line(), 12.0, W::Regular, 88.0, c.cy() + 9.5, maxw, SUB.a(a));
        }
        let (th, tw) = ui.link(id("bar title"), &t.title, 14.0, W::Regular, 88.0, c.cy() - 9.0 + dy, maxw, WHITE.a(a));
        if th.click {
            app.acts.push(Act::Go(Route::Page(t.album.uri.clone())));
        }
        artist_links(app, ui, id("bar artists"), &t, 12.0, 88.0, c.cy() + 9.5 + dy, maxw, SUB.a(a));
        let aw = ui.g.width(&t.artist_line(), 12.0, W::Regular).min(maxw);
        let lx = ui.ease(id("bar like x"), 88.0 + tw.max(aw) + 28.0, 14.0); // it slides along as the name's length changes
        save_btn(app, ui, id("bar like"), lx, c.cy(), 16.0, &t, true);
    }
    transport(app, ui, mid, r.y + 32.0, true);
    let pw = (r.w * 0.4 - 123.0).clamp(120.0, 626.0);
    let track = rect(mid - pw / 2.0, r.y + 62.4, pw, 4.0);
    if let Some((shown, len)) = seek(app, ui, track) {
        ui.g.text_right(&clock(shown), 12.0, W::Regular, track.x - 9.0, track.cy(), SUB);
        ui.g.text(&clock(len), 12.0, W::Regular, track.right() + 9.0, track.cy(), 60.0, SUB);
    }

    // the right side
    let cy = r.y + 44.0;
    let on_ly = *app.route() == Route::Lyrics;
    let btn = |app: &mut App, ui: &mut Ui, name: &'static str, x: f32, on: bool, tip: &str, act: Act| {
        if ui.icon_btn(id(("bar", name)), name, r.w - x, cy, 16.0, if on { RUST } else { SUB }, tip).click {
            app.acts.push(act);
        }
        if on {
            ui.g.circle(r.w - x, cy + 14.0, 2.0, RUST);
        }
    };
    // in a small window the volume is only its icon, or this would reach into the buttons in the middle
    let near = if r.w < 960.0 { 139.5 } else { 0.0 };
    btn(app, ui, "mic", 325.5 - near, on_ly, "Lyrics", if on_ly { Act::Back } else { Act::Go(Route::Lyrics) });
    btn(app, ui, "queue", 293.0 - near, app.set.right == 2, "Queue", Act::Right(2));
    btn(app, ui, "panel", 88.5, app.set.right == 1, "Now playing view", Act::Right(1));
    btn(app, ui, "mini", 56.0, false, "Open the mini player", Act::Mini);
    btn(app, ui, "full", 23.5, app.full, if app.full { "Exit full screen" } else { "Enter full screen" }, Act::Full);
    if near > 0.0 { mute(app, ui, r.w - 121.0, cy) } else { volume(app, ui, rect(r.w - 244.5, cy - 2.0, 93.0, 4.0), r) }
}

fn vol_icon(app: &App) -> &'static str {
    let v = app.set.volume;
    if v <= 0.0 { "vol0" } else if v < 0.5 { "vol1" } else { "vol2" }
}

/// The volume with its button in front. The wheel works anywhere near it, as high as `bar`.
/// The speaker: a click mutes, the wheel turns it up and down.
fn mute(app: &mut App, ui: &mut Ui, x: f32, cy: f32) {
    let v = app.set.volume;
    if ui.icon_btn(id("mute"), vol_icon(app), x, cy, 16.0, SUB, if v <= 0.0 { "Unmute" } else { "Mute" }).click {
        app.acts.push(Act::Mute);
    }
    if ui.over(Rect::centered(x, cy, 32.0, 40.0)) && ui.i.wheel != 0.0 {
        app.acts.push(Act::Volume(v + std::mem::take(&mut ui.i.wheel) * 0.05));
    }
}

fn volume(app: &mut App, ui: &mut Ui, r: Rect, bar: Rect) {
    let v = app.set.volume;
    mute(app, ui, r.x - 17.0, r.cy());
    let most = app.set.loudest();
    let (hot, drag) = ui.slide(id("vol"), r, 12.0);
    let drag = drag.map(|d| d * most).map(|d| if most > 1.0 && (d - 1.0).abs() < 0.04 { 1.0 } else { d }); // 100 % is easy to hit
    if let Some(d) = drag
        && (d != v || ui.i.released)
    {
        app.acts.push(Act::Volume(d));
    }
    let wheel = ui.over(rect(r.x - 24.0, bar.y, r.w + 72.0, bar.h)).then(|| std::mem::take(&mut ui.i.wheel)).unwrap_or(0.0);
    if wheel != 0.0 {
        app.acts.push(Act::Volume(v + wheel * 0.05));
    }
    let v = drag.unwrap_or(v);
    slider(ui, r, v / most, hot);
    if most > 1.0 {
        ui.g.round(rect(r.cx() - 1.0, r.y - 4.0, 2.0, 12.0), 1.0, SUB);
    }
    ui.g.text(&format!("{:.0} %", v * 100.0), 12.0, W::Regular, r.right() + 10.0, r.cy(), 44.0, if v > 1.0 { RUST } else { SUB });
}

fn slider(ui: &mut Ui, r: Rect, f: f32, hot: bool) {
    if ui.fresh {
        return fresh::slider(ui, r, f, hot);
    }
    ui.g.round(r, 2.0, Color(0x4d4d4d, 1.0));
    if f > 0.0 {
        ui.g.round(rect(r.x, r.y, (r.w * f).max(4.0), r.h), 2.0, if hot { RUST } else { WHITE });
    }
    if hot {
        ui.g.circle(r.x + r.w * f, r.cy(), 6.0, WHITE);
    }
}

// ---------- settings ----------

fn toggle(ui: &mut Ui, key: u64, right: f32, cy: f32, on: bool) -> bool {
    let r = rect(right - 42.0, cy - 12.0, 42.0, 24.0);
    let h = ui.button(key, r);
    let t = ui.ease(id((key, "on")), if on { 1.0 } else { 0.0 }, 18.0);
    ui.g.round(r, 12.0, Color(if h.over { 0x6b6b6b } else { 0x535353 }, 1.0).mix(RUST, t));
    ui.g.circle(r.x + 12.0 + 18.0 * t, cy, 9.0, WHITE);
    h.click
}

/// Pills to choose one from, lined up on the right. Returns what was clicked.
fn choice(ui: &mut Ui, name: &str, right: f32, cy: f32, labels: &[&str], on: usize) -> Option<usize> {
    let mut x = right - labels.iter().map(|l| ui.g.width(l, 14.0, W::Regular) + 32.0).sum::<f32>() + 8.0;
    let mut out = None;
    for (i, l) in labels.iter().enumerate() {
        let (h, w) = ui.chip(id((name, i)), l, x, cy, i == on, None, false);
        if h.click && i != on {
            out = Some(i);
        }
        x += w + 8.0;
    }
    out
}

const PRESETS: [(&str, [f32; 6]); 22] = [
    ("Flat", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Acoustic", [4.9, 3.95, 2.15, 1.75, 3.5, 2.15]),
    ("Bass booster", [4.25, 3.5, 1.25, 0.0, 0.0, 0.0]),
    ("Bass reducer", [-4.25, -3.5, -1.25, 0.0, 0.0, 0.0]),
    ("Classical", [3.75, 3.0, -1.5, -1.5, 0.0, 3.75]),
    ("Dance", [6.55, 4.99, 1.92, 3.65, 5.15, 0.0]),
    ("Deep", [3.55, 1.75, 2.85, 2.5, 1.45, -2.15]),
    ("Electronic", [3.8, 1.2, -2.15, 2.25, 0.85, 4.8]),
    ("Hip-hop", [4.25, 1.5, -1.0, -1.0, 1.5, 3.0]),
    ("Jazz", [3.0, 1.5, -1.5, -1.5, 0.0, 3.75]),
    ("Latin", [3.0, 0.0, -1.5, -1.5, -1.5, 4.5]),
    ("Loudness", [4.0, 0.0, -2.0, 0.0, -1.0, 1.0]),
    ("Lounge", [-1.5, -0.5, 4.0, 2.5, 0.0, 1.0]),
    ("Piano", [2.0, 0.0, 3.0, 1.5, 3.5, 3.5]),
    ("Pop", [-1.0, 0.0, 4.0, 4.0, 2.0, -1.5]),
    ("R&B", [6.92, 5.65, -2.19, -1.5, 2.32, 3.75]),
    ("Rock", [4.0, 3.0, -0.5, -1.0, 0.5, 4.5]),
    ("Small speakers", [4.25, 3.5, 1.25, 0.0, -1.25, -4.25]),
    ("Spoken word", [-0.47, 0.0, 3.46, 4.61, 4.84, 0.0]),
    ("Treble booster", [0.0, 0.0, 0.0, 1.25, 2.5, 5.5]),
    ("Treble reducer", [0.0, 0.0, 0.0, -1.25, -2.5, -5.5]),
    ("Vocal booster", [-3.0, -3.0, 3.75, 3.75, 3.0, -1.5]),
];

/// A curve to drag into shape, a menu of ready-made ones, and the way back to flat.
fn equalizer(app: &mut App, ui: &mut Ui, r: Rect) {
    let on = app.set.eq_on;
    ui.g.round(r, 8.0, RAISED);
    let name = PRESETS.iter().find(|p| p.1 == app.set.eq).map_or("Your own", |p| p.0);
    let cy = r.y + 32.0;
    ui.g.text("Preset", 14.0, W::Regular, r.x + 20.0, cy, 80.0, SUB);
    let b = rect(r.x + 76.0, cy - 16.0, 170.0, 32.0);
    let h = ui.button(id("eq preset"), b);
    ui.g.round(b, 4.0, WHITE.a(if h.over { 0.15 } else { 0.10 }));
    ui.g.text(name, 14.0, W::Regular, b.x + 12.0, cy, 126.0, WHITE);
    ui.g.icon("unfold", Rect::centered(b.right() - 16.0, cy, 11.0, 11.0), SUB);
    if h.click {
        let items = PRESETS.iter().map(|p| item(p.0, if p.0 == name { "tick" } else { "" }, Act::Curve(p.1))).collect();
        app.acts.push(Act::Menu(b.x, b.bottom() + 4.0, items));
    }
    let rw = ui.g.width("Reset", 14.0, W::Bold) + 24.0;
    if ui.chip(id("eq reset"), "Reset", r.right() - 20.0 - rw, cy, false, None, true).0.click {
        app.acts.push(Act::Curve([0.0; 6]));
    }

    let (left, right) = (r.x + 64.0, r.right() - 32.0);
    let (top, bottom) = (r.y + 84.0, r.bottom() - 44.0);
    let mid = (top + bottom) / 2.0;
    for (db, y) in [("+12 dB", top), ("0", mid), ("-12 dB", bottom)] {
        ui.g.text_right(db, 11.0, W::Regular, left - 14.0, y, SUB);
        ui.g.fill(rect(left, y - 0.5, right - left, 1.0), WHITE.a(0.08));
    }
    let step = (right - left) / 5.0;
    let mut changed = false;
    let mut near = None;
    for i in 0..6 {
        let cx = left + step * i as f32;
        let key = id(("eq", i));
        let h = ui.button(key, rect(cx - step / 2.0, top - 12.0, step, bottom - top + 24.0));
        if h.over && ui.i.pressed {
            ui.drag = Some(key);
        }
        let held = ui.drag == Some(key);
        if held {
            let v = (((mid - ui.i.y) / (mid - top)).clamp(-1.0, 1.0) * 24.0).round() / 2.0; // half steps
            changed |= v != app.set.eq[i] || !on || ui.i.released;
            (app.set.eq[i], app.set.eq_on) = (v, true);
        }
        if held || (h.over && near.is_none()) {
            near = Some(i);
        }
    }
    // it glides when a preset is chosen, and follows the hand at once
    let dragging = ui.drag.is_some();
    let pts: Vec<(f32, f32)> = (0..6)
        .map(|i| {
            let y = mid - app.set.eq[i] / 12.0 * (mid - top);
            (left + step * i as f32, ui.ease(id(("eq y", i)), y - r.y, if dragging { 60.0 } else { 14.0 }) + r.y)
        })
        .collect();
    let c = if app.set.eq_on { RUST } else { Color(0x7c7c7c, 1.0) };
    ui.g.curve(&pts, bottom, c);
    for (i, (x, y)) in pts.iter().enumerate() {
        let hot = near == Some(i);
        ui.g.circle(*x, *y, if hot { 8.0 } else { 6.0 }, WHITE);
        if hot {
            ui.g.text_mid(&format!("{:+.1} dB", app.set.eq[i]), 12.0, W::Bold, *x, if *y - top < 20.0 { *y + 22.0 } else { *y - 20.0 }, WHITE);
        }
        let hz = BANDS[i];
        ui.g.text_mid(&if hz >= 1000.0 { format!("{} kHz", hz / 1000.0) } else { format!("{hz} Hz") }, 11.0, W::Regular, *x, r.bottom() - 18.0, SUB);
    }
    if changed {
        app.acts.push(Act::Eq);
    }
}

const SHORTCUTS: [(&str, &str); 14] = [
    ("Space", "Play or pause"),
    ("Ctrl + L", "Search"),
    ("Ctrl + Right", "Next song"),
    ("Ctrl + F", "Find in this playlist"),
    ("Ctrl + Left", "Previous song"),
    ("Ctrl + A", "Select every song"),
    ("Ctrl + Up", "Louder"),
    ("Ctrl + Click", "Select one more song"),
    ("Ctrl + Down", "Quieter"),
    ("Shift + Click", "Select up to here"),
    ("Ctrl + S", "Shuffle"),
    ("Alt + Left", "Page before"),
    ("Ctrl + R", "Repeat"),
    ("Ctrl + 0", "Normal size"),
];

/// Who is logged in and with which plan, and what others see of it.
fn account(app: &mut App, ui: &mut Ui, r: Rect) {
    let p = pad(r.w);
    let w = (r.w - 2.0 * p).min(820.0);
    let x = r.x + (r.w - w) / 2.0;
    let right = x + w;
    let mine: Vec<LibItem> = app.lib.items.iter().filter(|i| i.mine && i.kind == Kind::Playlist).cloned().collect();
    let a = app.account.clone();
    let mut facts: Vec<(&str, String)> = vec![];
    if let Some(a) = &a {
        let or = |s: &str| if s.is_empty() { "Not given".to_owned() } else { s.to_owned() };
        facts.extend([("Username", or(&a.user)), ("Country", or(&a.country)), ("Language", or(&a.language))]);
        facts.push(("Part of a shared plan", if a.family { "Yes" } else { "No" }.into()));
        if let Some(ok) = a.mail_ok {
            facts.push(("E-mail address", if ok { "Confirmed" } else { "Not confirmed yet" }.into()));
        }
        facts.push(("Explicit songs on this account", if a.explicit_ok { "Allowed" } else { "Blocked" }.into()));
    }
    let list_h = mine.len() as f32 * 56.0;
    let content = 64.0 + 136.0 + 72.0 + facts.len() as f32 * 44.0 + 128.0 + list_h + 200.0;
    let key = main_key(app);
    let mut y = r.y - ui.scroll(key, r, content) + 32.0;
    ui.g.text("Account", 32.0, W::Black, x, y + 20.0, w, WHITE);
    y += 64.0;

    // the card at the top
    let c = rect(x, y, w, 120.0);
    let face = app.lib.face.clone();
    let tint = tone(app, &face, Kind::Artist);
    ui.g.blend(c, 8.0, (c.x, c.y), (c.right(), c.y), &[(0.0, tint.mix(BLACK, 0.35)), (1.0, RAISED)]);
    ui.pic(&face, rect(c.x + 20.0, c.y + 20.0, 80.0, 80.0), 40.0, 1.0);
    let tx = c.x + 120.0;
    let name = app.lib.user.clone();
    ui.g.text(&name, 24.0, W::Bold, tx, c.y + 40.0, w - 280.0, WHITE);
    let line = match &a {
        Some(a) => format!("{} • {} follower{} • {} following", a.plan, a.followers, if a.followers == 1 { "" } else { "s" }, a.following),
        None => "Asking Spotify...".into(),
    };
    ui.g.text(&line, 14.0, W::Regular, tx, c.y + 70.0, w - 280.0, WHITE.a(0.8));
    if choice(ui, "profile", c.right() - 20.0, c.cy(), &["Your profile"], 9).is_some() {
        app.acts.push(Act::Go(Route::Page(app.lib.me.clone())));
    }
    y += 136.0;

    let head = |ui: &mut Ui, y: &mut f32, s: &str| {
        ui.g.text(s, 18.0, W::Bold, x, *y + 34.0, w, WHITE);
        *y += 64.0;
    };
    if !facts.is_empty() {
        head(ui, &mut y, "About your account");
        for (k, v) in &facts {
            ui.g.text(k, 14.0, W::Regular, x, y + 18.0, w / 2.0, SUB);
            ui.g.text_right(v, 14.0, W::Regular, right, y + 18.0, WHITE);
            ui.g.fill(rect(x, y + 39.0, w, 1.0), WHITE.a(0.06));
            y += 44.0;
        }
    }
    if !mine.is_empty() {
        head(ui, &mut y, "Who can see your playlists");
        ui.g.text("On: anyone can find it on your profile.", 13.0, W::Regular, x, y - 4.0, w, SUB);
        y += 20.0;
        for i in &mine {
            let rr = rect(x, y, w, 56.0);
            if ui.visible(rr) {
                ui.pic(&i.cover, rect(x, y + 8.0, 40.0, 40.0), 4.0, 1.0);
                if ui.link(id(("acc", &i.uri)), &i.title, 15.0, W::Regular, x + 56.0, rr.cy(), w - 130.0, WHITE).0.click {
                    app.acts.push(Act::Go(Route::Page(i.uri.clone())));
                }
                if toggle(ui, id(("open", &i.uri)), right, rr.cy(), i.public) {
                    app.acts.push(Act::Public(i.uri.clone(), !i.public));
                }
            }
            y += 56.0;
        }
    }
    head(ui, &mut y, "Password, e-mail and payment");
    let t = ui.g.block("Spotify only changes these on its own site, after asking for your password there. No other app can.", 14.0, W::Regular, w - 300.0, 0);
    ui.g.draw_block(&t, x, y - 6.0, SUB);
    if let Some(i) = choice(ui, "account end", right, y + 8.0, &["Go to the site", "Log out"], 9) {
        app.acts.push(if i == 0 { Act::Web("https://www.spotify.com/account") } else { Act::Logout });
    }
    ui.scrollbar(key, r, content);
}

const PARTS: [&str; 7] = ["Account", "Sound", "Music", "Display", "Rustify", "Shortcuts", "New look (Beta)"];

fn settings(app: &mut App, ui: &mut Ui, r: Rect) {
    let p = pad(r.w);
    let w = (r.w - 2.0 * p).min(820.0);
    let x = r.x + (r.w - w) / 2.0;
    let right = x + w;
    let key = main_key(app);
    let start = r.y - ui.scroll(key, r, app.settings_h);
    let mut y = start + 32.0;
    ui.g.text("Settings", 32.0, W::Black, x, y + 20.0, w, WHITE);
    y += 56.0;
    let head = |ui: &mut Ui, y: &mut f32, s: &str| {
        *y += 28.0;
        ui.g.text(s, 18.0, W::Bold, x, *y + 12.0, w, WHITE);
        *y += 36.0;
    };
    // one setting: what it is on the left, its switch on the right. Returns the line to put that on
    let row = |ui: &mut Ui, y: &mut f32, name: &str, about: &str, keep: f32| -> f32 {
        let room = w - keep;
        ui.g.text(name, 15.0, W::Regular, x, *y + if about.is_empty() { 18.0 } else { 16.0 }, room, WHITE);
        let mut h = 44.0;
        if !about.is_empty() {
            let t = ui.g.block(about, 13.0, W::Regular, room, 0);
            ui.g.draw_block(&t, x, *y + 28.0, SUB);
            h = 40.0 + t.h;
        }
        let cy = *y + if about.is_empty() { 18.0 } else { h / 2.0 - 4.0 };
        *y += h;
        cy
    };

    // the new look shows one part at a time
    let only = ui.fresh.then_some(app.part);
    if ui.fresh {
        let mut cx = x;
        for (i, name) in PARTS.iter().enumerate() {
            if cx + ui.g.width(name, 14.0, W::Bold) + 24.0 > right + 1.0 {
                (cx, y) = (x, y + 40.0);
            }
            let (h, cw) = ui.chip(id(("part", i)), name, cx, y + 16.0, app.part == i, None, true);
            if h.click {
                app.acts.push(Act::Part(i));
            }
            cx += cw + 8.0;
        }
        y += 32.0;
    }
    let shown = |n: usize| only.is_none_or(|o| o == n);
    if shown(0) {
        head(ui, &mut y, "Account");
        let face = rect(x, y, 48.0, 48.0);
        let (user, pic) = (app.lib.user.clone(), app.lib.face.clone());
        ui.pic(&pic, face, 24.0, 1.0);
        ui.g.text(&user, 16.0, W::Bold, x + 64.0, face.cy(), w * 0.4, WHITE);
        if let Some(i) = choice(ui, "account", right, face.cy(), &["Your account", "Log out"], 9) {
            app.acts.push(if i == 0 { Act::Go(Route::Account) } else { Act::Logout });
        }
        y += 56.0;

        let cy = row(ui, &mut y, "Import from the Spotify app", "Playlists, likes, pins, folders of local files, volume, volume levelling, crossfade and autostart. Its equalizer can't be read, so set that below.", 130.0);
        if choice(ui, "import", right, cy, &["Import"], 9).is_some() {
            app.acts.push(Act::Import);
        }
    }
    if shown(1) {
        head(ui, &mut y, "Sound");
        let cy = row(ui, &mut y, "Even out volume", "Quiet and loud songs play at a similar level. Changing it restarts the player for a moment.", 330.0);
        if let Some(i) = choice(ui, "level", right, cy, &["Off", "Quiet", "Normal", "Loud"], app.set.leveling as usize) {
            app.set.leveling = i as u8;
            app.acts.push(Act::Tune);
        }
        let cy = row(ui, &mut y, "Crossfade", "The end of a song blends into the start of the next one. Changing it restarts the player for a moment.", 260.0);
        let bar = rect(right - 200.0, cy - 2.0, 140.0, 4.0);
        let (hot, drag) = ui.slide(id("crossfade"), bar, 12.0);
        let v = drag.map_or(app.set.crossfade, |d| (d * 12.0).round() as u8);
        slider(ui, bar, v as f32 / 12.0, hot);
        ui.g.text_right(&if v == 0 { "Off".into() } else { format!("{v} s") }, 14.0, W::Regular, right, cy, WHITE);
        if ui.i.released && drag.is_some() && v != app.set.crossfade {
            app.set.crossfade = v;
            app.acts.push(Act::Tune);
        }
        let about = match (app.quality.0.as_str(), app.quality.1) {
            ("", _) => "Lossless uses about four times as much data as Very high.".to_owned(),
            (t, 0) => format!("Spotify sends right now: {}.", t.replace('_', " ")),
            (t, b) => format!("Spotify sends right now: {}, {b} bit.", t.replace('_', " ")),
        };
        let cy = row(ui, &mut y, "Quality of Spotify's songs", &format!("{about} Changing it restarts the player for a moment."), 300.0);
        if let Some(i) = choice(ui, "quality", right, cy, &crate::player::QUALITY.map(|q| q.0), app.set.quality as usize) {
            app.set.quality = i as u8;
            app.acts.push(Act::Tune);
        }
        let cy = row(ui, &mut y, "Volume up to 200 %", "Louder than Spotify allows. The loudest moments are held down, so it doesn't crackle. Mind your ears.", 80.0);
        if toggle(ui, id("loud"), right, cy, app.set.loud) {
            app.set.loud ^= true;
            app.acts.push(Act::Eq);
            app.acts.push(Act::Volume(app.set.volume));
        }
        let cy = row(ui, &mut y, "Keep playing", "When a playlist or album ends, similar songs follow.", 80.0);
        if toggle(ui, id("autoplay"), right, cy, app.set.autoplay) {
            app.set.autoplay ^= true;
            app.changed();
        }
        let cy = row(ui, &mut y, "Equalizer", "While it's off it costs nothing.", 80.0);
        if toggle(ui, id("eq on"), right, cy, app.set.eq_on) {
            app.set.eq_on ^= true;
            app.acts.push(Act::Eq);
        }
        equalizer(app, ui, rect(x, y + 4.0, w, 300.0));
        y += 312.0;
        let cy = row(ui, &mut y, "Mono", "Both sides play the same, for a single earphone or hearing on one side.", 80.0);
        if toggle(ui, id("mono"), right, cy, app.set.mono) {
            app.set.mono ^= true;
            app.acts.push(Act::Eq);
        }
    }
    if shown(2) {
        head(ui, &mut y, "Content");
        let cy = row(ui, &mut y, "Allow explicit songs", "While it's off, songs marked E are greyed out and skipped in Rustify.", 80.0);
        if toggle(ui, id("explicit"), right, cy, app.set.explicit) {
            app.acts.push(Act::Explicit);
        }
    }
    if shown(2) {
        let cy = row(ui, &mut y, "Play counts in playlists and search", "How often everyone together has played a song, straight from Spotify. Albums and artists always show it.", 80.0);
        if toggle(ui, id("counts"), right, cy, app.set.counts) {
            app.set.counts ^= true;
            app.changed();
        }
        let cy = row(ui, &mut y, "Blur AI-made music", "Songs and artists on a list people keep together (13,000 artists) go out of focus until you point at them. It can be wrong or miss some.", 80.0);
        if toggle(ui, id("slop"), right, cy, app.set.slop) {
            app.set.slop ^= true;
            if app.set.slop {
                app.send(crate::backend::Cmd::Slop);
            }
            app.changed();
        }
        head(ui, &mut y, "Local files");
        let cy = row(ui, &mut y, "Show music from this PC", "It gets its own place in your library, and files in your playlists play from here.", 80.0);
        if toggle(ui, id("local on"), right, cy, app.set.local_on) {
            app.set.local_on ^= true;
            app.acts.push(Act::Rescan);
        }
        if app.set.local_on {
            for (i, f) in app.set.folders.clone().iter().enumerate() {
                let rr = rect(x, y, w, 40.0);
                ui.g.round(rr, 4.0, RAISED);
                ui.g.icon("folder", rect(x + 12.0, rr.cy() - 8.0, 16.0, 16.0), SUB);
                ui.g.text(f, 14.0, W::Regular, x + 40.0, rr.cy(), w - 90.0, WHITE);
                if ui.icon_btn(id(("folder x", i)), "close", right - 20.0, rr.cy(), 12.0, SUB, "Remove from Rustify").click {
                    app.acts.push(Act::DropFolder(i));
                }
                y += 46.0;
            }
            let (h, cw) = ui.chip(id("add folder"), "Add a folder", x, y + 20.0, true, None, true);
            if h.click {
                app.acts.push(Act::AddFolder);
            }
            if !app.set.folders.is_empty() && ui.chip(id("rescan"), "Look again", x + cw + 8.0, y + 20.0, false, None, true).0.click {
                app.acts.push(Act::Rescan);
            }
            y += 48.0;
        }
    }
    if shown(3) {
        head(ui, &mut y, "Display");
        let cy = row(ui, &mut y, "Size of everything", "", 200.0);
        let z = app.set.zoom;
        if ui.icon_btn(id("zoom -"), "zoom_out", right - 104.0, cy, 18.0, SUB, "Smaller").click {
            app.acts.push(Act::Zoom(z - 0.05));
        }
        ui.g.text_mid(&format!("{:.0} %", z / 1.05 * 100.0), 14.0, W::Regular, right - 60.0, cy, WHITE);
        if ui.icon_btn(id("zoom +"), "zoom_in", right - 16.0, cy, 18.0, SUB, "Bigger").click {
            app.acts.push(Act::Zoom(z + 0.05));
        }
        let cy = row(ui, &mut y, "Your Library shows", "", 300.0);
        if let Some(i) = choice(ui, "lib look", right, cy, &["List", "Compact", "Grid"], app.set.lib_view as usize) {
            app.set.lib_view = i as u8;
            app.changed();
        }
        let cy = row(ui, &mut y, "Movement", "Pages, menus and panels glide and fade. Off also saves a little power.", 80.0);
        if toggle(ui, id("moves"), right, cy, !app.set.still) {
            app.set.still ^= true;
            app.changed();
        }
        let cy = row(ui, &mut y, "Cover behind the lyrics", "", 80.0);
        if toggle(ui, id("ly blur"), right, cy, app.set.lyrics_blur) {
            app.set.lyrics_blur ^= true;
            app.changed();
        }
        if app.set.lyrics_blur {
            let cy = row(ui, &mut y, "Blur behind the lyrics", "All the way left, the cover or the video is sharp.", 260.0);
            let bar = rect(right - 200.0, cy - 2.0, 140.0, 4.0);
            let (hot, drag) = ui.slide(id("blur"), bar, 12.0);
            let v = drag.map_or(app.set.blur, |d| (d * 20.0).round() / 20.0);
            slider(ui, bar, v, hot);
            ui.g.text_right(&format!("{:.0} %", v * 100.0), 14.0, W::Regular, right, cy, WHITE);
            if v != app.set.blur {
                app.set.blur = v;
                app.film.asked.clear(); // the video is read again
                app.changed();
            }
            let cy = row(ui, &mut y, "Short videos behind the lyrics", "Songs with one of Spotify's loops show it instead of their cover.", 80.0);
            if toggle(ui, id("loops"), right, cy, app.set.loops) {
                app.set.loops ^= true;
                app.changed();
            }
        }
    }
    if shown(3) {
        head(ui, &mut y, "Fonts");
        let own = |s: &str, none: &str| if s.is_empty() { none.to_owned() } else { s.to_owned() };
        for (i, (name, about, now)) in [("Font", "Fonts you install yourself show up here too.", own(&app.set.font, "Figtree")), ("Font of the lyrics", "", own(&app.set.lyrics_font, "Same as above"))].into_iter().enumerate() {
            let cy = row(ui, &mut y, name, about, 320.0);
            if choice(ui, name, right, cy, &[&now], 9).is_some() {
                let mut names = ui.g.families();
                if i == 1 {
                    names.insert(0, "Same as above".into());
                }
                if !names.contains(&now) {
                    names.push(now.clone()); // chosen when every font of Windows was offered
                }
                let m = names.into_iter().enumerate().map(|(n, f)| item(&f, if f == now { "tick" } else { "" }, Act::Font(i == 1, if n == 0 { String::new() } else { f.clone() })));
                app.acts.push(Act::Menu(right - 260.0, cy + 20.0, m.collect()));
            }
        }
        let cy = row(ui, &mut y, "Weight of the lyrics", "", 320.0);
        if let Some(i) = choice(ui, "lyric weight", right, cy, &["Regular", "Bold", "Extra bold"], app.set.lyrics_weight as usize) {
            app.set.lyrics_weight = i as u8;
            app.changed();
        }
        let cy = row(ui, &mut y, "Size of the lyrics", "", 260.0);
        let bar = rect(right - 200.0, cy - 2.0, 140.0, 4.0);
        let (hot, drag) = ui.slide(id("lyric size"), bar, 12.0);
        let v = drag.map_or(app.set.lyrics_size, |d| (20.0 + d * 44.0).round());
        slider(ui, bar, (v - 20.0) / 44.0, hot);
        ui.g.text_right(&format!("{v:.0}"), 14.0, W::Regular, right, cy, WHITE);
        if v != app.set.lyrics_size {
            app.set.lyrics_size = v;
            app.changed();
        }
    }
    if shown(4) {
        head(ui, &mut y, "Rustify");
        let cy = row(ui, &mut y, "Open when Windows starts", "", 80.0);
        if toggle(ui, id("startup"), right, cy, app.set.startup) {
            let on = !app.set.startup;
            app.acts.push(Act::Startup(on));
        }
        let cy = row(ui, &mut y, "Keep playing when closed", "The X hides Rustify next to the clock. Right-click its icon there to quit.", 80.0);
        if toggle(ui, id("tray"), right, cy, app.set.tray) {
            app.set.tray ^= true;
            app.changed();
        }
        let cy = row(ui, &mut y, "Space for saved covers", "Saved covers are why pages open without waiting.", 380.0);
        const MB: [u32; 3] = [200, 400, 1000];
        match choice(ui, "cache", right, cy, &["200 MB", "400 MB", "1 GB", "Delete now"], MB.iter().position(|m| *m == app.set.cache_mb).unwrap_or(9)) {
            Some(3) => app.acts.push(Act::ClearCache),
            Some(i) => {
                app.set.cache_mb = MB[i];
                app.changed();
            }
            None => {}
        }
        let cy = row(ui, &mut y, "Soloist, the player behind the sound", if app.player == Status::Ready { "Ready" } else { "Not ready yet" }, 180.0);
        if choice(ui, "player", right, cy, &[if app.player == Status::Ready { "Use another key" } else { "Set up" }], 9).is_some() {
            app.acts.push(if app.player == Status::Ready { Act::ForgetKey } else { Act::Go(Route::Setup) });
        }
        let cy = row(ui, &mut y, "Install updates by itself", "New versions are fetched in the background and start with the next restart. While it's off, a banner asks first.", 80.0);
        if toggle(ui, id("auto update"), right, cy, app.set.auto_update) {
            app.set.auto_update ^= true;
            app.changed();
            if app.set.auto_update && matches!(app.news, Some((_, Step::Out))) {
                app.acts.push(Act::Update);
            }
        }
        let cy = row(ui, &mut y, &format!("Version {}", env!("CARGO_PKG_VERSION")), "Made by fans. Rustify isn't made or approved by Spotify.", 180.0);
        if choice(ui, "about", right, cy, &["Project page"], 9).is_some() {
            app.acts.push(Act::Web("https://github.com/Erkanomv/Rustify"));
        }
    }
    if shown(5) {
        head(ui, &mut y, "Keyboard shortcuts");
        let half = (w - 24.0) / 2.0;
        for (i, (keys, what)) in SHORTCUTS.iter().enumerate() {
            let (kx, ky) = (x + (i % 2) as f32 * (half + 24.0), y + (i / 2) as f32 * 32.0 + 14.0);
            ui.g.text(what, 14.0, W::Regular, kx, ky, half - 130.0, SUB);
            let kw = ui.g.width(keys, 12.0, W::Bold) + 16.0;
            ui.g.round(rect(kx + half - kw, ky - 11.0, kw, 22.0), 4.0, HILITE);
            ui.g.text(keys, 12.0, W::Bold, kx + half - kw + 8.0, ky, kw, WHITE);
        }
        y += SHORTCUTS.len().div_ceil(2) as f32 * 32.0;
    }
    if shown(6) {
        head(ui, &mut y, PARTS[6]);
        let cy = row(ui, &mut y, "Use the new look", "Still being tried out. Switch it off here to get the usual layout back.", 80.0);
        if toggle(ui, id("new look"), right, cy, ui.fresh) {
            app.acts.push(Act::Classic(ui.fresh));
        }
        if ui.fresh {
            let cy = row(ui, &mut y, "Moves with the music", "On the stage, which opens from the cover in the player.", 380.0);
            if let Some(i) = choice(ui, "pulse", right, cy, &fresh::PULSES, app.set.pulse as usize) {
                app.acts.push(Act::Pulse(i as u8));
            }
            let cy = row(ui, &mut y, "Turning shapes", "The faint shapes behind playlists and lyrics turn slowly while music plays.", 80.0);
            if toggle(ui, id("shapes"), right, cy, app.set.shapes) {
                app.set.shapes ^= true;
                app.changed();
            }
        }
    }
    y += 40.0;
    if (y - start - app.settings_h).abs() > 0.5 {
        app.settings_h = y - start;
        ui.more = true;
    }
    ui.scrollbar(key, r, app.settings_h);
}

// ---------- on top of everything ----------

/// A box to type into.
/// A magnifier that opens into a box to type in, to the right of `x`, or to its left when `wide` is negative. Returns how far it's open.
fn find_box(ui: &mut Ui, f: &mut Field, name: &'static str, x: f32, cy: f32, wide: f32, hint: &str) -> f32 {
    let t = ui.ease(id((name, "open")), if f.focus || !f.text.is_empty() { 1.0 } else { 0.0 }, 18.0);
    let w = 32.0 + (wide.abs() - 32.0) * t;
    let b = rect(if wide < 0.0 { x - w } else { x }, cy - 16.0, w, 32.0);
    let h = ui.button(id(name), b);
    if t > 0.0 || h.over {
        ui.g.round(b, if t > 0.5 { 4.0 } else { 16.0 }, HILITE.a(t.max(if h.over { 0.8 } else { 0.0 })));
    }
    ui.g.icon("search", Rect::centered(b.x + 16.0, cy, 16.0, 16.0), if h.over { WHITE } else { SUB });
    if t > 0.6 {
        if f.text.is_empty() {
            ui.g.text(hint, 14.0, W::Regular, b.x + 32.0, cy, b.w - 40.0, Color(0x8a8a8a, 1.0));
        }
        field_text(ui, f, 14.0, b.x + 32.0, cy, b.w - 40.0);
    }
    if h.over && t < 0.5 {
        ui.tip(id(name), hint, b);
    }
    if ui.i.pressed {
        f.focus = h.over;
    }
    t
}

fn text_box(ui: &mut Ui, f: &mut Field, key: u64, r: Rect, hint: &str) {
    let h = ui.hit(key, r);
    if h.over {
        ui.cursor = Cursor::Text;
    }
    ui.g.round(r, 4.0, Color(0x3e3e3e, 1.0));
    ui.g.outline(r, 4.0, 1.0, if f.focus { WHITE.a(0.7) } else { WHITE.a(0.08) });
    if f.text.is_empty() {
        ui.g.text(hint, 14.0, W::Regular, r.x + 12.0, r.cy(), r.w - 24.0, SUB);
    }
    let shift = field_text(ui, f, 14.0, r.x + 12.0, r.cy(), r.w - 24.0);
    if ui.i.pressed {
        f.focus = h.over;
        if h.over {
            f.caret = caret_at(ui, &f.text, 14.0, ui.i.x - r.x - 12.0 + shift);
            f.anchor = f.caret;
        }
    }
}

/// The small windows: choosing a playlist, naming one, credits, listening together.
fn sheet(app: &mut App, ui: &mut Ui, w: f32, h: f32) {
    let out = app.sheet.is_none();
    let Some(what) = app.sheet.clone().or_else(|| app.sheet_was.take()) else { return };
    let new = std::mem::take(&mut app.sheet_new);
    let seen = if new { ui.appear(id("sheet in"), true) } else { ui.ease(id("sheet in"), !out as u8 as f32, 22.0) };
    if out && seen < 0.02 {
        return;
    }
    let keys = if out { std::mem::take(&mut ui.i.keys) } else { vec![] };
    ui.ghost = out;
    app.sheet_was = Some(what.clone());
    if seen < 1.0 {
        ui.g.fade(rect(0.0, 0.0, w, h), seen);
    }
    sheet_body(app, ui, w, h, what, new);
    if seen < 1.0 {
        ui.g.unfade();
    }
    if out {
        (ui.ghost, ui.i.keys) = (false, keys);
    }
}

fn sheet_body(app: &mut App, ui: &mut Ui, w: f32, h: f32, what: Sheet, new: bool) {
    if let Sheet::Pick(x, y, t) = &what {
        return pick(app, ui, (w, h), (*x, *y), t, new);
    }
    let credits = if let Sheet::Credits(t) = &what { app.credits.get(&t.uri).cloned() } else { None };
    let (sw, sh) = match &what {
        Sheet::Rename(_) => (480.0, 272.0),
        Sheet::New(_) | Sheet::Folder(_) | Sheet::RenameFolder(_) => (480.0, 212.0),
        Sheet::Delete(..) => (440.0, 184.0),
        Sheet::Credits(_) => (440.0, credits.as_ref().map_or(140.0, |c| 96.0 + c.len() as f32 * CREDIT).clamp(140.0, h - 120.0)),
        _ => (460.0, if let Some(j) = &app.jam { 232.0 + j.people.len() as f32 * 28.0 } else { 252.0 }),
    };
    let all = rect(0.0, 0.0, w, h);
    ui.cover(all);
    ui.g.fill(all, BLACK.a(0.6));
    let r = Rect::centered(w / 2.0, h / 2.0, sw, sh);
    ui.g.shadow(r, ui.look(10.0, 22.0), 48.0, 16.0, 0.5);
    ui.g.round(r, ui.look(10.0, 22.0), Color(0x282828, 1.0));
    let x = r.x + 24.0;
    let iw = sw - 48.0;
    let title = match &what {
        Sheet::Rename(_) => "Edit details",
        Sheet::New(_) => "New playlist",
        Sheet::Folder(_) => "New folder",
        Sheet::RenameFolder(_) => "Rename this folder",
        Sheet::Delete(..) => "Delete this playlist?",
        Sheet::Credits(_) => "Credits",
        _ => "Listen together",
    };
    ui.g.text(title, 22.0, W::Bold, x, r.y + 36.0, iw - 40.0, WHITE);
    if ui.icon_btn(id("sheet x"), "close", r.right() - 32.0, r.y + 36.0, 14.0, SUB, "").click {
        app.acts.push(Act::Close);
    }
    let foot = r.bottom() - 40.0;
    let enter = ui.i.keys.contains(&Key::Enter);
    match &what {
        Sheet::Rename(_) | Sheet::New(_) | Sheet::Folder(_) | Sheet::RenameFolder(_) => {
            text_box(ui, &mut app.box_a, id("box a"), rect(x, r.y + 72.0, iw, 44.0), "Name");
            if matches!(what, Sheet::Rename(_)) {
                text_box(ui, &mut app.box_b, id("box b"), rect(x, r.y + 132.0, iw, 44.0), "Description (optional)");
            }
            let name = app.box_a.text.trim().to_owned();
            let bw = ui.g.width("Save", 14.0, W::Bold) + 24.0;
            let go = ui.chip(id("save"), "Save", r.right() - 24.0 - bw, foot, !name.is_empty(), None, true).0.click;
            if (go || enter) && !name.is_empty() {
                app.acts.push(match &what {
                    Sheet::New(t) => Act::Create(name, t.clone()),
                    Sheet::Folder(first) => Act::Folder(FolderEdit::New(format!("folder:{:016x}", id((&name, crate::app::unix_now()))), name, first.clone())),
                    Sheet::RenameFolder(f) => Act::Folder(FolderEdit::Rename(f.clone(), name)),
                    Sheet::Rename(u) => Act::Describe(u.clone(), name, app.box_b.text.trim().to_owned()),
                    _ => Act::Close,
                });
            }
        }
        Sheet::Delete(uri, name) => {
            let t = ui.g.block(&format!("\"{name}\" disappears from your library on all your devices."), 14.0, W::Regular, iw, 2);
            ui.g.draw_block(&t, x, r.y + 68.0, SUB);
            let (d, c) = (ui.g.width("Delete", 14.0, W::Bold) + 24.0, ui.g.width("Keep it", 14.0, W::Bold) + 24.0);
            if ui.chip(id("no"), "Keep it", r.right() - 32.0 - d - c, foot, false, None, true).0.click {
                app.acts.push(Act::Close);
            }
            if ui.chip(id("yes"), "Delete", r.right() - 24.0 - d, foot, true, None, true).0.click {
                app.acts.extend([Act::Close, Act::Keep(uri.clone(), false)]);
                if *app.route() == Route::Page(uri.clone()) {
                    app.acts.push(Act::Go(Route::Home));
                }
            }
        }
        Sheet::Credits(t) => {
            let view = rect(r.x, r.y + 68.0, sw, sh - 84.0);
            match credits {
                None => drop(ui.g.text("Getting them...", 14.0, W::Regular, x, view.y + 24.0, iw, SUB)),
                Some(c) if c.is_empty() => drop(ui.g.text("Nobody is listed for this song.", 14.0, W::Regular, x, view.y + 24.0, iw, SUB)),
                Some(c) => {
                    ui.push(view);
                    let key = id(("credits", &t.uri));
                    let content = c.len() as f32 * CREDIT;
                    let y = view.y - ui.scroll(key, view, content);
                    for (i, c) in c.iter().enumerate() {
                        credit_row(app, ui, c, x, y + i as f32 * CREDIT + 24.0, iw);
                    }
                    ui.scrollbar(key, view, content);
                    ui.pop();
                }
            }
        }
        _ => {
            if let Some(j) = app.jam.clone() {
                let t = ui.g.block("Send this link to friends. It opens in the normal Spotify app too, and everyone in the Jam shares one queue.", 14.0, W::Regular, iw, 0);
                ui.g.draw_block(&t, x, r.y + 64.0, SUB);
                let b = rect(x, r.y + 116.0, iw, 40.0);
                ui.g.round(b, 4.0, Color(0x3e3e3e, 1.0));
                ui.g.text(&j.link, 13.0, W::Regular, x + 12.0, b.cy(), iw - 24.0, WHITE);
                for (i, p) in j.people.iter().enumerate() {
                    let cy = b.bottom() + 22.0 + i as f32 * 28.0;
                    ui.g.icon("person", Rect::centered(x + 8.0, cy, 16.0, 16.0), SUB);
                    ui.g.text(p, 14.0, W::Regular, x + 28.0, cy, iw - 28.0, WHITE);
                }
                let cw = ui.g.width("Copy link", 14.0, W::Bold) + 24.0;
                if ui.chip(id("jam copy"), "Copy link", r.right() - 24.0 - cw, foot, true, None, true).0.click {
                    app.acts.push(Act::Copy(j.link.clone()));
                }
                if ui.chip(id("jam end"), if j.mine { "End it" } else { "Leave" }, x, foot, false, None, true).0.click {
                    app.acts.push(Act::EndJam);
                }
            } else {
                let t = ui.g.block("Start a Jam and friends can join with a link, also from the normal Spotify app. Or paste a link somebody sent you.", 14.0, W::Regular, iw, 0);
                ui.g.draw_block(&t, x, r.y + 64.0, SUB);
                let jw = ui.g.width("Join", 14.0, W::Bold) + 24.0;
                text_box(ui, &mut app.box_a, id("jam link"), rect(x, r.y + 120.0, iw - jw - 12.0, 44.0), "Link to a Jam");
                let link = app.box_a.text.trim().to_owned();
                let go = ui.chip(id("jam join"), "Join", r.right() - 24.0 - jw, r.y + 142.0, !link.is_empty(), None, true).0.click;
                if (go || enter) && !link.is_empty() {
                    app.acts.push(Act::JoinJam(link));
                }
                let bw = ui.g.width("Start a Jam", 14.0, W::Bold) + 24.0;
                if ui.chip(id("jam go"), "Start a Jam", r.right() - 24.0 - bw, foot, true, None, true).0.click {
                    app.acts.push(Act::Jam(true));
                }
            }
        }
    }
    ui.top = false;
    if ui.i.keys.contains(&Key::Esc) || (ui.i.pressed && !r.has(ui.i.x, ui.i.y) && !new) {
        app.acts.push(Act::Close);
    }
}

/// The playlists a song can go to, next to the button that asked.
fn pick(app: &mut App, ui: &mut Ui, (w, h): (f32, f32), (x, y): (f32, f32), t: &[Arc<Track>], new: bool) {
    let q = app.box_a.text.trim().to_lowercase();
    let mut lists = app.lib.items.iter().filter(|i| i.mine && i.kind == Kind::Playlist && i.title.to_lowercase().contains(&q)).cloned().collect::<Vec<_>>();
    if q.is_empty() {
        lists.insert(0, LibItem { uri: LIKED.into(), title: "Liked Songs".into(), kind: Kind::Liked, ..Default::default() });
    }
    let ph = (108.0 + lists.len().max(1) as f32 * 48.0 + 8.0).min(400.0);
    let below = y + 24.0 + ph < h - 8.0;
    let r = rect((x - 40.0).clamp(8.0, (w - 308.0).max(8.0)), if below { y + 20.0 } else { (y - 20.0 - ph).max(8.0) }, 300.0, ph);
    ui.cover(r);
    ui.g.shadow(r, 6.0, 24.0, 16.0, 0.5);
    ui.g.round(r, 6.0, Color(0x282828, 1.0));
    text_box(ui, &mut app.box_a, id("pick find"), rect(r.x + 8.0, r.y + 8.0, 284.0, 40.0), "Find a playlist");
    let nr = rect(r.x + 4.0, r.y + 54.0, 292.0, 44.0);
    let hit = ui.button(id("pick new"), nr);
    if hit.over {
        ui.g.round(nr, ui.look(4.0, 10.0), WHITE.a(0.10));
    }
    ui.g.icon("plus", Rect::centered(nr.x + 24.0, nr.cy(), 16.0, 16.0), SUB);
    ui.g.text("New playlist", 14.0, W::Regular, nr.x + 52.0, nr.cy(), 200.0, WHITE);
    if hit.click {
        app.acts.push(Act::Open(Sheet::New(t.to_vec())));
    }
    ui.g.fill(rect(r.x, r.y + 102.0, r.w, 1.0), WHITE.a(0.10));
    let view = rect(r.x, r.y + 104.0, r.w, ph - 108.0);
    ui.push(view);
    let key = id("pick list");
    let content = lists.len() as f32 * 48.0 + 4.0;
    let y0 = view.y - ui.scroll(key, view, content);
    for (i, l) in lists.iter().enumerate() {
        let rr = rect(r.x + 4.0, y0 + i as f32 * 48.0, 292.0, 48.0);
        if !ui.visible(rr) {
            continue;
        }
        let hit = ui.button(id(("pick", &l.uri)), rr);
        if hit.over {
            ui.g.round(rr, ui.look(4.0, 10.0), WHITE.a(0.10));
        }
        lib_cover(ui, l, rect(rr.x + 8.0, rr.y + 8.0, 32.0, 32.0), 1.0);
        ui.g.text(&l.title, 14.0, W::Regular, rr.x + 52.0, rr.cy(), 196.0, WHITE);
        let has = |t: &Arc<Track>| if l.kind == Kind::Liked { app.liked.contains(&t.uri) } else { matches!(app.pages.get(&l.uri), Some(Page::List(p)) if p.tracks.iter().any(|x| x.uri == t.uri)) };
        let inside = !t.is_empty() && t.iter().all(has);
        if inside {
            ui.g.icon("check_bg", Rect::centered(rr.right() - 20.0, rr.cy(), 16.0, 16.0), RUST);
            ui.g.icon("check", Rect::centered(rr.right() - 20.0, rr.cy(), 16.0, 16.0), BLACK);
        }
        if hit.click {
            app.acts.push(Act::Close);
            match (l.kind, inside) {
                (Kind::Liked, _) => app.acts.push(Act::LikeAll(t.to_vec(), !inside)),
                _ if inside => app.acts.push(Act::TakeFrom(l.uri.clone(), t.to_vec())),
                _ => app.acts.push(Act::AddTo(l.uri.clone(), t.to_vec())),
            }
        }
    }
    if lists.is_empty() {
        ui.g.text("No playlist of yours has that name", 14.0, W::Regular, r.x + 16.0, view.y + 24.0, 270.0, SUB);
    }
    ui.scrollbar(key, view, content);
    ui.pop();
    ui.top = false;
    if ui.i.keys.contains(&Key::Esc) || (ui.i.pressed && !r.has(ui.i.x, ui.i.y) && !new) {
        app.acts.push(Act::Close);
    }
}


fn menu(app: &mut App, ui: &mut Ui, w: f32, h: f32) {
    let out = app.menu.is_none();
    let Some(m) = app.menu.take().or_else(|| app.menu_was.take()) else { return };
    let seen = if m.fresh { ui.appear(id("menu in"), true) } else { ui.ease(id("menu in"), !out as u8 as f32, 22.0) };
    if out && seen < 0.02 {
        return;
    }
    ui.ghost = out;
    if !out {
        ui.hush(); // the button that opened it would cover it with its tip
    }
    // every font in the list is written in itself
    let face = |ui: &mut Ui, i: &(String, &'static str, Act)| match &i.2 {
        Act::Font(false, _) => (ui.g.show_face(&i.0), 17.0),
        Act::Font(true, f) if !f.is_empty() => (ui.g.show_face(f), 17.0),
        _ => (W::Regular, 14.0),
    };
    let lead = if m.items.iter().any(|i| !i.1.is_empty()) { 40.0 } else { 12.0 }; // some menus have no icons
    let mw = m.items.iter().map(|i| { let (f, s) = face(ui, i); ui.g.width(&i.0, s, f) }).fold(148.0, f32::max) + lead + 36.0;
    let tall = |a: &Act| if matches!(a, Act::Line) { 9.0 } else { 40.0 };
    let full = m.items.iter().map(|i| tall(&i.2)).sum::<f32>() + 8.0;
    // a long one scrolls, in the larger space above or below
    let mh = full.min((h - m.y).max(m.y) - 8.0).min(if m.items.len() > 16 { 408.0 } else { h });
    // it settles into its place from the side of the button
    let up = m.y + mh > h - 8.0;
    let slide = (1.0 - seen) * if up { 8.0 } else { -8.0 };
    let r = rect(m.x.clamp(8.0, (w - mw - 8.0).max(8.0)), if up { (m.y - mh).max(8.0) } else { m.y } + slide, mw, mh);
    ui.cover(r);
    let key = id("menu");
    if m.fresh {
        // opens with the chosen entry in sight
        let at = m.items.iter().position(|i| i.1 == "tick").unwrap_or(0) as f32 * 40.0;
        ui.scroll_to(key, (at - mh / 2.0).clamp(0.0, full - mh));
    }
    if seen < 1.0 {
        ui.g.fade(r.grow(48.0), seen);
    }
    ui.g.shadow(r, ui.look(4.0, 14.0), 24.0, 16.0, 0.5);
    ui.g.round(r, ui.look(4.0, 14.0), Color(0x282828, 1.0));
    let mut done = false;
    ui.push(r);
    let mut my = r.y + 4.0 - ui.scroll(key, r, full);
    for (i, entry) in m.items.iter().enumerate() {
        let (label, icon, act) = entry;
        let rr = rect(r.x + 4.0, my, mw - 8.0, tall(act));
        my = rr.bottom();
        if !ui.visible(rr) {
            continue;
        }
        if matches!(act, Act::Line) {
            ui.g.fill(rect(rr.x, rr.cy() - 0.5, rr.w, 1.0), WHITE.a(0.10));
            continue;
        }
        let hit = ui.button(id(("menu", i)), rr);
        if hit.over {
            ui.g.round(rr, ui.look(2.0, 10.0), Color(0xffffff, 0.10));
            if let Act::Go(Route::Page(u)) = act {
                app.fetch(u);
            }
        }
        let c = if hit.over { WHITE } else { Color(0xffffff, 0.9) };
        if !icon.is_empty() {
            ui.g.icon(icon, rect(rr.x + 12.0, rr.cy() - 8.0, 16.0, 16.0), if hit.over { WHITE } else { SUB });
        }
        let (f, s) = face(ui, entry);
        ui.g.text(label, s, f, rr.x + lead, rr.cy(), mw, c);
        if matches!(act, Act::Web(_)) {
            ui.g.icon("out", rect(rr.right() - 28.0, rr.cy() - 8.0, 16.0, 16.0), c);
        }
        if hit.click {
            app.acts.push(act.clone());
            done = true;
        }
    }
    ui.scrollbar(key, r, full);
    ui.pop();
    if seen < 1.0 {
        ui.g.unfade();
    }
    ui.top = false;
    ui.ghost = false;
    if out {
        app.menu_was = Some(m);
        return;
    }
    done |= !m.fresh && (ui.i.pressed || ui.i.right) && !r.has(ui.i.x, ui.i.y);
    done |= ui.i.keys.contains(&Key::Esc);
    let m = Menu { fresh: false, ..m };
    if done {
        ui.more = true;
        app.shut = m.by;
        app.menu_was = Some(m);
    } else {
        app.menu = Some(m);
    }
}

fn toast(app: &mut App, ui: &mut Ui, w: f32, h: f32) {
    let Some((s, at)) = app.toast.clone() else { return };
    let t = at.elapsed().as_secs_f32();
    if t > 2.6 {
        app.toast = None;
        return;
    }
    let a = (t / 0.12).min((2.6 - t) / 0.25).clamp(0.0, 1.0);
    ui.more = true;
    let tw = ui.g.width(&s, 14.0, W::Regular) + 32.0;
    let r = rect((w - tw) / 2.0, h - BAR - 64.0, tw, 44.0);
    ui.g.shadow(r, 8.0, 24.0, 8.0, 0.5 * a);
    ui.g.round(r, 8.0, WHITE.a(a));
    ui.g.text(&s, 14.0, W::Regular, r.x + 16.0, r.cy(), tw, BLACK.a(a));
}

fn login(app: &mut App, ui: &mut Ui, w: f32, h: f32) {
    let (cx, cy) = (w / 2.0, h / 2.0);
    ui.g.fill(rect(0.0, 0.0, w, h), BASE);
    ui.g.text_mid("Rustify", 48.0, W::Black, cx, cy - 92.0, WHITE);
    ui.g.text_mid("Your Spotify Premium account, in a light player.", 16.0, W::Regular, cx, cy - 44.0, SUB);
    let r = Rect::centered(cx, cy + 20.0, 280.0, 48.0);
    let hit = ui.button(id("login"), r);
    ui.g.round(r, 24.0, if hit.over { Color(0xff9560, 1.0) } else { RUST });
    ui.g.text_mid(if app.waiting_login { "Open the login page again" } else { "Log in with Spotify" }, 16.0, W::Bold, cx, r.cy(), BLACK);
    let note = if app.waiting_login { "Finish logging in in your browser. Rustify continues by itself." } else { "Opens Spotify's own login page in your browser. Rustify never sees your password." };
    ui.g.text_mid(note, 14.0, W::Regular, cx, cy + 72.0, SUB);
    if hit.click {
        app.acts.push(Act::Login);
    }
    toast(app, ui, w, h);
}
