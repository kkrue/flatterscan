//! The crop box: a page shown large with marching ants around what's kept.
//! Drag a side or corner, drag inside to move it, drag outside (or anywhere,
//! if there's no box) to draw a new one. //! The box is in the page's own pixels; the page may be shown turned.

use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2};
use flatterscan::PageBox;

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    /// Sides being dragged: left, top, right, bottom (two for a corner).
    Sides([bool; 4]),
    /// Moving it: where in the box it was picked up.
    Move(f64, f64),
    /// Drawing: where it was started, in page pixels.
    New(f64, f64),
}

#[derive(Default)]
pub struct CropView {
    drag: Option<Drag>,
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
    /// Turning the page then turns it on the spot.
    fn new(full: Rect, (w, h): (f64, f64), turn: u32, mirror: bool, focus: Option<&PageBox>) -> Map {
        let shown = if turn % 180 == 90 { Vec2::new(h as f32, w as f32) } else { Vec2::new(w as f32, h as f32) };
        // Room around the page, so sides at the very edge can be grabbed.
        let pad = 14.0;
        let space = full.size() - Vec2::splat(2.0 * pad);
        let k = (space.x / shown.x).min(space.y / shown.y);
        let mut m = Map { rect: Rect::from_center_size(full.center(), shown * k), turn, mirror, w, h };
        if let Some(b) = focus.filter(|b| b.w * b.h < 0.6 * w * h) {
            // The same size whichever way it's turned.
            let close = space.x.min(space.y) / (1.15 * b.w.max(b.h)) as f32;
            m.rect = Rect::from_center_size(full.center(), shown * close.min(4.0 * k));
            m.rect = m.rect.translate(full.center() - m.screen((b.x, b.y)));
        }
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
    pub fn show(&mut self, ui: &mut egui::Ui, space: Vec2, tex: &egui::TextureHandle, size: (u32, u32), (turn, mirror): (u32, bool), dpi: f64, focus: Option<PageBox>, area: &mut Option<PageBox>) -> bool {
        let (w, h) = (size.0 as f64, size.1 as f64);
        let (full, resp) = ui.allocate_exact_size(space, Sense::click_and_drag());
        let map = Map::new(full, (w, h), turn, mirror, focus.as_ref().filter(|_| area.is_some()));
        let p = ui.painter_at(full);
        let page = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|c| map.screen(c));
        let mut mesh = egui::Mesh::with_texture(tex.id());
        for (at, uv) in page.iter().zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]) {
            mesh.vertices.push(egui::epaint::Vertex { pos: *at, uv: egui::pos2(uv[0], uv[1]), color: Color32::WHITE });
        }
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        p.add(mesh);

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
            if u.abs() < b.w / 2.0 && v.abs() < b.h / 2.0 { Drag::Move(u, v) } else { Drag::New(q.0, q.1) }
        };
        if resp.drag_started() {
            // Where the button went down, not where the pointer has got to since.
            if let Some(at) = ui.input(|i| i.pointer.press_origin()) {
                let q = map.page(at);
                self.drag = Some(area.as_ref().map(|b| grab(at, b)).unwrap_or(Drag::New(q.0, q.1)));
            }
        }
        // The spot where the button was let go counts, not where the pointer has flown to since.
        let let_go = ui.input(|i| i.events.iter().find_map(|e| match e {
            egui::Event::PointerButton { pos, pressed: false, .. } => Some(*pos),
            _ => None,
        }));
        if let (Some(d), Some(at)) = (self.drag, let_go.or(resp.interact_pointer_pos())) {
            let q = map.page(at);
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
        let ended = resp.drag_stopped() && self.drag.take().is_some();

        self.over = resp.interact_pointer_pos().or(resp.hover_pos()).filter(|at| map.rect.contains(*at)).map(|at| map.page(at));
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
            // Dim what goes: a ring between the page and the box.
            let shade = Color32::from_black_alpha(150);
            let mut ring = egui::Mesh::default();
            let near = |q: Pos2| Pos2::new(q.x.clamp(map.rect.min.x, map.rect.max.x), q.y.clamp(map.rect.min.y, map.rect.max.y));
            for q in page.iter().copied().chain(c.iter().map(|q| near(*q))) {
                ring.colored_vertex(q, shade);
            }
            for i in 0..4u32 {
                let n = (i + 1) % 4;
                ring.add_triangle(i, n, 4 + i);
                ring.add_triangle(n, 4 + n, 4 + i);
            }
            p.add(ring);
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
    fn turns_on_the_spot() {
        let full = Rect::from_min_size(egui::pos2(100.0, 50.0), Vec2::new(900.0, 700.0));
        let b = PageBox { x: 880.0, y: 600.0, w: 1760.0, h: 1200.0, angle: 0.0 };
        for (turn, mirror) in [(0, false), (90, false), (180, true), (270, false)] {
            let m = Map::new(full, (2544.0, 3504.0), turn, mirror, Some(&b));
            assert!(m.screen((b.x, b.y)).distance(full.center()) < 0.1);
            let c = b.corners().map(|c| m.screen(c));
            assert!(c.iter().all(|c| full.contains(*c)), "{turn}: {c:?}");
            // As large each time.
            assert!((c[0].distance(c[1]) - 672.0 / 1.15).abs() < 1.0);
            let q = m.page(m.screen((700.0, 2100.0)));
            assert!((q.0 - 700.0).abs() < 0.5 && (q.1 - 2100.0).abs() < 0.5);
        }
        // Something that fills most of the glass is shown with all of it.
        let page = PageBox { x: 1272.0, y: 1752.0, w: 2480.0, h: 3400.0, angle: 0.0 };
        assert!(full.contains_rect(Map::new(full, (2544.0, 3504.0), 90, false, Some(&page)).rect));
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
