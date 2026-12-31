//! Times how long songs really run on every device of the account, from looking at what is playing every few seconds. Spotify's own log only
//! knows when a song began, and says nothing when the same one begins again.

const COUNTS: i64 = 30_000;
const SLACK: i64 = 15_000;
/// Longer between two looks and nobody knows what happened: the log decides.
const GAP: i64 = 60_000;
/// Paused for this long, a song counts as over.
const REST: i64 = 600_000;

/// One look at the cluster. All times in ms on Spotify's clock.
#[derive(Clone, Default, PartialEq)]
pub struct Look { pub uri: String, pub id: String, pub device: String, pub own: bool, pub playing: bool, pub pos: i64, pub ts: i64, pub len: i64, pub now: i64 }

/// One play. `sure`: seen from its start to its end.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard { pub uri: String, pub at: i64, pub ms: i64, pub own: i64, pub sure: bool }

#[derive(Default)]
pub struct Watch { last: Option<Look>, pub song: Option<Heard>, pub done: Vec<Heard>, /** Watched without a gap since. */ pub since: i64 }

impl Look {
    fn at(&self, t: i64) -> i64 {
        if self.playing { (self.pos + (t - self.ts).max(0)).min(self.len.max(self.pos)) } else { self.pos }
    }
}

impl Watch {
    pub fn see(&mut self, n: Look) {
        let Some(o) = self.last.clone() else { return self.first(n) };
        if n.now < o.now { return } // an answer that came late
        if n.now - o.now > GAP {
            self.end(false);
            return self.first(n);
        }
        let edge = Look { now: 0, ..n.clone() } != Look { now: 0, ..o.clone() };
        // the old state held until the new one began
        let until = if edge { n.ts.clamp(o.now, n.now) } else { n.now };
        let (was, is) = (o.at(o.now), o.at(until));
        if o.playing && until > o.ts + o.len - o.pos + SLACK {
            if let Some(s) = &mut self.song { s.sure = false } // over, and nobody said so
        }
        let back = edge && n.pos < 3000 && is > COUNTS;
        let other = edge && n.device == o.device && n.id != o.id && (n.pos - is).abs() > 5000;
        if n.uri == o.uri && !back && !other {
            // a pause between two looks shows in the position, a jump back doesn't
            let run = if edge && n.pos >= was { (is - was).min(n.pos - was) } else { is - was };
            self.add(run, o.own);
            if edge { self.add(n.at(n.now) - n.at(until), n.own) }
        } else {
            let zero = n.ts - n.pos;
            let whole = zero >= o.now - 2000; // it began after the last look
            let at = if whole { zero } else { until };
            self.add(o.at(at.clamp(o.now, until)) - was, o.own);
            self.end(true);
            self.song = Some(Heard { uri: n.uri.clone(), at, ms: 0, own: 0, sure: true });
            self.add(n.at(n.now) - if whole { 0 } else { n.at(until) }, n.own);
        }
        self.last = Some(n);
    }

    /// What ran before the first look is the log's.
    fn first(&mut self, n: Look) {
        self.since = n.now;
        self.song = Some(Heard { uri: n.uri.clone(), at: n.now, ms: 0, own: 0, sure: false });
        self.last = Some(n);
    }

    fn add(&mut self, ms: i64, own: bool) {
        if let Some(s) = &mut self.song { s.ms += ms; if own { s.own += ms } }
    }

    fn end(&mut self, sure: bool) {
        if let Some(mut s) = self.song.take() { s.sure &= sure; self.done.push(s) }
        let old = self.done.len().saturating_sub(500);
        self.done.drain(..old);
    }
}

/// The finished plays behind every entry of the log, `starts`, in order; None where nobody watched all of it. The log names a song once
/// however often it ran in a row.
pub fn measured(w: &Watch, starts: &[(i64, &str)]) -> Vec<Option<Vec<Heard>>> {
    let owner = |h: &Heard| starts.iter().rposition(|s| s.0 <= h.at + SLACK && s.1 == h.uri);
    let mut out: Vec<_> = starts.iter().map(|s| (w.since > 0 && w.since <= s.0 + SLACK).then(Vec::new)).collect();
    // one that was paused long ago is over, as far as counting goes
    let resting = w.last.as_ref().is_some_and(|l| !l.playing && l.now - l.ts > REST);
    let on = w.song.as_ref().filter(|_| !resting);
    for h in w.done.iter().chain(w.song.iter().filter(|_| resting)) {
        if let Some(i) = owner(h) {
            if h.sure {
                out[i].iter_mut().for_each(|v| v.push(h.clone()));
            } else {
                out[i] = None;
            }
        }
    }
    let on = on.and_then(owner);
    for (i, o) in out.iter_mut().enumerate() {
        if on == Some(i) {
            *o = Some(vec![]); // still on: wait
        } else if o.as_ref().is_some_and(|v| v.is_empty()) {
            *o = None;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Plays a script of (when, uri, id, device, playing, pos) and looks every `step` s.
    fn run(script: &[(i64, &str, &str, &str, bool, i64)], step: i64, to: i64) -> Watch {
        let mut w = Watch::default();
        for now in (0..=to).step_by(step as usize) {
            let s = script.iter().rev().find(|s| s.0 <= now).unwrap();
            w.see(Look { uri: s.1.into(), id: s.2.into(), device: s.3.into(), own: s.3 == "pc", playing: s.4, pos: s.5 * 1000, ts: s.0 * 1000, len: 200_000, now: now * 1000 });
        }
        w
    }
    fn got(w: &Watch) -> Vec<(String, i64, bool)> { w.done.iter().skip(1).map(|h| (h.uri.clone(), h.ms / 1000, h.sure)).collect() }
    const Z: (i64, &str, &str, &str, bool, i64) = (0, "z", "0", "ph", false, 0);

    #[test] fn all_cases() {
        for step in [1, 5, 10, 15] {
            let a = |v: &[(i64, bool)]| v.iter().map(|x| ("a".to_string(), x.0, x.1)).collect::<Vec<_>>();
            // pause and resume: one play
            let w = run(&[Z, (20, "a","1","ph",true,0), (70,"a","1","ph",false,50), (170,"a","1","ph",true,50), (320,"b","2","ph",true,0)], step, 340);
            assert_eq!(got(&w), a(&[(200, true)]), "pause {step}");
            // a pause too short to be seen
            let w = run(&[Z, (20, "a","1","ph",true,0), (71,"a","1","ph",false,51), (74,"a","1","ph",true,51), (223,"b","2","ph",true,0)], step, 240);
            assert_eq!(got(&w), a(&[(200, true)]), "short pause {step}");
            // started again, then repeat-one with and without a new id
            let w = run(&[Z, (20, "a","1","ph",true,0), (120,"a","1","ph",true,0), (320,"a","2","ph",true,0), (520,"a","2","ph",true,0), (720,"b","3","ph",true,0)], step, 740);
            assert_eq!(got(&w), a(&[(100,true),(200,true),(200,true),(200,true)]), "again {step}");
            // seek forward 100 s, later back 50 s
            let w = run(&[Z, (20, "a","1","ph",true,0), (60,"a","1","ph",true,140), (90,"a","1","ph",true,120), (170,"b","3","ph",true,0)], step, 190);
            assert_eq!(got(&w), a(&[(150,true)]), "seek {step}");
            // to the PC and on
            let w = run(&[Z, (20, "a","1","ph",true,0), (60,"a","9","pc",true,40), (220,"b","3","ph",true,0)], step, 240);
            assert_eq!((got(&w), w.done[1].own), (a(&[(200,true)]), 160_000), "transfer {step}");
            // crossfade 12 s
            let w = run(&[Z, (20, "a","1","ph",true,0), (208,"b","2","ph",true,0)], step, 220);
            assert_eq!(got(&w), a(&[(188,true)]), "fade {step}");
            // the end was never announced
            let w = run(&[Z, (20, "a","1","ph",true,0), (900,"b","2","ph",true,0)], step, 920);
            assert_eq!(got(&w), a(&[(200,false)]), "silent end {step}");
        }
    }
    #[test] fn sleep_and_the_log() {
        let mut w = run(&[Z, (20, "a","1","ph",true,0)], 10, 100);
        let l = |now, uri: &str| Look { uri: uri.into(), id: uri.into(), device: "ph".into(), playing: true, ts: now, len: 200_000, now, ..Default::default() };
        w.since = 1;
        let starts = [(20_000, "a"), (4_000_000, "b"), (4_050_000, "c")];
        assert_eq!(measured(&w, &starts)[0], Some(vec![])); // still on
        w.see(l(4_000_000, "b"));
        assert_eq!((w.done.last().unwrap().sure, &measured(&w, &starts)[0]), (false, &None));
        let mut w = run(&[Z, (20, "a","1","ph",true,0), (220,"a","2","ph",true,0), (420,"b","3","ph",true,0), (425,"a","4","pc",true,0), (625,"c","5","ph",true,0)], 5, 640);
        w.since = 1;
        let starts = [(21_000, "a"), (421_000, "b"), (426_000, "a"), (626_000, "c")];
        let of = |i: usize| measured(&w, &starts)[i].clone().map(|v| v.iter().map(|h| (h.at, h.ms, h.own)).collect::<Vec<_>>());
        assert_eq!(of(0), Some(vec![(20_000, 200_000, 0), (220_000, 200_000, 0)]));
        assert_eq!(of(2), Some(vec![(425_000, 200_000, 200_000)])); // Rustify's own
        // paused for good: counted without waiting for the next song
        let mut w = run(&[Z, (20, "a","1","ph",true,0), (90,"a","1","ph",false,70)], 10, 120);
        w.since = 1;
        assert_eq!(measured(&w, &starts[..1])[0], Some(vec![]));
        for m in 3..15 {
            w.see(Look { uri: "a".into(), id: "1".into(), device: "ph".into(), pos: 70_000, ts: 90_000, len: 200_000, now: m * 55_000, ..Default::default() });
        }
        assert_eq!(measured(&w, &starts[..1])[0].as_ref().map(|v| v[0].ms), Some(70_000));
    }
}
