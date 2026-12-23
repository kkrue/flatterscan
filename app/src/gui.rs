//! The window: settings on the left, the chosen scan in the middle with its
//! crop box, and every scan so far in a row along the bottom.

use eframe::egui::{self, Color32, RichText, Sense, Stroke, Vec2};
use image::RgbImage;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::crop::CropView;
use crate::export::{self, Format};
use crate::look;
use crate::scanner::{Caps, Opts, Scanner};
use crate::sheet::{turned, Auto, Sheet};
use crate::store::{self, Gone, Session, Settings, SIZES};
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
    /// The texture, and the whitening and crop it was made with.
    made: Option<(Sheet, egui::TextureHandle)>,
}

pub struct App {
    work: Work,
    set: Settings,
    kept: Settings,
    ses: Session,
    pick: usize,
    /// Chosen along with it, for Stitch and the like.
    also: HashSet<String>,
    /// Where a Shift-click counts from.
    anchor: usize,
    /// The long job going on, if any.
    busy: Option<&'static str>,
    thumbs: HashMap<String, Thumb>,
    large: Option<Large>,
    crop: CropView,
    drag: Option<usize>,
    show_picked: bool,

    list: Vec<Scanner>,
    at: usize,
    caps: Option<Caps>,
    looking: bool,
    trouble: Option<String>,
    scanning: bool,
    adding: usize,
    saving: bool,
    /// The files being saved: anything added meanwhile stays in the row.
    going: Vec<String>,
    note: Option<(String, bool, Instant)>,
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

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        look::apply(&cc.egui_ctx);
        cc.egui_ctx.all_styles_mut(|s| {
            for (kind, font) in s.text_styles.iter_mut() {
                font.size = match kind {
                    egui::TextStyle::Heading => 19.0,
                    egui::TextStyle::Small => 12.0,
                    _ => 14.5,
                };
            }
        });
        let (set, ses) = (store::settings(), store::session());
        let work = Work::new(cc.egui_ctx.clone());
        work.find(set.address.clone());
        work.small(ses.sheets.iter().chain(ses.gone.iter().flat_map(|g| &g.sheets)).map(|s| s.file.clone()).collect());
        App {
            work,
            kept: set.clone(),
            set,
            pick: ses.sheets.len().saturating_sub(1),
            also: HashSet::new(),
            anchor: ses.sheets.len().saturating_sub(1),
            busy: None,
            ses,
            thumbs: HashMap::new(),
            large: None,
            crop: CropView::default(),
            drag: None,
            show_picked: true,
            list: vec![],
            at: 0,
            caps: None,
            looking: true,
            trouble: None,
            scanning: false,
            adding: 0,
            saving: false,
            going: vec![],
            note: None,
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

    fn keep(&mut self) {
        if let Err(e) = store::keep_session(&self.ses) {
            self.say(format!("Couldn't keep track of the scans: {e:#}"), true);
        }
    }

    fn find(&mut self) {
        (self.looking, self.trouble, self.caps) = (true, None, None);
        self.list.clear();
        self.work.find(self.set.address.clone());
    }

    fn check(&mut self) {
        (self.looking, self.trouble, self.caps) = (true, None, None);
        self.work.check(self.list[self.at].url.clone());
    }

    fn scan(&mut self, instead_of: Option<String>) {
        let (Some(caps), Some(s)) = (self.caps.clone(), self.list.get(self.at)) else { return };
        if self.scanning {
            return;
        }
        self.scanning = true;
        let o = Opts { dpi: self.set.dpi, color: self.set.color, area: self.set.area((caps.max_w, caps.max_h)) };
        self.work.scan(s.url.clone(), caps, o, self.auto(), self.set.white, self.set.level, instead_of);
    }

    /// Puts scans aside so they can be brought back; only the last few groups are kept.
    fn put_aside(&mut self, at: usize, sheets: Vec<Sheet>, made: Vec<String>) {
        self.ses.gone.push(Gone { at, sheets, made });
        while self.ses.gone.len() > 5 {
            for s in self.ses.gone.remove(0).sheets {
                store::forget(&s.file);
                self.thumbs.remove(&s.file);
            }
        }
    }

    fn bring_back(&mut self) {
        let Some(Gone { at, sheets, made }) = self.ses.gone.pop() else { return };
        // Undoing a stitch or the like: the pieces come back, the result goes.
        self.ses.sheets.retain(|s| !made.contains(&s.file));
        for f in made {
            store::forget(&f);
            self.thumbs.remove(&f);
        }
        let at = at.min(self.ses.sheets.len());
        self.also.clear();
        self.ses.sheets.splice(at..at, sheets);
        (self.pick, self.anchor) = (at, at);
        self.show_picked = true;
        self.keep();
    }

    fn delete(&mut self, i: usize) {
        // Everything chosen goes, not just the one shown.
        let shown = self.ses.sheets[i].file.clone();
        let (out, rest): (Vec<Sheet>, Vec<Sheet>) = std::mem::take(&mut self.ses.sheets).into_iter().partition(|s| s.file == shown || self.also.contains(&s.file));
        self.ses.sheets = rest;
        self.put_aside(i, out, vec![]);
        self.also.clear();
        self.pick = self.pick.min(self.ses.sheets.len().saturating_sub(1));
        self.keep();
    }

    fn take(&mut self, m: Msg) {
        match m {
            Msg::Scanners(Ok(l)) if l.is_empty() => {
                self.looking = false;
                self.trouble = Some("No scanner found. Is it on, and on the same network?".into());
            }
            Msg::Scanners(Ok(l)) => {
                self.at = l.iter().position(|s| s.name == self.set.scanner).unwrap_or(0);
                self.list = l;
                self.check();
            }
            Msg::Scanners(Err(e)) | Msg::Ready(Err(e)) => {
                self.looking = false;
                self.trouble = Some(format!("{e:#}"));
            }
            Msg::Ready(Ok(c)) => {
                self.looking = false;
                // The nearest resolution it has.
                self.set.dpi = c.dpis.iter().copied().min_by_key(|d| d.abs_diff(self.set.dpi)).unwrap_or(self.set.dpi);
                self.caps = Some(c);
            }
            Msg::Scanned(r, instead_of) => {
                self.scanning = false;
                match r {
                    Ok((s, small)) => {
                        self.thumbs.insert(s.file.clone(), Thumb { base: small, made: None });
                        match instead_of.and_then(|f| self.ses.sheets.iter().position(|x| x.file == f)) {
                            Some(i) => {
                                let old = std::mem::replace(&mut self.ses.sheets[i], s);
                                self.put_aside(i + 1, vec![old], vec![]);
                                (self.pick, self.anchor) = (i, i);
                            }
                            None => {
                                self.ses.sheets.push(s);
                                self.pick = self.ses.sheets.len() - 1;
                        (self.anchor, _) = (self.pick, self.also.clear());
                            }
                        }
                        self.show_picked = true;
                        self.keep();
                    }
                    Err(e) => self.say(format!("{e:#}"), true),
                }
            }
            Msg::Note(t) => self.say(t, true),
            Msg::Added(r) => {
                self.adding = self.adding.saturating_sub(1);
                match r {
                    Ok((s, small)) => {
                        self.thumbs.insert(s.file.clone(), Thumb { base: small, made: None });
                        self.ses.sheets.push(s);
                        self.pick = self.ses.sheets.len() - 1;
                        (self.anchor, _) = (self.pick, self.also.clear());
                        self.show_picked = true;
                        self.keep();
                    }
                    Err(e) => self.say(format!("{e:#}"), true),
                }
            }
            Msg::Small(f, i) => {
                self.thumbs.insert(f, Thumb { base: i, made: None });
            }
            Msg::Large(f, r) => {
                if let Some(l) = self.large.as_mut().filter(|l| l.file == f) {
                    match r {
                        Ok(i) => l.base = Some(i),
                        Err(e) => self.say(format!("{e:#}"), true),
                    }
                }
            }
            Msg::Edges(f, b) => match (b, self.ses.sheets.iter_mut().find(|s| s.file == f)) {
                (Some(b), Some(s)) => {
                    s.area = Some(b);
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
                        let (all, rest) = std::mem::take(&mut self.ses.sheets).into_iter().partition(|s| self.going.contains(&s.file));
                        let all: Vec<Sheet> = all;
                        self.ses.sheets = rest;
                        let n = all.len();
                        self.put_aside(0, all, vec![]);
                        self.also.clear();
                        (self.pick, self.large) = (0, None);
                        self.keep();
                        let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        self.say(
                            match files.as_slice() {
                                [one] if n > 1 => format!("Saved {} ({})", name(one), count(n, "page")),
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
            Msg::Made(r) => {
                self.busy = None;
                match r {
                    Ok(m) => self.made(m),
                    Err(e) => self.say(format!("{e:#}"), true),
                }
            }
        }
    }

    /// Results take the place of the scans they were made from.
    fn made(&mut self, m: Made) {
        let at = self.ses.sheets.iter().position(|s| m.used.contains(&s.file)).unwrap_or(self.ses.sheets.len());
        let (used, mut rest): (Vec<Sheet>, Vec<Sheet>) = std::mem::take(&mut self.ses.sheets).into_iter().partition(|s| m.used.contains(&s.file));
        let files = m.sheets.iter().map(|(s, _)| s.file.clone()).collect();
        let mut new = vec![];
        for (s, small) in m.sheets {
            self.thumbs.insert(s.file.clone(), Thumb { base: small, made: None });
            new.push(s);
        }
        rest.splice(at..at, new);
        self.ses.sheets = rest;
        self.put_aside(at, used, files);
        self.also.clear();
        (self.pick, self.anchor, self.show_picked) = (at, at, true);
        self.keep();
        if !m.notes.is_empty() {
            self.say(m.notes.join("\n"), true);
        }
    }

    /// The chosen scans, in the row's order.
    fn chosen(&self) -> Vec<Sheet> {
        self.ses.sheets.iter().enumerate().filter(|(i, s)| *i == self.pick || self.also.contains(&s.file)).map(|(_, s)| s.clone()).collect()
    }

    /// What FlatterScan is for: books, big things in pieces, a glass full of photos.
    fn tools(&mut self, ui: &mut egui::Ui) {
        let all = self.chosen();
        let n = all.len();
        let free = self.busy.is_none() && !self.saving && !self.scanning;
        let blue = Color32::from_rgb(0, 98, 190);
        ui.horizontal_wrapped(|ui| {
            let mut b = egui::Button::new("Flatten Book");
            if n <= 2 && all.iter().all(|s| s.spread) {
                b = b.fill(blue);
            }
            let tip = "Two flat pages from a scan of an open book. A second scan with the book turned around takes the glare out; it's found by itself if it's in the row.";
            if ui.add_enabled(free && (n == 1 || n == 2), b).on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
                self.busy = Some("Flattening…");
                let others = if n == 1 { self.ses.sheets.iter().filter(|s| s.file != all[0].file).cloned().collect() } else { vec![] };
                self.work.book(all[0].clone(), all.get(1).cloned(), others);
            }
            let mut b = egui::Button::new(if n > 1 { format!("Stitch {n}") } else { "Stitch".into() });
            if n > 1 && !all.iter().any(|s| s.spread) {
                b = b.fill(blue);
            }
            let tip = "Joins overlapping pieces of something too big for the glass. Click the first piece in the row below, then Shift-click the last.";
            if ui.add_enabled(free && n > 1, b).on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
                self.busy = Some("Stitching…");
                self.work.stitch(all.clone());
            }
            let label = if n > 1 { format!("Split Photos on {n}") } else { "Split Photos".into() };
            if ui.add_enabled(free, egui::Button::new(label)).on_hover_text("A glass full of photos: one straightened picture each").clicked() {
                self.busy = Some("Splitting…");
                self.work.split(all);
            }
            if let Some(b) = self.busy {
                ui.spinner();
                ui.label(b);
            } else if n > 1 {
                ui.label(format!("{n} chosen"));
            }
        });
    }

    // ------------------------------------------------------------ left: settings

    fn settings(&mut self, ui: &mut egui::Ui) {
        let wide = ui.available_width();
        ui.add_space(6.0);
        ui.heading("Scan");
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
            ui.add(egui::Label::new(&c.name).truncate());
        }
        if let Some(i) = switch {
            self.at = i;
            self.set.scanner = self.list[i].name.clone();
            self.check();
        }
        if let Some(t) = self.trouble.clone() {
            ui.add(egui::Label::new(RichText::new(t).color(look::ORANGE)).wrap());
            let mut again = false;
            ui.horizontal(|ui| {
                again |= ui.button("Look Again").clicked();
                let r = ui.add(egui::TextEdit::singleline(&mut self.set.address).hint_text("or its address").desired_width(ui.available_width()));
                again |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
            if again {
                self.find();
            }
        }
        ui.add_space(2.0);
        egui::Grid::new("scan").num_columns(2).min_col_width(82.0).spacing([10.0, 8.0]).show(ui, |ui| {
            let rest = wide - 94.0;
            ui.label("Size");
            egui::ComboBox::from_id_salt("size").selected_text(&self.set.size).width(rest).height(400.0).truncate().show_ui(ui, |ui| {
                for s in SIZES {
                    ui.selectable_value(&mut self.set.size, s.name.to_string(), s.name);
                }
            });
            ui.end_row();
            ui.label("");
            // Always there, so the rest doesn't jump about.
            ui.add_enabled(self.set.can_lie(), egui::Checkbox::new(&mut self.set.sideways, "Lying sideways"));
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
        });
        ui.add_space(4.0);
        let ready = self.caps.is_some() && !self.scanning && !self.saving && self.busy.is_none();
        let label = if self.scanning { "Scanning…" } else { "Scan" };
        if main_button(ui, ready, label, wide, 42.0) {
            self.scan(None);
        }

        ui.add_space(8.0);
        ui.separator();
        ui.label(RichText::new("After each scan").strong());
        ui.checkbox(&mut self.set.edges, "Find the edges");
        ui.checkbox(&mut self.set.upright, "Turn text upright");
        ui.checkbox(&mut self.set.straighten, "Straighten");
        ui.checkbox(&mut self.set.white, "Whiten paper").on_hover_text("Takes out the paper's color and print showing through from the back. For documents, not photos.");

        ui.add_space(8.0);
        ui.separator();
        ui.heading("Save");
        let mut pick = false;
        egui::Grid::new("save").num_columns(2).min_col_width(82.0).spacing([10.0, 8.0]).show(ui, |ui| {
            let rest = wide - 94.0;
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
        let ok = n > 0 && !self.saving && !self.scanning && self.adding == 0 && self.busy.is_none();
        if main_button(ui, ok, &label, wide, 38.0) {
            self.saving = true;
            self.going = self.ses.sheets.iter().map(|s| s.file.clone()).collect();
            self.work.save(self.ses.sheets.clone(), self.set.folder.clone(), self.set.prefix.clone(), self.set.number, self.set.format);
        }
    }

    // ------------------------------------------------------------ bottom: every scan

    fn row(&mut self, ui: &mut egui::Ui) {
        const TALL: f32 = 104.0;
        const WIDE: f32 = 100.0;
        let ctx = ui.ctx().clone();
        let mut put: Option<(usize, usize)> = None;
        ui.horizontal_top(|ui| {
            let back = !self.ses.gone.is_empty();
            let room = ui.available_width() - if back { 122.0 } else { 0.0 };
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
                            if self.also.contains(&s.file) && !on {
                                p.rect_filled(rect, 5.0, Color32::from_rgb(0, 62, 120));
                                p.rect_stroke(rect, 5.0, Stroke::new(2.0_f32, Color32::from_rgb(130, 196, 255)), egui::StrokeKind::Inside);
                            } else if on {
                                p.rect_filled(rect, 5.0, Color32::from_rgb(0, 98, 190));
                            } else if r.hovered() {
                                p.rect_filled(rect, 5.0, Color32::from_rgb(58, 63, 74));
                            }
                            if let Some(t) = self.thumbs.get_mut(&s.file) {
                                if t.made.as_ref().is_none_or(|m| m.0 != s) {
                                    // While a box is being dragged the row can wait.
                                    if t.made.is_none() || !ctx.input(|i| i.pointer.any_down()) {
                                        t.made = Some((s.clone(), texture(&ctx, &format!("small {}", s.file), &turned(s.cut(&t.base), s.turn))));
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
                            if r.clicked() {
                                let (shift, command) = ctx.input(|i| (i.modifiers.shift, i.modifiers.command));
                                if shift {
                                    let (a, b) = (self.anchor.min(i), self.anchor.max(i));
                                    self.also = self.ses.sheets.iter().take(b + 1).skip(a).map(|s| s.file.clone()).collect();
                                } else if command && i != self.pick {
                                    // One more, or one less.
                                    if let Some(now) = self.ses.sheets.get(self.pick) {
                                        self.also.insert(now.file.clone());
                                    }
                                    if !self.also.remove(&s.file) {
                                        self.also.insert(s.file.clone());
                                    }
                                } else {
                                    self.also.clear();
                                }
                                if !command || self.also.contains(&s.file) {
                                    self.pick = i;
                                }
                                if !shift {
                                    self.anchor = i;
                                }
                            }
                            if r.drag_started() {
                                self.also.clear();
                                (self.pick, self.anchor) = (i, i);
                            }
                            if r.drag_started() {
                                self.drag = Some(i);
                            }
                            if on && self.show_picked {
                                r.scroll_to_me(None);
                                self.show_picked = false;
                            }
                        }
                        if self.scanning || self.adding > 0 {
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
                            look::soft(ui, "Scans line up here. Drag them to change their order; pictures can be dropped in from the Finder too.");
                        }
                    });
                });
            });
            if back {
                let n = self.ses.gone.last().map(|g| g.sheets.len()).unwrap_or(0);
                if ui.add_enabled(self.busy.is_none() && !self.saving, egui::Button::new(format!("Bring Back {n}")).min_size(Vec2::new(110.0, 30.0))).on_hover_text("Undoes the last save, delete, flatten, stitch or split").clicked() {
                    self.bring_back();
                }
            }
        });
        if !ctx.input(|i| i.pointer.any_down()) {
            self.drag = None;
        }
        if let Some((from, to)) = put {
            let s = self.ses.sheets.remove(from);
            self.ses.sheets.insert(to, s);
            (self.pick, self.anchor) = (to, to);
            self.keep();
        }
    }

    // ------------------------------------------------------------ middle: the chosen one

    fn middle(&mut self, ui: &mut egui::Ui) {
        let Some(before) = self.ses.sheets.get(self.pick).cloned() else {
            let text = if self.scanning { "Scanning…" } else { "Put something face down on the glass and click Scan." };
            ui.centered_and_justified(|ui| ui.label(RichText::new(text).size(18.0)));
            return;
        };
        let mut s = before.clone();
        let (mut again, mut delete, mut edges) = (false, false, false);
        ui.horizontal_wrapped(|ui| {
            if ui.button("⟲").on_hover_text("Turn left").clicked() {
                s.turn = (s.turn + 270) % 360;
            }
            if ui.button("⟳").on_hover_text("Turn right").clicked() {
                s.turn = (s.turn + 90) % 360;
            }
            ui.separator();
            edges = ui.button("Find Edges").clicked();
            if ui.add_enabled(s.area.is_some(), egui::Button::new("Don't Crop")).clicked() {
                s.area = None;
            }
            ui.separator();
            ui.checkbox(&mut s.white, "Whiten paper");
            if s.white {
                ui.spacing_mut().slider_width = 110.0;
                ui.add(egui::Slider::new(&mut s.level, 0.0..=1.0).show_value(false)).on_hover_text("Further right, more of what's faint goes");
            }
            ui.separator();
            let idle = !self.saving && self.busy.is_none();
            let free = self.caps.is_some() && !self.scanning && idle;
            again = ui.add_enabled(free, egui::Button::new("Scan Again")).on_hover_text("Scan this one again, in its place").clicked();
            delete = ui.add_enabled(idle, egui::Button::new("Delete")).clicked();
            ui.separator();
            let (w, h) = s.mm();
            ui.label(format!("{w:.0} × {h:.0} mm, {} dpi", s.dpi));
        });
        self.tools(ui);
        ui.add_space(2.0);

        // Load it if it isn't the one shown.
        if self.large.as_ref().is_none_or(|l| l.file != s.file) {
            self.work.large(s.file.clone());
            self.crop = CropView::default();
            self.large = Some(Large { file: s.file.clone(), base: None, made: None });
        }
        let l = self.large.as_mut().unwrap();
        let space = ui.available_size();
        if let Some(base) = &l.base {
            // Turning and cropping don't change this picture, unless it's whitened by what's in the box.
            let same = l.made.as_ref().is_some_and(|(m, _)| m.white == s.white && (!s.white || (m.level == s.level && (m.area == s.area || ui.input(|i| i.pointer.any_down())))));
            if !same {
                l.made = Some((s.clone(), texture(ui.ctx(), "large", &s.behind(base))));
            }
        }
        let mut dragging = false;
        match &l.made {
            Some((_, t)) if space.x > 60.0 && space.y > 60.0 => {
                self.crop.show(ui, space, t, s.size, s.turn, s.dpi as f64, &mut s.area);
                dragging = ui.input(|i| i.pointer.any_down());
            }
            _ => {
                ui.centered_and_justified(|ui| ui.spinner());
            }
        }

        if s != before {
            if s.white != before.white || s.level != before.level {
                // How much to fade is remembered for the next scans.
                self.set.level = s.level;
            }
            self.ses.sheets[self.pick] = s.clone();
        }
        if !dragging && self.dirty() {
            self.keep();
        }
        if edges {
            self.work.edges(s.file.clone(), s.dpi);
        }
        if again {
            self.scan(Some(s.file));
        } else if delete {
            self.delete(self.pick);
        }
    }

    /// Has anything changed since the session was last kept?
    fn dirty(&mut self) -> bool {
        thread_local!(static LAST: std::cell::RefCell<Session> = Default::default());
        LAST.with_borrow_mut(|l| {
            let d = *l != self.ses;
            if d {
                *l = self.ses.clone();
            }
            d
        })
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() || self.ses.sheets.is_empty() {
            return;
        }
        let (left, right, del) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight), i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)));
        if left && self.pick > 0 {
            self.pick -= 1;
            (self.anchor, _) = (self.pick, self.also.clear());
            self.show_picked = true;
        }
        if right && self.pick + 1 < self.ses.sheets.len() {
            self.pick += 1;
            (self.anchor, _) = (self.pick, self.also.clear());
            self.show_picked = true;
        }
        if del && !self.saving && self.busy.is_none() {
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
        self.keys(ctx);
        egui::SidePanel::left("settings").exact_width(310.0).resizable(false).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.settings(ui));
        });
        egui::TopBottomPanel::bottom("row").exact_height(148.0).show(ctx, |ui| self.row(ui));
        egui::CentralPanel::default().show(ctx, |ui| self.middle(ui));
        self.message(ctx);
        if self.set != self.kept && !ctx.input(|i| i.pointer.any_down()) {
            self.kept = self.set.clone();
            if let Err(e) = store::keep_settings(&self.set) {
                self.say(format!("Couldn't keep the settings: {e:#}"), true);
            }
        }
    }
}
