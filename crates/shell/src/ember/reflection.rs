//! A fixed, antialiased coverage mask for each fold. Windows moves only the
//! gradient. No frame timer, re-upload or CPU simulation runs on the desktop.
use super::*;
use windows_numerics::Vector2;

const PERIOD: f32 = 1.53;
const START: [f32; 3] = [0.753, 0.236, 1.196];
const BRIGHTNESS: [f32; 3] = [1., 0.56, 0.75];
fn duration(speed: u8, lane: usize) -> f32 {
    [21., 28., 24.][lane]
        * match speed {
            0 => 1.65,
            2 => 0.65,
            _ => 1.,
        }
}
fn direction(side: Role, lane: usize) -> f32 {
    if (side == Role::Left) ^ (lane == 1) {
        -1.
    } else {
        1.
    }
}
fn origin(side: Role, lane: usize) -> f32 {
    let centre = if side == Role::Left { 1. - START[lane] } else { START[lane] };
    centre - direction(side, lane) * 0.5 * PERIOD
}
// Relative distance along the glass, opacity, whitening. The long dim
// shoulder and narrow pale ridge form a travelling specular reflection.
fn stops(c: Color, lane: usize) -> Vec<(f32, Color)> {
    [
        (-0.765, 0., 0.),
        (-0.48, 0., 0.),
        (-0.375, 0.04, 0.),
        (-0.29, 0.12, 0.),
        (-0.21, 0.27, 0.),
        (-0.137, 0.5, 0.),
        (-0.081, 0.72, 0.025),
        (-0.047, 0.88, 0.08),
        (-0.023, 0.96, 0.18),
        (0., 1., 0.39),
        (0.014, 0.99, 0.31),
        (0.034, 0.92, 0.13),
        (0.057, 0.75, 0.04),
        (0.094, 0.46, 0.),
        (0.14, 0.2, 0.),
        (0.198, 0.065, 0.),
        (0.28, 0., 0.),
        (0.765, 0., 0.),
    ]
    .into_iter()
    .map(|(x, a, w)| ((0.5_f32 + x / PERIOD).clamp(0., 1.), c.mix(Color::WHITE, w).alpha(a * BRIGHTNESS[lane])))
    .collect()
}

fn noise(x: f32, y: f32) -> f32 {
    fn hash(x: i32, y: i32) -> f32 {
        let n = (x as u32).wrapping_mul(0x7804b39d) ^ (y as u32).wrapping_mul(0x9e3779b1);
        let m = (n ^ (n >> 16)).wrapping_mul(0x27d4eb2d);
        ((m ^ (m >> 15)) >> 8) as f32 / 16777216.
    }
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let s = |v: f32| v * v * (3. - 2. * v);
    let (u, v) = (s(x - i as f32), s(y - j as f32));
    let row = |j| hash(i, j) * (1. - u) + hash(i + 1, j) * u;
    row(j) * (1. - v) + row(j + 1) * v
}

fn coverage(x: f32, d: f32, aa: f32, mist: bool) -> f32 {
    let z = d.abs();
    let core = ((0.72 + aa * 0.5 - z) / aa).clamp(0., 1.);
    let hair = 0.96 * core;
    let bevel = 0.51 * (-z / 2.4).exp() + 0.20 * (-z / 10.5).exp();
    let wash = if d > 0. { 0.108 * (-z / 23.).exp() } else { 0.04 * (-z / 14.).exp() };
    let haze = if mist && d < 7. && d > -115. {
        // Long, soft strands drifting above the lip. Bend the sample space
        // along the tangent to avoid circular halos and uniform blur bands.
        let flow = noise(x / 142., d / 52. + 8.);
        let u = x * 0.012 + flow * 1.8;
        let v = d * 0.065 + flow * 3.25;
        let n = 0.60 * noise(u, v) + 0.27 * noise(u * 2.1, v * 2.0) + 0.13 * noise(u * 4.3, v * 4.1);
        let falloff = (-((d + 12. + flow * 9.) / 37.).powi(2)).exp();
        0.19 * falloff * (n * 1.7 - 0.28).max(0.).powi(2) * ((7. - d) / 13.).clamp(0., 1.)
    } else {
        0.
    };
    (hair + bevel + wash + haze).min(1.)
}

// Invert the monotonic cubic once per column. Signed normal distance keeps
// the highlight equally fine on a steep rise and at the bottom of a fold.
fn section(lane: usize, x: f32) -> (f32, f32) {
    let point = |u: f32| {
        let t = if lane == 1 { 1. - u } else { u };
        path(Role::Main, (lane as f32 + t) / 3.)
    };
    let (mut lo, mut hi) = (0., 0.99999);
    for _ in 0..18 {
        let mid = (lo + hi) * 0.5;
        if point(mid).0 < x {
            lo = mid
        } else {
            hi = mid
        }
    }
    let (u, y) = point(lo);
    let (v, b) = point(lo + 0.0004);
    let slope = (b - y) / (v - u);
    (y + (x - u) * slope, (1. + slope * slope).sqrt().recip())
}

pub(super) struct Mask {
    width: usize,
    top: usize,
    height: usize,
    pixels: Vec<u8>,
    lane: usize,
    side: Role,
}
impl Mask {
    pub(super) fn new(side: Role, lane: usize, w: usize, h: usize, mist: bool) -> Self {
        let scale = h as f32 / 900.;
        let mut columns = Vec::with_capacity(w);
        let (mut top, mut bottom) = (h, 0);
        for i in 0..w {
            let x = 1600. * (i as f32 + 0.5) / w as f32;
            let x = if side == Role::Left { 1600. - x } else { x };
            let (y, n) = section(lane, x);
            let a = (((y - 119. / n) * scale).floor() as usize).min(h);
            let b = (((y + 91. / n) * scale).ceil() as usize).min(h);
            top = top.min(a);
            bottom = bottom.max(b);
            columns.push((x, y, n, a, b));
        }
        let height = bottom.saturating_sub(top).max(1);
        let mut pixels = vec![0; w * height];
        for (i, (x, y, n, a, b)) in columns.into_iter().enumerate() {
            for j in a..b {
                let d = ((j as f32 + 0.5) / scale - y) * n;
                let alpha = coverage(x + lane as f32 * 311., d, scale.recip(), mist);
                pixels[(j - top) * w + i] = (alpha * 255. + 0.5) as u8;
            }
        }
        Self { width: w, top, height, pixels, lane, side }
    }
    // Offscreen rendering uses the exact same coverage and stop tables as
    // the live compositor. Never called by the desktop rendering loop.
    pub(super) fn frame(&self, accent: Color, speed: u8, time: f32) -> Rc<Bitmap> {
        let stops = stops(accent, self.lane);
        let dir = direction(self.side, self.lane);
        let offset = origin(self.side, self.lane) + dir * PERIOD * time / duration(speed, self.lane);
        let colors: Vec<_> = (0..self.width)
            .map(|x| {
                let t = (((x as f32 + 0.5) / self.width as f32 - offset) / (dir * PERIOD)).rem_euclid(1.);
                let i = stops.partition_point(|s| s.0 < t).clamp(1, stops.len() - 1);
                let (a, c) = stops[i - 1];
                let (b, d) = stops[i];
                let f = (t - a) / (b - a);
                c.mix(d, f).alpha(c.a + (d.a - c.a) * f)
            })
            .collect();
        let mut bytes = vec![0; 4 * self.pixels.len()];
        for (row, raw) in bytes.chunks_exact_mut(4 * self.width).zip(self.pixels.chunks_exact(self.width)) {
            for ((p, &m), c) in row.chunks_exact_mut(4).zip(raw).zip(&colors) {
                if m == 0 || c.a == 0. {
                    continue;
                }
                let alpha = c.a * m as f32;
                p.copy_from_slice(&[(c.b * alpha + 0.5) as u8, (c.g * alpha + 0.5) as u8, (c.r * alpha + 0.5) as u8, (alpha + 0.5) as u8]);
            }
        }
        Bitmap::new(self.width as u32, self.height as u32, bytes)
    }
    pub(super) fn bounds(&self, scale: f32) -> smooth_core::Rect {
        rect(0., self.top as f32 / scale, self.width as f32 / scale, self.height as f32 / scale)
    }
}

pub(super) struct Beam {
    pub(super) layer: Layer,
    controller: Option<AnimationController>,
    brush: CompositionLinearGradientBrush,
    start: Vector2KeyFrameAnimation,
    end: Vector2KeyFrameAnimation,
}
impl Beam {
    pub(super) fn new(gfx: &Rc<Gfx>, st: &State, m: &Monitor, side: Role, lane: usize) -> Result<Self> {
        let c = &gfx.compositor;
        let mask = Mask::new(side, lane, m.w as usize, m.h as usize, st.cfg.look.ember_mist);
        let layer = gfx.layer()?;
        let mut bytes = vec![0u8; mask.pixels.len() * 4];
        for (pixel, a) in bytes.chunks_exact_mut(4).zip(&mask.pixels) {
            pixel.fill(*a);
        }
        let bitmap = Bitmap::new(mask.width as u32, mask.height as u32, bytes);
        layer.paint(mask.width as f32, mask.height as f32, 1., |p| p.image(&bitmap, p.area(), 0., 1.))?;
        layer.visual.SetOffset(vector(0., mask.top as f32))?;
        let brush = c.CreateLinearGradientBrush()?;
        let stops = stops(accent(st), lane);
        for (f, v) in stops {
            let byte = |x: f32| (x * 255. + 0.5) as u8;
            let rgba = windows::UI::Color { R: byte(v.r), G: byte(v.g), B: byte(v.b), A: byte(v.a) };
            brush.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(f, rgba)?)?;
        }
        brush.SetExtendMode(CompositionGradientExtendMode::Wrap)?;
        let x0 = origin(side, lane);
        let dx = direction(side, lane) * PERIOD;
        let v = |x| Vector2 { X: x, Y: 0. };
        brush.SetStartPoint(v(x0))?;
        brush.SetEndPoint(v(x0 + dx))?;
        let masked = c.CreateMaskBrush()?;
        masked.SetMask(layer.brush())?;
        masked.SetSource(&brush)?;
        layer.visual.SetBrush(&masked)?;
        let linear = c.CreateLinearEasingFunction()?;
        let motion = |x: f32| -> Result<Vector2KeyFrameAnimation> {
            let k = c.CreateVector2KeyFrameAnimation()?;
            k.InsertKeyFrameWithEasingFunction(0., v(x), &linear)?;
            k.InsertKeyFrameWithEasingFunction(1., v(x + dx), &linear)?;
            k.SetDuration(windows::Foundation::TimeSpan { Duration: (duration(st.cfg.look.ember_speed, lane) * 1e7) as i64 })?;
            k.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
            Ok(k)
        };
        let start = motion(x0)?;
        let end = motion(x0 + dx)?;
        // Drive both endpoints from the same clock. Covering a monitor
        // pauses the reflection in place. Older compositors can restart.
        let controller = (|| -> Result<AnimationController> {
            let clock = c.CreateAnimationController()?;
            clock.Pause()?;
            brush.StartAnimationWithController(h!("StartPoint"), &start, &clock)?;
            if let Err(e) = brush.StartAnimationWithController(h!("EndPoint"), &end, &clock) {
                let _ = brush.StopAnimation(h!("StartPoint"));
                return Err(e);
            }
            Ok(clock)
        })()
        .ok();
        Ok(Self { layer, brush, controller, start, end })
    }
    pub(super) fn synchronized(&self) -> bool {
        self.controller.is_some()
    }
    pub(super) fn run(&self, on: bool) -> Result<()> {
        self.layer.visual.SetIsVisible(on)?;
        if let Some(clock) = &self.controller {
            if on {
                clock.Resume()
            } else {
                clock.Pause()
            }
        } else if on {
            self.brush.StartAnimation(h!("StartPoint"), &self.start)?;
            self.brush.StartAnimation(h!("EndPoint"), &self.end)
        } else {
            self.brush.StopAnimation(h!("StartPoint"))?;
            self.brush.StopAnimation(h!("EndPoint"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mask_tracks_all_three_edges() {
        for i in 0..3 {
            for u in 1..99 {
                let (x, y) = path(Role::Main, (i as f32 + u as f32 / 100.) / 3.);
                if (0.0..1600.).contains(&x) {
                    assert!((section(i, x).0 - y).abs() < 0.02);
                }
            }
            let a = Mask::new(Role::Main, i, 480, 270, true);
            let b = Mask::new(Role::Left, i, 480, 270, true);
            assert_eq!(a.top, b.top);
            assert_eq!(a.height, b.height);
            assert!(a.pixels.iter().zip(b.pixels.chunks(480).flat_map(|r| r.iter().rev())).all(|(x, y)| x.abs_diff(*y) <= 1));
        }
    }
    #[test]
    fn mist_is_separate_from_specular_edge() {
        assert!(coverage(80., 0., 1., false) > 0.95);
        assert!(coverage(80., -100., 1., true) < 0.01);
        assert!(coverage(80., -12., 1., true) > coverage(80., -12., 1., false));
    }
}
