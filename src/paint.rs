use crate::model::Action;
use fontdue::Font;
use std::sync::OnceLock;
use tiny_skia::*;
const WHITE: u32 = 0xf5f2ef;
const MUTE: u32 = 0xb9b8ba;
const FIRE: u32 = 0xff9251;
pub fn scale(n: i32) -> i32 {
    (n as f32 * 0.84).round() as i32
}
pub fn logical(n: i32) -> i32 {
    (n as f32 / 0.84).round() as i32
}
pub struct Art(pub Pixmap);
fn paint(col: u32, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8((col >> 16) as u8, (col >> 8) as u8, col as u8, a);
    p
}
impl Art {
    pub fn new(w: u32, h: u32) -> Self {
        Self(Pixmap::new(w, h).unwrap())
    }
    fn path(&mut self, path: &Path, c: u32, a: u8, width: f32) {
        let p = paint(c, a);
        if width == 0. {
            self.0
                .fill_path(path, &p, FillRule::Winding, Transform::identity(), None)
        } else {
            self.0.stroke_path(
                path,
                &p,
                &Stroke {
                    width,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            )
        }
    }
    fn line(&mut self, pts: &[(f32, f32)], c: u32, a: u8, width: f32) {
        let mut p = PathBuilder::new();
        p.move_to(pts[0].0, pts[0].1);
        for &(x, y) in &pts[1..] {
            p.line_to(x, y)
        }
        if let Some(p) = p.finish() {
            self.path(&p, c, a, width)
        }
    }
    fn round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: u32, a: u8, d: f32) {
        if w <= 0. || h <= 0. {
            return;
        }
        let r = r.min(w / 2.).min(h / 2.);
        let mut p = PathBuilder::new();
        let (b, k) = (x + w, y + h);
        let q = r * 0.448;
        p.move_to(x + r, y);
        p.line_to(b - r, y);
        p.cubic_to(b - q, y, b, y + q, b, y + r);
        p.line_to(b, k - r);
        p.cubic_to(b, k - q, b - q, k, b - r, k);
        p.line_to(x + r, k);
        p.cubic_to(x + q, k, x, k - q, x, k - r);
        p.line_to(x, y + r);
        p.cubic_to(x, y + q, x + q, y, x + r, y);
        p.close();
        self.path(&p.finish().unwrap(), c, a, d);
    }
    fn ring(&mut self, x: f32, y: f32, r: f32, c: u32, a: u8, d: f32) {
        if let Some(p) = PathBuilder::from_circle(x, y, r) {
            self.path(&p, c, a, d)
        }
    }
    fn text(&mut self, x: i32, y: i32, s: &str, size: f32, c: u32, max: i32) {
        static FONT: OnceLock<Font> = OnceLock::new();
        let f = FONT.get_or_init(|| {
            Font::from_bytes(
                std::fs::read(r"C:\Windows\Fonts\segoeui.ttf").unwrap(),
                Default::default(),
            )
            .unwrap()
        });
        let mut x0 = x as f32;
        let w = self.0.width() as i32;
        let h = self.0.height() as i32;
        let data = self.0.data_mut();
        for ch in s.chars().take(500) {
            let (m, b) = f.rasterize(if ch.is_control() { ' ' } else { ch }, size);
            if x0 as i32 + m.width as i32 > x + max {
                break;
            }
            let xx = x0.round() as i32 + m.xmin;
            let yy = y - m.height as i32 - m.ymin;
            for (i, &v) in b.iter().enumerate() {
                if v == 0 {
                    continue;
                }
                let u = xx + (i % m.width) as i32;
                let z = yy + (i / m.width) as i32;
                if u < 0 || u >= w || z < 0 || z >= h {
                    continue;
                }
                let j = ((z * w + u) * 4) as usize;
                for (n, k) in [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]
                    .iter()
                    .enumerate()
                {
                    data[j + n] =
                        ((data[j + n] as u32 * (255 - v as u32) + *k as u32 * v as u32) / 255) as u8
                }
            }
            x0 += m.advance_width;
        }
    }
    fn plasma(&mut self, t: f32, r: f32, hot: bool) {
        let w = self.0.width() as usize;
        let data = self.0.data_mut();
        for py in 0..166usize {
            for px in 0..182usize {
                let x = (px as f32 - 91.) / r;
                let y = (py as f32 - 81.) / r;
                let rr = x * x + y * y;
                let d = rr.sqrt();
                let i = (px + py * w) * 4;
                let (red, green, blue, a) = if d > 1. {
                    let g = 0.56 * (-(d - 1.) * 3.65).exp();
                    (255., 105., 37., g)
                } else {
                    let z = (1. - rr).sqrt();
                    let u = x + 0.38 * (y * 3.8 + t).sin() + 0.16 * (z * 6.4 - t).sin();
                    let v = y + 0.28 * (3.3 * u - 1.6 * t).sin() + 0.24 * (z * 5. + t).cos();
                    let a = (4.5 * u + t * 1.1 + 1.6 * v).sin()
                        + (4.2 * v - t).cos()
                        + 0.6 * (z * 5. - u * 3. + t).sin();
                    let b = (5. * u - 2.8 * v - t).cos() + (v * 3.4 + z * 3. + t).sin();
                    let l = 0.48
                        + 0.23 * a
                        + 0.1 * b
                        + 0.28 * (-(a * 4.5).abs()).exp()
                        + 0.3 * (-(b * 6.).abs()).exp()
                        + 0.46 * d.powi(9)
                        - 0.26 * y
                        - 0.18 * x
                        + if hot { 0.12 } else { 0. };
                    let spec = 0.85 * (-((x + 0.43).powi(2) + (y + 0.54).powi(2)) * 12.).exp();
                    (
                        155. + l * 170. + spec * 70.,
                        33. + l * 110. + spec * 97.,
                        6. + l * 28. + spec * 123. + (l - 0.88).max(0.) * 120.,
                        1.,
                    )
                };
                for (k, c) in [red, green, blue, 255.].iter().enumerate() {
                    data[i + k] = (c.min(255.) * a + data[i + k] as f32 * (1. - a)) as u8
                }
            }
        }
        self.ring(91., 81., r, 0xffd69f, 183, 1.3);
    }
    pub fn compact(&self) -> Self {
        let mut out = Self::new(
            scale(self.0.width() as i32) as u32,
            scale(self.0.height() as i32) as u32,
        );
        let style = PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..Default::default()
        };
        out.0.draw_pixmap(
            0,
            0,
            self.0.as_ref(),
            &style,
            Transform::from_scale(0.84, 0.84),
            None,
        );
        out
    }
    pub fn extra(line: &str) -> i32 {
        (line.chars().take(256).count().saturating_sub(1) / 32) as i32 * 21
    }
    pub fn pill(
        status: &str,
        guide: bool,
        mic: bool,
        level: f32,
        t: f32,
        line: &str,
        expand: bool,
        confirm: bool,
    ) -> Self {
        let extra = Self::extra(line);
        let mut v = Self::new(
            632,
            if confirm {
                310 + extra as u32
            } else if expand {
                266
            } else if !line.is_empty() {
                224 + extra as u32
            } else {
                166
            },
        );
        let w = 632;
        let data = v.0.data_mut();
        for y in 0..166 {
            for x in 0..w {
                let dx = x as f32 - 316.;
                let dy = y as f32 - 81.;
                let d = ((dx.abs() - 225.).max(0.).powi(2) + dy * dy).sqrt() - 64.;
                let k = (1. - dx.abs() / 290.).max(0.);
                let edge = (-(d.abs() * 1.25)).exp();
                let shine = k.powi(4);
                let glow = (-d.abs() * 0.066).exp() * (0.1 + 0.52 * shine);
                let (r, g, b, a) = if d <= 0. {
                    let base = 33.
                        + (dx + 300.) * 0.044
                        + ((dx * 43. + dy * 103.).sin()) * 1.4
                        + dy * 0.038;
                    (
                        base + edge * 97. + shine * glow * 65.,
                        base + edge * 79. + shine * glow * 18.,
                        base + 2. + edge * 70.,
                        0.88 + 0.095 * edge,
                    )
                } else {
                    (255., 119., 48., glow * if dy > 0. { 0.69 } else { 0.42 })
                };
                let i = 4 * (y * w + x);
                for (j, f) in [r, g, b, 255.].iter().enumerate() {
                    data[i + j] = (a * f) as u8
                }
            }
        }
        let busy = status == "Working" || status == "Thinking";
        let rad = 41.5 + (t * 1.8).sin() * 0.9 + level * 5.;
        v.plasma(t * if busy { 2.8 } else { 0.58 }, rad, busy);
        if confirm {
            v.ring(
                91.,
                81.,
                rad + 5.,
                0xffb637,
                (170. + 80. * (6. * t).sin()) as u8,
                2.,
            )
        }
        v.text(153, 88, status, 20., WHITE, 137);
        for j in 0..11 {
            let x = 299. + 6. * j as f32;
            let peak = [4., 12., 24., 36., 25., 10., 6., 14., 21., 10., 4.][j];
            let len = if mic || busy {
                3. + peak
                    * (0.23 + level * 1.1 + if busy { 0.46 } else { 0. })
                    * (0.79 + 0.21 * (t * 10. + j as f32).sin())
            } else {
                2. + peak * 0.15
            };
            let pts = [(x, 81. - len / 2.), (x, 81. + len / 2.)];
            v.line(&pts, FIRE, 20, 10.);
            v.line(
                &pts,
                FIRE,
                if mic || busy { 235 - j as u8 * 10 } else { 115 },
                3.,
            )
        }
        v.round(381., 67., 10., 18., 5., MUTE, 255, 0.);
        let mut p = PathBuilder::new();
        p.move_to(377., 78.);
        p.cubic_to(376., 92., 396., 92., 395., 78.);
        v.path(&p.finish().unwrap(), MUTE, 255, 2.);
        v.line(&[(386., 89.), (386., 94.)], MUTE, 255, 2.);
        v.line(&[(380., 94.), (392., 94.)], MUTE, 255, 2.);
        if !mic {
            v.line(&[(375., 69.), (397., 92.)], 0x38383a, 255, 5.);
            v.line(&[(375., 69.), (397., 92.)], MUTE, 255, 1.8)
        }
        v.round(414., 67., 100., 28., 14., WHITE, 20, 0.);
        v.round(414., 67., 100., 28., 14., WHITE, 55, 1.);
        v.round(
            if guide { 417. } else { 473. },
            69.,
            if guide { 53. } else { 38. },
            24.,
            12.,
            FIRE,
            if guide { 78 } else { 165 },
            0.,
        );
        v.text(425, 86, "Guide", 15., if guide { WHITE } else { MUTE }, 45);
        v.text(482, 86, "Do", 15., if guide { MUTE } else { WHITE }, 26);
        v.ring(540., 81., 12.6, MUTE, 242, 2.);
        if status == "Paused" {
            v.line(
                &[(537., 76.), (545., 81.), (537., 86.), (537., 76.)],
                WHITE,
                255,
                2.,
            )
        } else {
            for x in [537.5, 542.5] {
                v.line(&[(x, 77.), (x, 85.)], MUTE, 255, 2.8)
            }
        }
        v.ring(572., 81., 5.6, MUTE, 245, 1.7);
        v.ring(572., 81., 1.4, MUTE, 245, 0.);
        for j in 0..8 {
            let (a, b) = (j as f32 * 0.7854).sin_cos();
            v.line(
                &[
                    (572. + a * 6., 81. + b * 6.),
                    (572. + a * 7.5, 81. + b * 7.5),
                ],
                MUTE,
                233,
                2.,
            )
        }
        if expand || confirm || !line.is_empty() {
            let h = if confirm {
                142. + extra as f32
            } else if expand {
                98.
            } else {
                52. + extra as f32
            };
            v.round(44., 155., 544., h, 24., 0x1d1d21, 248, 0.);
            v.round(44., 155., 544., h, 24., WHITE, 45, 1.);
            if confirm {
                v.text(66, 183, "Подтвердить действие?", 17., FIRE, 485);
                for (i, s) in line
                    .chars()
                    .take(256)
                    .collect::<Vec<_>>()
                    .chunks(32)
                    .enumerate()
                {
                    v.text(
                        66,
                        211 + i as i32 * 21,
                        &s.iter().collect::<String>(),
                        14.,
                        WHITE,
                        500,
                    );
                }
                for (x, c, s, f) in [
                    (65., 0xff8a43, "Подтвердить", 0x241709),
                    (323., 0x414145, "Отмена", WHITE),
                ] {
                    v.round(x, 232. + extra as f32, 243., 46., 20., c, 255, 0.);
                    v.text(
                        x as i32 + if x > 300. { 93 } else { 72 },
                        260 + extra,
                        s,
                        16.,
                        f,
                        160,
                    )
                }
            } else {
                if expand {
                    v.round(58., 167., 516., 42., 17., 0x343438, 255, 0.);
                    v.text(541, 194, "↵", 21., FIRE, 30)
                }
                if expand {
                    v.text(68, 235, line, 15., 0xe9e5e3, 498)
                } else {
                    for (i, s) in line
                        .chars()
                        .take(256)
                        .collect::<Vec<_>>()
                        .chunks(32)
                        .enumerate()
                    {
                        v.text(
                            68,
                            186 + i as i32 * 21,
                            &s.iter().collect::<String>(),
                            15.,
                            0xe9e5e3,
                            498,
                        )
                    }
                }
            }
        }
        v
    }
    pub fn overlay(
        w: u32,
        h: u32,
        a: Option<&Action>,
        trail: &[(i32, i32)],
        t: f32,
        click: f32,
        active: bool,
    ) -> Self {
        let mut z = Self::new(w, h);
        let (w, h) = (w as f32, h as f32);
        let cv = |x: i32, y: i32| {
            (
                x.clamp(0, 1000) as f32 * (w - 1.) / 1000.,
                y.clamp(0, 1000) as f32 * (h - 1.) / 1000.,
            )
        };
        if active {
            for (d, a) in [(12., 23), (5., 40), (2., 211)] {
                z.round(1., 1., w - 2., h - 2., 14., FIRE, a, d)
            }
        }
        if let Some(a) = a {
            let (x, y) = a.point().map(|(x, y)| cv(x, y)).unwrap_or((w / 2., h / 2.));
            for &[u, v, m, n] in a.boxes.iter().take(12) {
                let (u, v) = cv(u, v);
                let (m, n) = cv(m, n);
                for (d, b) in [(10., 45), (2., 255)] {
                    z.round(
                        u.min(m),
                        v.min(n),
                        (u - m).abs(),
                        (v - n).abs(),
                        8.,
                        FIRE,
                        b,
                        d,
                    )
                }
            }
            let arrow = |z: &mut Self, (u, v): (f32, f32), (m, n): (f32, f32)| {
                let r = (v - n).atan2(u - m);
                z.line(&[(u, v), (m, n)], FIRE, 245, 3.);
                for k in [-0.48, 0.48] {
                    z.line(
                        &[(m, n), (m + 14. * (r + k).cos(), n + 14. * (r + k).sin())],
                        FIRE,
                        255,
                        3.,
                    )
                }
            };
            for &[u, v, m, n] in a.arrows.iter().take(12) {
                arrow(&mut z, cv(u, v), cv(m, n))
            }
            let side = if x + 370. < w { 1. } else { -1. };
            let yy = if y < 146. { 1. } else { -1. };
            arrow(
                &mut z,
                (x + 76. * side, y + 54. * yy),
                (x + 18. * side, y + 13. * yy),
            );
            let left = (x + if side > 0. { 68. } else { -353. }).max(5.);
            let top = y + yy * 78. - 22.;
            z.round(left, top, 289., 44., 18., 0x211c19, 248, 0.);
            z.round(left, top, 289., 44., 18., FIRE, 200, 1.);
            z.text(left as i32 + 16, top as i32 + 28, &a.label, 16., WHITE, 260);
            z.ring(x, y, 16. + 4. * (5. * t).sin(), FIRE, 233, 2.5);
            z.ring(x, y, 5., FIRE, 245, 0.);
        }
        for (i, &(x, y)) in trail.iter().rev().take(12).enumerate() {
            z.ring(
                x as f32,
                y as f32,
                6. - i as f32 * 0.4,
                FIRE,
                95 - i as u8 * 7,
                0.,
            )
        }
        if let Some(&(x, y)) = trail.last() {
            let (x, y) = (x as f32, y as f32);
            if (0.0..0.55).contains(&click) {
                z.ring(
                    x,
                    y,
                    7. + click * 90.,
                    FIRE,
                    (225. - click * 400.) as u8,
                    3.,
                )
            }
            let pts = [
                (x, y),
                (x + 2., y + 43.),
                (x + 13., y + 32.),
                (x + 22., y + 49.),
                (x + 30., y + 44.),
                (x + 20., y + 28.),
                (x + 35., y + 27.),
                (x, y),
            ];
            for (d, b) in [(15., 20), (8., 35), (4., 95)] {
                z.line(&pts, FIRE, b, d)
            }
            z.line(&pts, 0xffcbab, 250, 2.4);
        }
        z
    }
}
