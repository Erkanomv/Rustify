use super::*;
use crate::spare::{Game, Level, Move, Rank, chance};
use std::f32::consts::TAU;
use std::time::Instant;

const LIGHT: Color = Color(0xecdccb, 1.0);
const DARK: Color = Color(0xb0714f, 1.0);
const RANKS: [(Rank, &str, &str, &str, u32); 10] = [
    (Rank::Brilliant, "Brilliant", "is brilliant", "!!", 0x1fb8a6),
    (Rank::Great, "Great", "is great", "!", 0x5b8fd0),
    (Rank::Best, "Best", "is the best move", "\u{2605}", 0x7fb24a),
    (Rank::Excellent, "Excellent", "is excellent", "", 0x7fb24a),
    (Rank::Good, "Good", "is good", "", 0x74a08a),
    (Rank::Book, "Book", "is a book move", "", 0xa98865),
    (Rank::Inaccuracy, "Inaccuracy", "is an inaccuracy", "?!", 0xe8b83a),
    (Rank::Mistake, "Mistake", "is a mistake", "?", 0xec9142),
    (Rank::Miss, "Miss", "is a miss", "\u{00d7}", 0xee6b55),
    (Rank::Blunder, "Blunder", "is a blunder", "??", 0xe0393e),
];

fn badge(ui: &mut Ui, rank: Rank, cx: f32, cy: f32, r: f32) {
    let k = RANKS.iter().find(|k| k.0 == rank).unwrap();
    ui.g.circle(cx, cy, r, Color(k.4, 1.0));
    match rank {
        Rank::Excellent | Rank::Good => ui.g.icon("check", Rect::centered(cx, cy, r * 1.4, r * 1.4), WHITE),
        Rank::Book => ui.g.icon("library", Rect::centered(cx, cy, r * 1.1, r * 1.1), WHITE),
        _ => ui.g.text_mid(k.3, r * 1.25, W::Black, cx, cy - r * 0.04, WHITE),
    }
}

fn piece(ui: &mut Ui, p: i8, r: Rect) {
    let i = (p.unsigned_abs() as usize - 1) * 3;
    let (body, edge, line) = if p > 0 { (0xfbf8f3, 0x2b2320, 0x2b2320) } else { (0x3a3230, 0x15100e, 0xd9ccc2) };
    for (n, c) in [body, edge, line].into_iter().enumerate() {
        ui.g.icon(crate::spare::SHAPES[i + n].0, r, Color(c, 1.0));
    }
}

pub fn draw(app: &mut App, ui: &mut Ui, r: Rect) {
    let mut g = app.spare.take().unwrap_or_else(|| Box::new(Game::new(Level::Easy, true)));
    for i in g.listen() {
        ui.settle(id(("spare rank", i, g.turns[i].name.as_str())), 0.0);
    }
    if g.waiting > 0 {
        ui.wake_in(0.05);
    }
    let h = r.h - ui.foot - 48.0;
    let beside = r.w >= 640.0;
    let side = if beside { (r.w - 48.0 - 24.0 - 18.0 - 250.0).min(h) } else { (r.w - 48.0 - 18.0).min(h - 150.0) }.max(160.0);
    let side = ((side - 20.0) / 8.0).floor() * 8.0 + 20.0;
    let wide = if beside { side + 18.0 + 24.0 + 250.0 } else { side + 18.0 };
    let x = r.x + ((r.w - wide) / 2.0).max(16.0);
    let y = r.y + 24.0 + if beside { (h - side).max(0.0) / 2.0 } else { 0.0 };
    // who stands better
    let score = g.turns.iter().rev().find_map(|t| t.verdict.as_ref()).map_or(0, |v| v.score);
    let up = ui.ease(id("spare bar"), chance(if g.first { score } else { -score }), 8.0).clamp(0.03, 0.97);
    let bar = rect(x, y, 8.0, side);
    let (mine, other) = if g.first { (WHITE, HILITE) } else { (HILITE, WHITE) };
    ui.g.round(bar, 4.0, other);
    ui.g.round(rect(x, bar.bottom() - side * up, 8.0, side * up), 4.0, mine);
    board(ui, &mut g, rect(x + 18.0, y, side, side), app.set.still);
    let p = if beside { rect(x + side + 42.0, y, 250.0, side) } else { rect(x + 18.0, y + side + 12.0, side, 138.0) };
    panel(ui, &mut g, p, beside);
    app.spare = Some(g);
}

fn board(ui: &mut Ui, g: &mut Game, r: Rect, still: bool) {
    // the frame is as wide as its corners are round, so what's inside is square
    ui.g.round(r, 10.0, Color(0x3b2a21, 1.0));
    let s = (r.w - 20.0) / 8.0;
    let (bx, by) = (r.x + 10.0, r.y + 10.0);
    let first = g.first;
    let turned = |i: u8| if first { i } else { 63 - i };
    let spot = |i: u8| rect(bx + (turned(i) % 8) as f32 * s, by + (turned(i) / 8) as f32 * s, s, s);
    let inside = rect(bx, by, s * 8.0, s * 8.0);
    g.inside = inside;
    let over = ui.hit(id("spare board"), inside).over;
    let under = over.then(|| turned(((ui.i.y - by) / s).clamp(0.0, 7.0) as u8 * 8 + ((ui.i.x - bx) / s).clamp(0.0, 7.0) as u8));
    let mine = g.mine();
    let moves = if mine { g.now().moves() } else { vec![] };
    let own = |g: &Game, i: u8| g.now().at[i as usize].signum() == if first { 1 } else { -1 };

    if let Some(m) = g.becoming {
        choose(ui, g, m, inside, s);
    } else if mine && ui.i.pressed {
        match under {
            Some(i) if own(g, i) => (g.chosen, g.held) = (Some(i), true),
            Some(i) => go(g, &moves, i, true),
            None => g.chosen = None,
        }
    } else if mine && ui.i.released && std::mem::take(&mut g.held) {
        ui.more = true;
        if let Some(i) = under.filter(|i| Some(*i) != g.chosen) {
            go(g, &moves, i, false);
        }
    }
    if let Some(i) = under
        && (g.held || mine && (own(g, i) || moves.iter().any(|m| Some(m.from) == g.chosen && m.to == i)))
    {
        ui.cursor = Cursor::Hand;
    }

    let last = g.turns.last().map(|t| t.m);
    for i in 0..64u8 {
        let q = spot(i);
        let dark = (i / 8 + i % 8) % 2 == 1;
        let mut c = if dark { DARK } else { LIGHT };
        if last.is_some_and(|m| m.from == i || m.to == i) || g.chosen == Some(i) {
            c = c.mix(Color(0xf5c542, 1.0), 0.55);
        }
        if g.now().at[i as usize] == if g.now().first { 6 } else { -6 } && g.now().alarm() {
            c = c.mix(Color(0xe0393e, 1.0), 0.6);
        }
        ui.g.fill(q, c);
        let (name, c) = (turned(i), if dark { LIGHT } else { DARK });
        if name % 8 == 0 {
            ui.g.text(["8", "7", "6", "5", "4", "3", "2", "1"][i as usize / 8], s * 0.17, W::Bold, q.x + s * 0.05, q.y + s * 0.13, s, c);
        }
        if name / 8 == 7 {
            ui.g.text_right(["a", "b", "c", "d", "e", "f", "g", "h"][i as usize % 8], s * 0.17, W::Bold, q.right() - s * 0.05, q.bottom() - s * 0.13, c);
        }
    }
    // the last one glides, or both when two moved
    let t = g.moved.map_or(1.0, |t| if still { 1.0 } else { (t.elapsed().as_secs_f32() / 0.22).min(1.0) });
    let k = 1.0 - (1.0 - t).powi(3);
    if t < 1.0 {
        ui.more = true;
    }
    let from = |i: u8| {
        let m = last?;
        let two = m.from.abs_diff(m.to) == 2 && g.now().at[m.to as usize].abs() == 6;
        if m.to == i {
            Some(m.from)
        } else if two && i == (m.from + m.to) / 2 {
            Some(if m.to > m.from { m.to + 1 } else { m.to - 2 })
        } else {
            None
        }
    };
    // the one in the hand and the one on its way are above the others
    for top in [false, true] {
        for i in 0..64u8 {
            let p = g.now().at[i as usize];
            let held = g.held && g.chosen == Some(i);
            let start = from(i).filter(|_| t < 1.0);
            if p == 0 || top != (held || start.is_some()) {
                continue;
            }
            let mut q = spot(i);
            if held {
                q = Rect::centered(ui.i.x, ui.i.y, s * 1.12, s * 1.12);
            } else if let Some(f) = start {
                let f = spot(f);
                (q.x, q.y) = (f.x + (q.x - f.x) * k, f.y + (q.y - f.y) * k);
            }
            piece(ui, p, q);
        }
    }
    if g.becoming.is_none() {
        for m in moves.iter().filter(|m| Some(m.from) == g.chosen && matches!(m.into, 0 | 5)) {
            let q = spot(m.to);
            if g.now().takes(*m) { ui.g.arc(q.cx(), q.cy(), s * 0.43, 0.0, TAU, s * 0.08, BLACK.a(0.28)) } else { ui.g.circle(q.cx(), q.cy(), s * 0.15, BLACK.a(0.22)) }
        }
    }
    // how good the last two were
    let n = g.turns.len();
    for i in n.saturating_sub(2)..n {
        let to = g.turns[i].m.to;
        if let Some(v) = &g.turns[i].verdict
            && (i == n - 1 || last.is_none_or(|m| m.to != to))
        {
            let new = ui.ease(id(("spare rank", i, g.turns[i].name.as_str())), 1.0, 14.0);
            let q = spot(to);
            let e = s * 0.19 * new;
            badge(ui, v.rank, (q.right() - s * 0.08).min(inside.right() - e * 0.6), (q.y + s * 0.08).max(inside.y + e * 0.6), e);
        }
    }
    if let Some(m) = g.becoming {
        ui.g.fill(inside, BLACK.a(0.45));
        let b = Rect::centered(inside.cx(), inside.cy(), s * 4.0 + 24.0, s + 24.0);
        ui.g.round(b, 18.0, LIGHT);
        let side = g.now().at[m.from as usize].signum();
        for (n, k) in INTO.into_iter().enumerate() {
            let q = rect(b.x + 12.0 + n as f32 * s, b.y + 12.0, s, s);
            if ui.over(q) {
                ui.g.round(q, 6.0, DARK.a(0.35));
                ui.cursor = Cursor::Hand;
            }
            piece(ui, k * side, q);
        }
    }
}

const INTO: [i8; 4] = [5, 2, 4, 3];

fn choose(ui: &mut Ui, g: &mut Game, m: Move, inside: Rect, s: f32) {
    if !ui.i.pressed {
        return;
    }
    let b = Rect::centered(inside.cx(), inside.cy(), s * 4.0, s);
    if ui.over(b) {
        g.play(Move { into: INTO[((ui.i.x - b.x) / s).clamp(0.0, 3.0) as usize], ..m });
    } else {
        (g.becoming, g.chosen) = (None, None);
    }
    ui.more = true;
}

fn go(g: &mut Game, moves: &[Move], to: u8, glide: bool) {
    match moves.iter().find(|m| Some(m.from) == g.chosen && m.to == to) {
        Some(m) if m.into != 0 => g.becoming = Some(*m),
        Some(m) => {
            g.play(*m);
            if !glide {
                g.moved = None;
            }
        }
        None if glide => g.chosen = None,
        None => {}
    }
}

fn panel(ui: &mut Ui, g: &mut Game, r: Rect, tall: bool) {
    let (mut x, mut y) = (r.x, r.y);
    for (l, name) in [(Level::Easy, "Easy"), (Level::Medium, "Medium"), (Level::Hard, "Hard")] {
        let (h, w) = ui.chip(id(("spare level", name)), name, x, y + 16.0, g.level == l, None, true);
        if h.click {
            g.level = l;
        }
        x += w + 8.0;
    }
    y += 52.0;
    let over = g.over();
    let said = g.turns.iter().enumerate().rev().find(|(i, t)| g.line[*i].first == g.first && t.verdict.is_some());
    if let Some((why, who)) = over {
        ui.g.text(["You lost", "A draw", "You won"][(who + 1) as usize], 22.0, W::Black, r.x, y + 12.0, r.w, WHITE);
        ui.g.text(why, 14.0, W::Regular, r.x, y + 36.0, r.w, SUB);
    } else if let Some((_, t)) = said {
        let v = t.verdict.as_ref().unwrap();
        badge(ui, v.rank, r.x + 14.0, y + 14.0, 14.0);
        let k = RANKS.iter().find(|k| k.0 == v.rank).unwrap();
        ui.g.text(&format!("{} {}", t.name, k.2), 16.0, W::Bold, r.x + 38.0, y + 14.0, r.w - 38.0, WHITE);
        let more = v.better.as_ref().map(|b| format!("{b} was best"));
        ui.g.text(&more.unwrap_or_else(|| if g.mine() { "Your turn" } else { "Thinking" }.into()), 14.0, W::Regular, r.x + 38.0, y + 36.0, r.w - 38.0, SUB);
    } else {
        ui.g.text(if g.mine() { "Your turn" } else { "Thinking" }, 16.0, W::Bold, r.x, y + 14.0, r.w, WHITE);
    }
    y += 62.0;
    let foot = r.bottom() - 32.0;
    if tall {
        let list = rect(r.x, y, r.w, foot - 16.0 - y);
        if over.is_some() && !g.turns.is_empty() {
            ui.g.text_right("You", 13.0, W::Regular, r.right() - 70.0, y + 8.0, SUB);
            ui.g.text_right("Rustify", 13.0, W::Regular, r.right(), y + 8.0, SUB);
            let row = ((list.h - 20.0) / RANKS.len() as f32).min(28.0);
            for (n, k) in RANKS.iter().enumerate() {
                let cy = y + 20.0 + (n as f32 + 0.5) * row;
                badge(ui, k.0, r.x + 9.0, cy, 8.0);
                ui.g.text(k.1, 14.0, W::Regular, r.x + 26.0, cy, 120.0, WHITE);
                ui.g.text_right(&g.count(k.0, true).to_string(), 14.0, W::Bold, r.right() - 70.0, cy, WHITE);
                ui.g.text_right(&g.count(k.0, false).to_string(), 14.0, W::Bold, r.right(), cy, SUB);
            }
        } else {
            names(ui, g, list);
        }
    }
    let mut x = r.x;
    let (h, w) = ui.chip(id("spare new"), "New game", x, foot + 16.0, false, None, true);
    if h.click {
        g.again(g.first);
    }
    x += w + 8.0;
    if !g.turns.is_empty() && ui.icon_btn(id("spare back"), "back", x + 16.0, foot + 16.0, 18.0, SUB, "Take back").click {
        g.back();
    }
    if ui.icon_btn(id("spare side"), "repeat", x + 52.0, foot + 16.0, 18.0, SUB, if g.first { "Play black" } else { "Play white" }).click {
        g.again(!g.first);
    }
}

/// Everything played so far, two in a row.
fn names(ui: &mut Ui, g: &mut Game, r: Rect) {
    let rows = g.turns.len().div_ceil(2);
    let key = id("spare names");
    let foot = std::mem::take(&mut ui.foot); // it ends above the floating player anyway
    if std::mem::take(&mut g.follow) {
        ui.scroll_to(key, (rows as f32 * 26.0 - r.h).max(0.0));
    }
    let top = r.y - ui.scroll(key, r, rows as f32 * 26.0);
    ui.push(r);
    for (i, t) in g.turns.iter().enumerate() {
        let cy = top + (i / 2) as f32 * 26.0 + 13.0;
        if cy < r.y - 13.0 || cy > r.bottom() + 13.0 {
            continue;
        }
        if i % 2 == 0 {
            ui.g.text(&format!("{}.", i / 2 + 1), 14.0, W::Regular, r.x, cy, 30.0, SUB);
        }
        let x = r.x + 34.0 + (i % 2) as f32 * 104.0;
        if let Some(v) = &t.verdict {
            badge(ui, v.rank, x + 7.0, cy, 7.0);
        }
        ui.g.text(&t.name, 14.0, W::Bold, x + 20.0, cy, 80.0, WHITE);
    }
    ui.pop();
    ui.foot = foot;
}

pub const HERE: usize = 7;

/// A click on the logo. True for the last of many quick ones.
pub fn tap(app: &mut App) -> bool {
    let now = Instant::now();
    app.taps.retain(|t| now - *t < std::time::Duration::from_millis(2500));
    app.taps.push(now);
    let there = app.taps.len() >= HERE;
    if there {
        app.taps.clear();
        app.menu = None;
        app.acts.push(Act::Go(Route::Spare));
    }
    there
}
