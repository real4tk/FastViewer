// The one animation system. Every value that moves is an `Anim`: a tween (fixed time, curve) or a spring (settles by
// physics). Both are evaluated in closed form from the time they started, so an animation follows exactly the same
// path at 60, 144 or 500 Hz, and every new target starts from the current value and speed (interruptible, no jump).
//
// Reading a running app-driven anim (`get`) marks the frame "active", which keeps the screen-paced ticks coming;
// nothing running = no ticks = no CPU. Compositor anims (`to_comp`) are run by DirectComposition itself: reading
// them only books a wake-up at their end, so the app draws nothing while they play.
use std::{cell::Cell, sync::OnceLock, time::Instant};

static EPOCH: OnceLock<Instant> = OnceLock::new();
thread_local! {
    static NOW: Cell<f64> = const { Cell::new(0.0) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static WAKE: Cell<f64> = const { Cell::new(f64::INFINITY) };
}

/// Seconds on the animation clock (monotonic).
pub fn clock() -> f64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64()
}
/// The time every animation in this frame is evaluated at (the screen refresh the frame is for).
pub fn now() -> f64 {
    NOW.with(|n| n.get())
}
pub fn set_now(t: f64) {
    NOW.with(|n| n.set(t));
}
pub fn mark_active() {
    ACTIVE.with(|a| a.set(true));
}
pub fn take_active() -> bool {
    ACTIVE.with(|a| a.replace(false))
}
pub fn wake_at(t: f64) {
    WAKE.with(|w| w.set(w.get().min(t)));
}
pub fn take_wake() -> f64 {
    WAKE.with(|w| w.replace(f64::INFINITY))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Curve {
    Linear,
    /// Decelerating (ease-out cubic): Windows-like.
    Out3,
    InOut3,
    /// response = seconds per oscillation, damping 1 = no overshoot, < 1 overshoots a little and settles.
    Spring { response: f32, damping: f32 },
}

impl Curve {
    /// Can DirectComposition run it exactly (a cubic polynomial in time)?
    pub fn compositor(&self) -> bool {
        true // springs too: sent as sampled cubic pieces (`Anim::comp_map`)
    }
    fn ease(&self, u: f32) -> (f32, f32) {
        match self {
            Curve::Linear => (u, 1.0),
            Curve::Out3 => (1.0 - (1.0 - u).powi(3), 3.0 * (1.0 - u).powi(2)),
            Curve::InOut3 => {
                if u < 0.5 {
                    (4.0 * u * u * u, 12.0 * u * u)
                } else {
                    (1.0 - (2.0 - 2.0 * u).powi(3) / 2.0, 3.0 * (2.0 - 2.0 * u).powi(2))
                }
            }
            Curve::Spring { .. } => (u, 1.0),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Anim {
    from: f32,
    to: f32,
    v0: f32,
    start: f64,
    dur: f32,
    curve: Curve,
    comp: bool,
    /// Changes whenever a new target is set (the renderer uses it to know a compositor anim is new).
    pub ver: u32,
}

impl Anim {
    pub const fn new(v: f32) -> Anim {
        Anim { from: v, to: v, v0: 0.0, start: 0.0, dur: 0.0, curve: Curve::Linear, comp: false, ver: 0 }
    }

    /// Value, velocity per second, finished?
    fn eval(&self, t: f64) -> (f32, f32, bool) {
        let el = (t - self.start).max(0.0) as f32;
        match self.curve {
            Curve::Spring { response, damping } => {
                let x0 = self.from - self.to;
                let w0 = std::f32::consts::TAU / response.max(0.01);
                let (x, v) = if damping < 1.0 {
                    let a = damping * w0;
                    let wd = w0 * (1.0 - damping * damping).sqrt();
                    let (aa, bb) = (x0, (self.v0 + a * x0) / wd);
                    let (s, c) = (wd * el).sin_cos();
                    let e = (-a * el).exp();
                    (e * (aa * c + bb * s), e * (-a * (aa * c + bb * s) + (-aa * wd * s + bb * wd * c)))
                } else {
                    let k = self.v0 + w0 * x0;
                    let e = (-w0 * el).exp();
                    ((x0 + k * el) * e, e * (k - w0 * (x0 + k * el)))
                };
                let scale = (self.from - self.to).abs().max(1.0);
                let done = el > 0.0 && ((x.abs() < 0.0005 * scale && v.abs() < 0.005 * scale) || el > response * 4.0);
                if done { (self.to, 0.0, true) } else { (self.to + x, v, false) }
            }
            c => {
                if self.dur <= 0.0 || el >= self.dur {
                    return (self.to, 0.0, true);
                }
                let (e, de) = c.ease(el / self.dur);
                (self.from + (self.to - self.from) * e, (self.to - self.from) * de / self.dur, false)
            }
        }
    }

    /// Current value; keeps the frames coming (or books a wake-up for compositor anims) while it runs.
    pub fn get(&self) -> f32 {
        let (v, _, done) = self.eval(now());
        if !done {
            if self.comp { wake_at(self.end_time()) } else { mark_active() }
        }
        v
    }
    /// Current value without asking for frames (hit-testing, reading state).
    pub fn peek(&self) -> f32 {
        self.eval(now()).0
    }
    pub fn target(&self) -> f32 {
        self.to
    }
    pub fn done(&self) -> bool {
        self.eval(now()).2
    }
    pub fn end_time(&self) -> f64 {
        match self.curve {
            Curve::Spring { response, .. } => self.start + response as f64 * 4.0,
            _ => self.start + self.dur as f64,
        }
    }
    pub fn is_comp(&self) -> bool {
        self.comp
    }

    /// Jump (no animation).
    pub fn set(&mut self, v: f32) {
        if self.to == v && self.done() {
            return;
        }
        *self = Anim { ver: self.ver.wrapping_add(1), ..Anim::new(v) };
    }

    /// Animate to `target` from wherever it is now, keeping its speed.
    pub fn to(&mut self, target: f32, ms: f32, curve: Curve) {
        self.to_inner(target, ms, curve, false)
    }
    /// Same, but run by the compositor when the curve allows it (layer opacity / offset / scale).
    pub fn to_comp(&mut self, target: f32, ms: f32, curve: Curve) {
        self.to_inner(target, ms, curve, curve.compositor())
    }
    fn to_inner(&mut self, target: f32, ms: f32, curve: Curve, comp: bool) {
        if self.to == target && self.curve == curve && self.comp == comp {
            return; // already heading there
        }
        let t = now();
        let (v, vel, _) = self.eval(t);
        if ms <= 0.0 {
            self.set(target);
            return;
        }
        *self = Anim { from: v, to: target, v0: vel, start: t, dur: ms / 1000.0, curve, comp, ver: self.ver.wrapping_add(1) };
    }

    /// Re-time a fresh compositor anim to start now (when it is handed to DirectComposition), so the app's idea of
    /// its value and the compositor's stay the same.
    /// Changes whenever the path changes (target, start, version): lets the render thread skip unchanged animations
    /// even when a node id was reused.
    pub fn stamp(&self) -> u32 {
        let h = (self.ver as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ self.start.to_bits() ^ ((self.to.to_bits() as u64) << 17);
        (h ^ (h >> 32)) as u32 | 1
    }

    /// The compositor path of `clamp(a + b * value, lo, hi)`: (end value, cubic pieces (begin s, [c0..c3]), duration s).
    /// Curves map exactly; springs are sampled 60 times a second as Hermite cubics (value and speed match at every
    /// sample), clamped like the app-drawn version, and cut where the spring has settled.
    pub fn comp_map(&self, a: f32, b: f32, lo: f32, hi: f32) -> (f32, Vec<(f64, [f32; 4])>, f64) {
        let f = |v: f32| (a + b * v).clamp(lo, hi);
        let end = f(self.to);
        if let Curve::Spring { .. } = self.curve {
            let total = self.end_time() - self.start;
            let h = 1.0 / 60.0;
            let mut segs = Vec::new();
            let at = |t: f64| {
                let (v, dv, done) = self.eval(self.start + t);
                let m = a + b * v;
                (m.clamp(lo, hi), if m < lo || m > hi { 0.0 } else { b * dv }, done)
            };
            let (mut t, mut p) = (0.0f64, at(0.0));
            while t < total {
                let q = at(t + h);
                let hh = h as f32;
                let c = (3.0 * (q.0 - p.0) / hh - 2.0 * p.1 - q.1) / hh;
                let d = (2.0 * (p.0 - q.0) / hh + p.1 + q.1) / (hh * hh);
                segs.push((t, [p.0, p.1, c, d]));
                t += h;
                p = q;
                if p.2 {
                    break;
                }
            }
            return (end, segs, t.max(h));
        }
        let (_, segs, dur) = self.segments();
        let segs = segs.into_iter().map(|(t, c)| (t, [a + b * c[0], b * c[1], b * c[2], b * c[3]])).collect();
        (end, segs, dur)
    }

    pub fn restart_now(&mut self) {
        self.start = now();
    }

    /// The animation as cubic segments for DirectComposition: (start, value at end, [(begin offset s, c0, c1, c2, c3)]).
    pub fn segments(&self) -> (f32, Vec<(f64, [f32; 4])>, f64) {
        let (a, d, dur) = (self.from, self.to - self.from, self.dur.max(0.001));
        let seg = match self.curve {
            Curve::Linear => vec![(0.0, [a, d / dur, 0.0, 0.0])],
            Curve::Out3 => vec![(0.0, [a, 3.0 * d / dur, -3.0 * d / (dur * dur), d / (dur * dur * dur)])],
            Curve::InOut3 => vec![
                (0.0, [a, 0.0, 0.0, 4.0 * d / (dur * dur * dur)]),
                (dur as f64 / 2.0, [a + d / 2.0, 3.0 * d / dur, -6.0 * d / (dur * dur), 4.0 * d / (dur * dur * dur)]),
            ],
            Curve::Spring { .. } => vec![(0.0, [self.to, 0.0, 0.0, 0.0])],
        };
        (self.to, seg, dur as f64)
    }
}

/// The last UI animation's real frames a second (window.rs count_anim; 0 = none yet): Settings > About > Screen.
pub static LAST_ANIM_FPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
