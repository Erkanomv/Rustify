//! For quiet moments.
use std::collections::HashMap;
use std::time::{Duration, Instant};

const P: i8 = 1;
const N: i8 = 2;
const B: i8 = 3;
const R: i8 = 4;
const Q: i8 = 5;
const K: i8 = 6;

/// What each is worth, in hundredths.
const WORTH: [i32; 7] = [0, 100, 320, 330, 500, 900, 0];
const WON: i32 = 30_000;
const FAR: i32 = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Move {
    pub from: u8,
    pub to: u8,
    pub into: i8,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Pos {
    /// From the far left corner of the second side to the near right one of the first, whose pieces are above 0.
    pub at: [i8; 64],
    pub first: bool,
    /// Who may still swap: 1 and 2 the first side to the right and left, 4 and 8 the other.
    may: u8,
    skipped: i8,
    quiet: u8,
}

const ALL: [(i8, i8); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];
const JUMPS: [(i8, i8); 8] = [(1, 2), (2, 1), (-1, 2), (-2, 1), (1, -2), (2, -1), (-1, -2), (-2, -1)];

fn on(x: i8, y: i8) -> Option<usize> {
    ((0..8).contains(&x) && (0..8).contains(&y)).then_some((y * 8 + x) as usize)
}

fn ways(kind: i8) -> &'static [(i8, i8)] {
    match kind {
        N => &JUMPS,
        B => &ALL[4..],
        R => &ALL[..4],
        _ => &ALL,
    }
}

impl Pos {
    pub fn new() -> Pos {
        Pos::read("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -")
    }

    pub fn read(s: &str) -> Pos {
        let mut p = Pos { at: [0; 64], first: true, may: 0, skipped: -1, quiet: 0 };
        let mut parts = s.split(' ');
        let mut i = 0;
        for c in parts.next().unwrap_or("").chars() {
            if let Some(n) = c.to_digit(10) {
                i += n as usize;
            } else if let Some(k) = "PNBRQK".find(c.to_ascii_uppercase()) {
                p.at[i] = (k as i8 + 1) * if c.is_uppercase() { 1 } else { -1 };
                i += 1;
            }
        }
        p.first = parts.next() != Some("b");
        p.may = parts.next().unwrap_or("").chars().filter_map(|c| "KQkq".find(c)).map(|n| 1 << n).sum();
        p.skipped = parts.next().and_then(spot).map_or(-1, |s| s as i8);
        p
    }

    fn side(&self) -> i8 {
        if self.first { 1 } else { -1 }
    }

    /// Whether `by` could take what stands on `s`.
    fn hit(&self, s: usize, by: i8) -> bool {
        let (x, y) = (s as i8 % 8, s as i8 / 8);
        let is = |x, y, k: i8| on(x, y).is_some_and(|i| self.at[i] == k * by);
        if is(x - 1, y + by, P) || is(x + 1, y + by, P) || JUMPS.iter().any(|d| is(x + d.0, y + d.1, N)) || ALL.iter().any(|d| is(x + d.0, y + d.1, K)) {
            return true;
        }
        ALL.iter().enumerate().any(|(n, d)| {
            let (mut x, mut y) = (x + d.0, y + d.1);
            while let Some(i) = on(x, y) {
                let k = self.at[i] * by;
                if k != 0 {
                    return k == Q || k == if n < 4 { R } else { B };
                }
                (x, y) = (x + d.0, y + d.1);
            }
            false
        })
    }

    fn threatened(&self, side: i8) -> bool {
        self.at.iter().position(|p| *p == K * side).is_some_and(|k| self.hit(k, -side))
    }

    pub fn alarm(&self) -> bool {
        self.threatened(self.side())
    }

    pub fn takes(&self, m: Move) -> bool {
        self.at[m.to as usize] != 0 || self.at[m.from as usize].abs() == P && m.from % 8 != m.to % 8
    }

    /// Everything that can move, allowed or not.
    fn tries(&self, only_takes: bool) -> Vec<Move> {
        let me = self.side();
        let mut out = Vec::with_capacity(48);
        for from in 0..64usize {
            let k = self.at[from] * me;
            if k <= 0 {
                continue;
            }
            let (x, y) = (from as i8 % 8, from as i8 / 8);
            let mut add = |to: usize, into: i8| out.push(Move { from: from as u8, to: to as u8, into });
            if k == P {
                let last = if me > 0 { 0 } else { 7 };
                let mut step = |to: usize| if to as i8 / 8 == last { [Q, N, R, B].iter().for_each(|i| add(to, *i)) } else { add(to, 0) };
                for dx in [-1, 1] {
                    if let Some(to) = on(x + dx, y - me).filter(|t| self.at[*t] * me < 0 || *t as i8 == self.skipped) {
                        step(to);
                    }
                }
                if let Some(to) = on(x, y - me).filter(|t| self.at[*t] == 0) {
                    if !only_takes || to as i8 / 8 == last {
                        step(to);
                    }
                    if !only_takes && y == if me > 0 { 6 } else { 1 } {
                        let two = (to as i8 - 8 * me) as usize;
                        if self.at[two] == 0 {
                            step(two);
                        }
                    }
                }
                continue;
            }
            for d in ways(k) {
                let (mut tx, mut ty) = (x + d.0, y + d.1);
                while let Some(to) = on(tx, ty) {
                    let there = self.at[to] * me;
                    if there < 0 || there == 0 && !only_takes {
                        add(to, 0);
                    }
                    if there != 0 || k == N || k == K {
                        break;
                    }
                    (tx, ty) = (tx + d.0, ty + d.1);
                }
            }
            if k == K && !only_takes {
                let (right, left) = if me > 0 { (1, 2) } else { (4, 8) };
                let free = |a: std::ops::Range<usize>| a.clone().all(|i| self.at[i] == 0);
                let safe = |i: usize| !self.hit(i, -me);
                if self.may & right != 0 && free(from + 1..from + 3) && safe(from) && safe(from + 1) {
                    add(from + 2, 0);
                }
                if self.may & left != 0 && free(from - 3..from) && safe(from) && safe(from - 1) {
                    add(from - 2, 0);
                }
            }
        }
        out
    }

    pub fn after(&self, m: Move) -> Pos {
        let (mut p, me) = (*self, self.side());
        let (from, to) = (m.from as usize, m.to as usize);
        let k = p.at[from] * me;
        p.quiet = if k == P || self.takes(m) { 0 } else { p.quiet.saturating_add(1) };
        if k == P && to as i8 == p.skipped {
            p.at[(to as i8 + 8 * me) as usize] = 0;
        }
        p.skipped = if k == P && from.abs_diff(to) == 16 { (from + to) as i8 / 2 } else { -1 };
        p.at[to] = if m.into != 0 { m.into * me } else { p.at[from] };
        p.at[from] = 0;
        if k == K && from.abs_diff(to) == 2 {
            let (corner, beside) = if to > from { (to + 1, to - 1) } else { (to - 2, to + 1) };
            p.at[beside] = p.at[corner];
            p.at[corner] = 0;
        }
        for (s, gone) in [(60, 3), (63, 1), (56, 2), (4, 12), (7, 4), (0, 8)] {
            if from == s || to == s {
                p.may &= !gone;
            }
        }
        p.first = !p.first;
        p
    }

    pub fn moves(&self) -> Vec<Move> {
        let me = self.side();
        self.tries(false).into_iter().filter(|m| !self.after(*m).threatened(me)).collect()
    }

    /// Too little left on both sides to ever win.
    fn bare(&self) -> bool {
        let left: Vec<i8> = self.at.iter().map(|p| p.abs()).filter(|p| *p != 0 && *p != K).collect();
        left.len() < 2 && left.iter().all(|k| matches!(*k, N | B))
    }

    /// How well the side to move stands.
    fn value(&self) -> i32 {
        // near the end the middle is the place to be
        let heavy: i32 = self.at.iter().map(|p| if p.abs() == P { 0 } else { WORTH[p.unsigned_abs() as usize] }).sum();
        let late = heavy < 2600;
        let mut files = [[0i32; 8]; 2];
        let mut pair = [0; 2];
        let mut sum = 0;
        for (i, p) in self.at.iter().enumerate().filter(|(_, p)| **p != 0) {
            let (side, k) = (p.signum(), p.abs());
            let x = i % 8;
            let y = if side > 0 { i / 8 } else { 7 - i / 8 };
            let mid = |v: usize| (v.min(7 - v)) as i32;
            let place = match k {
                P => {
                    files[(side < 0) as usize][x] += 1;
                    let up = 6 - y as i32;
                    let centre = if matches!(x, 3 | 4) { up.min(2) * 12 - (up == 0) as i32 * 14 } else { 0 };
                    centre + if late { up * up * 3 } else { up * up }
                }
                N => (mid(x) + mid(y)) * 9 - 34,
                B => {
                    pair[(side < 0) as usize] += 1;
                    (mid(x) + mid(y)) * 4 - 10 - if y == 7 { 8 } else { 0 }
                }
                R => (y == 1) as i32 * 20 + (matches!(x, 3 | 4) && y == 7) as i32 * 8,
                Q => (mid(x) + mid(y)) * 2 - 6,
                _ if late => (mid(x) + mid(y)) * 9 - 26,
                _ => {
                    let home = if y == 7 { [18, 28, 8, -6, -4, 2, 32, 18][x] } else { -26 * (7 - y as i32).min(3) };
                    let wall = (y == 7 && !matches!(x, 3 | 4)).then(|| (x.max(1) - 1..=(x + 1).min(7)).filter(|f| self.at[(i as i32 - 8 * side as i32 - x as i32 + *f as i32) as usize] == P * side).count() as i32 * 9);
                    home + wall.unwrap_or(0)
                }
            };
            sum += side as i32 * (WORTH[k as usize] + place);
        }
        for (n, sign) in [(0, 1), (1, -1)] {
            sum += sign * if pair[n] > 1 { 30 } else { 0 };
            for x in 0..8 {
                let alone = (x == 0 || files[n][x - 1] == 0) && (x == 7 || files[n][x + 1] == 0);
                sum -= sign * ((files[n][x] - 1).max(0) * 14 + if alone { files[n][x] * 12 } else { 0 });
            }
        }
        sum * self.side() as i32 + 10
    }

    /// What taking on `s` over and over wins the side to move.
    fn trade(&self, s: u8) -> i32 {
        let me = self.side();
        let least = self.tries(true).into_iter().filter(|m| m.to == s && !self.after(*m).threatened(me)).min_by_key(|m| WORTH[self.at[m.from as usize].unsigned_abs() as usize] + (self.at[m.from as usize].abs() == K) as i32 * 9999);
        least.map_or(0, |m| (WORTH[self.at[s as usize].unsigned_abs() as usize] - self.after(m).trade(s)).max(0))
    }

    /// How people write it.
    pub fn name(&self, m: Move) -> String {
        let k = self.at[m.from as usize].abs();
        let after = self.after(m);
        let end = if !after.alarm() { "" } else if after.moves().is_empty() { "#" } else { "+" };
        if k == K && m.from.abs_diff(m.to) == 2 {
            return format!("{}{end}", if m.to > m.from { "O-O" } else { "O-O-O" });
        }
        let letter = |k: i8| ["", "", "N", "B", "R", "Q", "K"][k as usize];
        let file = |s: u8| (b'a' + s % 8) as char;
        let rank = |s: u8| (b'8' - s / 8) as char;
        let mut s = String::from(letter(k));
        if k == P {
            if self.takes(m) {
                s.push(file(m.from));
            }
        } else {
            let same: Vec<Move> = self.moves().into_iter().filter(|o| o.to == m.to && o.from != m.from && self.at[o.from as usize].abs() == k).collect();
            if !same.is_empty() {
                let by_file = same.iter().all(|o| o.from % 8 != m.from % 8);
                let by_rank = same.iter().all(|o| o.from / 8 != m.from / 8);
                if by_file || !by_rank {
                    s.push(file(m.from));
                }
                if !by_file {
                    s.push(rank(m.from));
                }
            }
        }
        if self.takes(m) {
            s.push('x');
        }
        s.push(file(m.to));
        s.push(rank(m.to));
        if m.into != 0 {
            s.push('=');
            s += letter(m.into);
        }
        s + end
    }
}

fn spot(s: &str) -> Option<u8> {
    let b = s.as_bytes();
    (b.len() == 2 && (b'a'..=b'h').contains(&b[0]) && (b'1'..=b'8').contains(&b[1])).then(|| (b'8' - b[1]) * 8 + b[0] - b'a')
}

// ---------- looking ahead ----------

#[derive(Clone, Copy)]
struct Seen {
    depth: i32,
    score: i32,
    /// 0 exact, 1 at least, 2 at most
    kind: u8,
    best: Option<Move>,
}

struct Search {
    known: HashMap<Pos, Seen>,
    /// The way here, against going round in circles.
    line: Vec<Pos>,
    until: Instant,
    count: u32,
    stop: bool,
    killers: [Option<Move>; 64],
}

/// Without the counter, which would make the same position look new each time.
fn plain(p: &Pos) -> Pos {
    Pos { quiet: 0, ..*p }
}

impl Search {
    fn new(line: &[Pos], ms: u64) -> Search {
        Search { known: HashMap::new(), line: line.iter().map(plain).collect(), until: Instant::now() + Duration::from_millis(ms), count: 0, stop: false, killers: [None; 64] }
    }

    fn sorted(&self, p: &Pos, mut m: Vec<Move>, best: Option<Move>, ply: usize) -> Vec<Move> {
        m.sort_by_cached_key(|m| {
            let (a, b) = (p.at[m.from as usize].unsigned_abs() as usize, p.at[m.to as usize].unsigned_abs() as usize);
            -if Some(*m) == best { 100_000 } else if b != 0 { 10_000 + WORTH[b] * 10 - WORTH[a] / 10 } else if m.into == Q { 9_000 } else if self.killers.get(ply) == Some(&Some(*m)) { 5_000 } else { 0 }
        });
        m
    }

    /// Only trades, until it's calm.
    fn calm(&mut self, p: &Pos, mut a: i32, b: i32) -> i32 {
        self.count += 1;
        let now = p.value();
        if now >= b {
            return now;
        }
        a = a.max(now);
        for m in self.sorted(p, p.tries(true), None, 99) {
            if now + WORTH[p.at[m.to as usize].unsigned_abs() as usize] + 200 + if m.into != 0 { 800 } else { 0 } < a {
                continue;
            }
            let n = p.after(m);
            if n.threatened(p.side()) {
                continue;
            }
            let s = -self.calm(&n, -b, -a);
            if s >= b {
                return s;
            }
            a = a.max(s);
        }
        a
    }

    fn deep(&mut self, p: &Pos, mut depth: i32, mut a: i32, b: i32, ply: i32) -> i32 {
        self.count += 1;
        if self.count.is_multiple_of(512) && Instant::now() > self.until {
            self.stop = true;
        }
        if self.stop {
            return 0;
        }
        let key = plain(p);
        if p.quiet >= 100 || p.bare() || self.line.contains(&key) {
            return 0;
        }
        let alarm = p.alarm();
        if alarm {
            depth += 1;
        }
        if depth <= 0 || ply > 40 {
            return self.calm(p, a, b);
        }
        let seen = self.known.get(&key).copied();
        if let Some(s) = seen
            && s.depth >= depth
            && s.score.abs() < WON - 100
            && (s.kind == 0 || s.kind == 1 && s.score >= b || s.kind == 2 && s.score <= a)
        {
            return s.score;
        }
        self.line.push(key);
        let was = a;
        let (mut top, mut best, mut any) = (-FAR, None, false);
        // if even doing nothing is too good, it needn't be looked at closely
        let pieces = p.at.iter().any(|k| *k * p.side() > P && *k * p.side() < K);
        if !alarm && depth >= 3 && pieces && b < WON - 100 && p.value() >= b {
            let s = -self.deep(&Pos { first: !p.first, skipped: -1, ..*p }, depth - 3, -b, -b + 1, ply + 1);
            if s >= b && !self.stop {
                self.line.pop();
                return b;
            }
        }
        for (i, m) in self.sorted(p, p.tries(false), seen.and_then(|s| s.best), ply as usize).into_iter().enumerate() {
            let n = p.after(m);
            if n.threatened(p.side()) {
                continue;
            }
            any = true;
            let calm = !p.takes(m) && m.into == 0;
            let less = (calm && i > 3 && depth >= 3 && !alarm) as i32;
            let mut s = if top == -FAR { -self.deep(&n, depth - 1, -b, -a, ply + 1) } else { -self.deep(&n, depth - 1 - less, -a - 1, -a, ply + 1) };
            if top != -FAR && s > a && (s < b || less > 0) {
                s = -self.deep(&n, depth - 1, -b, -a, ply + 1);
            }
            if self.stop {
                break;
            }
            if s > top {
                (top, best) = (s, Some(m));
            }
            a = a.max(s);
            if a >= b {
                if calm && let Some(k) = self.killers.get_mut(ply as usize) {
                    *k = Some(m);
                }
                break;
            }
        }
        self.line.pop();
        if self.stop {
            return 0;
        }
        if !any {
            return if alarm { ply - WON } else { 0 };
        }
        if self.known.len() < 150_000 {
            self.known.insert(key, Seen { depth, score: top, kind: if top >= b { 1 } else if top <= was { 2 } else { 0 }, best });
        }
        top
    }
}

/// The best of `from` for the side to move, how good that is, and how far it looked. `line` is every position before this one.
fn think(p: &Pos, line: &[Pos], mut from: Vec<Move>, most: i32, ms: u64) -> (Option<Move>, i32, i32) {
    let mut s = Search::new(line, ms);
    s.line.push(plain(p));
    from = s.sorted(p, from, None, 99);
    let mut found = (from.first().copied(), 0, 0);
    for depth in 1..=most {
        let (mut a, mut best) = (-FAR, None);
        for m in &from {
            let n = p.after(*m);
            let mut v = if a == -FAR { FAR } else { -s.deep(&n, depth - 1, -a - 1, -a, 1) };
            if v > a {
                v = -s.deep(&n, depth - 1, -FAR, -a, 1);
            }
            if s.stop {
                break;
            }
            if v > a {
                (a, best) = (v, Some(*m));
            }
        }
        // what an unfinished round found is still better than nothing, as it begins with the last one's best
        let Some(b) = best else { break };
        found = (Some(b), a, if s.stop { depth - 1 } else { depth });
        if s.stop || from.len() < 2 && depth > 3 || a.abs() > WON - 100 {
            break;
        }
        let i = from.iter().position(|m| *m == b).unwrap_or(0);
        from[..=i].rotate_right(1);
    }
    found
}

// ---------- how good it was ----------

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Rank {
    Brilliant,
    Great,
    Best,
    Excellent,
    Good,
    Book,
    Inaccuracy,
    Mistake,
    Miss,
    Blunder,
}

pub struct Verdict {
    pub rank: Rank,
    /// How the first side stands afterwards.
    pub score: i32,
    /// What would have been better.
    pub better: Option<String>,
    /// The share of the chances it gave away.
    lost: f32,
}

/// The chance to win, from how one stands.
pub fn chance(score: i32) -> f32 {
    1.0 / (1.0 + (-0.00368 * score as f32).exp())
}

/// The most the side to move can win at once, looking at everything but the smallest.
fn loose(p: &Pos) -> i32 {
    (0..64u8).filter(|s| p.at[*s as usize] * p.side() < -P).map(|s| p.trade(s)).max().unwrap_or(0)
}

fn judge(line: &[Pos], p: &Pos, m: Move, before: Option<(Move, bool, f32)>, known: bool, most: i32, ms: u64) -> Verdict {
    let sign = p.side() as i32;
    let after = p.after(m);
    let all = p.moves();
    let (best, top, depth) = think(p, line, all.clone(), most, ms);
    let mine = if best == Some(m) { top } else { think(p, line, vec![m], depth.max(1), ms * 2).1 };
    let top = top.max(mine);
    let lost = (chance(top) - chance(mine)).max(0.0);
    let mut rank = match lost {
        _ if best == Some(m) => Rank::Best,
        x if x < 0.02 => Rank::Excellent,
        x if x < 0.05 => Rank::Good,
        x if x < 0.10 => Rank::Inaccuracy,
        x if x < 0.20 => Rank::Mistake,
        _ => Rank::Blunder,
    };
    // far ahead or behind, a lost piece hardly changes the chances, but it's still lost
    if top - mine >= 200 && matches!(rank, Rank::Excellent | Rank::Good) {
        rank = Rank::Inaccuracy;
    }
    if known && lost < 0.10 {
        rank = Rank::Book;
    } else if matches!(rank, Rank::Best | Rank::Excellent) && all.len() > 1 {
        let rest: Vec<Move> = all.into_iter().filter(|o| *o != m).collect();
        let second = chance(think(p, line, rest, depth.max(1), ms).1);
        let taken = WORTH[p.at[m.to as usize].unsigned_abs() as usize];
        let given = loose(&after) - taken;
        let back = before.is_some_and(|b| b.1 && b.0.to == m.to);
        if given >= 200 && chance(mine) >= 0.5 && second < 0.95 && m.into == 0 {
            rank = Rank::Brilliant;
        } else if rank == Rank::Best && chance(mine) - second >= 0.12 && !back && !p.alarm() && chance(mine) > 0.4 {
            rank = Rank::Great;
        }
    } else if matches!(rank, Rank::Mistake | Rank::Blunder) && before.is_some_and(|b| b.2 >= 0.10) && chance(mine) >= 0.4 {
        rank = Rank::Miss; // the other side slipped, and it went unpunished
    }
    let better = best.filter(|b| *b != m && !matches!(rank, Rank::Book | Rank::Brilliant | Rank::Great | Rank::Excellent)).map(|b| p.name(b));
    Verdict { rank, score: mine * sign, better, lost }
}

// ---------- a game ----------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    Easy,
    Medium,
    Hard,
}

pub struct Turn {
    pub m: Move,
    pub name: String,
    pub verdict: Option<Verdict>,
}

/// What the thread that thinks sends back, with the game and the turn it was for.
enum Out {
    Reply(u32, Move),
    Judged(u32, usize, Verdict),
}

pub struct Game {
    pub level: Level,
    /// The person has the first side.
    pub first: bool,
    /// Every position so far; the last one is on the board.
    pub line: Vec<Pos>,
    pub turns: Vec<Turn>,
    /// Counts up whenever thoughts in progress stop mattering.
    no: u32,
    ask: std::sync::mpsc::Sender<Ask>,
    hear: std::sync::mpsc::Receiver<Out>,
    pub waiting: u32,
    pub chosen: Option<u8>,
    /// A piece in the hand.
    pub held: bool,
    /// Which piece to turn into, for this move.
    pub becoming: Option<Move>,
    /// When the last one moved, to let it glide.
    pub moved: Option<Instant>,
    /// The list of moves is to show its end.
    pub follow: bool,
    /// Where the board is on screen.
    pub inside: crate::gfx::Rect,
}

struct Ask {
    no: u32,
    line: Vec<Pos>,
    made: Vec<Move>,
    /// Judge the last move instead of finding the next.
    judge: bool,
    before: f32,
    level: Level,
}

/// Well-known beginnings.
const OPENINGS: [&str; 26] = [
    "e2e4 e7e5 g1f3 b8c6 f1b5 a7a6 b5a4 g8f6 e1g1 f8e7 f1e1 b7b5 a4b3 d7d6 c2c3 e8g8",
    "e2e4 e7e5 g1f3 b8c6 f1b5 g8f6 e1g1 f6e4 d2d4 e4d6 b5c6 d7c6",
    "e2e4 e7e5 g1f3 b8c6 f1c4 f8c5 c2c3 g8f6 d2d3 d7d6 e1g1 a7a6",
    "e2e4 e7e5 g1f3 b8c6 f1c4 f8c5 b2b4 c5b4 c2c3 b4a5 d2d4",
    "e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 d2d3 f8e7 e1g1 e8g8",
    "e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 f3g5 d7d5 e4d5 c6a5",
    "e2e4 e7e5 g1f3 b8c6 d2d4 e5d4 f3d4 g8f6 b1c3 f8b4",
    "e2e4 e7e5 g1f3 b8c6 b1c3 g8f6 f1b5 f8b4",
    "e2e4 e7e5 g1f3 g8f6 f3e5 d7d6 e5f3 f6e4 d2d4 d6d5",
    "e2e4 e7e5 b1c3 g8f6 f2f4 d7d5",
    "e2e4 e7e5 f2f4 e5f4 g1f3 g7g5",
    "e2e4 c7c5 g1f3 d7d6 d2d4 c5d4 f3d4 g8f6 b1c3 a7a6 c1e3 e7e5",
    "e2e4 c7c5 g1f3 b8c6 d2d4 c5d4 f3d4 g8f6 b1c3 d7d6",
    "e2e4 c7c5 g1f3 e7e6 d2d4 c5d4 f3d4 a7a6",
    "e2e4 c7c5 c2c3 d7d5 e4d5 d8d5 d2d4",
    "e2e4 e7e6 d2d4 d7d5 b1c3 g8f6 c1g5 f8e7",
    "e2e4 e7e6 d2d4 d7d5 e4e5 c7c5 c2c3 b8c6 g1f3",
    "e2e4 c7c6 d2d4 d7d5 b1c3 d5e4 c3e4 c8f5 e4g3 f5g6",
    "e2e4 c7c6 d2d4 d7d5 e4e5 c8f5 g1f3 e7e6",
    "e2e4 d7d5 e4d5 d8d5 b1c3 d5a5 d2d4 g8f6",
    "d2d4 d7d5 c2c4 e7e6 b1c3 g8f6 c1g5 f8e7 e2e3 e8g8 g1f3",
    "d2d4 d7d5 c2c4 c7c6 g1f3 g8f6 b1c3 d5c4 a2a4 c8f5",
    "d2d4 d7d5 g1f3 g8f6 c1f4 e7e6 e2e3 c7c5 c2c3 b8c6",
    "d2d4 g8f6 c2c4 g7g6 b1c3 f8g7 e2e4 d7d6 g1f3 e8g8",
    "d2d4 g8f6 c2c4 e7e6 b1c3 f8b4 e2e3 e8g8 f1d3 d7d5",
    "c2c4 e7e5 b1c3 g8f6 g1f3 b8c6",
];

/// The openings that go on from here, and their next move.
fn openings(made: &[Move]) -> Vec<Move> {
    let read = |s: &str| Some(Move { from: spot(s.get(..2)?)?, to: spot(s.get(2..4)?)?, into: 0 });
    OPENINGS
        .iter()
        .filter_map(|o| {
            let mut o = o.split(' ').filter_map(read);
            made.iter().all(|m| o.next() == Some(*m)).then(|| o.next())?
        })
        .collect()
}

fn answer(a: &Ask, seed: &mut u64) -> Option<Move> {
    let mut roll = |n: i32| {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed % n as u64) as i32
    };
    let (p, line) = (a.line.last()?, &a.line[..a.line.len() - 1]);
    let known = openings(&a.made);
    if !known.is_empty() && (a.level != Level::Easy || roll(2) == 0) {
        return Some(known[roll(known.len() as i32) as usize]);
    }
    let all = p.moves();
    let (depth, slip) = match a.level {
        Level::Hard => return think(p, line, all, 30, 900).0,
        Level::Medium => (3, 45),
        Level::Easy => (1, 170),
    };
    // each is weighed on its own, with a hand that trembles
    let mut s = Search::new(line, 700);
    all.into_iter().max_by_key(|m| -s.deep(&p.after(*m), depth - 1, -FAR, FAR, 1) + roll(slip * 2) - slip)
}

fn work(asks: std::sync::mpsc::Receiver<Ask>, out: std::sync::mpsc::Sender<Out>) {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    let mut seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
    let mut waiting = std::collections::VecDeque::<Ask>::new();
    while let Some(a) = waiting.pop_front().or_else(|| asks.recv().ok()) {
        waiting.extend(asks.try_iter());
        waiting.retain(|w| w.no >= a.no);
        if waiting.iter().any(|w| w.no > a.no) {
            continue; // taken back or started over meanwhile
        }
        let n = a.made.len();
        let r = if a.judge {
            let (m, p) = (a.made[n - 1], &a.line[n - 1]);
            let before = (n > 1).then(|| (a.made[n - 2], a.line[n - 2].takes(a.made[n - 2]), a.before));
            let known = openings(&a.made[..n - 1]).contains(&m);
            Out::Judged(a.no, n - 1, judge(&a.line[..n - 1], p, m, before, known, 12, 220))
        } else {
            match answer(&a, &mut seed) {
                Some(m) => Out::Reply(a.no, m),
                None => continue,
            }
        };
        if out.send(r).is_err() {
            return;
        }
    }
}

impl Game {
    pub fn new(level: Level, first: bool) -> Game {
        let (ask, asks) = std::sync::mpsc::channel();
        let (out, hear) = std::sync::mpsc::channel();
        std::thread::spawn(move || work(asks, out));
        let mut g = Game { level, first, line: vec![Pos::new()], turns: vec![], no: 0, ask, hear, waiting: 0, chosen: None, held: false, becoming: None, moved: None, follow: false, inside: Default::default() };
        g.reply();
        g
    }

    pub fn now(&self) -> &Pos {
        self.line.last().expect("never empty")
    }

    pub fn mine(&self) -> bool {
        self.now().first == self.first && self.over().is_none()
    }

    /// Why it's over, and who won: 1 the person, -1 the other, 0 nobody.
    pub fn over(&self) -> Option<(&'static str, i32)> {
        let p = self.now();
        if p.moves().is_empty() {
            return Some(if p.alarm() { ("Checkmate", if p.first == self.first { -1 } else { 1 }) } else { ("Stalemate", 0) });
        }
        if self.line.iter().filter(|o| plain(o) == plain(p)).count() >= 3 {
            return Some(("Same position three times", 0));
        }
        (p.quiet >= 100).then_some(("Fifty quiet moves", 0)).or(p.bare().then_some(("Too few pieces left", 0)))
    }

    fn send(&mut self, judge: bool) {
        let made: Vec<Move> = self.turns.iter().map(|t| t.m).collect();
        let before = self.turns.len().checked_sub(2).and_then(|i| self.turns[i].verdict.as_ref()).map_or(0.0, |v| v.lost);
        if self.ask.send(Ask { no: self.no, line: self.line.clone(), made, judge, before, level: self.level }).is_ok() {
            self.waiting += 1;
        }
    }

    fn reply(&mut self) {
        if self.now().first != self.first && self.over().is_none() {
            self.send(false);
        }
    }

    pub fn play(&mut self, m: Move) {
        let name = self.now().name(m);
        self.line.push(self.now().after(m));
        self.turns.push(Turn { m, name, verdict: None });
        (self.chosen, self.held, self.becoming, self.moved) = (None, false, None, Some(Instant::now()));
        self.follow = true;
        self.send(true);
        self.reply();
    }

    /// Takes what has been thought meanwhile. Gives the turns that have been judged.
    pub fn listen(&mut self) -> Vec<usize> {
        let mut judged = vec![];
        while let Ok(o) = self.hear.try_recv() {
            match o {
                Out::Reply(no, m) if no == self.no && self.now().moves().contains(&m) => {
                    self.waiting -= 1;
                    self.play(m);
                }
                Out::Judged(no, i, v) if no == self.no && i < self.turns.len() => {
                    self.waiting -= 1;
                    self.turns[i].verdict = Some(v);
                    judged.push(i);
                }
                _ => {}
            }
        }
        judged
    }

    /// Back to before the person's last move.
    pub fn back(&mut self) {
        let mut n = self.turns.len();
        while n > 0 {
            n -= 1;
            if self.line[n].first == self.first {
                self.cut(n);
                return;
            }
        }
    }

    fn cut(&mut self, n: usize) {
        self.turns.truncate(n);
        self.line.truncate(n + 1);
        self.no += 1;
        (self.waiting, self.chosen, self.held, self.becoming, self.moved) = (0, None, false, None, None);
    }

    pub fn again(&mut self, first: bool) {
        self.first = first;
        self.cut(0);
        self.reply();
    }

    pub fn count(&self, rank: Rank, mine: bool) -> usize {
        self.turns.iter().enumerate().filter(|(i, t)| (self.line[*i].first == self.first) == mine && t.verdict.as_ref().is_some_and(|v| v.rank == rank)).count()
    }
}

/// Colin M. L. Burnett's drawings (see assets/shapes-LICENSE.txt): each one's area, its edge, and the lines on it.
pub const SHAPES: [(&str, crate::icons::Icon); 18] = [
    ("p0", (45.0, &[("M22.5 9 C20.29 9 18.5 10.79 18.5 13 C18.5 13.89 18.79 14.71 19.28 15.38 C17.33 16.5 16 18.59 16 21 C16 23.03 16.94 24.84 18.41 26.03 C15.41 27.09 11 31.58 11 39.5 L34 39.5 C34 31.58 29.59 27.09 26.59 26.03 C28.06 24.84 29 23.03 29 21 C29 18.59 27.67 16.5 25.72 15.38 C26.21 14.71 26.5 13.89 26.5 13 C26.5 10.79 24.71 9 22.5 9 Z", 0.0)])),
    ("p1", (45.0, &[("M22.5 9 C20.29 9 18.5 10.79 18.5 13 C18.5 13.89 18.79 14.71 19.28 15.38 C17.33 16.5 16 18.59 16 21 C16 23.03 16.94 24.84 18.41 26.03 C15.41 27.09 11 31.58 11 39.5 L34 39.5 C34 31.58 29.59 27.09 26.59 26.03 C28.06 24.84 29 23.03 29 21 C29 18.59 27.67 16.5 25.72 15.38 C26.21 14.71 26.5 13.89 26.5 13 C26.5 10.79 24.71 9 22.5 9 Z", 1.5)])),
    ("p2", (45.0, &[])),
    ("n0", (45.0, &[("M22 10.3 C32.5 11.3 38.5 18.3 38 39.3 L15 39.3 C15 30.3 25 32.8 23 18.3", 0.0), ("M24 18.3 C24.38 21.21 18.45 25.67 16 27.3 C13 29.3 13.18 31.64 11 31.3 C9.96 30.36 12.41 28.26 11 28.3 C10 28.3 11.19 29.53 10 30.3 C9 30.3 6 31.3 6 26.3 C6 24.3 12 14.3 12 14.3 C12 14.3 13.89 12.4 14 10.8 C13.27 9.81 13.5 8.8 13.5 7.8 C14.5 6.8 16.5 10.3 16.5 10.3 L18.5 10.3 C18.5 10.3 19.28 8.31 21 7.3 C22 7.3 22 10.3 22 10.3", 0.0)])),
    ("n1", (45.0, &[("M22 10.3 C32.5 11.3 38.5 18.3 38 39.3 L15 39.3 C15 30.3 25 32.8 23 18.3", 1.5), ("M24 18.3 C24.38 21.21 18.45 25.67 16 27.3 C13 29.3 13.18 31.64 11 31.3 C9.96 30.36 12.41 28.26 11 28.3 C10 28.3 11.19 29.53 10 30.3 C9 30.3 6 31.3 6 26.3 C6 24.3 12 14.3 12 14.3 C12 14.3 13.89 12.4 14 10.8 C13.27 9.81 13.5 8.8 13.5 7.8 C14.5 6.8 16.5 10.3 16.5 10.3 L18.5 10.3 C18.5 10.3 19.28 8.31 21 7.3 C22 7.3 22 10.3 22 10.3", 1.5)])),
    ("n2", (45.0, &[("M9.5 25.8 A0.5 0.5 0 1 1 8.5 25.8 A0.5 0.5 0 1 1 9.5 25.8 Z", 1.5), ("M14.9 15.9 L14.1 17.3", 1.5)])),
    ("b0", (45.0, &[("M9 36.6 C12.39 35.63 19.11 37.03 22.5 34.6 C25.89 37.03 32.61 35.63 36 36.6 C36 36.6 37.65 37.14 39 38.6 C38.32 39.57 37.35 39.59 36 39.1 C32.61 38.13 25.89 39.56 22.5 38.1 C19.11 39.56 12.39 38.13 9 39.1 C7.65 39.59 6.68 39.57 6 38.6 C7.35 37.14 9 36.6 9 36.6 Z", 0.0), ("M15 32.6 C17.5 35.1 27.5 35.1 30 32.6 C30.5 31.1 30 30.6 30 30.6 C30 28.1 27.5 26.6 27.5 26.6 C33 25.1 33.5 15.1 22.5 11.1 C11.5 15.1 12 25.1 17.5 26.6 C17.5 26.6 15 28.1 15 30.6 C15 30.6 14.5 31.1 15 32.6 Z", 0.0), ("M25 8.6 A2.5 2.5 0 1 1 20 8.6 A2.5 2.5 0 1 1 25 8.6 Z", 0.0)])),
    ("b1", (45.0, &[("M9 36.6 C12.39 35.63 19.11 37.03 22.5 34.6 C25.89 37.03 32.61 35.63 36 36.6 C36 36.6 37.65 37.14 39 38.6 C38.32 39.57 37.35 39.59 36 39.1 C32.61 38.13 25.89 39.56 22.5 38.1 C19.11 39.56 12.39 38.13 9 39.1 C7.65 39.59 6.68 39.57 6 38.6 C7.35 37.14 9 36.6 9 36.6 Z", 1.5), ("M15 32.6 C17.5 35.1 27.5 35.1 30 32.6 C30.5 31.1 30 30.6 30 30.6 C30 28.1 27.5 26.6 27.5 26.6 C33 25.1 33.5 15.1 22.5 11.1 C11.5 15.1 12 25.1 17.5 26.6 C17.5 26.6 15 28.1 15 30.6 C15 30.6 14.5 31.1 15 32.6 Z", 1.5), ("M25 8.6 A2.5 2.5 0 1 1 20 8.6 A2.5 2.5 0 1 1 25 8.6 Z", 1.5)])),
    ("b2", (45.0, &[("M17.5 26.6 L27.5 26.6 M15 30.6 L30 30.6 M22.5 16.1 L22.5 21.1 M20 18.6 L25 18.6", 1.5)])),
    ("r0", (45.0, &[("M9 39.3 L36 39.3 L36 36.3 L9 36.3 L9 39.3 Z", 0.0), ("M12 36.3 L12 32.3 L33 32.3 L33 36.3 L12 36.3 Z", 0.0), ("M11 14.3 L11 9.3 L15 9.3 L15 11.3 L20 11.3 L20 9.3 L25 9.3 L25 11.3 L30 11.3 L30 9.3 L34 9.3 L34 14.3", 0.0), ("M34 14.3 L31 17.3 L14 17.3 L11 14.3", 0.0), ("M31 17.3 L31 29.8 L14 29.8 L14 17.3", 0.0), ("M31 29.8 L32.5 32.3 L12.5 32.3 L14 29.8", 0.0)])),
    ("r1", (45.0, &[("M9 39.3 L36 39.3 L36 36.3 L9 36.3 L9 39.3 Z", 1.5), ("M12 36.3 L12 32.3 L33 32.3 L33 36.3 L12 36.3 Z", 1.5), ("M11 14.3 L11 9.3 L15 9.3 L15 11.3 L20 11.3 L20 9.3 L25 9.3 L25 11.3 L30 11.3 L30 9.3 L34 9.3 L34 14.3", 1.5), ("M34 14.3 L31 17.3 L14 17.3 L11 14.3", 1.5), ("M31 17.3 L31 29.8 L14 29.8 L14 17.3", 1.5), ("M31 29.8 L32.5 32.3 L12.5 32.3 L14 29.8", 1.5)])),
    ("r2", (45.0, &[("M11 14.3 L34 14.3", 1.5), ("M12 32.3 L33 32.3", 1.5), ("M14 29.8 L31 29.8", 1.5), ("M14 17.3 L31 17.3", 1.5), ("M12 36.3 L33 36.3", 1.5)])),
    ("q0", (45.0, &[("M9 26 C17.5 24.5 30 24.5 36 26 L38.5 13.5 L31 25 L30.7 10.9 L25.5 24.5 L22.5 10 L19.5 24.5 L14.3 10.9 L14 25 L6.5 13.5 L9 26 Z", 0.0), ("M9 26 C9 28 10.5 28 11.5 30 C12.5 31.5 12.5 31 12 33.5 C10.5 34.5 11 36 11 36 C9.5 37.5 11 38.5 11 38.5 C17.5 39.5 27.5 39.5 34 38.5 C34 38.5 35.5 37.5 34 36 C34 36 34.5 34.5 33 33.5 C32.5 31 32.5 31.5 33.5 30 C34.5 28 36 28 36 26 C27.5 24.5 17.5 24.5 9 26 Z", 0.0), ("M4 12 A2 2 0 1 1 8 12 A2 2 0 1 1 4 12 Z", 0.0), ("M12 9 A2 2 0 1 1 16 9 A2 2 0 1 1 12 9 Z", 0.0), ("M20.5 8 A2 2 0 1 1 24.5 8 A2 2 0 1 1 20.5 8 Z", 0.0), ("M29 9 A2 2 0 1 1 33 9 A2 2 0 1 1 29 9 Z", 0.0), ("M37 12 A2 2 0 1 1 41 12 A2 2 0 1 1 37 12 Z", 0.0)])),
    ("q1", (45.0, &[("M9 26 C17.5 24.5 30 24.5 36 26 L38.5 13.5 L31 25 L30.7 10.9 L25.5 24.5 L22.5 10 L19.5 24.5 L14.3 10.9 L14 25 L6.5 13.5 L9 26 Z", 1.5), ("M9 26 C9 28 10.5 28 11.5 30 C12.5 31.5 12.5 31 12 33.5 C10.5 34.5 11 36 11 36 C9.5 37.5 11 38.5 11 38.5 C17.5 39.5 27.5 39.5 34 38.5 C34 38.5 35.5 37.5 34 36 C34 36 34.5 34.5 33 33.5 C32.5 31 32.5 31.5 33.5 30 C34.5 28 36 28 36 26 C27.5 24.5 17.5 24.5 9 26 Z", 1.5), ("M4 12 A2 2 0 1 1 8 12 A2 2 0 1 1 4 12 Z", 1.5), ("M12 9 A2 2 0 1 1 16 9 A2 2 0 1 1 12 9 Z", 1.5), ("M20.5 8 A2 2 0 1 1 24.5 8 A2 2 0 1 1 20.5 8 Z", 1.5), ("M29 9 A2 2 0 1 1 33 9 A2 2 0 1 1 29 9 Z", 1.5), ("M37 12 A2 2 0 1 1 41 12 A2 2 0 1 1 37 12 Z", 1.5)])),
    ("q2", (45.0, &[("M11.5 30 C15 29 30 29 33.5 30", 1.5), ("M12 33.5 C18 32.5 27 32.5 33 33.5", 1.5)])),
    ("k0", (45.0, &[("M22.5 25 C22.5 25 27 17.5 25.5 14.5 C25.5 14.5 24.5 12 22.5 12 C20.5 12 19.5 14.5 19.5 14.5 C18 17.5 22.5 25 22.5 25", 0.0), ("M12.5 37 C18 40.5 27 40.5 32.5 37 L32.5 30 C32.5 30 41.5 25.5 38.5 19.5 C34.5 13 25 16 22.5 23.5 L22.5 27 L22.5 23.5 C20 16 10.5 13 6.5 19.5 C3.5 25.5 12.5 30 12.5 30 L12.5 37", 0.0)])),
    ("k1", (45.0, &[("M22.5 25 C22.5 25 27 17.5 25.5 14.5 C25.5 14.5 24.5 12 22.5 12 C20.5 12 19.5 14.5 19.5 14.5 C18 17.5 22.5 25 22.5 25", 1.5), ("M12.5 37 C18 40.5 27 40.5 32.5 37 L32.5 30 C32.5 30 41.5 25.5 38.5 19.5 C34.5 13 25 16 22.5 23.5 L22.5 27 L22.5 23.5 C20 16 10.5 13 6.5 19.5 C3.5 25.5 12.5 30 12.5 30 L12.5 37", 1.5), ("M22.5 11.63 L22.5 6 M20 8 L25 8", 1.5)])),
    ("k2", (45.0, &[("M12.5 30 C18 27 27 27 32.5 30 M12.5 33.5 C18 30.5 27 30.5 32.5 33.5 M12.5 37 C18 34 27 34 32.5 37", 1.5)])),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn count(p: &Pos, depth: u32) -> u64 {
        if depth == 0 { 1 } else { p.moves().into_iter().map(|m| count(&p.after(m), depth - 1)).sum() }
    }

    fn mv(s: &str) -> Move {
        Move { from: spot(&s[..2]).unwrap(), to: spot(&s[2..4]).unwrap(), into: 0 }
    }

    /// The well-known numbers of ways the first few moves can go.
    #[test]
    fn every_rule_is_there() {
        for (p, depth, n) in [
            ("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -", 3, 8902),
            ("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq -", 3, 97862),
            ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - -", 4, 43238),
            ("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq -", 3, 9467),
            ("rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ -", 3, 62379),
        ] {
            assert_eq!(count(&Pos::read(p), depth), n, "{p}");
        }
    }

    #[test]
    fn it_finds_what_wins() {
        for (p, best) in [
            ("6k1/5ppp/8/8/8/8/5PPP/R5K1 w - -", "a1a8"),
            ("r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq -", "h5f7"),
            ("4k3/8/8/3q4/8/4N3/8/4K3 w - -", "e3d5"),
        ] {
            let p = Pos::read(p);
            assert_eq!(think(&p, &[], p.moves(), 5, 5000).0, Some(mv(best)));
        }
        // over in two
        let p = Pos::read("7k/8/8/8/8/8/R7/1R2K3 w - -");
        assert!(think(&p, &[], p.moves(), 5, 5000).1 > WON - 10);
    }

    #[test]
    fn moves_are_judged() {
        // by depth, as a busy computer gets less far in the same time
        let judged = |p: &str, m: &str, before| judge(&[], &Pos::read(p), mv(m), before, false, 6, 60_000);
        // gives the most away
        let v = judged("rnbqkbnr/ppp1pppp/8/3p4/4P3/8/PPPP1PPP/RNBQKBNR w KQkq -", "d1g4", None);
        assert_eq!(v.rank, Rank::Blunder);
        assert!(v.better.is_some() && v.score < -300);
        // far behind already, and the last piece goes too
        assert_eq!(judged("r1bq1rk1/5ppp/8/8/8/5N2/5PPP/5RK1 w - -", "f3d4", None).rank, Rank::Inaccuracy);
        // gives it for the end
        assert_eq!(judged("5r1k/6pp/7N/8/2Q5/8/6PP/6K1 w - -", "c4g8", None).rank, Rank::Brilliant);
        assert_eq!(judged("4k3/8/8/3q4/8/4N3/8/4K3 w - -", "e3d5", None).rank, Rank::Great);
        // what stood there for free is left standing
        assert_eq!(judged("rnb1kbnr/pppp1ppp/8/4p3/4P1q1/5N1P/PPPP1PP1/RNBQKB1R w KQkq -", "a2a3", Some((mv("d8g4"), false, 0.4))).rank, Rank::Miss);
        assert_eq!(openings(&[]).len(), OPENINGS.len());
        for o in OPENINGS {
            let mut p = Pos::new();
            for m in o.split(' ').map(mv) {
                assert!(p.moves().contains(&m), "{o}");
                p = p.after(m);
            }
        }
    }

    #[test]
    fn moves_get_their_names() {
        let p = Pos::read("r3k2r/8/8/8/8/8/4P3/R3K2R w KQkq -");
        assert_eq!([p.name(mv("e1g1")), p.name(mv("e1c1")), p.name(mv("a1a8")), p.name(mv("e2e4"))], ["O-O", "O-O-O", "Rxa8+", "e4"]);
        let p = Pos::read("4k3/8/8/8/8/8/3K4/R6R w - -");
        assert_eq!([p.name(mv("a1e1")), p.name(Move { into: Q, ..mv("a1a8") })], ["Rae1+", "Ra8=Q+"]);
    }

    /// Both sides at every level, to the end, taking back now and then.
    #[test]
    fn whole_games_end() {
        for level in [Level::Easy, Level::Medium] {
            let mut g = Game::new(level, true);
            let (mut seed, t) = (7u64, Instant::now());
            while g.over().is_none() && g.turns.len() < 24 {
                assert!(t.elapsed().as_secs() < 60, "stuck after {} turns", g.turns.len());
                g.listen();
                if g.mine() {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    if seed >> 60 == 3 {
                        g.back();
                    }
                    let m = g.now().moves();
                    g.play(m[(seed >> 33) as usize % m.len()]);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(g.line.len(), g.turns.len() + 1);
        }
    }
}
