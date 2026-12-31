//! What covers the window while an update takes over. The old copy closes it over its own picture and keeps it up until the
//! new one has drawn the very same thing on top. The new one finishes the ring and opens it again, so the window never goes away.
use super::*;
use crate::app::{Fold, Veil};
use std::f32::consts::TAU;

const CLOSE: f32 = 0.45;
/// So long the new copy keeps the old one's picture, which leaves while it does.
const STAY: f32 = 0.5;
const DONE: f32 = 1.25;
const OPEN: f32 = 0.5;

fn part(t: f32, from: f32, long: f32) -> f32 {
    ((t - from) / long).clamp(0.0, 1.0)
}

/// Quick at first and gently to a stop.
fn out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// How much of the window it covers.
pub fn shut(v: &Veil, t: f32, still: bool) -> f32 {
    match v.fold {
        _ if still && v.fold == Fold::Opening => 0.0,
        Fold::Closing if !still => out(part(t, 0.0, CLOSE)),
        Fold::Opening => 1.0 - out(part(t, 0.0, OPEN)),
        _ => 1.0,
    }
}

/// Moves on to what comes next. Ok to call with every frame.
pub fn step(app: &mut App, ui: &mut Ui) {
    let (still, playing, volume) = (app.set.still, app.p.playing, app.set.volume);
    let Some(v) = &mut app.veil else { return };
    let t = v.since.elapsed().as_secs_f32();
    let quiet = (v.fold == Fold::Closing && playing).then(|| volume * (1.0 - part(t, 0.0, CLOSE)));
    let next = match v.fold {
        Fold::Closing if still || t >= CLOSE => Fold::Waiting,
        Fold::Arrived if t >= STAY => Fold::Done,
        Fold::Done if t >= DONE => Fold::Opening,
        Fold::Opening if still || t >= OPEN => {
            app.veil = None;
            ui.more = true;
            return;
        }
        _ => {
            if let Some(q) = quiet {
                app.send(crate::backend::Cmd::Volume(q)); // the music fades with the picture; the setting stays
            }
            return;
        }
    };
    (v.fold, v.since) = (next, std::time::Instant::now());
    if next == Fold::Waiting {
        app.win.push(Act::HandOver);
    }
}

pub fn draw(app: &App, ui: &mut Ui, w: f32, h: f32) {
    let Some(v) = &app.veil else { return };
    let (t, still) = (v.since.elapsed().as_secs_f32(), app.set.still);
    let a = shut(v, t, still);
    ui.g.gradient(rect(0.0, 0.0, w, h), &[(0.0, RUST.mix(BLACK, 0.86).a(a)), (0.7, BLACK.a(a))]);
    // the mark comes in with the curtain and leaves towards the viewer
    let k = match v.fold {
        _ if still => 1.0,
        Fold::Closing => 0.86 + 0.14 * a,
        Fold::Opening => 1.0 + 0.10 * (1.0 - a),
        _ => 1.0,
    };
    let done = match v.fold {
        Fold::Done if !still => out(part(t, 0.0, 0.5)),
        Fold::Done | Fold::Opening => 1.0,
        _ => 0.0,
    };
    let (cx, cy) = (w / 2.0, h / 2.0 - 34.0);
    if ui.fresh { ui.g.shape(Form::Sun, cx, cy, 46.0 * k, 0.0, RUST.a(a)) } else { ui.g.circle(cx, cy, 44.0 * k, RUST.a(a)) }
    // the bars make room for the tick
    let bars = 1.0 - part(done, 0.0, 0.45);
    for (i, tall) in [38.0, 25.0, 12.0].into_iter().enumerate() {
        if bars > 0.0 {
            ui.g.round(Rect::centered(cx + (i as f32 * 13.4 - 12.6) * k, cy, 8.8 * k, (tall * bars).max(8.8) * k), 4.4 * k, BLACK.a(a * bars));
        }
    }
    let tick = part(done, 0.45, 0.55);
    if tick > 0.0 {
        let at = |x: f32, y: f32| (cx + x * k, cy + y * k);
        let (p, q, r) = (at(-15.0, 1.0), at(-4.5, 11.5), at(15.5, -11.0));
        let on = |a: (f32, f32), b: (f32, f32), t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let mut l = vec![p, on(p, q, (tick / 0.35).min(1.0))];
        if tick > 0.35 {
            l.push(on(q, r, (tick - 0.35) / 0.65));
        }
        ui.g.line(&l, 7.0 * k, BLACK.a(a));
    }
    // both copies read the turn from the clock, so the ring doesn't jump when one takes over from the other
    let turn = if still { 0.0 } else { (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()) % 1100) as f32 / 1100.0 * TAU };
    ui.g.arc(cx, cy, 66.0 * k, 0.0, TAU, 4.0, WHITE.a(0.10 * a));
    ui.g.arc(cx, cy, 66.0 * k, if done < 1.0 { turn } else { 0.0 }, TAU * (0.28 + 0.72 * done), 4.0, RUST.a(a));
    // the words change like a song's title: the old line leaves upwards, the new one comes after it
    let ty = cy + 66.0 + 44.0;
    let (gone, come) = (part(done, 0.0, 0.4), part(done, 0.35, 0.65));
    if gone < 1.0 {
        ui.g.text_mid("Restarting", 22.0, W::Bold, cx, ty - 6.0 * gone, WHITE.a(a * (1.0 - gone)));
    }
    if come > 0.0 {
        ui.g.text_mid("Updated", 22.0, W::Bold, cx, ty + 6.0 * (1.0 - come), WHITE.a(a * come));
    }
    ui.g.text_mid(&format!("Rustify {}", v.version), 14.0, W::Regular, cx, ty + 27.0, SUB.a(a));
    ui.more = true;
}
