//! The new look: soft shapes, a floating player, and the stage, a large view of the song that moves with the music.
use super::*;
use crate::pulse;
use std::f32::consts::TAU;

const HEAD: f32 = 56.0;
const PLAYER: f32 = 72.0;
const ROW: f32 = 42.0;

pub fn draw(app: &mut App, ui: &mut Ui, w: f32, h: f32) -> Vec<Rect> {
    let all = rect(0.0, 0.0, w, h);
    let has = app.p.cur.is_some();
    let on = has && (app.stage || app.full);
    let k = ui.ease(id("stage in"), on as u8 as f32, 6.0);
    let mut hot = vec![];
    if k < 1.0 {
        ui.hole = on.then_some(all);
        hot = shell(app, ui, w, h);
    }
    if k > 0.0 && has {
        ui.hole = (!on).then_some(all);
        if k < 1.0 {
            // it grows out of the player's cover, turning, until even the dents of the shape are outside the window
            let (x, y) = app.stage_from;
            let far = (x.max(w - x)).hypot(y.max(h - y)) / 0.62;
            ui.g.mask(Form::Flower, x, y, far * k * k + 30.0 * k, (1.0 - k) * 2.6);
        }
        let over = stage(app, ui, w, h);
        if k < 1.0 {
            ui.g.unfade();
        }
        if on {
            hot = over;
        }
    }
    ui.hole = None;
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

// ---------- the main window ----------

fn shell(app: &mut App, ui: &mut Ui, w: f32, h: f32) -> Vec<Rect> {
    let shut = ui.hole;
    let strip = if news(app).is_some() { 48.0 } else { 0.0 };
    let (lib_w, unfold, right_w, slide) = widths(app, ui, w - 2.0 * GAP);
    let nav = rect(GAP, GAP, 72.0 + (lib_w - 72.0) * unfold, h - 2.0 * GAP);
    let right_x = w - if right_w > 0.0 { (right_w + GAP) * slide } else { 0.0 };
    let main = rect(nav.right() + GAP, HEAD + strip, right_x - 2.0 * GAP - nav.right(), h - HEAD - GAP - strip);
    app.panels = (nav.right(), right_x);

    let mut hot = vec![];
    ui.push(nav);
    side(app, ui, rect(nav.x, nav.y, lib_w, nav.h), if lib_w > 72.0 { unfold } else { 0.0 }, &mut hot);
    ui.pop();

    ui.g.round(main, 8.0, BASE);
    let has = app.p.cur.is_some();
    let up = ui.ease(id("player in"), has as u8 as f32, 10.0);
    let bar = rect(main.x + 12.0, main.bottom() - 12.0 - PLAYER + (PLAYER + 12.0) * (1.0 - up), main.w - 24.0, PLAYER);
    if has {
        ui.foot = PLAYER + 16.0;
        ui.hole = shut.or(Some(bar));
    }
    main_view(app, ui, main);
    (ui.foot, ui.hole) = (0.0, shut);
    ui.push(main);
    player(app, ui, bar);
    ui.pop();
    ui.g.corners(main, 8.0, BLACK);

    if right_w > 0.0 {
        let r = rect(right_x, main.y, right_w, main.h);
        match app.right_was {
            2 => queue(app, ui, r, false),
            3 => friends(app, ui, r),
            4 => words_panel(app, ui, r),
            _ => now_playing(app, ui, r),
        }
        resizer(app, ui, rect(main.right(), main.y, GAP, main.h), 1);
    }
    if lib_w > 72.0 {
        resizer(app, ui, rect(nav.right(), main.y, GAP, main.h), 0);
    }
    top(app, ui, w, main.x, &mut hot);
    if strip > 0.0 {
        banner(app, ui, rect(main.x, HEAD, w - GAP - main.x, strip - GAP));
    }
    hot
}

/// Back and forward, the search and the window's buttons.
fn top(app: &mut App, ui: &mut Ui, w: f32, x: f32, hot: &mut Vec<Rect>) {
    let cy = HEAD / 2.0;
    for (i, (icon, on, act, tip)) in [("back", app.here > 0, Act::Back, "Go back"), ("fwd", app.here + 1 < app.history.len(), Act::Forward, "Go forward")].into_iter().enumerate() {
        let bx = x + 18.0 + i as f32 * 36.0;
        if ui.icon_btn(id(icon), icon, bx, cy, 16.0, if on { SUB } else { WHITE.a(0.2) }, tip).click && on {
            app.acts.push(act);
        }
        hot.push(Rect::centered(bx, cy, 36.0, 36.0));
    }
    let (from, to) = (x + 84.0, w - 134.4 - 16.0);
    let sw = (to - from).clamp(120.0, 340.0);
    let s = rect(((x + w - sw) / 2.0).min(to - sw).max(from), cy - 18.0, sw, 36.0);
    search_box(app, ui, s);
    hot.push(s);
    hot.extend(caption(app, ui, w, 40.0));
    if app.drop_open && app.field.focus {
        search_drop(app, ui, s);
    }
}

/// The name, the places, the library and the account. `wide` goes from 1 to 0 while it folds to icons, and fewer of them.
fn side(app: &mut App, ui: &mut Ui, r: Rect, wide: f32, hot: &mut Vec<Rect>) {
    let open = r.w > 72.0;
    let logo = rect(r.x + 4.0, r.y, if open { 130.0 } else { r.w - 8.0 }, 40.0);
    let h = ui.button(id("app menu"), logo);
    let (lx, ly) = (r.x + 36.0, logo.cy());
    let t = ui.ease(id("logo"), h.over as u8 as f32, 12.0);
    ui.g.shape(Form::Sun, lx, ly, 15.0 + t, t * TAU / 8.0, RUST);
    for (i, tall) in [13.0, 8.5, 4.0].into_iter().enumerate() {
        ui.g.round(Rect::centered(lx - 4.3 + i as f32 * 4.6, ly, 3.0, tall), 1.5, BLACK);
    }
    if open {
        ui.g.text("Rustify", 18.0, W::Black, r.x + 60.0, ly, 100.0, WHITE);
    }
    if h.click && !spare::tap(app) {
        app.acts.push(Act::Menu(r.x, logo.bottom() + 4.0, app_menu(app)));
    }
    hot.push(logo);

    let mut y = r.y + 50.0;
    let at = app.route().clone();
    let places = [
        ("home", "Home", Route::Home, at == Route::Home),
        ("browse", "Browse", Route::Browse, matches!(at, Route::Browse | Route::Search(_))),
        ("chart", "Listening stats", Route::Stats(None), matches!(at, Route::Stats(_))),
    ];
    for (icon, name, to, on) in places {
        let b = rect(r.x + 4.0, y, r.w - 8.0, ROW - 4.0);
        let gone = if icon == "browse" { 1.0 - wide } else { 0.0 }; // folded, it's in the search field
        if gone >= 1.0 {
            continue;
        }
        let h = if gone > 0.0 { Hit::default() } else { ui.button(id(("place", icon)), b) };
        if gone > 0.0 {
            ui.g.fade(b, 1.0 - gone);
        }
        let k = ui.ease(id((icon, "place in")), if on { 0.13 } else if h.over { 0.07 } else { 0.0 }, 18.0);
        if k > 0.0 {
            ui.g.round(b, b.h / 2.0, WHITE.a(k));
        }
        let c = if on || h.over { WHITE } else { SUB };
        let icon = if on && icon == "home" { "home_on" } else { icon };
        ui.g.icon(icon, Rect::centered(r.x + 36.0, b.cy(), 20.0, 20.0), if on { RUST } else { c });
        if open {
            ui.g.text(name, 15.0, W::Bold, r.x + 60.0, b.cy(), b.w - 62.0, c);
        } else if h.over {
            ui.tip(id(("place", icon)), name, rect(b.right(), b.cy() + 6.0, 60.0, 0.0));
        }
        if h.click {
            app.acts.push(Act::Go(to));
        }
        if gone > 0.0 {
            ui.g.unfade();
        }
        hot.push(b);
        y += ROW * (1.0 - gone);
    }

    let me = rect(r.x, r.bottom() - 56.0, r.w, 56.0);
    library(app, ui, rect(r.x, y + 2.0, r.w, me.y - y - 8.0), wide);

    let h = ui.button(id("me"), if open { rect(me.x, me.y, me.w - 84.0, me.h) } else { me });
    ui.g.round(me, 8.0, if h.over { RAISED } else { BASE });
    let f = Rect::centered(me.x + 36.0, me.cy(), 34.0, 34.0);
    if app.lib.face.is_empty() {
        ui.g.shape(Form::Sun, f.cx(), f.cy(), 18.0, 0.0, Color(0x535353, 1.0));
        let who = app.lib.user.chars().next().unwrap_or('R').to_uppercase().to_string();
        ui.g.text_mid(&who, 14.0, W::Bold, f.cx(), f.cy(), WHITE);
    } else {
        ui.shaped(&app.lib.face.clone(), Form::Sun, (f.cx(), f.cy(), 19.0), 0.0, 1.0);
    }
    if h.click {
        app.acts.push(me_menu(app, me.x, me.y - 262.0));
    }
    if open {
        ui.g.text(&app.lib.user.clone(), 14.0, W::Bold, me.x + 62.0, me.cy(), me.w - 152.0, WHITE);
        let on = app.set.right == 3;
        if ui.icon_btn(id("friends"), "people", me.right() - 26.0, me.cy(), 18.0, if on { RUST } else { SUB }, "Friend activity").click {
            app.acts.push(Act::Right(3));
        }
        let on = matches!(&at, Route::Page(u) if u == NEW);
        if app.signed_in && ui.icon_btn(id("new releases"), "bell", me.right() - 62.0, me.cy(), 17.0, if on { RUST } else { SUB }, "New releases").click {
            app.acts.push(Act::Go(Route::Page(NEW.into())));
        }
    }
}

/// The player, floating over the page.
fn player(app: &mut App, ui: &mut Ui, r: Rect) {
    let Some(t) = app.p.cur.clone() else { return };
    let cy = r.cy();
    let tint = tone(app, &t.cover, Kind::Playlist);
    let past = app.swap.old.as_ref().map_or(tint, |o| tone(app, &o.cover, Kind::Playlist));
    ui.g.shadow(r, r.h / 2.0, 24.0, 6.0, 0.5);
    ui.g.round(r, r.h / 2.0, past.mix(tint, app.swap.text).mix(Color(0x1d1d1d, 1.0), 0.78));

    let wide = r.w >= 820.0;
    let mid = r.x + if wide { 122.0 } else { 78.0 };
    transport(app, ui, mid, cy, wide);
    let c = rect(mid + if wide { 114.0 } else { 74.0 }, cy - 26.0, 52.0, 52.0);
    let h = ui.button(id("bar cover"), c);
    app.stage_from = (c.cx(), c.cy());
    swap_cover(app, ui, "bar cover", &t, c, 10.0);
    let k = ui.ease(id("bar cover up"), h.over as u8 as f32, 18.0);
    if k > 0.0 {
        ui.g.round(c, 10.0, BLACK.a(0.55 * k));
        ui.g.icon("fold", Rect::centered(c.cx(), c.cy(), 20.0, 20.0), WHITE.a(k));
        ui.tip(id("bar cover"), "Open the stage", c);
    }
    if h.click {
        app.acts.push(Act::Stage);
    }

    // the right end
    let mut x = r.right() - 26.0;
    let mut btn = |app: &mut App, ui: &mut Ui, name: &'static str, on: bool, tip: &str, act: Act| {
        if ui.icon_btn(id(("bar", name)), name, x, cy, 16.0, if on { RUST } else { SUB }, tip).click {
            app.acts.push(act);
        }
        x -= 33.0;
        x
    };
    if wide {
        btn(app, ui, "full", false, "Enter full screen", Act::Full);
        btn(app, ui, "mini", false, "Open the mini player", Act::Mini);
        btn(app, ui, "panel", app.set.right == 1, "Now playing view", Act::Right(1));
    }
    if r.w >= 480.0 {
        btn(app, ui, "queue", app.set.right == 2, "Queue", Act::Right(2));
    }
    let mut end = btn(app, ui, "mic", app.set.right == 4, "Lyrics", Act::Right(4));
    if r.w >= 660.0 {
        volume(app, ui, rect(end - 114.0, cy - 2.0, 88.0, 4.0), r);
        end -= 162.0;
    } else if r.w >= 480.0 {
        mute(app, ui, end, cy);
        end -= 33.0;
    }

    // name and time in between
    let tx = c.right() + 14.0;
    let tw = end - 32.0 - tx;
    if tw < 60.0 {
        return;
    }
    let ny = cy - 13.0;
    let nw = tw;
    let (old, a, dy) = swap_names(app);
    if let Some((o, a)) = old {
        ui.g.text(&o.title, 14.0, W::Bold, tx, ny, nw, WHITE.a(a));
    }
    let (th, w) = ui.link(id("bar title"), &t.title, 14.0, W::Bold, tx, ny + dy, nw, WHITE.a(a));
    if th.click {
        app.acts.push(Act::Go(Route::Page(t.album.uri.clone())));
    }
    if nw - w > 40.0 {
        artist_links(app, ui, id("bar artists"), &t, 13.0, tx + w + 9.0, ny + 0.5 + dy, nw - w - 9.0, SUB.a(a));
    }
    save_btn(app, ui, id("bar like"), tx + tw + 22.0, cy, 18.0, &t, true);
    let times = tw > 190.0;
    let line = if times { rect(tx + 42.0, cy + 13.0, tw - 84.0, 4.0) } else { rect(tx, cy + 13.0, tw, 4.0) };
    if let Some((shown, len)) = seek(app, ui, line).filter(|_| times) {
        ui.g.text(&clock(shown), 12.0, W::Regular, tx, line.cy(), 40.0, SUB);
        ui.g.text_right(&clock(len), 12.0, W::Regular, tx + tw, line.cy(), SUB);
    }
}

/// The lyrics as a panel beside the page.
pub fn words_panel(app: &mut App, ui: &mut Ui, r: Rect) {
    ui.g.round(r, 8.0, BASE);
    let song = app.p.cur.clone();
    let (f, old) = song.as_ref().map_or((1.0, None), |t| turned(app, ui, t));
    ui.push(r);
    if let Some(t) = &song {
        behind(app, ui, r, t, true);
    }
    ui.g.text("Lyrics", 16.0, W::Bold, r.x + 20.0, r.y + 32.0, 200.0, WHITE);
    if ui.icon_btn(id("close words"), "close", r.right() - 28.0, r.y + 32.0, 16.0, SUB, "Close").click {
        app.acts.push(Act::Right(4));
    }
    if let Some(t) = song {
        let v = rect(r.x, r.y + 58.0, r.w, r.h - 58.0);
        ui.push(v);
        words(app, ui, v, rect(v.x + 26.0, v.y, v.w - 46.0, v.h), &t, old.as_ref(), f);
        ui.pop();
    } else {
        ui.g.text_mid("Play a song to read along", 14.0, W::Bold, r.cx(), r.cy(), SUB);
    }
    ui.pop();
    ui.g.corners(r, 8.0, BLACK);
}

// ---------- sliders ----------

fn track(ui: &mut Ui, r: Rect, x: f32, hot: bool) {
    let cy = r.cy();
    if x + 6.0 < r.right() {
        ui.g.round(rect(x + 6.0, cy - 2.0, r.right() - x - 6.0, 4.0), 2.0, WHITE.a(0.18));
    }
    let tall = ui.ease(id(("tick", r.y as i32, r.w as i32)), if hot { 18.0 } else { 14.0 }, 20.0);
    ui.g.round(Rect::centered(x, cy, 4.0, tall), 2.0, WHITE);
}

pub fn slider(ui: &mut Ui, r: Rect, f: f32, hot: bool) {
    let x = r.x + r.w * f;
    if x - 6.0 > r.x {
        ui.g.round(rect(r.x, r.cy() - 2.0, x - 6.0 - r.x, 4.0), 2.0, RUST);
    }
    track(ui, r, x, hot);
}

/// The time as a wave that travels while the music plays and lies flat while it doesn't.
pub fn time_line(ui: &mut Ui, r: Rect, f: f32, hot: bool, playing: bool) {
    let x = r.x + r.w * f;
    // it moves for as long as it's there, so it sinks to rest instead of freezing
    let high = ui.ease(id("wave high"), if playing { 3.2 } else { 0.0 }, 5.0);
    let phase = ui.turning(id("wave"), 4.0, 2.4, high > 0.0);
    ui.g.wave(r.x, x - 6.0, r.cy(), high, -phase, 3.6, RUST);
    track(ui, r, x, hot);
}

// ---------- the top of a playlist or album ----------

fn pill(ui: &mut Ui, x: f32, cy: f32, s: &str) -> f32 {
    let w = ui.g.width(s, 13.0, W::Regular) + 24.0;
    ui.g.round(rect(x, cy - 15.0, w, 30.0), 15.0, WHITE.a(0.09));
    ui.g.text(s, 13.0, W::Regular, x + 12.0, cy, w, WHITE.a(0.85));
    w + 8.0
}

pub fn list_head(app: &mut App, ui: &mut Ui, r: Rect, l: &List, y: f32, cs: f32, tint: Color) {
    let p = pad(r.w);
    let high = 48.0 + cs + p + 110.0;
    ui.g.gradient(rect(r.x, y, r.w, high), &[(0.0, tint.mix(BASE, 0.5)), (1.0, BASE)]);
    let soft = tint.mix(WHITE, 0.3);
    let spin = ui.turning(id("shapes"), 210.0, 0.07, app.p.playing && app.set.shapes);
    ui.g.shape(Form::Flower, r.right() - 70.0, y + 70.0, 210.0, 0.3 + spin, soft.a(0.09));
    ui.g.shape(Form::Sun, r.right() - 330.0, y + cs + 40.0, 84.0, 0.2 - 2.0 * spin, soft.a(0.07));

    let c = rect(r.x + p, y + 48.0, cs, cs);
    ui.g.shadow(c, 12.0, 40.0, 8.0, 0.45);
    list_cover(app, ui, l, c);

    let tx = c.right() + p;
    let tw = r.right() - p - tx;
    let cy = c.bottom() - 15.0;
    let mut x = tx;
    if !l.owner.name.is_empty() {
        let face = !app.lib.face.is_empty() && l.owner.uri == app.lib.me;
        let lead = if face { 30.0 } else { 12.0 };
        let w = (ui.g.width(&l.owner.name, 13.0, W::Bold) + lead + 12.0).min(tw);
        let b = rect(x, cy - 15.0, w, 30.0);
        let h = ui.button(id("owner"), b);
        ui.g.round(b, 15.0, WHITE.a(if h.over { 0.18 } else { 0.09 }));
        if face {
            ui.pic(&app.lib.face.clone(), Rect::centered(x + 15.0, cy, 22.0, 22.0), 11.0, 1.0);
        }
        ui.g.text(&l.owner.name, 13.0, W::Bold, x + lead, cy, w - lead - 8.0, WHITE);
        if h.click && !l.owner.uri.is_empty() {
            app.acts.push(Act::Go(Route::Page(l.owner.uri.clone())));
        }
        x += w + 8.0;
    }
    let n = l.total.max(l.tracks.len());
    let mut info = vec![l.year.clone(), if n > 0 { songs(n) } else { String::new() }];
    if n > 0 && l.tracks.len() == n {
        info.push(long_time(l.tracks.iter().map(|t| t.ms as u64).sum()));
    }
    for s in info.iter().filter(|s| !s.is_empty()) {
        if x + ui.g.width(s, 13.0, W::Regular) + 24.0 <= tx + tw {
            x += pill(ui, x, cy, s);
        }
    }
    let mut b = c.bottom() - 40.0;
    if !l.desc.is_empty() && cs > 150.0 {
        ui.g.text(&l.desc, 14.0, W::Regular, tx, b - 9.0, tw, WHITE.a(0.7));
        b -= 24.0;
    }
    let hh = heading(ui, &l.title, tx, b, tw);
    let label = list_label(app, l).to_uppercase();
    let lw = ui.g.width(&label, 11.0, W::Bold) + 18.0;
    let ly = b - hh - 12.0;
    ui.g.round(rect(tx, ly - 10.0, lw, 20.0), 10.0, RUST);
    ui.g.text(&label, 11.0, W::Bold, tx + 9.0, ly, lw, BLACK);
}

// ---------- the stage ----------

/// Text around `cx` that ends in dots when it's too long.
fn mid_text(ui: &mut Ui, s: &str, size: f32, wt: W, cx: f32, cy: f32, maxw: f32, c: Color) {
    let w = ui.g.width(s, size, wt).min(maxw);
    ui.g.text(s, size, wt, cx - w / 2.0, cy, maxw + 1.0, c);
}

pub fn sleep_menu(app: &App, x: f32, y: f32) -> Act {
    let mut m: Vec<_> = [15, 30, 45, 60, 90].into_iter().map(|n| item(&format!("Pause in {n} minutes"), "moon", Act::Sleep(n))).collect();
    if let Some(t) = app.sleep {
        let left = t.saturating_duration_since(std::time::Instant::now()).as_secs().div_ceil(60);
        m.insert(0, line());
        m.insert(0, item(&format!("Turn off, {left} min left"), "close", Act::Sleep(0)));
    }
    Act::Menu(x, y, m)
}

pub const PULSES: [&str; 5] = ["Off", "Bars", "Wave", "Rays", "Cloud"];

fn stage(app: &mut App, ui: &mut Ui, w: f32, h: f32) -> Vec<Rect> {
    let Some(t) = app.p.cur.clone() else { return vec![] };
    let all = rect(0.0, 0.0, w, h);
    let (f, old) = turned(app, ui, &t);
    let out = 1.0 - (1.0 - f).powi(3);
    behind(app, ui, all, &t, true);
    let spin = ui.turning(id("shapes"), h * 0.3, 0.07, app.p.playing && app.set.shapes);
    ui.g.shape(Form::Flower, w * 0.06, h * 0.16, h * 0.36, 0.5 + spin, WHITE.a(0.025));
    ui.g.shape(Form::Cookie, w * 0.97, h * 0.9, h * 0.42, -spin, WHITE.a(0.025));
    ui.g.shape(Form::Sun, w * 0.62, h * 0.04, h * 0.16, 2.0 * spin, WHITE.a(0.02));

    // where everything stands
    let beside = app.set.stage;
    let roomy = w >= 800.0;
    let bare = !roomy && beside > 0; // no room for both: the lines or the queue instead of the cover
    let s = ui.ease(id("stage beside"), (roomy && beside > 0) as u8 as f32, 9.0);
    const BELOW: f32 = 204.0;
    let free = h - 64.0 - 20.0 - BELOW;
    let rad = (free / 2.5).min(w * 0.19).clamp(40.0, 270.0);
    let cx = w * (0.5 - 0.22 * s);
    let ccy = 64.0 + free / 2.0;
    let ty = if bare { h - 20.0 - BELOW } else { ccy + (rad * 1.25).min(free / 2.0) } + 22.0;
    let maxw = if roomy { (w * (0.9 - 0.46 * s)).min(620.0) } else { w - 48.0 };

    // what moves with the music. It sinks when the music stops, and then costs nothing
    let kind = app.set.pulse;
    let k = ui.ease(id("pulse"), (kind > 0 && app.p.playing) as u8 as f32, 5.0);
    if k > 0.0 {
        ui.wake_in(1.0 / 60.0);
        let b = follow(app, ui, k);
        let c = tone(app, &t.cover, Kind::Playlist).mix(WHITE, 0.42);
        let c = ui.hue(id("pulse hue"), c, 5.0);
        let turn = ui.turning(id("around"), rad, 0.12, app.p.playing);
        match kind {
            1 | 2 => floor(ui, w, h, &b, kind == 1, c),
            _ if !bare => around(ui, (cx, ccy, rad), &b, kind == 3, c, turn),
            _ => {}
        }
    }

    if !bare {
        let turn = ui.turning(id("cover"), rad, 0.08, app.p.playing && kind > 0);
        ui.g.shadow(Rect::centered(cx, ccy, rad * 1.94, rad * 1.94), rad, 60.0, 12.0, 0.45);
        match old.as_ref().filter(|o| o.cover != t.cover) {
            Some(o) => {
                ui.shaped(&o.cover, Form::Cookie, (cx, ccy, rad * (1.0 - 0.06 * out)), turn, 1.0);
                ui.shaped(&t.cover, Form::Cookie, (cx, ccy, rad * (0.94 + 0.06 * out)), turn, out);
            }
            None => ui.shaped(&t.cover, Form::Cookie, (cx, ccy, rad), turn, 1.0),
        }
    }

    // the song
    let (was, a, dy) = swap_names(app);
    if let Some((o, a)) = was {
        mid_text(ui, &o.title, 26.0, W::Bold, cx, ty, maxw, WHITE.a(a));
        mid_text(ui, &o.artist_line(), 16.0, W::Regular, cx, ty + 30.0, maxw, WHITE.a(0.65 * a));
    }
    mid_text(ui, &t.title, 26.0, W::Bold, cx, ty + dy, maxw, WHITE.a(a));
    let aw = ui.g.width(&t.artist_line(), 16.0, W::Regular).min(maxw);
    artist_links(app, ui, id("stage artists"), &t, 16.0, cx - aw / 2.0, ty + 30.0 + dy, aw + 2.0, WHITE.a(0.65 * a));
    let tw = maxw.min(420.0) - 96.0;
    let time = rect(cx - tw / 2.0, ty + 64.0, tw, 4.0);
    if let Some((shown, len)) = seek(app, ui, time) {
        ui.g.text_right(&clock(shown), 12.0, W::Regular, time.x - 12.0, time.cy(), WHITE.a(0.65));
        ui.g.text(&format!("\u{2212}{}", clock(len.saturating_sub(shown))), 12.0, W::Regular, time.right() + 12.0, time.cy(), 60.0, WHITE.a(0.65));
    }
    let by = ty + 112.0;
    let vol = rect(cx - 72.0, by + 44.0, 144.0, 4.0);
    volume(app, ui, vol, rect(vol.x, vol.y - 14.0, vol.w, 32.0));
    transport(app, ui, cx, by, true);
    save_btn(app, ui, id("stage like"), cx - 132.0, by, 18.0, &t, true);
    if ui.icon_btn(id("stage more"), "dots", cx + 132.0, by, 20.0, SUB, "More options").click {
        track_menu(app, &t, ui.i.x - 100.0, ui.i.y - 260.0, "");
    }

    // beside it
    let from = if bare { 32.0 } else { w * 0.28 + maxw.min(rad * 2.6) / 2.0 + 48.0 };
    let b = rect(from, 64.0, w - from - if bare { 32.0 } else { 56.0 }, if bare { ty - 34.0 - 64.0 } else { h - 84.0 });
    let seen = if bare { 1.0 } else { s };
    if beside > 0 && seen > 0.0 && b.h > 80.0 {
        if seen < 1.0 {
            ui.g.fade(all, seen);
        }
        ui.push(b.grow(24.0).inter(&all));
        if beside == 1 {
            words(app, ui, all, rect(b.x, b.y, b.w.min(860.0), b.h), &t, old.as_ref(), f);
        } else {
            queue(app, ui, rect(b.x, b.y + 8.0, b.w.min(560.0), b.h - 8.0), true);
        }
        ui.pop();
        if seen < 1.0 {
            ui.g.unfade();
        }
    }

    // the top: closing it, what stands beside the cover, sleep and what moves
    let mut hot = if app.full { vec![] } else { caption(app, ui, w, 40.0) };
    let shut = Rect::centered(34.0, 34.0, 40.0, 40.0);
    if ui.icon_btn(id("stage x"), "unfold", shut.cx(), shut.cy(), 20.0, SUB, "Close").click {
        app.acts.push(if app.full { Act::Full } else { Act::Stage });
    }
    hot.push(shut);
    let bar = Rect::centered(if roomy { w / 2.0 } else { 60.0 + 126.0 }, 34.0, 6.0 * 42.0, 40.0);
    ui.g.round(bar, 20.0, BLACK.a(0.28));
    let items = [
        ("disc", "Only the cover", beside == 0),
        ("mic", "Lyrics", beside == 1),
        ("queue", "Queue", beside == 2),
        ("moon", "Sleep timer", app.sleep.is_some()),
        ("tune", "Moves with the music", false),
        ("full", if app.full { "Exit full screen" } else { "Enter full screen" }, app.full),
    ];
    for (i, (icon, tip, on)) in items.into_iter().enumerate() {
        let x = bar.x + 21.0 + i as f32 * 42.0;
        let lit = ui.ease(id((icon, "stage on")), on as u8 as f32, 16.0);
        if lit > 0.0 {
            ui.g.round(Rect::centered(x, bar.cy(), 38.0, 32.0), 16.0, WHITE.a(0.18 * lit));
        }
        if ui.icon_btn(id(("stage", icon)), icon, x, bar.cy(), 17.0, if on { WHITE } else { WHITE.a(0.7) }, tip).click {
            app.acts.push(match i {
                0..=2 => Act::Beside(i as u8),
                3 => sleep_menu(app, x - 110.0, bar.bottom() + 8.0),
                4 => {
                    let mut m: Vec<_> = PULSES.iter().enumerate().map(|(i, s)| item(s, if i as u8 == kind { "tick" } else { "" }, Act::Pulse(i as u8))).collect();
                    m.extend([line(), item("Equalizer", "tune", Act::Part(1))]);
                    Act::Menu(x - 110.0, bar.bottom() + 8.0, m)
                }
                _ => Act::Full,
            });
        }
    }
    hot.push(bar);
    hot
}

/// The levels as a soft line: 0 is the first of them, `n - 1` the last.
fn smooth(x: f32, n: usize, level: impl Fn(usize) -> f32) -> f32 {
    let i = x as usize;
    let at = |k: isize| level((i as isize + k).clamp(0, n as isize - 1) as usize);
    let f = x.fract();
    // a cubic spline that has no corners and never swings past its points
    let w = [(1.0 - f).powi(3), 3.0 * f.powi(3) - 6.0 * f * f + 4.0, -3.0 * f.powi(3) + 3.0 * f * f + 3.0 * f + 1.0, f.powi(3)];
    (0..4).map(|k| w[k] * at(k as isize - 1)).sum::<f32>() / 6.0
}

/// Every level follows the music at its own speed, quickly up and slowly down, once per picture.
fn follow(app: &mut App, ui: &mut Ui, on: f32) -> [f32; pulse::N] {
    let to = if app.demo { pulse::made_up() } else { pulse::bands() };
    let dt = ui.span.min(0.1);
    for (b, t) in app.bands.iter_mut().zip(to) {
        *b += (t - *b) * (1.0 - (-dt * if t > *b { 20.0 } else { 6.0 }).exp());
    }
    app.bands.map(|b| b * on)
}

/// Along the bottom, the low notes in the middle.
fn floor(ui: &mut Ui, w: f32, h: f32, b: &[f32; pulse::N], bars: bool, c: Color) {
    let high = h * 0.13;
    let n = 2 * pulse::N;
    let level = |i: usize| b[if i < pulse::N { pulse::N - 1 - i } else { i - pulse::N }];
    let (top, foot) = ((h - high, c.a(0.5)), (h, c.a(0.18)));
    if bars {
        let step = w / n as f32;
        let wide = step * 0.5;
        let all: Vec<_> = (0..n).map(|i| [((i as f32 + 0.5) * step, h + wide), ((i as f32 + 0.5) * step, h - 2.0 - level(i) * high)]).collect();
        ui.g.sticks(&all, wide, top, foot);
    } else {
        const M: usize = 14;
        // fewer, broader hills than there are levels
        let hill = |i: usize| (0..n).filter(|k| k * M / n == i).map(level).sum::<f32>() / (n as f32 / M as f32);
        let hills: [f32; M] = std::array::from_fn(hill);
        for (k, a) in [(1.25, 0.5), (0.75, 0.8)] {
            let mut pts = vec![(-2.0, h + 2.0)];
            pts.extend((0..=120).map(|i| i as f32 / 120.0).map(|x| (x * (w + 4.0) - 2.0, h - 4.0 - smooth(x * (M - 1) as f32, M, |i| hills[i]) * high * k)));
            pts.push((w + 2.0, h + 2.0));
            ui.g.blob_fade(&pts, (top.0, top.1.a(a)), (foot.0, foot.1.a(a)));
        }
    }
}

/// Around the cover. The levels go round it three times, there and back, so no side is louder than another, and all of it turns slowly.
fn around(ui: &mut Ui, (cx, cy, rad): (f32, f32, f32), b: &[f32; pulse::N], rays: bool, c: Color, turn: f32) {
    const M: usize = 9;
    let part: [f32; M] = std::array::from_fn(|i| {
        let (from, to) = (i * pulse::N / M, (i + 1) * pulse::N / M);
        b[from..to].iter().sum::<f32>() / (to - from) as f32
    });
    let level = |x: f32| {
        let x = (x * 3.0).fract();
        smooth((1.0 - (2.0 * x - 1.0).abs()) * (M - 1) as f32, M, |i| part[i])
    };
    let at = |x: f32, r: f32| {
        let (s, co) = (x * TAU + turn).sin_cos();
        (cx + r * co, cy + r * s)
    };
    let (top, foot) = (c.mix(WHITE, 0.35), c);
    let far = rad * 1.3;
    if rays {
        const N: usize = 90;
        let all: Vec<_> = (0..N).map(|i| i as f32 / N as f32).map(|x| [at(x, rad * 1.05), at(x, rad * (1.08 + 0.24 * level(x)))]).collect();
        ui.g.sticks(&all, (rad * 0.026).max(2.0), (cy - far, top.a(0.85)), (cy + far, foot.a(0.6)));
    } else {
        for (k, a) in [(0.34, 0.22), (0.2, 0.75)] {
            let pts: Vec<_> = (0..216).map(|i| i as f32 / 216.0).map(|x| at(x, rad * (1.03 + k * level(x)))).collect();
            ui.g.blob_fade(&pts, (cy - far, top.a(a)), (cy + far, foot.a(a * 0.75)));
        }
    }
}


