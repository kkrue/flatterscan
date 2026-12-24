//! The window. Left: what to scan and how to save. Middle: the chosen scan with
//! its crop box, and its tools beside it. Bottom: every scan so far.

use eframe::egui::{self, Color32, RichText, Sense, Stroke, Vec2};
use flatterscan::PageBox;
use image::RgbImage;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::crop::CropView;
use crate::export::{self, Format};
use crate::look;
use crate::preview::Look;
use crate::scanner::{Caps, Opts, Scanner};
use crate::sheet::{turned, Auto, Sheet};
use crate::store::{self, Join, Session, Settings, Source, State, SIZES};
use crate::update::{self, Release};
use crate::work::{Made, Msg, Work};

/// A small picture for the row, and what it was made from.
struct Thumb {
    base: RgbImage,
    made: Option<(Sheet, egui::TextureHandle)>,
}

/// The chosen scan, large.
struct Large {
    file: String,
    base: Option<RgbImage>,
    /// Every pixel of it, for the magnifier.
    full: Option<RgbImage>,
    /// Loaded without its printing dots.
    smooth: bool,
    /// For whitening what the magnifier shows, and what it was measured with.
    paper: Option<(Sheet, (flatterscan::Whitener, i64, i64))>,
    lens: Option<egui::TextureHandle>,
    /// The texture, and the whitening and crop it was made with.
    made: Option<(Sheet, egui::TextureHandle)>,
    /// What the view centers on: what was scanned, not the glass around it.
    focus: Option<PageBox>,
}

pub struct App {
    work: Work,
    set: Settings,
    kept: Settings,
    ses: Session,
    pick: usize,
    /// The last settled state, which the next change can be undone to.
    now: State,
    thumbs: HashMap<String, Thumb>,
    /// Small copies asked for.
    asked: HashSet<String>,
    large: Option<Large>,
    crop: CropView,
    drag: Option<usize>,
    show_picked: bool,

    list: Vec<Scanner>,
    at: usize,
    caps: Option<Caps>,
    looking: bool,
    trouble: Option<String>,
    /// How many times in a row each scanner in the list didn't answer.
    missed: HashMap<String, u32>,
    /// When a delayed scan starts.
    start: Option<Instant>,
    scanning: bool,
    /// A quick look at the whole glass, shown in place of the chosen scan.
    look: Option<Look>,
    /// It's the preview that's being scanned.
    looking_first: bool,
    /// Set to cancel the scan going on.
    stop: Arc<AtomicBool>,
    adding: usize,
    /// New scans that Flatten, Split or Stitch hasn't seen yet.
    fresh: Vec<String>,
    /// The long job going on, if any.
    busy: Option<&'static str>,
    saving: bool,

    options: bool,
    settings: bool,
    note: Option<(String, bool, Instant)>,
    /// An edited copy is being taken in.
    taking: bool,
    looked: Instant,

    /// A newer version to ask about, or being installed.
    newer: Option<Release>,
    updating: bool,
    /// The new version is in place: start it as soon as nothing is going on.
    restart: bool,
}

fn texture(ctx: &egui::Context, name: &str, img: &RgbImage) -> egui::TextureHandle {
    let c = egui::ColorImage::from_rgb([img.width() as usize, img.height() as usize], img.as_raw());
    ctx.load_texture(name, c, egui::TextureOptions::LINEAR)
}

/// One of the two buttons that matter.
fn main_button(ui: &mut egui::Ui, on: bool, text: &str, wide: f32, tall: f32) -> bool {
    let b = egui::Button::new(RichText::new(text).size(18.0).color(Color32::WHITE)).fill(Color32::from_rgb(0, 98, 190));
    ui.add_enabled_ui(on, |ui| ui.add_sized([wide, tall], b).clicked()).inner
}

fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// A titled box around things that belong together.
fn group<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let frame = egui::Frame::new().fill(Color32::from_rgb(28, 30, 35)).stroke(Stroke::new(1.0_f32, Color32::from_rgb(70, 76, 88))).corner_radius(6).inner_margin(10);
    let r = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).size(15.0).strong());
        ui.add_space(2.0);
        add(ui)
    });
    ui.add_space(4.0);
    r.inner
}

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Left,
    Right,
    Mirror,
    Magnifier,
    Undo,
    Redo,
}

/// A square button with a drawn picture on it, all in one style.
fn icon(ui: &mut egui::Ui, what: Icon, on: bool, tip: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
    let v = ui.style().interact_selectable(&r, on);
    let p = ui.painter();
    p.rect(rect.shrink(1.0), 5.0, v.weak_bg_fill, v.bg_stroke, egui::StrokeKind::Inside);
    let c = rect.center();
    let line = Stroke::new(2.0_f32, v.text_color());
    let at = |x: f32, y: f32| c + Vec2::new(x, y);
    match what {
        Icon::Left | Icon::Right => {
            // Three quarters of a circle with an arrowhead.
            let m = if what == Icon::Left { -1.0 } else { 1.0 };
            let arc: Vec<egui::Pos2> = (0..=24).map(|i| (-60.0 + i as f32 * 11.5f32).to_radians()).map(|a| at(m * -8.5 * a.cos(), -8.5 * a.sin() + 0.5)).collect();
            let end = arc[24];
            p.add(egui::Shape::line(arc, line));
            p.add(egui::Shape::convex_polygon(vec![end + Vec2::new(m * 5.5, 1.0), end + Vec2::new(m * -3.5, -4.5), end + Vec2::new(m * -2.5, 5.0)], v.text_color(), Stroke::NONE));
        }
        Icon::Mirror => {
            p.add(egui::Shape::closed_line(vec![at(-3.0, -8.0), at(-3.0, 8.0), at(-11.0, 8.0)], line));
            p.add(egui::Shape::convex_polygon(vec![at(3.0, -8.0), at(3.0, 8.0), at(11.0, 8.0)], v.text_color(), line));
            p.extend(egui::Shape::dashed_line(&[at(0.0, -12.0), at(0.0, 12.0)], Stroke::new(1.0_f32, v.text_color()), 3.0, 2.5));
        }
        Icon::Undo | Icon::Redo => {
            // An arrow that turns back on itself.
            let m = if what == Icon::Undo { 1.0 } else { -1.0 };
            let line = Stroke::new(2.8_f32, v.text_color());
            let bend = (0..=16).map(|i| (-90.0 + i as f32 * 11.25f32).to_radians()).map(|a| at(m * (3.5 + 6.0 * a.cos()), 1.5 + 6.0 * a.sin()));
            let shaft: Vec<egui::Pos2> = [at(m * -10.0, -4.5)].into_iter().chain(bend).chain([at(m * -2.0, 7.5)]).collect();
            let head = vec![at(m * -4.5, -10.0), at(m * -10.0, -4.5), at(m * -4.5, 1.0)];
            // Round ends.
            for q in [shaft[shaft.len() - 1], head[0], head[1], head[2]] {
                p.circle_filled(q, 1.4, v.text_color());
            }
            p.add(egui::Shape::line(shaft, line));
            p.add(egui::Shape::line(head, line));
        }
        Icon::Magnifier => {
            p.circle_stroke(at(-2.5, -2.5), 7.0, line);
            p.line_segment([at(2.8, 2.8), at(10.0, 10.0)], Stroke::new(3.5_f32, v.text_color()));
        }
    }
    r.on_hover_text(tip).clicked()
}

/// Seconds since 1970.
fn seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn state(ses: &Session, set: &Settings) -> State {
    State { sheets: ses.sheets.clone(), sources: ses.sources.clone(), join: set.join, white: set.white, level: set.level, smooth: set.smooth }
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        look::apply(&cc.egui_ctx);
        cc.egui_ctx.all_styles_mut(|s| {
            for (kind, font) in s.text_styles.iter_mut() {
                font.size = match kind {
                    egui::TextStyle::Heading => 19.0,
                    egui::TextStyle::Small => 12.5,
                    _ => 14.5,
                };
            }
        });
        let (mut set, ses) = (store::settings(), store::session());
        if !set.editor.exists() {
            set.editor = usual_editor();
        }
        let work = Work::new(cc.egui_ctx.clone());
        work.find(set.address.clone());
        work.watch();
        if update::enabled() && set.update_later <= seconds() {
            work.look_for_update();
        }
        let now = state(&ses, &set);
        App {
            work,
            kept: set.clone(),
            set,
            pick: ses.sheets.len().saturating_sub(1),
            ses,
            now,
            thumbs: HashMap::new(),
            asked: HashSet::new(),
            large: None,
            crop: CropView::default(),
            drag: None,
            show_picked: true,
            list: vec![],
            at: 0,
            caps: None,
            looking: true,
            trouble: None,
            missed: HashMap::new(),
            start: None,
            scanning: false,
            look: None,
            looking_first: false,
            stop: Arc::default(),
            adding: 0,
            fresh: vec![],
            busy: None,
            saving: false,
            options: false,
            settings: false,
            note: None,
            taking: false,
            looked: Instant::now(),
            newer: None,
            updating: false,
            restart: false,
        }
    }

    fn say(&mut self, text: impl Into<String>, bad: bool) {
        let text = text.into();
        let first: String = text.chars().take(1).flat_map(char::to_uppercase).collect();
        self.note = Some((first + text.get(1..).unwrap_or(""), bad, Instant::now()));
    }

    fn auto(&self) -> Auto {
        Auto { edges: self.set.edges, upright: self.set.upright, straighten: self.set.straighten }
    }

    /// Writes it all down. A change that isn't settled yet is written as one that can be undone.
    fn keep(&mut self) {
        let mut ses = self.ses.clone();
        if state(&self.ses, &self.set) != self.now {
            ses.undo.push(self.now.clone());
        }
        if let Err(e) = store::keep_session(&ses) {
            self.say(format!("Couldn't keep track of the scans: {e:#}"), true);
        }
    }

    // ------------------------------------------------------------ undo

    /// Once a change is complete (a drag has ended, a scan is in and flattened), it becomes one step.
    fn settle(&mut self, ctx: &egui::Context) {
        if !self.idle() || self.taking || !self.fresh.is_empty() || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let new = state(&self.ses, &self.set);
        if new != self.now {
            self.ses.undo.push(std::mem::replace(&mut self.now, new));
            self.ses.redo.clear();
            // Files that no step needs any more are cleared out the next time the app starts.
            if self.ses.undo.len() > 40 {
                self.ses.undo.remove(0);
            }
            self.keep();
        }
    }

    fn step(&mut self, back: bool) {
        if !self.idle() || self.taking {
            return;
        }
        let Some(to) = (if back { self.ses.undo.pop() } else { self.ses.redo.pop() }) else { return };
        self.close_look();
        let from = std::mem::replace(&mut self.now, to.clone());
        if back { self.ses.redo.push(from.clone()) } else { self.ses.undo.push(from.clone()) }
        self.put(to);
        // Show what changed, if it's one of those in the row now.
        if let Some(i) = self.ses.sheets.iter().position(|s| !from.sheets.contains(s)) {
            self.pick = i;
        }
        self.show_picked = true;
        self.keep();
    }

    fn put(&mut self, t: State) {
        (self.ses.sheets, self.ses.sources) = (t.sheets, t.sources);
        (self.set.join, self.set.white, self.set.level, self.set.smooth) = (t.join, t.white, t.level, t.smooth);
        self.fresh.clear();
        self.pick = self.pick.min(self.ses.sheets.len().saturating_sub(1));
    }

    /// A scan that never came: the row is as it was before the click.
    fn call_off(&mut self) {
        self.start = None;
        self.put(self.now.clone());
        self.pick = self.ses.sheets.len().saturating_sub(1);
    }

    /// Nothing going on that the row has to hold still for.
    fn idle(&self) -> bool {
        self.busy.is_none() && !self.saving && !self.scanning && self.start.is_none() && self.adding == 0
    }

    // ------------------------------------------------------------ scanning

    fn find(&mut self) {
        (self.looking, self.trouble, self.caps) = (true, None, None);
        self.list.clear();
        self.work.find(self.set.address.clone());
    }

    fn check(&mut self) {
        (self.looking, self.trouble, self.caps) = (true, None, None);
        self.work.check(self.list[self.at].url.clone());
    }

    /// What answers now: scanners come and go as they're switched on and off.
    fn seen(&mut self, now: Vec<Scanner>) {
        // One typed in by hand is the one to use. And nothing changes in the middle of something.
        if !self.idle() || (self.looking && self.list.is_empty()) {
            return;
        }
        if !self.set.address.trim().is_empty() {
            if let Some(s) = self.list.get(self.at).filter(|_| self.trouble.is_some()) {
                self.work.check(s.url.clone());
            }
            return;
        }
        let using = self.list.get(self.at).map(|s| s.url.clone());
        let mut list = std::mem::take(&mut self.list);
        // An answer can get lost, so it takes a few to call one gone.
        list.retain(|s| {
            let n = self.missed.entry(s.url.clone()).or_default();
            *n = if now.contains(s) { 0 } else { *n + 1 };
            *n < 3
        });
        let new: Vec<Scanner> = now.into_iter().filter(|s| !list.contains(s)).collect();
        // The one chosen last time, switched on late.
        let back = new.iter().find(|s| s.name == self.set.scanner).map(|s| s.url.clone());
        list.extend(new);
        self.list = list;
        let at = |url: &Option<String>| self.list.iter().position(|s| Some(&s.url) == url.as_ref());
        match at(&back).or(at(&using)) {
            Some(i) if using.as_ref() == Some(&self.list[i].url) => {
                self.at = i;
                if self.trouble.is_some() {
                    // Perhaps it's awake by now.
                    self.work.check(self.list[i].url.clone());
                }
            }
            _ if self.list.is_empty() => {
                (self.at, self.caps) = (0, None);
                self.trouble = Some("No scanner found. Is it on, and on the same network?".into());
            }
            i => {
                self.at = i.unwrap_or(0);
                self.check();
            }
        }
    }

    /// Scan starts a new row; Add Page goes on with this one.
    fn begin(&mut self, add: bool) {
        if !add && !self.ses.sheets.is_empty() {
            self.ses.sheets.clear();
            self.ses.sources.clear();
            (self.pick, self.large) = (0, None);
        }
        if self.set.delay > 0 {
            self.start = Some(Instant::now() + Duration::from_secs(self.set.delay as u64));
        } else {
            self.scan();
        }
    }

    fn scan(&mut self) {
        self.start = None;
        let (Some(caps), Some(s)) = (self.caps.clone(), self.list.get(self.at)) else { return };
        self.scanning = true;
        self.stop = Arc::default();
        let mut o = Opts { dpi: self.set.dpi, color: self.set.color, area: self.set.area((caps.max_w, caps.max_h)), from: (0, 0) };
        let mut look = self.look.clone();
        match look.as_ref().and_then(|l| l.part(&caps)) {
            Some((from, area)) => (o.from, o.area) = (from, area),
            None => look = None,
        }
        self.work.scan(s.url.clone(), caps, o, look, self.auto(), self.set.white, self.set.level, self.stop.clone());
    }

    fn preview(&mut self) {
        let (Some(caps), Some(s)) = (self.caps.clone(), self.list.get(self.at)) else { return };
        (self.scanning, self.looking_first, self.stop) = (true, true, Arc::default());
        self.work.preview(s.url.clone(), caps, self.set.color, self.auto(), self.stop.clone());
        self.close_look();
    }

    fn close_look(&mut self) {
        if let Some(l) = self.look.take() {
            let _ = std::fs::remove_file(store::waiting().join(&l.sheet.file));
            self.large = None;
        }
    }

    /// A new scan or picture goes at the end of the row.
    fn arrived(&mut self, mut s: Sheet, small: RgbImage) {
        self.close_look();
        (s.white, s.level, s.smooth) = (self.set.white, self.set.level, self.set.smooth);
        self.thumbs.insert(s.file.clone(), Thumb { base: small, made: None });
        self.fresh.push(s.file.clone());
        self.ses.sheets.push(s);
        self.pick = self.ses.sheets.len() - 1;
        self.show_picked = true;
        self.keep();
    }

    // ------------------------------------------------------------ flatten, split, stitch

    /// The scans in the row as they came off the glass, in place of what was made of them.
    fn undo_join(&mut self) {
        for o in std::mem::take(&mut self.ses.sources) {
            let Some(at) = self.ses.sheets.iter().position(|s| o.made.contains(&s.file)) else {
                continue;
            };
            self.ses.sheets.retain(|s| !o.made.contains(&s.file));
            let at = at.min(self.ses.sheets.len());
            self.ses.sheets.splice(at..at, o.raws);
        }
        self.pick = self.pick.min(self.ses.sheets.len().saturating_sub(1));
        self.apply_looks();
        self.keep();
    }

    /// Gives the job whatever is new. `all` = start over with the whole row.
    fn join(&mut self, all: bool) {
        let how = self.set.join;
        let fresh = std::mem::take(&mut self.fresh);
        if how == Join::None {
            return;
        }
        if all {
            self.undo_join();
        }
        let new: Vec<Sheet> = self.ses.sheets.iter().filter(|s| all || fresh.contains(&s.file)).cloned().collect();
        let (mut raws, mut with) = (new, None);
        match how {
            Join::Stitch => {
                // Every piece counts each time: undo, and take the whole row.
                self.undo_join();
                raws = self.ses.sheets.clone();
                if raws.len() < 2 {
                    return;
                }
                self.busy = Some("Stitching…");
            }
            Join::Flatten => {
                // The page just before may be the same one, scanned the other way round.
                let before = self.ses.sheets.iter().rev().find(|s| !raws.iter().any(|r| r.file == s.file)).map(|s| s.file.clone());
                with = before.and_then(|f| self.ses.sources.iter().find(|o| o.made.contains(&f) && o.raws.len() == 1)).map(|o| o.raws[0].clone());
                self.busy = Some("Flattening…");
            }
            Join::Split => self.busy = Some("Splitting…"),
            Join::None => {}
        }
        if raws.is_empty() {
            self.busy = None;
            return;
        }
        self.work.join(how, raws, with, self.set.straighten);
    }

    /// Results take the place of the scans they were made from.
    fn made(&mut self, m: Made) {
        self.busy = None;
        for g in m.groups {
            let mut used: Vec<String> = g.raws.iter().map(|r| r.file.clone()).collect();
            // A page scanned a second time: the first try at it goes too.
            self.ses.sources.retain(|o| {
                let again = o.raws.iter().any(|r| used.contains(&r.file));
                if again {
                    used.extend(o.made.iter().cloned());
                }
                !again
            });
            let at = self.ses.sheets.iter().position(|s| used.contains(&s.file)).unwrap_or(self.ses.sheets.len());
            self.ses.sheets.retain(|s| !used.contains(&s.file));
            let made: Vec<String> = g.sheets.iter().map(|(s, _)| s.file.clone()).collect();
            let at = at.min(self.ses.sheets.len());
            for (i, (s, small)) in g.sheets.into_iter().enumerate() {
                self.thumbs.insert(s.file.clone(), Thumb { base: small, made: None });
                self.ses.sheets.insert(at + i, s);
            }
            self.pick = at;
            self.ses.sources.push(Source { raws: g.raws, made });
        }
        self.pick = self.pick.min(self.ses.sheets.len().saturating_sub(1));
        self.show_picked = true;
        self.apply_looks();
        self.keep();
        if !m.notes.is_empty() {
            self.say(m.notes.join("\n"), true);
        }
    }

    /// Whiten and Descreen go for the whole row.
    fn apply_looks(&mut self) {
        for s in &mut self.ses.sheets {
            (s.white, s.level, s.smooth) = (self.set.white, self.set.level, self.set.smooth);
        }
    }

    // ------------------------------------------------------------ the row

    fn delete(&mut self, i: usize) {
        self.ses.sheets.remove(i);
        self.pick = self.pick.min(self.ses.sheets.len().saturating_sub(1));
    }

    // ------------------------------------------------------------ news from the background

    fn take(&mut self, m: Msg) {
        match m {
            Msg::Newer(r) => self.newer = Some(r),
            Msg::Updated(Ok(())) => self.restart = true,
            Msg::Updated(Err(e)) => {
                (self.newer, self.updating) = (None, false);
                self.say(format!("Couldn't update: {e:#}"), true);
            }
            Msg::Scanners(Ok(l)) if l.is_empty() => {
                self.looking = false;
                self.trouble = Some("No scanner found. Is it on, and on the same network?".into());
            }
            Msg::Scanners(Ok(l)) => {
                self.at = l.iter().position(|s| s.name == self.set.scanner).unwrap_or(0);
                self.list = l;
                self.check();
            }
            Msg::Seen(l) => self.seen(l),
            // About one that isn't chosen any more.
            Msg::Ready(url, _) if self.list.get(self.at).is_none_or(|s| s.url != url) => {}
            Msg::Scanners(Err(e)) | Msg::Ready(_, Err(e)) => {
                self.looking = false;
                self.trouble = Some(format!("{e:#}"));
            }
            Msg::Ready(_, Ok(c)) => {
                (self.looking, self.trouble) = (false, None);
                // The nearest resolution it has.
                self.set.dpi = c.dpis.iter().copied().min_by_key(|d| d.abs_diff(self.set.dpi)).unwrap_or(self.set.dpi);
                self.caps = Some(c);
            }
            Msg::Cancelled if self.looking_first => (self.scanning, self.looking_first) = (false, false),
            Msg::Cancelled => {
                self.scanning = false;
                self.call_off();
            }
            Msg::Previewed(r) => {
                (self.scanning, self.looking_first) = (false, false);
                match r {
                    Ok(l) => (self.look, self.large) = (Some(l), None),
                    Err(e) => self.say(format!("{e:#}"), true),
                }
            }
            Msg::Scanned(r) => {
                self.scanning = false;
                match r {
                    Ok((s, small)) => self.arrived(s, small),
                    Err(e) => {
                        self.call_off();
                        self.say(format!("{e:#}"), true);
                    }
                }
            }
            Msg::Note(t) => self.say(t, true),
            Msg::Added(r) => {
                self.adding = self.adding.saturating_sub(1);
                match r {
                    Ok((s, small)) => self.arrived(s, small),
                    Err(e) => self.say(format!("{e:#}"), true),
                }
            }
            Msg::Small(f, i) => {
                self.thumbs.insert(f, Thumb { base: i, made: None });
            }
            Msg::Large(f, smooth, r) => {
                if let Some(l) = self.large.as_mut().filter(|l| l.file == f && l.smooth == smooth) {
                    match r {
                        Ok((base, full, dots)) => {
                            (l.base, l.full, l.made, l.paper) = (Some(base), Some(full), None, None);
                            if smooth && !dots {
                                self.say("No printing dots found in this one, so Descreen leaves it as it is.", false);
                            }
                        }
                        Err(e) => self.say(format!("{e:#}"), true),
                    }
                }
            }
            Msg::Editor(p) => {
                self.set.editor = p;
            }
            Msg::Editing(r) => {
                self.busy = None;
                match r {
                    Ok(e) => {
                        self.ses.edits.retain(|x| x.copy != e.copy);
                        self.ses.edits.push(e);
                        self.keep();
                    }
                    Err(e) => self.say(format!("{e:#}"), true),
                }
            }
            Msg::Edited(copy, seen, r) => {
                self.taking = false;
                self.edited(copy, seen, r);
            }
            Msg::Edges(f, b) if self.look.as_ref().is_some_and(|l| l.sheet.file == f) => match b {
                Some(b) => {
                    let l = self.look.as_mut().unwrap();
                    (l.sheet.area, l.found.0) = (Some(b), Some(b));
                    if let Some(l) = self.large.as_mut().filter(|l| l.file == f) {
                        l.focus = None;
                    }
                }
                None => self.say("Couldn't tell where the edges are. Drag a box around it.", true),
            },
            Msg::Edges(f, b) => match (b, self.ses.sheets.iter_mut().find(|s| s.file == f)) {
                (Some(b), Some(s)) => {
                    s.area = Some(b);
                    if let Some(l) = self.large.as_mut().filter(|l| l.file == f) {
                        l.focus = Some(b);
                    }
                    self.keep();
                }
                (None, Some(_)) => self.say("Couldn't tell where the edges are. Drag a box around it.", true),
                _ => {}
            },
            Msg::Saved(r) => {
                self.saving = false;
                match r {
                    Ok((files, next)) => {
                        self.set.number = next;
                        // The row stays, to be saved again another way. The next Scan clears it.
                        let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        self.say(
                            match files.as_slice() {
                                [one] if self.set.format == Format::Pdf => format!("Saved {} ({})", name(one), count(self.ses.sheets.len(), "page")),
                                [one] => format!("Saved {}", name(one)),
                                _ => format!("Saved {} to {}", name(&files[0]), name(files.last().unwrap())),
                            },
                            false,
                        );
                    }
                    Err(e) => self.say(format!("{e:#}"), true),
                }
            }
            Msg::Folder(p) => self.set.folder = p,
            Msg::Made(m) => self.made(m),
        }
    }

    // ------------------------------------------------------------ editing elsewhere

    /// Opens the shown scan in the other app.
    fn edit(&mut self) {
        if !self.set.editor.exists() {
            self.settings = true;
            self.say("Choose the app to edit with first.", false);
            return;
        }
        let Some(s) = self.ses.sheets.get(self.pick).cloned() else { return };
        // Nothing done to it here since it was handed over: carry on with the same copy.
        let plain = |s: &Sheet| s.area.is_none() && s.turn == 0 && !s.white && !s.mirror && !s.smooth;
        let had = self.ses.edits.iter().position(|e| e.copy.is_file() && ((e.now.is_none() && e.from == s) || (e.now.as_ref() == Some(&s.file) && plain(&s))));
        if let Some(i) = had {
            if let Err(e) = crate::work::open_in(&self.set.editor, &self.ses.edits[i].copy) {
                self.say(format!("{e:#}"), true);
            }
            return;
        }
        // Another round starts from how it looks now; the older copy no longer counts.
        self.ses.edits.retain(|e| e.from.file != s.file && e.now.as_ref() != Some(&s.file));
        let stem = s.file.split('.').next().unwrap_or_default();
        let copy = (1..).map(|n| store::dir().join("edits").join(format!("scan {} {}-{n}.png", self.pick + 1, &stem[stem.len().saturating_sub(6)..]))).find(|p| !p.exists()).unwrap();
        self.busy = Some("Opening…");
        self.work.edit(s, copy, self.set.editor.clone());
    }

    /// Has the other app saved over a copy?
    fn watch(&mut self, ctx: &egui::Context) {
        if self.ses.edits.is_empty() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(1000));
        if self.looked.elapsed() < Duration::from_millis(900) || self.taking || self.busy.is_some() || self.saving || self.scanning {
            return;
        }
        self.looked = Instant::now();
        for e in &self.ses.edits {
            let now = store::stamp(&e.copy);
            // Changed, and not still being written.
            let settled = now.is_some_and(|(t, _)| t.elapsed().is_ok_and(|d| d > Duration::from_millis(600)));
            if now == e.seen || !settled {
                continue;
            }
            let here = |f: &String| self.ses.sheets.iter().find(|s| s.file == *f);
            if let Some(s) = e.now.as_ref().and_then(here).or_else(|| here(&e.from.file)) {
                self.taking = true;
                self.work.edited(e.clone(), s.clone());
                return;
            }
        }
    }

    fn edited(&mut self, copy: std::path::PathBuf, seen: Option<(std::time::SystemTime, u64)>, r: anyhow::Result<(Sheet, RgbImage)>) {
        let Some(i) = self.ses.edits.iter().position(|e| e.copy == copy) else { return };
        let (new, small) = match r {
            Ok(x) => x,
            Err(e) => {
                self.ses.edits[i].seen = seen;
                self.say(format!("Couldn't take in the edited picture: {e:#}"), true);
                return;
            }
        };
        let e = &mut self.ses.edits[i];
        e.seen = seen;
        let (from, before) = (e.from.file.clone(), e.now.replace(new.file.clone()));
        self.thumbs.insert(new.file.clone(), Thumb { base: small, made: None });
        if let Some((old, at)) = before.and_then(|f| self.ses.sheets.iter().position(|s| s.file == f).map(|at| (f, at))) {
            // Saved again: the new version takes the last one's place.
            self.ses.sheets[at] = new.clone();
            for f in self.ses.sources.iter_mut().flat_map(|o| &mut o.made).filter(|f| **f == old) {
                *f = new.file.clone();
            }
        } else if let Some(at) = self.ses.sheets.iter().position(|s| s.file == from) {
            self.ses.sheets[at] = new.clone();
            // It counts as made from the same scans, so unticking the option still finds them.
            for o in self.ses.sources.iter_mut().filter(|o| o.made.contains(&from)) {
                o.made.push(new.file.clone());
            }
        }
        self.keep();
        self.say("Your edit is in.", false);
    }

    // ------------------------------------------------------------ left

    fn left(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        group(ui, "Scan", |ui| self.scan_group(ui));
        group(ui, "After each scan", |ui| {
            ui.checkbox(&mut self.set.edges, "Find the edges");
            ui.checkbox(&mut self.set.upright, "Turn text upright");
            ui.checkbox(&mut self.set.straighten, "Straighten");
        });
        group(ui, "Save", |ui| self.save_group(ui));
        if ui.button("Settings…").clicked() {
            self.settings = !self.settings;
        }
    }

    fn scan_group(&mut self, ui: &mut egui::Ui) {
        let wide = ui.available_width();
        let mut switch = None;
        if self.looking {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Looking for the scanner…");
            });
        } else if self.list.len() > 1 {
            egui::ComboBox::from_id_salt("scanner").selected_text(&self.list[self.at].name).width(wide).truncate().show_ui(ui, |ui| {
                for (i, s) in self.list.iter().enumerate() {
                    if ui.selectable_label(i == self.at, &s.name).clicked() && i != self.at {
                        switch = Some(i);
                    }
                }
            });
        } else if let Some(c) = &self.caps {
            ui.add(egui::Label::new(RichText::new(&c.name).color(look::SOFT)).truncate());
        }
        if let Some(i) = switch {
            self.at = i;
            self.set.scanner = self.list[i].name.clone();
            self.check();
        }
        if let Some(t) = self.trouble.clone() {
            ui.add(egui::Label::new(RichText::new(t).color(look::ORANGE)).wrap());
            if ui.button("Look Again").clicked() {
                self.find();
            }
        }
        ui.add_space(2.0);
        egui::Grid::new("scan").num_columns(2).min_col_width(78.0).spacing([10.0, 8.0]).show(ui, |ui| {
            let rest = wide - 90.0;
            ui.label("Size");
            // The box on the preview says what to scan.
            let boxed = self.look.as_ref().is_some_and(|l| l.sheet.area.is_some());
            ui.add_enabled_ui(!boxed, |ui| {
                egui::ComboBox::from_id_salt("size").selected_text(if boxed { "The box" } else { self.set.size.as_str() }).width(rest).height(400.0).truncate().show_ui(ui, |ui| {
                    for s in SIZES {
                        ui.selectable_value(&mut self.set.size, s.name.to_string(), s.name);
                    }
                });
            });
            ui.end_row();
            ui.label("");
            // Always there, so the rest doesn't jump about.
            ui.add_enabled(self.set.can_lie() && !boxed, egui::Checkbox::new(&mut self.set.sideways, "Lying sideways"));
            ui.end_row();
            ui.label("Resolution");
            let dpis = self.caps.as_ref().map(|c| c.dpis.clone()).unwrap_or_else(|| vec![self.set.dpi]);
            egui::ComboBox::from_id_salt("dpi").selected_text(format!("{} dpi", self.set.dpi)).width(rest).show_ui(ui, |ui| {
                for d in dpis {
                    ui.selectable_value(&mut self.set.dpi, d, format!("{d} dpi"));
                }
            });
            ui.end_row();
            ui.label("Color");
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.set.color, true, "Color");
                ui.radio_value(&mut self.set.color, false, "B&W").on_hover_text("Shades of gray, for text and for black and white photos");
            });
            ui.end_row();
            ui.label("Delay");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.set.delay).range(0..=120).speed(0.1)).on_hover_text("Time to get to the scanner. Click to type, or drag.");
                ui.label("seconds");
            });
            ui.end_row();
        });
        ui.add_space(4.0);
        if let Some(t) = self.start {
            let left = t.saturating_duration_since(Instant::now()).as_secs_f32().ceil() as u32;
            if main_button(ui, true, &format!("Cancel ({left})"), wide, 42.0) {
                self.call_off();
            }
        } else if self.scanning {
            let stopping = self.stop.load(Ordering::Relaxed);
            if main_button(ui, !stopping, if stopping { "Stopping…" } else { "Cancel" }, wide, 42.0) {
                self.stop.store(true, Ordering::Relaxed);
            }
        } else {
            let ready = self.caps.is_some() && self.idle();
            if main_button(ui, ready, "Scan", wide, 42.0) {
                self.begin(false);
            }
        }
        let (label, tip) = match self.set.join {
            Join::Stitch => ("Add Piece", "Scans the next piece and stitches it on"),
            _ => ("Add Page", "Scans another one into the row below. Scan starts a new row."),
        };
        let ready = self.caps.is_some() && self.idle();
        let (mut look, mut add) = (false, false);
        ui.horizontal(|ui| {
            let half = [(wide - ui.spacing().item_spacing.x) / 2.0, 30.0];
            let t = "A quick look at the whole glass. Draw a box on it, and Scan does only what's in the box.";
            look = ui.add_enabled_ui(ready, |ui| ui.add_sized(half, egui::Button::new("Preview"))).inner.on_hover_text(t).on_disabled_hover_text(t).clicked();
            add = ui.add_enabled_ui(ready && !self.ses.sheets.is_empty(), |ui| ui.add_sized(half, egui::Button::new(label))).inner.on_hover_text(tip).on_disabled_hover_text(tip).clicked();
        });
        if look {
            self.preview();
        } else if add {
            self.begin(true);
        }
    }

    fn save_group(&mut self, ui: &mut egui::Ui) {
        let wide = ui.available_width();
        let mut pick = false;
        egui::Grid::new("save").num_columns(2).min_col_width(78.0).spacing([10.0, 8.0]).show(ui, |ui| {
            let rest = wide - 90.0;
            ui.label("As");
            egui::ComboBox::from_id_salt("format").selected_text(self.set.format.label()).width(rest).show_ui(ui, |ui| {
                for f in Format::ALL {
                    ui.selectable_value(&mut self.set.format, f, f.label());
                }
            });
            ui.end_row();
            ui.label("Prefix");
            ui.add(egui::TextEdit::singleline(&mut self.set.prefix).desired_width(rest - 8.0));
            ui.end_row();
            ui.label("Number");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.set.number).range(0..=999_999).speed(0.1).custom_formatter(|n, _| format!("{n:03}")));
                if ui.add_enabled(self.set.number != 1, egui::Button::new("Reset")).on_hover_text("Start again at 1").clicked() {
                    self.set.number = 1;
                }
            });
            ui.end_row();
            ui.label("Folder");
            ui.horizontal(|ui| {
                let name = self.set.folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.set.folder.display().to_string());
                ui.set_max_width(rest);
                let r = ui.add_sized([rest - 58.0, 24.0], egui::Button::new(name).truncate());
                pick = r.on_hover_text(format!("{}\nClick to change", self.set.folder.display())).clicked();
                if ui.add_enabled(self.set.folder.is_dir(), egui::Button::new("Open")).clicked() {
                    open_folder(&self.set.folder);
                }
            });
            ui.end_row();
        });
        if pick {
            self.work.pick_folder(self.set.folder.clone());
        }
        let (first, n) = export::next_name(&self.set.folder, &self.set.prefix, self.set.number, self.set.format);
        let hint = format!("Next: {}", first.file_name().unwrap_or_default().to_string_lossy());
        let r = ui.add(egui::Label::new(RichText::new(hint).color(look::SOFT)).truncate());
        if n != self.set.number {
            r.on_hover_text("The numbers before it are already in the folder. Nothing is ever overwritten.");
        }
        let n = self.ses.sheets.len();
        let label = match (self.saving, n, self.set.format) {
            (true, ..) => "Saving…".to_string(),
            (_, 0, _) => "Save".to_string(),
            (_, n, Format::Pdf) => format!("Save PDF, {}", count(n, "page")),
            (_, n, _) => format!("Save {}", count(n, "Picture")),
        };
        let ok = n > 0 && self.idle() && !self.taking;
        if main_button(ui, ok, &label, wide, 38.0) {
            self.saving = true;
            self.work.save(self.ses.sheets.clone(), self.set.folder.clone(), self.set.prefix.clone(), self.set.number, self.set.format);
        }
    }

    // ------------------------------------------------------------ dialogs

    fn options_window(&mut self, ctx: &egui::Context) {
        if !self.options {
            return;
        }
        let mut open = true;
        let (before, look) = (self.set.join, (self.set.white, self.set.level, self.set.smooth));
        let free = self.idle();
        egui::Window::new("Options").open(&mut open).collapsible(false).resizable(false).default_pos(ctx.screen_rect().right_top() + Vec2::new(-400.0, 60.0)).show(ctx, |ui| {
            ui.set_width(330.0);
            let why = |ui: &mut egui::Ui, t: &str| {
                ui.indent(t, |ui| ui.add(egui::Label::new(RichText::new(t).small().color(look::SOFT)).wrap()));
                ui.add_space(4.0);
            };
            ui.checkbox(&mut self.set.white, "Whiten paper");
            ui.indent("level", |ui| {
                ui.add_enabled_ui(self.set.white, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Gentle").small());
                        ui.add(egui::Slider::new(&mut self.set.level, 0.0..=1.0).show_value(false));
                        ui.label(RichText::new("Strong").small());
                    });
                });
            });
            why(ui, "Takes out the paper's color and print showing through. Not for photos.");
            ui.checkbox(&mut self.set.smooth, "Descreen");
            why(ui, "Takes out the dots of a printed picture.");
            ui.separator();
            ui.add_enabled_ui(free, |ui| {
                let mut tick = |ui: &mut egui::Ui, how: Join, name: &str| {
                    let mut on = self.set.join == how;
                    if ui.checkbox(&mut on, name).changed() {
                        self.set.join = if on { how } else { Join::None };
                    }
                };
                tick(ui, Join::Flatten, "Flatten");
                why(ui, "A page of an open book, without the shadow and squeeze at the fold. Flat pages are left alone. If glare is left, turn the book around and use Add Page.");
                tick(ui, Join::Split, "Split");
                why(ui, "A glass full of photos: a picture of each.");
                tick(ui, Join::Stitch, "Stitch");
                why(ui, "Something too big for the glass: Scan the first piece, then Add Piece for the others. Overlap them by about 4 cm.");
            });
        });
        self.options = open && !ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if look != (self.set.white, self.set.level, self.set.smooth) {
            self.apply_looks();
        }
        if before != self.set.join {
            if self.set.join == Join::None {
                self.undo_join();
            } else {
                self.join(true);
            }
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings {
            return;
        }
        let mut open = true;
        let (mut app, mut look) = (false, false);
        egui::Window::new("Settings").open(&mut open).collapsible(false).resizable(false).default_pos(ctx.screen_rect().center() - Vec2::new(210.0, 120.0)).show(ctx, |ui| {
            ui.set_width(420.0);
            egui::Grid::new("settings").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
                ui.label("Edit with");
                ui.horizontal(|ui| {
                    let name = if self.set.editor.exists() { self.set.editor.file_stem().unwrap_or_default().to_string_lossy().into_owned() } else { "Nothing chosen".into() };
                    ui.label(RichText::new(name).strong());
                    app = ui.button("Change…").clicked();
                });
                ui.end_row();
                ui.label("Scanner address");
                let r = ui.add(egui::TextEdit::singleline(&mut self.set.address).hint_text("found by itself").desired_width(220.0));
                look = r.lost_focus() && self.set.address != self.kept.address;
                ui.end_row();
            });
        });
        self.settings = open && !ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if app {
            self.work.pick_app();
        }
        if look {
            self.find();
        }
    }

    /// Asks once about a newer version, installs it, and starts it.
    fn update_window(&mut self, ctx: &egui::Context) {
        if self.restart && self.idle() && !self.taking && self.fresh.is_empty() {
            self.restart = false;
            self.keep();
            // The new copy waits for this one to close.
            match std::process::Command::new(update::program()).env("FLATTERSCAN_RESTART", "1").spawn() {
                Ok(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Err(_) => {
                    (self.newer, self.updating) = (None, false);
                    self.say("Updated. Quit and open FlatterScan again to use the new version.", false);
                }
            }
        }
        let Some(r) = self.newer.clone() else { return };
        let (mut now, mut later) = (false, false);
        egui::Window::new("Update").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).order(egui::Order::Foreground).show(ctx, |ui| {
            ui.label(RichText::new(format!("FlatterScan {} is available", r.version)).size(16.0).strong());
            ui.label(format!("You have version {}. Your scans stay, and FlatterScan restarts when it's done.", update::VERSION));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if self.updating {
                    ui.spinner();
                    ui.label("Updating…");
                } else {
                    now = ui.button(RichText::new("Update Now").strong()).clicked();
                    later = ui.button("Not Now").clicked();
                }
            });
        });
        if later {
            self.newer = None;
            // Tomorrow, even if that's a little earlier in the day.
            self.set.update_later = seconds() + 16 * 3600;
        }
        if now {
            self.updating = true;
            self.work.update(r);
        }
    }

    // ------------------------------------------------------------ bottom: every scan

    fn row(&mut self, ui: &mut egui::Ui) {
        const TALL: f32 = 104.0;
        const WIDE: f32 = 100.0;
        let ctx = ui.ctx().clone();
        let mut put: Option<(usize, usize)> = None;
        let mut shut = false;
        ui.horizontal_top(|ui| {
            let room = ui.available_width() - 92.0;
            ui.allocate_ui(Vec2::new(room, TALL + 34.0), |ui| {
                ui.add_space(4.0);
                egui::ScrollArea::horizontal().auto_shrink([false, false]).drag_to_scroll(false).show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.set_min_height(TALL + 20.0);
                        let mut middles = vec![];
                        for i in 0..self.ses.sheets.len() {
                            let s = self.ses.sheets[i].clone();
                            let (rect, r) = ui.allocate_exact_size(Vec2::new(WIDE, TALL + 18.0), Sense::click_and_drag());
                            middles.push(rect.center().x);
                            let p = ui.painter();
                            let on = i == self.pick;
                            if on {
                                p.rect_filled(rect, 5.0, Color32::from_rgb(0, 98, 190));
                            } else if r.hovered() {
                                p.rect_filled(rect, 5.0, Color32::from_rgb(58, 63, 74));
                            }
                            if let Some(t) = self.thumbs.get_mut(&s.file) {
                                if t.made.as_ref().is_none_or(|m| m.0 != s) {
                                    // While a box is being dragged the row can wait.
                                    if t.made.is_none() || !ctx.input(|i| i.pointer.any_down()) {
                                        t.made = Some((s.clone(), texture(&ctx, &format!("small {}", s.file), &turned(s.cut(&t.base), s.turn, s.mirror))));
                                    } else {
                                        ctx.request_repaint_after(Duration::from_millis(100));
                                    }
                                }
                                if let Some((_, tex)) = &t.made {
                                    let v = tex.size_vec2();
                                    let v = v * ((WIDE - 10.0) / v.x).min((TALL - 8.0) / v.y);
                                    let at = egui::Rect::from_center_size(rect.min + Vec2::new(WIDE / 2.0, TALL / 2.0), v);
                                    p.image(tex.id(), at, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                                    p.rect_stroke(at, 0.0, Stroke::new(1.0_f32, Color32::from_rgb(112, 118, 128)), egui::StrokeKind::Outside);
                                }
                            }
                            p.text(rect.center_bottom() - Vec2::new(0.0, 9.0), egui::Align2::CENTER_CENTER, (i + 1).to_string(), egui::FontId::proportional(13.0), Color32::WHITE);
                            if r.clicked() || r.drag_started() {
                                self.pick = i;
                                shut = true;
                            }
                            if r.drag_started() {
                                self.drag = Some(i);
                            }
                            let r = r.on_hover_text(if on { "Press Delete to remove it. Drag it to change the order." } else { "Click to look at it. Press Delete to remove the one that's chosen." });
                            if on && self.show_picked {
                                r.scroll_to_me(None);
                                self.show_picked = false;
                            }
                        }
                        if (self.scanning && !self.looking_first) || self.adding > 0 {
                            let (rect, _) = ui.allocate_exact_size(Vec2::new(WIDE, TALL), Sense::hover());
                            ui.put(egui::Rect::from_center_size(rect.center(), Vec2::splat(28.0)), egui::Spinner::new().size(28.0));
                        }
                        // Dragged to another place in the row.
                        if let (Some(from), Some(at)) = (self.drag, ctx.pointer_interact_pos()) {
                            let to = middles.iter().filter(|m| **m < at.x).count();
                            if to != from && to != from + 1 {
                                let half = (WIDE + ui.spacing().item_spacing.x) / 2.0;
                                let x = middles.get(to).map(|m| m - half).unwrap_or_else(|| middles.last().unwrap() + half);
                                let y = ui.min_rect().y_range();
                                ui.painter().vline(x, y, Stroke::new(3.0_f32, Color32::WHITE));
                                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                if ctx.input(|i| i.pointer.any_released()) {
                                    put = Some((from, if to > from { to - 1 } else { to }));
                                }
                            }
                        }
                        if self.ses.sheets.is_empty() && !self.scanning && self.adding == 0 {
                            let from = if cfg!(target_os = "macos") { "the Finder" } else if cfg!(windows) { "File Explorer" } else { "a folder" };
                            look::soft(ui, &format!("Scans line up here. Pictures can be dropped in from {from} too."));
                        }
                    });
                });
            });
            ui.vertical(|ui| {
                ui.add_space(6.0);
                let free = self.idle() && !self.taking;
                ui.horizontal(|ui| {
                    for (what, tip, back, any) in [(Icon::Undo, "Undo", true, !self.ses.undo.is_empty()), (Icon::Redo, "Redo", false, !self.ses.redo.is_empty())] {
                        if ui.add_enabled_ui(free && any, |ui| icon(ui, what, false, tip)).inner {
                            self.step(back);
                        }
                    }
                });
            });
        });
        // Not while a scan still needs it.
        if shut && self.idle() {
            self.close_look();
        }
        if !ctx.input(|i| i.pointer.any_down()) {
            self.drag = None;
        }
        if let Some((from, to)) = put {
            let s = self.ses.sheets.remove(from);
            self.ses.sheets.insert(to, s);
            self.pick = to;
            self.keep();
        }
    }

    // ------------------------------------------------------------ middle: the chosen one

    fn middle(&mut self, ui: &mut egui::Ui) {
        // Along the top: what can be done with it.
        let looking = self.look.is_some();
        let have = looking || self.pick < self.ses.sheets.len();
        let (mut edges, mut whole, mut edit, mut close) = (false, false, false, false);
        ui.horizontal(|ui| {
            ui.add_space(44.0);
            edges = ui.add_enabled(have, egui::Button::new("Find Edges")).clicked();
            let cropped = self.look.as_ref().map(|l| &l.sheet).or(self.ses.sheets.get(self.pick)).is_some_and(|s| s.area.is_some());
            whole = ui.add_enabled(cropped, egui::Button::new(if looking { "No Box" } else { "Don't Crop" })).clicked();
            if looking {
                close = ui.add_enabled(self.idle(), egui::Button::new("Close Preview")).clicked();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
let app = if self.set.editor.exists() { self.set.editor.file_stem().unwrap_or_default().to_string_lossy().into_owned() } else { "the app chosen in Settings".into() };
                let tip = format!("Opens it in {app}. Save it there under the same name, and it's replaced here.");
                edit = ui.add_enabled(have && !looking && self.idle(), egui::Button::new("Edit")).on_hover_text(tip).clicked();
                let on: Vec<&str> = [(self.set.white, "Whiten"), (self.set.smooth, "Descreen"), (self.set.join == Join::Flatten, "Flatten"), (self.set.join == Join::Split, "Split"), (self.set.join == Join::Stitch, "Stitch")].iter().filter(|o| o.0).map(|o| o.1).collect();
                if ui.add(egui::Button::new("Options…").selected(self.options)).clicked() {
                    self.options = !self.options;
                }
                // What's on, so nothing happens by surprise.
                ui.label(RichText::new(on.join(", ")).small().color(look::SOFT));
            });
        });
        ui.add_space(4.0);

        let all = ui.available_rect_before_wrap();
        let foot = egui::Rect::from_min_max(egui::pos2(all.min.x, all.max.y - 20.0), all.max);
        let page = egui::Rect::from_min_max(all.min + Vec2::new(44.0, 0.0), egui::pos2(all.max.x - 4.0, foot.min.y - 2.0));
        ui.allocate_rect(all, Sense::hover());
        let part = |ui: &mut egui::Ui, r: egui::Rect| ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Center)));

        let big = |ui: &mut egui::Ui, text: String, size: f32| {
            ui.painter().text(page.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(size), Color32::WHITE);
        };
        if let Some(t) = self.start {
            // Large enough to read from the scanner.
            let left = t.saturating_duration_since(Instant::now()).as_secs_f32().ceil();
            big(ui, format!("{left}"), (page.height() * 0.6).min(420.0));
            return;
        }
        if close {
            self.close_look();
        }
        let looking = self.look.is_some();
        if self.looking_first {
            big(ui, "Taking a quick look…".into(), 18.0);
            return;
        }
        let Some(before) = self.look.as_ref().map(|l| &l.sheet).or(self.ses.sheets.get(self.pick)).cloned() else {
            big(ui, if self.scanning { "Scanning…".into() } else { "Put something face down on the glass and click Scan.".into() }, 18.0);
            return;
        };
        let mut s = before.clone();

        // Left: turning and looking.
        let mut strip = part(ui, egui::Rect::from_min_max(all.min, egui::pos2(page.min.x, page.max.y)));
        strip.set_width(36.0);
        if icon(&mut strip, Icon::Left, false, "Turn left") {
            s.turn_by(270);
        }
        if icon(&mut strip, Icon::Right, false, "Turn right") {
            s.turn_by(90);
        }
        if icon(&mut strip, Icon::Mirror, s.mirror, "Mirror: flip it left to right") {
            s.mirror = !s.mirror;
        }
        strip.add_space(10.0);
        if icon(&mut strip, Icon::Magnifier, self.set.magnify, "Magnifier: every pixel of the scan where you point") {
            self.set.magnify = !self.set.magnify;
        }
        let turned = (s.turn, s.mirror) != (before.turn, before.mirror);
        if whole {
            s.area = None;
        }

        // Load it if it isn't the one shown.
        if self.large.as_ref().is_none_or(|l| l.file != s.file) {
            self.work.large(s.file.clone(), s.dpi, s.smooth);
            self.crop = CropView::default();
            // A preview starts with the whole glass.
            self.large = Some(Large { focus: s.area.filter(|_| !looking), file: s.file.clone(), base: None, full: None, smooth: s.smooth, paper: None, lens: None, made: None });
        }
        if let Some(l) = self.large.as_mut().filter(|l| l.smooth != s.smooth) {
            // The old picture stays up until the other is ready.
            l.smooth = s.smooth;
            self.work.large(s.file.clone(), s.dpi, s.smooth);
        }
        let l = self.large.as_mut().unwrap();
        if turned {
            l.focus = s.area;
        }
        let down = ui.input(|i| i.pointer.any_down());
        if let Some(base) = &l.base {
            // Turning and cropping don't change this picture, unless it's whitened by what's in the box.
            let same = l.made.as_ref().is_some_and(|(m, _)| m.white == s.white && (!s.white || (m.level == s.level && (m.area == s.area || down))));
            if !same {
                l.made = Some((s.clone(), texture(ui.ctx(), "large", &s.behind(base))));
            }
        }
        let mut view = part(ui, page);
        match &l.made {
            Some((_, t)) if page.width() > 60.0 && page.height() > 60.0 => {
                self.crop.show(&mut view, page.size(), t, s.size, (s.turn, s.mirror), s.dpi as f64, l.focus, &mut s.area);
            }
            _ => {
                view.centered_and_justified(|ui| ui.spinner());
            }
        }

        // Bottom: its size, and what's going on.
        let mut foot = part(ui, foot);
        foot.vertical_centered(|ui| {
            if let Some(b) = self.busy.or(self.scanning.then_some("Scanning…")) {
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 110.0).max(0.0) / 2.0);
                    ui.add(egui::Spinner::new().size(14.0));
                    ui.label(RichText::new(b).small());
                });
            } else {
                let (w, h) = s.mm();
                let text = match (looking, s.area) {
                    (true, Some(_)) => format!("Preview. Scan takes only the box: {w:.0} × {h:.0} mm"),
                    (true, None) => "Preview. Drag a box around what you want to scan.".into(),
                    _ => format!("{w:.0} × {h:.0} mm, {} dpi", s.dpi),
                };
                ui.label(RichText::new(text).small().color(look::SOFT));
            }
        });

        if self.set.magnify && !self.options && !self.settings {
            lens(ui.ctx(), self.large.as_mut().unwrap(), &s, self.crop.over);
        }
        if s != before {
            match &mut self.look {
                Some(_) if self.scanning => {}
                Some(l) => l.sheet = s.clone(),
                None => self.ses.sheets[self.pick] = s.clone(),
            }
        }
        if edges {
            self.work.edges(s.file.clone(), s.dpi);
        }
        if edit {
            self.edit();
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !self.options && !self.settings {
            if self.start.is_some() {
                self.call_off();
                return;
            }
            if self.scanning {
                self.stop.store(true, Ordering::Relaxed);
            } else {
                self.close_look();
            }
        }
        if ctx.wants_keyboard_input() {
            return;
        }
        let z = |m: egui::Modifiers| ctx.input_mut(|i| i.consume_key(m, egui::Key::Z));
        if z(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT) {
            self.step(false);
        } else if z(egui::Modifiers::COMMAND) {
            self.step(true);
        }
        if self.ses.sheets.is_empty() || self.look.is_some() {
            return;
        }
        let (left, right, del) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight), i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)));
        if left && self.pick > 0 {
            self.pick -= 1;
            self.show_picked = true;
        }
        if right && self.pick + 1 < self.ses.sheets.len() {
            self.pick += 1;
            self.show_picked = true;
        }
        if del && self.idle() {
            self.delete(self.pick);
        }
    }

    /// A brief message that goes away by itself.
    fn message(&mut self, ctx: &egui::Context) {
        let Some((text, bad, since)) = &self.note else { return };
        let left = Duration::from_millis(if *bad { 7000 } else { 3500 }).saturating_sub(since.elapsed());
        if left.is_zero() {
            self.note = None;
            return;
        }
        egui::Area::new("note".into()).anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 84.0)).order(egui::Order::Foreground).interactable(false).show(ctx, |ui| {
            egui::Frame::window(ui.style()).show(ui, |ui| {
                ui.set_max_width(460.0);
                ui.label(RichText::new(text).size(15.0).color(if *bad { look::ORANGE } else { Color32::WHITE }));
            });
        });
        ctx.request_repaint_after(left);
    }
}

/// The magnifier: one pixel of the scan to one of the screen (as the system
/// counts them), beside the pointer, the way the page is shown.
fn lens(ctx: &egui::Context, l: &mut Large, s: &Sheet, over: Option<(f64, f64)>) {
    const SIDE: f32 = 460.0;
    let (Some(full), Some((x, y)), Some(at)) = (&l.full, over, ctx.pointer_latest_pos()) else { return };
    let n = SIDE as i64;
    let (x0, y0) = (x as i64 - n / 2, y as i64 - n / 2);
    let mut part = RgbImage::from_fn(n as u32, n as u32, |i, j| {
        let (x, y) = (x0 + i as i64, y0 + j as i64);
        if x >= 0 && y >= 0 && x < full.width() as i64 && y < full.height() as i64 { *full.get_pixel(x as u32, y as u32) } else { image::Rgb([16, 17, 20]) }
    });
    if s.white {
        let old = l.paper.as_ref().is_none_or(|(m, _)| m.level != s.level || (m.area != s.area && !ctx.input(|i| i.pointer.any_down())));
        if old {
            l.paper = Some((s.clone(), s.whitener(full)));
        }
        let (w, px, py) = &l.paper.as_ref().unwrap().1;
        part = w.apply(&part, x0 - px, y0 - py);
    }
    let part = turned(part, s.turn, s.mirror);
    let img = egui::ColorImage::from_rgb([n as usize, n as usize], part.as_raw());
    match &mut l.lens {
        Some(t) => t.set(img, egui::TextureOptions::NEAREST),
        None => l.lens = Some(ctx.load_texture("lens", img, egui::TextureOptions::NEAREST)),
    }
    // Beside the pointer, on whichever side there's room.
    let room = ctx.screen_rect().shrink(6.0);
    let put = |p: f32, lo: f32, hi: f32| if p + 28.0 + SIDE <= hi { p + 28.0 } else if p - 28.0 - SIDE >= lo { p - 28.0 - SIDE } else { hi - SIDE };
    let (mut left, top) = (put(at.x, room.min.x, room.max.x), put(at.y, room.min.y, room.max.y));
    if (left..left + SIDE).contains(&at.x) && (top..top + SIDE).contains(&at.y) {
        // No room either way: over the settings then, never over the spot itself.
        left = if at.x > room.center().x { at.x - 28.0 - SIDE } else { at.x + 28.0 };
    }
    let rect = egui::Rect::from_min_size(egui::pos2(left, top), Vec2::splat(SIDE));
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, "lens".into())).with_clip_rect(rect.expand(3.0));
    p.image(l.lens.as_ref().unwrap().id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
    // The crop box's edge, where it passes by.
    if let Some(b) = &s.area {
        let c = b.corners().map(|(cx, cy)| {
            let (dx, dy) = ((cx - x) as f32, (cy - y) as f32);
            let (dx, dy) = match s.turn {
                90 => (-dy, dx),
                180 => (-dx, -dy),
                270 => (dy, -dx),
                _ => (dx, dy),
            };
            rect.center() + Vec2::new(if s.mirror { -dx } else { dx }, dy)
        });
        let clip = p.with_clip_rect(rect);
        for i in 0..4 {
            clip.line_segment([c[i], c[(i + 1) % 4]], Stroke::new(3.0_f32, Color32::BLACK));
            clip.line_segment([c[i], c[(i + 1) % 4]], Stroke::new(1.0_f32, Color32::WHITE));
        }
    }
    // Where the pointer is.
    for (r, w, c) in [(7.0, 3.0_f32, Color32::from_black_alpha(140)), (7.0, 1.0_f32, Color32::WHITE)] {
        p.circle_stroke(rect.center(), r, Stroke::new(w, c));
    }
    p.rect_stroke(rect, 0.0, Stroke::new(3.0_f32, Color32::from_rgb(0, 98, 190)), egui::StrokeKind::Outside);
    ctx.request_repaint_after(Duration::from_millis(60));
}

/// PhotoCraft if it's there; Settings can name another.
fn usual_editor() -> PathBuf {
    let mut at = vec![PathBuf::from("/Applications/PhotoCraft.app")];
    if cfg!(windows) {
        let dir = |v: &str| std::env::var_os(v).map(PathBuf::from);
        let places = [dir("LOCALAPPDATA").map(|d| d.join("Programs")), dir("LOCALAPPDATA"), dir("ProgramFiles")];
        at = places.into_iter().flatten().flat_map(|d| [d.join("PhotoCraft").join("PhotoCraft.exe"), d.join("ArtCraft").join("PhotoCraft.exe")]).collect();
    }
    if cfg!(target_os = "linux") {
        at = ["/usr/bin/gimp", "/usr/bin/krita"].map(PathBuf::from).to_vec();
    }
    at.into_iter().find(|p| p.exists()).unwrap_or_default()
}

fn open_folder(p: &Path) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(p).spawn();
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(m) = self.work.rx.try_recv() {
            self.take(m);
        }
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.adding += dropped.len();
            self.work.add(dropped, self.auto(), self.set.white, self.set.level);
        }
        if !self.fresh.is_empty() && self.idle() && !self.taking {
            self.join(false);
        }
        if let Some(t) = self.start {
            if Instant::now() >= t {
                self.scan();
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        let want: Vec<String> = self.ses.sheets.iter().map(|s| s.file.clone()).filter(|f| !self.thumbs.contains_key(f) && !self.asked.contains(f)).collect();
        if !want.is_empty() {
            self.asked.extend(want.iter().cloned());
            self.work.small(want);
        }
        self.settle(ctx);
        self.watch(ctx);
        self.keys(ctx);
        egui::SidePanel::left("settings").exact_width(318.0).resizable(false).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.left(ui));
        });
        egui::TopBottomPanel::bottom("row").exact_height(148.0).show(ctx, |ui| self.row(ui));
        egui::CentralPanel::default().show(ctx, |ui| self.middle(ui));
        self.options_window(ctx);
        self.settings_window(ctx);
        self.update_window(ctx);
        self.message(ctx);
        if self.set != self.kept && !ctx.input(|i| i.pointer.any_down()) {
            self.kept = self.set.clone();
            if let Err(e) = store::keep_settings(&self.set) {
                self.say(format!("Couldn't keep the settings: {e:#}"), true);
            }
        }
    }
}
