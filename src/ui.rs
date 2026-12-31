//! Hover, clicks, scrolling and text input. The whole screen is described every frame; nothing is drawn while nothing changes.
use crate::gfx::*;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Back,
    Del,
    Enter,
    Esc,
    Space,
    Char(char), // with Ctrl held
}

#[derive(Default)]
pub struct Input {
    pub x: f32,
    pub y: f32,
    pub inside: bool,
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    pub right: bool,
    pub double: bool,
    pub wheel: f32,
    pub shift: bool,
    pub ctrl: bool,
    pub keys: Vec<Key>,
    pub text: String,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Cursor {
    #[default]
    Arrow,
    Hand,
    Text,
    Size,
}

#[derive(Clone, Copy, Default)]
pub struct Hit {
    pub over: bool,
    pub held: bool,
    pub click: bool,
    pub right: bool,
    pub double: bool,
}

/// A value on its way: where it is, how fast it moves, and when it was last used.
#[derive(Default, Clone, Copy)]
struct Anim {
    v: f32,
    speed: f32,
    used: u32,
}

#[derive(Default, Clone, Copy)]
struct Scroll {
    pos: f32,
    target: f32,
    grab: f32,
}

pub struct Ui {
    pub g: Gfx,
    pub i: Input,
    pub dt: f32,
    /// The time since the last picture as it really was, for what moves steadily.
    pub span: f32,
    /// Something is still moving: draw another frame.
    pub more: bool,
    /// Seconds until something slow changes by itself (the time, a sung line).
    pub wake: f32,
    pub cursor: Cursor,
    /// Pictures that were needed but aren't in memory: (id, pixels).
    pub want: Vec<(String, u32)>,
    clips: Vec<Rect>,
    press: Option<u64>,
    pub drag: Option<u64>,
    /// Where the mouse button went down.
    pub from: (f32, f32),
    anims: HashMap<u64, Anim>,
    /// Counts pictures, so values nobody asks for any more can go.
    age: u32,
    /// Nothing glides, for people who'd rather not have movement.
    pub still: bool,
    /// The new look: soft shapes, a wavy line for the time.
    pub fresh: bool,
    /// Room kept free below what scrolls, for something that floats over it.
    pub foot: f32,
    /// Nothing reacts in here, because something else is drawn over it later in the same frame.
    pub hole: Option<Rect>,
    /// What's drawn now is on its way out: it's seen, but nothing in it reacts.
    pub ghost: bool,
    scrolls: HashMap<u64, Scroll>,
    covers: Vec<Rect>,
    covers_next: Vec<Rect>,
    pub top: bool,
    tip: Option<(String, Rect)>,
    tip_id: u64,
    tip_for: f32,
}

pub fn id(parts: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

/// The sizes covers are kept in.
const SIZES: [u32; 4] = [64, 160, 320, 640];

impl Ui {
    pub fn new(g: Gfx) -> Ui {
        Ui {
            g,
            i: Input::default(),
            dt: 0.0,
            span: 0.0,
            more: false,
            wake: f32::MAX,
            cursor: Cursor::Arrow,
            want: vec![],
            clips: vec![],
            press: None,
            drag: None,
            from: (0.0, 0.0),
            anims: HashMap::new(),
            age: 0,
            still: false,
            fresh: false,
            foot: 0.0,
            hole: None,
            ghost: false,
            scrolls: HashMap::new(),
            covers: vec![],
            covers_next: vec![],
            top: false,
            tip: None,
            tip_id: 0,
            tip_for: 0.0,
        }
    }

    pub fn begin(&mut self, dt: f32) {
        self.dt = dt;
        if self.i.pressed {
            self.from = (self.i.x, self.i.y);
        }
        self.more = false;
        self.wake = f32::MAX;
        self.cursor = Cursor::Arrow;
        self.covers = std::mem::take(&mut self.covers_next);
        self.top = false;
        self.tip = None;
        self.g.begin();
    }

    pub fn end(&mut self) -> windows::core::Result<()> {
        self.draw_tip();
        if !self.i.down {
            self.press = None;
            self.drag = None;
        }
        let i = &mut self.i;
        (i.pressed, i.released, i.right, i.double, i.wheel) = (false, false, false, false, 0.0);
        i.keys.clear();
        i.text.clear();
        self.age = self.age.wrapping_add(1);
        if self.anims.len() > 3000 {
            let now = self.age;
            self.anims.retain(|_, a| now.wrapping_sub(a.used) < 600);
        }
        self.more |= self.g.end()?;
        Ok(())
    }

    // ---------- pointer ----------

    /// Marks an area drawn on top (a menu, a dropdown): what's underneath stops reacting there.
    pub fn cover(&mut self, r: Rect) {
        if self.ghost {
            return;
        }
        self.covers_next.push(r);
        self.top = true;
    }

    pub fn over(&self, r: Rect) -> bool {
        let (x, y) = (self.i.x, self.i.y);
        !self.ghost && self.i.inside && r.has(x, y) && self.hole.is_none_or(|h| !h.has(x, y)) && self.clips.last().is_none_or(|c| c.has(x, y)) && (self.top || !self.covers.iter().any(|c| c.has(x, y)))
    }

    pub fn hit(&mut self, id: u64, r: Rect) -> Hit {
        let over = self.over(r) && (self.drag.is_none() || self.drag == Some(id));
        if over && self.i.pressed {
            self.press = Some(id);
        }
        let mine = self.press == Some(id);
        Hit { over, held: mine && self.i.down, click: over && mine && self.i.released, right: over && self.i.right, double: over && self.i.double }
    }

    pub fn button(&mut self, id: u64, r: Rect) -> Hit {
        let h = self.hit(id, r);
        if h.over {
            self.cursor = Cursor::Hand;
        }
        h
    }

    /// Drags a slider; returns 0..1 while it's held.
    pub fn slide(&mut self, id: u64, r: Rect, reach: f32) -> (bool, Option<f32>) {
        let area = rect(r.x, r.cy() - reach, r.w, reach * 2.0);
        let h = self.button(id, area);
        if h.over && self.i.pressed {
            self.drag = Some(id);
        }
        let on = self.drag == Some(id);
        (h.over || on, on.then(|| ((self.i.x - r.x) / r.w).clamp(0.0, 1.0)))
    }

    // ---------- movement ----------

    /// Moves a value to `to` like a spring that never overshoots: it gathers speed, slows down softly, and keeps its
    /// speed when the goal changes on the way. `rate` is how many times per second it closes most of the gap.
    pub fn ease(&mut self, id: u64, to: f32, rate: f32) -> f32 {
        let used = self.age;
        let a = self.anims.entry(id).or_insert(Anim { v: to, speed: 0.0, used });
        a.used = used;
        if self.still {
            (a.v, a.speed) = (to, 0.0);
            return to;
        }
        if a.v == to && a.speed == 0.0 {
            return to;
        }
        // solved exactly, so a slow picture can't make it shoot past
        let w = rate * 2.15;
        let (gap, fade) = (a.v - to, (-w * self.dt).exp());
        let push = a.speed + w * gap;
        a.v = to + (gap + push * self.dt) * fade;
        a.speed = (a.speed - w * push * self.dt) * fade;
        let near = if to.abs() > 4.0 { 0.05 } else { 0.004 };
        if (a.v - to).abs() < near && a.speed.abs() < near * 20.0 {
            (a.v, a.speed) = (to, 0.0);
        } else {
            self.more = true;
        }
        a.v
    }

    /// A size that differs between the usual look and the new one.
    pub fn look(&self, usual: f32, new: f32) -> f32 {
        if self.fresh { new } else { usual }
    }

    /// Blurs what's drawn next, unless the mouse is on it. `clear` ends it.
    pub fn blur(&mut self, key: u64, over: bool) {
        self.g.fog = self.ease(id((key, "fog")), !over as u8 as f32, 12.0);
    }

    pub fn clear(&mut self) {
        self.g.fog = 0.0;
    }

    /// A colour that passes over to `to`.
    pub fn hue(&mut self, key: u64, to: Color, rate: f32) -> Color {
        let part = |shift: u32| (to.0 >> shift & 255) as f32 / 255.0;
        let [r, g, b] = [16u32, 8, 0].map(|s| (self.ease(id((key, s)), part(s), rate) * 255.0).round().clamp(0.0, 255.0) as u32);
        Color(r << 16 | g << 8 | b, to.1)
    }

    /// Which control the mouse button went down on.
    pub fn by(&self) -> Option<u64> {
        self.press
    }

    /// How far something that just opened has faded in.
    pub fn appear(&mut self, id: u64, new: bool) -> f32 {
        if new {
            self.settle(id, 0.0);
        }
        self.ease(id, 1.0, 22.0)
    }

    /// Puts an eased value somewhere at once.
    pub fn settle(&mut self, id: u64, v: f32) {
        self.anims.insert(id, Anim { v, speed: 0.0, used: self.age });
    }

    pub fn wake_in(&mut self, secs: f32) {
        self.wake = self.wake.min(secs.max(0.01));
    }

    pub fn push(&mut self, r: Rect) {
        let r = self.clips.last().map_or(r, |c| c.inter(&r));
        self.clips.push(r);
        self.g.clip(r);
    }

    pub fn pop(&mut self) {
        self.clips.pop();
        self.g.unclip();
    }

    pub fn visible(&self, r: Rect) -> bool {
        self.clips.last().is_none_or(|c| r.bottom() >= c.y && r.y <= c.bottom())
    }

    pub fn scroll_to(&mut self, key: u64, y: f32) {
        self.scrolls.insert(key, Scroll { pos: y, target: y, grab: 0.0 });
    }

    /// Scrolls on while something is dragged to the edge.
    pub fn nudge(&mut self, key: u64, by: f32) {
        self.scrolls.entry(key).or_default().target += by;
        self.more = true;
    }

    /// Smooth wheel scrolling with Spotify's overlay scrollbar. Call `scrollbar` after the content with the same key.
    pub fn scroll(&mut self, key: u64, view: Rect, content: f32) -> f32 {
        let max = (content + self.foot - view.h).max(0.0);
        let wheel = if self.over(view) { std::mem::take(&mut self.i.wheel) } else { 0.0 };
        let s = self.scrolls.entry(key).or_default();
        s.target = (s.target - wheel * 100.0).clamp(0.0, max);
        s.pos = s.pos.min(max);
        s.pos += (s.target - s.pos) * (1.0 - (-18.0 * self.dt).exp());
        if (s.target - s.pos).abs() < 0.3 {
            s.pos = s.target;
        } else {
            self.more = true;
        }
        // whole screen pixels, so text stays crisp while it glides
        (s.pos * self.g.scale).round() / self.g.scale
    }

    pub fn scrollbar(&mut self, key: u64, view: Rect, content: f32) {
        let content = content + self.foot;
        if content <= view.h + 1.0 {
            return;
        }
        let max = content - view.h;
        let bar_h = (view.h * view.h / content).max(32.0);
        let pos = self.scrolls.get(&key).map_or(0.0, |s| s.pos);
        let y = view.y + (view.h - bar_h) * pos / max;
        let bid = id((key, "bar"));
        let h = self.hit(bid, rect(view.right() - 12.0, y, 12.0, bar_h));
        if h.over && self.i.pressed {
            self.drag = Some(bid);
            let grab = self.i.y - y;
            self.scrolls.entry(key).or_default().grab = grab;
        }
        let held = self.drag == Some(bid);
        if held {
            let my = self.i.y;
            let s = self.scrolls.entry(key).or_default();
            s.target = ((my - s.grab - view.y) / (view.h - bar_h) * max).clamp(0.0, max);
            s.pos = s.target;
        }
        let near = self.over(view) || held;
        let a = self.ease(id((key, "bar a")), if near { 1.0 } else { 0.0 }, 9.0);
        let tone = if held { 0.7 } else if h.over { 0.5 } else { 0.3 };
        // slim at rest, fuller once the cursor is on it
        let fat = self.ease(id((key, "bar w")), if h.over || held { 8.0 } else { 6.0 }, 20.0);
        self.g.round(rect(view.right() - 2.0 - fat, y + 2.0, fat, bar_h - 4.0), fat / 2.0, WHITE.a(a * tone));
    }

    // ---------- small shared controls ----------

    /// An icon that brightens and grows a hair under the cursor.
    pub fn icon_btn(&mut self, key: u64, icon: &'static str, cx: f32, cy: f32, size: f32, c: Color, tip: &str) -> Hit {
        let h = self.button(key, Rect::centered(cx, cy, size.max(32.0), size.max(32.0)));
        let t = self.ease(id((key, "glow")), if h.over { 1.0 } else { 0.0 }, 22.0);
        let lit = if c == SUB { WHITE } else if c == RUST { Color(0xff9560, 1.0) } else { c };
        let p = self.ease(id((key, "down")), h.held as u8 as f32, 30.0);
        let k = 1.0 + 0.04 * t - 0.12 * p;
        self.g.icon(icon, Rect::centered(cx, cy, size * k, size * k), c.mix(lit, t).a(1.0 - 0.3 * p));
        if h.over && !tip.is_empty() {
            self.tip(key, tip, Rect::centered(cx, cy, size, size));
        }
        h
    }

    /// The rust-coloured (or white) round play button.
    pub fn play_btn(&mut self, key: u64, cx: f32, cy: f32, d: f32, playing: bool, bg: Color, alpha: f32) -> Hit {
        let h = self.button(key, Rect::centered(cx, cy, d, d));
        let t = self.ease(id((key, "glow")), if h.over { 1.0 } else { 0.0 }, 22.0);
        let p = self.ease(id((key, "down")), h.held as u8 as f32, 30.0);
        let k = 1.0 + 0.04 * t - 0.09 * p;
        let c = if bg == RUST { RUST.mix(Color(0xff9560, 1.0), t) } else { bg };
        if self.fresh {
            // the large ones turn slowly while the music plays
            let turn = self.turning(id((key, "turn")), d, 0.35, playing && d >= 40.0);
            self.g.shape(if d >= 40.0 { Form::Cookie } else { Form::Sun }, cx, cy, d / 2.0 * k * 1.06, turn, c.a(alpha));
        } else {
            self.g.circle(cx, cy, d / 2.0 * k, c.a(alpha));
        }
        let s = if d <= 32.0 { 16.0 } else { 24.0 } * k;
        self.g.icon(if playing { "pause" } else { "play" }, Rect::centered(cx, cy, s, s), BLACK.a(alpha));
        h
    }

    /// An angle that grows while `on`, by `speed` radians a second, and otherwise stays where it is. Something of `size` points
    /// only needs as many pictures as move its edge.
    pub fn turning(&mut self, key: u64, size: f32, speed: f32, on: bool) -> f32 {
        let a = self.anims.entry(key).or_default();
        a.used = self.age;
        // it gets going and comes to rest gently
        let goal = if on && !self.still { speed } else { 0.0 };
        a.speed = if self.still || (a.speed - goal).abs() < 0.03 * speed { goal } else { goal + (a.speed - goal) * (-2.5 * self.span.min(0.1)).exp() };
        a.v = (a.v + a.speed * self.span) % std::f32::consts::TAU;
        let v = a.v;
        if on && !self.still || a.speed > 0.0 {
            self.wake_in((1.0 / (size * speed)).clamp(1.0 / 60.0, 1.0 / 24.0));
        }
        v
    }

    /// A cover cut to a soft shape: its middle, its radius and how far it's turned.
    pub fn shaped(&mut self, pic: &str, f: Form, at: (f32, f32, f32), turn: f32, alpha: f32) {
        let (cx, cy, r) = at;
        let ready = self.ready(pic, Rect::centered(cx, cy, r * 2.0, r * 2.0));
        let best = self.px(Rect::centered(cx, cy, r * 2.0, r * 2.0));
        let keys = std::iter::once(best).filter(|_| ready).chain(SIZES.into_iter().rev()).map(|s| pic_key(pic, s));
        if pic.is_empty() || !keys.into_iter().any(|k| self.g.shape_pic(&k, f, at, turn, alpha)) {
            self.g.shape(f, cx, cy, r, turn, Color(0x282828, alpha));
            self.g.icon("note", Rect::centered(cx, cy, (r * 0.8).min(64.0), (r * 0.8).min(64.0)), Color(0x7f7f7f, alpha));
        }
    }

    /// A pill button. Returns its width as well, so rows of them can flow.
    pub fn chip(&mut self, key: u64, label: &str, x: f32, cy: f32, on: bool, icon: Option<&'static str>, bold: bool) -> (Hit, f32) {
        let wt = if bold { W::Bold } else { W::Regular };
        let lead = if icon.is_some() { 24.0 } else { 0.0 };
        let w = self.g.width(label, 14.0, wt) + 24.0 + lead;
        let r = rect(x, cy - 16.0, w, 32.0);
        let h = self.button(key, r);
        let t = self.ease(id((key, "glow")), if h.over { 1.0 } else { 0.0 }, 22.0);
        let bg = if on { WHITE } else { Color(0xffffff, 0.10 + 0.05 * t) };
        self.g.round(r, 16.0, bg);
        let fg = if on { BLACK } else { WHITE };
        if let Some(i) = icon {
            self.g.icon(i, Rect::centered(x + 20.0, cy, 16.0, 16.0), fg);
        }
        self.g.text(label, 14.0, wt, x + 12.0 + lead, cy, 400.0, fg);
        (h, w)
    }

    /// Text that underlines and lights up when pointed at.
    pub fn link(&mut self, key: u64, s: &str, size: f32, wt: W, x: f32, cy: f32, maxw: f32, c: Color) -> (Hit, f32) {
        let w = self.g.width(s, size, wt).min(maxw);
        let h = self.button(key, rect(x, cy - size * 0.7, w, size * 1.4));
        let c = if h.over { WHITE } else { c };
        self.g.text(s, size, wt, x, cy, maxw, c);
        if h.over {
            self.g.fill(rect(x, cy + size * 0.46, w, 1.0), c);
        }
        (h, w)
    }

    /// A cover. Until the right size arrives it shows any size already in memory, so there's never a hole.
    /// A big picture that fills `r` and may be cut off, more at the bottom than at the top. False while it's on its way.
    pub fn wide(&mut self, pic: &str, r: Rect, alpha: f32) -> bool {
        const PX: u32 = 1280;
        let key = pic_key(pic, PX);
        let Some(age) = self.g.pic(&key, r, 0.0, 0.0) else {
            self.want.push((pic.to_owned(), PX));
            return false;
        };
        let t = (age / 0.25).min(1.0);
        self.more |= t < 1.0;
        let h = (r.w * 9.0 / 16.0).max(r.h);
        let w = h * 16.0 / 9.0;
        self.push(r);
        self.g.pic(&key, rect(r.cx() - w / 2.0, r.y - (h - r.h) * 0.25, w, h), 0.0, alpha * t);
        self.pop();
        true
    }

    fn px(&self, r: Rect) -> u32 {
        let need = (r.w.max(r.h) * self.g.scale).ceil() as u32;
        *SIZES.iter().find(|s| **s >= need).unwrap_or(&640)
    }

    /// Whether a cover can be drawn sharply right away. If not, it's asked for.
    pub fn ready(&mut self, pic: &str, r: Rect) -> bool {
        let px = self.px(r);
        let have = pic.is_empty() || self.g.has_pic(&pic_key(pic, px));
        if !have {
            self.want.push((pic.to_owned(), px));
        }
        have
    }

    pub fn pic(&mut self, pic: &str, r: Rect, radius: f32, alpha: f32) {
        if pic.is_empty() {
            self.g.round(r, radius, Color(0x282828, alpha));
            let s = (r.w * 0.45).min(64.0);
            self.g.icon(if radius >= r.w / 2.0 - 0.5 { "person" } else { "note" }, Rect::centered(r.cx(), r.cy(), s, s), Color(0x7f7f7f, alpha));
            return;
        }
        if !self.visible(r) {
            return;
        }
        let px = self.px(r);
        let key = pic_key(pic, px);
        let have = self.g.has_pic(&key);
        if !have {
            self.want.push((pic.to_owned(), px));
        }
        let stand_in = SIZES.iter().rev().map(|s| pic_key(pic, *s)).find(|k| *k != key && self.g.has_pic(k));
        if have {
            let Some(age) = self.g.pic(&key, r, radius, 0.0) else { return };
            let t = (age / 0.12).min(1.0);
            if t < 1.0 {
                self.more = true;
                match &stand_in {
                    Some(k) => drop(self.g.pic(k, r, radius, alpha)),
                    None => self.g.round(r, radius, Color(0x282828, alpha)),
                }
            }
            self.g.pic(&key, r, radius, alpha * t);
        } else if let Some(k) = stand_in {
            self.g.pic(&k, r, radius, alpha);
        } else {
            self.g.round(r, radius, Color(0x282828, alpha));
        }
    }

    // ---------- tooltips ----------

    pub fn tip(&mut self, key: u64, s: &str, at: Rect) {
        if self.tip_id != key {
            self.tip_id = key;
            self.tip_for = 0.0;
        }
        self.tip = Some((s.to_owned(), at));
    }

    pub fn hush(&mut self) {
        self.tip = None;
    }

    fn draw_tip(&mut self) {
        let Some((s, at)) = self.tip.take() else {
            self.tip_id = 0;
            return;
        };
        self.tip_for += self.dt;
        self.more |= self.tip_for < 0.7;
        let a = ((self.tip_for - 0.5) / 0.1).clamp(0.0, 1.0);
        if a <= 0.0 || self.i.down {
            return;
        }
        let w = self.g.width(&s, 14.0, W::Regular) + 16.0;
        let win = self.g.size.0 as f32 / self.g.scale;
        let y = if at.y > 60.0 { at.y - 38.0 } else { at.bottom() + 12.0 };
        let r = rect((at.cx() - w / 2.0).clamp(8.0, (win - w - 8.0).max(8.0)), y, w, 28.0);
        self.g.shadow(r, 4.0, 24.0, 8.0, 0.5 * a);
        self.g.round(r, 4.0, Color(0x282828, a));
        self.g.text(&s, 14.0, W::Regular, r.x + 8.0, r.cy(), 600.0, WHITE.a(a));
    }
}

pub fn pic_key(pic: &str, px: u32) -> String {
    format!("{pic}@{px}")
}

/// The search box's text and caret.
#[derive(Default)]
pub struct Field {
    pub text: String,
    pub caret: usize,
    pub anchor: usize,
    pub focus: bool,
}

impl Field {
    pub fn set(&mut self, s: &str) {
        self.text = s.to_owned();
        self.caret = s.len();
        self.anchor = self.caret;
    }

    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    fn insert(&mut self, s: &str) {
        let (a, b) = self.selection();
        self.text.replace_range(a..b, s);
        self.caret = a + s.len();
        self.anchor = self.caret;
    }

    fn step(&self, forward: bool) -> usize {
        if forward {
            self.text[self.caret..].chars().next().map_or(self.caret, |c| self.caret + c.len_utf8())
        } else {
            self.text[..self.caret].chars().next_back().map_or(0, |c| self.caret - c.len_utf8())
        }
    }

    /// Applies typing. Returns true if the text changed.
    pub fn edit(&mut self, i: &Input, paste: impl Fn() -> String, copy: impl Fn(&str)) -> bool {
        let before = self.text.clone();
        let typed: String = i.text.chars().filter(|c| !c.is_control()).collect();
        if !typed.is_empty() {
            self.insert(&typed);
        }
        for k in &i.keys {
            let (a, b) = self.selection();
            let to = match k {
                Key::Left if a != b && !i.shift => a,
                Key::Right if a != b && !i.shift => b,
                Key::Left => self.step(false),
                Key::Right => self.step(true),
                Key::Home => 0,
                Key::End => self.text.len(),
                Key::Back | Key::Del => {
                    if a == b {
                        self.anchor = self.step(*k == Key::Del);
                    }
                    self.insert("");
                    continue;
                }
                Key::Char('A') => {
                    self.anchor = 0;
                    self.caret = self.text.len();
                    continue;
                }
                Key::Char(c @ ('C' | 'X')) => {
                    if a != b {
                        copy(&self.text[a..b]);
                        if *c == 'X' {
                            self.insert("");
                        }
                    }
                    continue;
                }
                Key::Char('V') => {
                    let s: String = paste().chars().filter(|c| !c.is_control()).take(4096).collect();
                    self.insert(&s);
                    continue;
                }
                _ => continue,
            };
            self.caret = to;
            if !i.shift {
                self.anchor = to;
            }
        }
        self.text != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing() {
        let mut f = Field::default();
        let press = |f: &mut Field, text: &str, keys: &[Key], shift: bool| {
            let i = Input { text: text.into(), keys: keys.to_vec(), shift, ..Default::default() };
            f.edit(&i, || "päste".into(), |_| {})
        };
        assert!(press(&mut f, "héy", &[], false));
        press(&mut f, "", &[Key::Left, Key::Back], false); // removes é, a two-byte letter
        assert_eq!(f.text, "hy");
        press(&mut f, "", &[Key::Home], false);
        press(&mut f, "", &[Key::Right], true);
        assert_eq!(f.selection(), (0, 1));
        press(&mut f, "s", &[], false);
        assert_eq!(f.text, "sy");
        press(&mut f, "", &[Key::Char('A'), Key::Char('V')], false);
        assert_eq!((f.text.as_str(), f.caret), ("päste", 6));
        assert!(!press(&mut f, "", &[Key::Del], false));
    }
}
