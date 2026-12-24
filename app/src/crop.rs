//! The crop box: a page shown large with marching ants around what's kept.
//! Drag a side or corner, drag inside to move it, drag outside (or anywhere,
//! if there's no box) to draw a new one. The box is in the page's own pixels.
//! Turning turns what's in the box, right where it is: the glass around it
//! stays put. Only a page that fills most of the glass turns with all of it.

use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2};
use flatterscan::PageBox;
use image::RgbImage;

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    /// Sides being dragged: left, top, right, bottom (two for a corner).
    Sides([bool; 4]),
    /// Moving it: where in the box it was picked up.
    Move(f64, f64),
    /// Drawing: where it was started, in page pixels.
    New(f64, f64),
}

/// What's in the box, turned where it lies.
#[derive(Clone, Copy)]
struct Pin {
    /// The box when it was last turned or made.
    b: PageBox,
    /// Where on the glass its middle is shown.
    at: (f64, f64),
    turn: u32,
    mirror: bool,
}

#[derive(Default)]
pub struct CropView {
    drag: Option<Drag>,
    pin: Option<Pin>,
    /// The box as it was last shown.
    known: Option<PageBox>,
    /// Where the pointer is on the page, in page pixels, if it's over it.
    pub over: Option<(f64, f64)>,
}

/// Page pixels <-> screen, for a page turned clockwise, then maybe mirrored.
struct Map {
    rect: Rect,
    turn: u32,
    mirror: bool,
    w: f64,
    h: f64,
}

impl Map {
    /// The whole page in `full`; or, with `focus` on something much smaller, that in the middle and large.
    fn new(full: Rect, (w, h): (f64, f64), turn: u32, mirror: bool, focus: Option<&PageBox>) -> Map {
        let shown = if turn % 180 == 90 { Vec2::new(h as f32, w as f32) } else { Vec2::new(w as f32, h as f32) };
        // Room around the page, so sides at the very edge can be grabbed.
        let pad = 14.0;
        let space = full.size() - Vec2::splat(2.0 * pad);
        let k = (space.x / shown.x).min(space.y / shown.y);
        let mut m = Map { rect: Rect::from_center_size(full.center(), shown * k), turn, mirror, w, h };
        if let Some(b) = focus.filter(|b| small(b, w, h)) {
            // The same size whichever way it's turned.
            let close = space.x.min(space.y) / (1.15 * b.w.max(b.h)) as f32;
            m.rect = Rect::from_center_size(full.center(), shown * close.min(4.0 * k));
            m.rect = m.rect.translate(full.center() - m.screen((b.x, b.y)));
        }
        m
    }

    /// This page turned around the middle of a box, with nothing else about it changed.
    fn pinned(&self, pin: &Pin) -> Map {
        let size = if pin.turn % 180 == 90 { Vec2::new(self.rect.height(), self.rect.width()) } else { self.rect.size() };
        let mut m = Map { rect: Rect::from_min_size(Pos2::ZERO, size), turn: pin.turn, mirror: pin.mirror, w: self.w, h: self.h };
        m.rect = m.rect.translate(self.screen(pin.at) - m.screen((pin.b.x, pin.b.y)));
        m
    }

    fn screen(&self, p: (f64, f64)) -> Pos2 {
        let (x, y) = ((p.0 / self.w) as f32, (p.1 / self.h) as f32);
        let (u, v) = match self.turn {
            90 => (1.0 - y, x),
            180 => (1.0 - x, 1.0 - y),
            270 => (y, 1.0 - x),
            _ => (x, y),
        };
        self.rect.lerp_inside(Vec2::new(if self.mirror { 1.0 - u } else { u }, v))
    }

    fn page(&self, p: Pos2) -> (f64, f64) {
        let (u, v) = (((p.x - self.rect.min.x) / self.rect.width()) as f64, ((p.y - self.rect.min.y) / self.rect.height()) as f64);
        let u = if self.mirror { 1.0 - u } else { u };
        let (x, y) = match self.turn {
            90 => (v, 1.0 - u),
            180 => (1.0 - u, 1.0 - v),
            270 => (1.0 - v, u),
            _ => (u, v),
        };
        (x.clamp(0.0, 1.0) * self.w, y.clamp(0.0, 1.0) * self.h)
    }
}

/// Small enough on the glass to be seen as a thing lying on it.
fn small(b: &PageBox, w: f64, h: f64) -> bool {
    b.w * b.h < 0.6 * w * h
}

/// How far to move something so that all of it shows.
fn back_in(full: Rect, c: &[Pos2; 4]) -> Vec2 {
    let r = Rect::from_points(c);
    let one = |lo: f32, hi: f32, from: f32, to: f32| if hi - lo > to - from { 0.0 } else { (from - lo).max(0.0) - (hi - to).max(0.0) };
    Vec2::new(one(r.min.x, r.max.x, full.min.x, full.max.x), one(r.min.y, r.max.y, full.min.y, full.max.y))
}

/// The usual color around the box, for covering up where something lay before it was turned.
fn around(base: &RgbImage, b: &PageBox, w: f64) -> Color32 {
    let k = base.width() as f64 / w;
    let (u, v, out) = (b.w / 2.0, b.h / 2.0, 0.03 * b.w.max(b.h));
    let mut seen: [Vec<u8>; 3] = Default::default();
    for i in 0..40 {
        let t = i as f64 / 20.0 - 1.0;
        for (x, y) in [(t * u, -v - out), (t * u, v + out), (-u - out, t * v), (u + out, t * v)] {
            let p = b.at(x, y);
            let (x, y) = (p.0 * k, p.1 * k);
            if x >= 0.0 && y >= 0.0 && x < base.width() as f64 && y < base.height() as f64 {
                (0..3).for_each(|c| seen[c].push(base.get_pixel(x as u32, y as u32)[c]));
            }
        }
    }
    let mid = seen.map(|mut v| {
        v.sort_unstable();
        v.get(v.len() / 2).copied().unwrap_or(255)
    });
    Color32::from_rgb(mid[0], mid[1], mid[2])
}

/// A box from its sides in the frame of `b` (left, top, right, bottom from its middle).
fn from_sides(b: &PageBox, s: [f64; 4]) -> PageBox {
    let (x, y) = b.at((s[0] + s[2]) / 2.0, (s[1] + s[3]) / 2.0);
    PageBox { x, y, w: s[2] - s[0], h: s[3] - s[1], angle: b.angle }
}

fn pull(b: &PageBox, sides: [bool; 4], to: (f64, f64), least: f64) -> PageBox {
    let (u, v) = b.within(to.0, to.1);
    let mut s = [-b.w / 2.0, -b.h / 2.0, b.w / 2.0, b.h / 2.0];
    if sides[0] { s[0] = u.min(s[2] - least); }
    if sides[1] { s[1] = v.min(s[3] - least); }
    if sides[2] { s[2] = u.max(s[0] + least); }
    if sides[3] { s[3] = v.max(s[1] + least); }
    from_sides(b, s)
}

fn off_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1.0)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

impl CropView {
    /// Shows the page in `space`. True once a drag that changed the box ends.
    /// `size` is the page's real size in pixels, `dpi` its resolution, `focus` what to put in the middle.
    /// `base` is the picture in the texture.
    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, ui: &mut egui::Ui, space: Vec2, (tex, base): (&egui::TextureHandle, &RgbImage), size: (u32, u32), (turn, mirror): (u32, bool), dpi: f64, focus: Option<PageBox>, area: &mut Option<PageBox>) -> bool {
        let (w, h) = (size.0 as f64, size.1 as f64);
        let (full, resp) = ui.allocate_exact_size(space, Sense::click_and_drag());
        // Something small lying on the glass: the glass stays as it is.
        let still = self.settle_pin(*area, (w, h), turn, mirror);
        let glass = if still { Map::new(full, (w, h), 0, false, focus.as_ref()) } else { Map::new(full, (w, h), turn, mirror, None) };
        let turned = |pin: Option<&Pin>| match pin {
            Some(pin) if still => {
                let mut m = glass.pinned(pin);
                m.rect = m.rect.translate(back_in(full.shrink(8.0), &pin.b.corners().map(|c| m.screen(c))));
                m
            }
            _ => Map { ..glass },
        };
        // A new box is drawn on the glass as it lies.
        let map = turned(self.pin.as_ref().filter(|_| !matches!(self.drag, Some(Drag::New(..)))));
        let p = ui.painter_at(full);
        let page = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|c| glass.screen(c));
        let patch = |on: &Map, of: [(f64, f64); 4]| {
            let mut mesh = egui::Mesh::with_texture(tex.id());
            for c in of {
                mesh.vertices.push(egui::epaint::Vertex { pos: on.screen(c), uv: egui::pos2((c.0 / w) as f32, (c.1 / h) as f32), color: Color32::WHITE });
            }
            mesh.indices = vec![0, 1, 2, 0, 2, 3];
            mesh
        };
        p.add(patch(&glass, [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]));

        // What's under the pointer.
        let least = 3.0 / 25.4 * dpi;
        let grab = |at: Pos2, b: &PageBox| -> Drag {
            let c = b.corners().map(|c| map.screen(c));
            // Corners join left+top, top+right, right+bottom, bottom+left.
            for (i, sides) in [[true, true, false, false], [false, true, true, false], [false, false, true, true], [true, false, false, true]].into_iter().enumerate() {
                if c[i].distance(at) < 16.0 {
                    return Drag::Sides(sides);
                }
            }
            for (i, side) in [1usize, 2, 3, 0].into_iter().enumerate() {
                if off_segment(at, c[i], c[(i + 1) % 4]) < 10.0 {
                    let mut s = [false; 4];
                    s[side] = true;
                    return Drag::Sides(s);
                }
            }
            let q = map.page(at);
            let (u, v) = b.within(q.0, q.1);
            if u.abs() < b.w / 2.0 && v.abs() < b.h / 2.0 {
                Drag::Move(u, v)
            } else {
                let q = glass.page(at);
                Drag::New(q.0, q.1)
            }
        };
        if resp.drag_started() {
            // Where the button went down, not where the pointer has got to since.
            if let Some(at) = ui.input(|i| i.pointer.press_origin()) {
                let q = glass.page(at);
                self.drag = Some(area.as_ref().map(|b| grab(at, b)).unwrap_or(Drag::New(q.0, q.1)));
            }
        }
        // The spot where the button was let go counts, not where the pointer has flown to since.
        let let_go = ui.input(|i| i.events.iter().find_map(|e| match e {
            egui::Event::PointerButton { pos, pressed: false, .. } => Some(*pos),
            _ => None,
        }));
        if let (Some(d), Some(at)) = (self.drag, let_go.or(resp.interact_pointer_pos())) {
            let q = if matches!(d, Drag::New(..)) { glass.page(at) } else { map.page(at) };
            match (d, area.as_mut()) {
                (Drag::Sides(s), Some(b)) => *b = pull(b, s, q, least),
                (Drag::Move(u, v), Some(b)) => {
                    let (s, c) = b.angle.sin_cos();
                    let (x, y) = (q.0 - (c * u - s * v), q.1 - (s * u + c * v));
                    (b.x, b.y) = (x.clamp(0.0, w), y.clamp(0.0, h));
                }
                (Drag::New(x, y), _) => {
                    // A new box keeps the tilt that was found, so it still comes out straight.
                    let o = PageBox { x, y, w: 0.0, h: 0.0, angle: area.map(|b| b.angle).unwrap_or(0.0) };
                    let (u, v) = o.within(q.0, q.1);
                    if u.abs() > least && v.abs() > least {
                        *area = Some(from_sides(&o, [u.min(0.0), v.min(0.0), u.max(0.0), v.max(0.0)]));
                    }
                }
                _ => {}
            }
        }
        let ended = resp.drag_stopped() && match self.drag.take() {
            Some(Drag::New(..)) => {
                self.pin = None;
                true
            }
            d => d.is_some(),
        };
        self.known = *area;

        self.over = resp.interact_pointer_pos().or(resp.hover_pos()).and_then(|at| {
            let q = map.page(at);
            let inside = area.as_ref().is_some_and(|b| {
                let (u, v) = b.within(q.0, q.1);
                u.abs() < b.w / 2.0 && v.abs() < b.h / 2.0
            });
            if inside && map.rect.contains(at) { Some(q) } else { glass.rect.contains(at).then(|| glass.page(at)) }
        });
        if let Some(at) = resp.hover_pos() {
            let icon = match self.drag.or_else(|| area.as_ref().map(|b| grab(at, b))) {
                Some(Drag::Move(..)) => CursorIcon::Move,
                Some(Drag::Sides(s)) => {
                    // As seen on screen, whichever way the page is turned.
                    let n = s.iter().filter(|x| **x).count();
                    let across = (s[0] || s[2]) != (turn % 180 == 90);
                    let falling = ((s[0] == s[1]) != (turn % 180 == 90)) != mirror;
                    match (n, across, falling) {
                        (2, _, true) => CursorIcon::ResizeNwSe,
                        (2, _, false) => CursorIcon::ResizeNeSw,
                        (_, true, _) => CursorIcon::ResizeHorizontal,
                        _ => CursorIcon::ResizeVertical,
                    }
                }
                _ => CursorIcon::Crosshair,
            };
            ui.ctx().set_cursor_icon(icon);
        }

        if let Some(b) = area {
            let c = b.corners().map(|c| map.screen(c));
            // Dim what goes.
            let shade = Color32::from_black_alpha(150);
            let mut dim = egui::Mesh::default();
            page.iter().for_each(|q| dim.colored_vertex(*q, shade));
            dim.indices = vec![0, 1, 2, 0, 2, 3];
            if still && (map.turn, map.mirror) != (0, false) {
                // It isn't lying there any more.
                let mut gone = egui::Mesh::default();
                let was = self.pin.map(|p| p.b).unwrap_or(*b);
                let color = around(base, &was, w);
                // Its shadow too.
                let more = 3.0 / 25.4 * dpi;
                PageBox { w: was.w + more, h: was.h + more, ..was }.corners().iter().for_each(|q| gone.colored_vertex(glass.screen(*q), color));
                gone.indices = vec![0, 1, 2, 0, 2, 3];
                p.with_clip_rect(full.intersect(glass.rect)).add(gone);
            }
            p.add(dim);
            // What's kept, over it, as it's turned. Off the page there's nothing.
            p.with_clip_rect(full.intersect(map.rect)).add(patch(&map, b.corners()));
            // Marching ants: white dashes moving over a black line.
            let t = ui.input(|i| i.time) as f32;
            let path = [c[0], c[1], c[2], c[3], c[0]];
            p.add(egui::Shape::line(path.to_vec(), Stroke::new(2.0_f32, Color32::BLACK)));
            p.extend(egui::Shape::dashed_line_with_offset(&path, Stroke::new(2.0_f32, Color32::WHITE), &[7.0], &[7.0], (t * 18.0) % 14.0));
            for q in c.iter().copied().chain((0..4).map(|i| c[i] + (c[(i + 1) % 4] - c[i]) * 0.5)) {
                let r = Rect::from_center_size(q, Vec2::splat(9.0));
                p.rect(r, 1.0, Color32::WHITE, Stroke::new(1.5_f32, Color32::BLACK), egui::StrokeKind::Inside);
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        }
        ended
    }

    /// Keeps track of where what's in the box is shown. False if the page should turn as a whole.
    fn settle_pin(&mut self, area: Option<PageBox>, (w, h): (f64, f64), turn: u32, mirror: bool) -> bool {
        let Some(b) = area else {
            self.pin = None;
            return false;
        };
        if self.drag.is_none() {
            self.pin = match self.pin {
                Some(p) if self.known == area && (p.turn, p.mirror) == (turn, mirror) => Some(p),
                Some(p) if self.known == area => {
                    // Turned: its middle stays where it's shown now. The size of the page on the screen doesn't matter.
                    let glass = Map { rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, (1000.0 * h / w) as f32)), turn: 0, mirror: false, w, h };
                    Some(Pin { b, at: glass.page(glass.pinned(&p).screen((b.x, b.y))), turn, mirror })
                }
                _ => Some(Pin { b, at: (b.x, b.y), turn, mirror }),
            };
        }
        self.pin.is_some_and(|p| small(&p.b, w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_and_back() {
        for turn in [0, 90, 180, 270] {
            let m = Map { rect: Rect::from_min_size(egui::pos2(10.0, 20.0), Vec2::new(300.0, 400.0)), turn, mirror: turn == 90, w: 2550.0, h: 3300.0 };
            let q = m.page(m.screen((700.0, 2100.0)));
            assert!((q.0 - 700.0).abs() < 0.5 && (q.1 - 2100.0).abs() < 0.5, "{turn}: {q:?}");
        }
        // Turned right, the page's top left is at the top right.
        let m = Map { rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 400.0)), turn: 90, mirror: false, w: 100.0, h: 100.0 };
        assert_eq!(m.screen((0.0, 0.0)), egui::pos2(300.0, 0.0));
    }

    #[test]
    fn turns_where_it_lies() {
        let full = Rect::from_min_size(egui::pos2(100.0, 50.0), Vec2::new(900.0, 700.0));
        let size = (2544.0, 3504.0);
        // A photo in the corner of the glass.
        let b = PageBox { x: 880.0, y: 600.0, w: 1760.0, h: 1200.0, angle: 0.0 };
        let mut v = CropView::default();
        for focus in [None, Some(&b)] {
            let glass = Map::new(full, size, 0, false, focus);
            let was = Rect::from_points(&b.corners().map(|c| glass.screen(c)));
            for (turn, mirror) in [(0, false), (90, false), (180, false), (270, false), (0, false), (0, true), (180, true)] {
                assert!(v.settle_pin(Some(b), size, turn, mirror));
                v.known = Some(b);
                let m = glass.pinned(v.pin.as_ref().unwrap());
                let now = Rect::from_points(&b.corners().map(|c| m.screen(c)));
                assert!(now.center().distance(was.center()) < 0.5, "{turn}: {now:?} {was:?}");
                let same = if turn % 180 == 0 { was.size() } else { Vec2::new(was.height(), was.width()) };
                assert!((now.size() - same).length() < 0.5);
                let q = m.page(m.screen((700.0, 1100.0)));
                assert!((q.0 - 700.0).abs() < 0.5 && (q.1 - 1100.0).abs() < 0.5);
            }
        }
        // A page that fills most of the glass turns with it.
        let page = PageBox { x: 1272.0, y: 1752.0, w: 2480.0, h: 3400.0, angle: 0.0 };
        assert!(!v.settle_pin(Some(page), size, 90, false));
        assert_eq!(back_in(full, &[egui::pos2(90.0, 60.0), egui::pos2(200.0, 60.0), egui::pos2(200.0, 800.0), egui::pos2(90.0, 800.0)]), Vec2::new(10.0, 0.0));
    }

    #[test]
    fn pulling_sides() {
        let b = PageBox { x: 500.0, y: 500.0, w: 400.0, h: 200.0, angle: 0.0 };
        let r = pull(&b, [false, false, true, true], (900.0, 800.0), 30.0);
        assert_eq!((r.x, r.y, r.w, r.h), (600.0, 600.0, 600.0, 400.0));
        // Never inside out.
        assert_eq!(pull(&b, [true, false, false, false], (2000.0, 500.0), 30.0).w, 30.0);
    }
}
