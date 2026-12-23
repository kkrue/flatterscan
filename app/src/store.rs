//! What's remembered between runs: the settings, and the scans not saved yet.

use anyhow::Result;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::export::Format;
use crate::sheet::Sheet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Typed by hand when the scanner isn't found by itself.
    pub address: String,
    /// The scanner used last, when there are several.
    pub scanner: String,
    pub size: String,
    pub sideways: bool,
    pub dpi: u32,
    pub color: bool,
    pub edges: bool,
    pub upright: bool,
    pub straighten: bool,
    pub white: bool,
    pub level: f32,
    pub folder: PathBuf,
    pub prefix: String,
    pub number: u32,
    pub format: Format,
    pub magnify: bool,
    pub smooth: bool,
    pub join: Join,
    /// Seconds between the click and the scan. Starts at 0 every time.
    #[serde(skip)]
    pub delay: u32,
    /// The app Edit opens scans in.
    pub editor: PathBuf,
    /// Not Now to an update: don't ask again before this time (seconds since 1970).
    pub update_later: u64,
}

impl Default for Settings {
    fn default() -> Self {
        let folder = dirs::picture_dir().or_else(dirs::home_dir).unwrap_or_default().join("FlatterScan");
        Settings {
            address: String::new(),
            scanner: String::new(),
            size: SIZES[0].name.into(),
            sideways: false,
            dpi: 300,
            color: true,
            edges: true,
            upright: true,
            straighten: true,
            white: false,
            level: 0.4,
            folder,
            prefix: "scan-".into(),
            number: 1,
            format: Format::Jpeg,
            magnify: false,
            smooth: false,
            join: Join::None,
            delay: 0,
            editor: PathBuf::new(),
            update_later: 0,
        }
    }
}

/// What's made of the scans, if anything. One at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Join {
    #[default]
    None,
    Flatten,
    Split,
    Stitch,
}

pub struct Size {
    pub name: &'static str,
    /// Width and height in 300ths of an inch. 0 = as much as the glass has.
    pub area: (u32, u32),
}

pub const SIZES: &[Size] = &[
    Size { name: "Whole glass", area: (0, 0) },
    Size { name: "Letter, 216 × 279 mm", area: (2550, 3300) },
    Size { name: "A4, 210 × 297 mm", area: (2480, 3508) },
    Size { name: "Half letter, 140 × 216 mm", area: (1650, 2550) },
    Size { name: "A5, 148 × 210 mm", area: (1748, 2480) },
    Size { name: "Photo 5 × 7, 127 × 178 mm", area: (1500, 2100) },
    Size { name: "Photo 4 × 6, 102 × 152 mm", area: (1200, 1800) },
    Size { name: "Photo 3.5 × 5, 89 × 127 mm", area: (1050, 1500) },
];

impl Settings {
    /// The area to scan on a glass this big.
    pub fn area(&self, glass: (u32, u32)) -> (u32, u32) {
        let (w, h) = SIZES.iter().find(|s| s.name == self.size).map(|s| s.area).unwrap_or((0, 0));
        if w == 0 {
            return glass;
        }
        let (w, h) = if self.can_lie() && self.sideways { (h, w) } else { (w, h) };
        (w.min(glass.0), h.min(glass.1))
    }

    /// Small enough to be laid on the glass either way.
    pub fn can_lie(&self) -> bool {
        SIZES.iter().any(|s| s.name == self.size && s.area.0 > 0 && s.area.1 <= 2550)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub sheets: Vec<Sheet>,
    /// Only in older files: groups that Bring Back would have put in the row.
    #[serde(skip_serializing)]
    pub gone: Vec<Gone>,
    /// Earlier states, the latest last, and those undone, the next one last.
    pub undo: Vec<State>,
    pub redo: Vec<State>,
    /// What was made from what, so it can be taken back or added to.
    pub sources: Vec<Source>,
    /// Scans opened in another app.
    pub edits: Vec<Edit>,
}

/// Everything Undo puts back: the row, and the options that shaped it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub sheets: Vec<Sheet>,
    pub sources: Vec<Source>,
    pub join: Join,
    pub white: bool,
    pub level: f32,
    pub smooth: bool,
}

/// Scans that were flattened, split or stitched, and what came of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub raws: Vec<Sheet>,
    pub made: Vec<String>,
}

/// A copy of a scan handed to another app. When it's saved over, the scan in
/// the row is replaced by it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    /// The scan as it was handed over.
    pub from: Sheet,
    /// The file in the row that holds the last edited version.
    pub now: Option<String>,
    pub copy: PathBuf,
    /// When the copy was last taken in, and its size.
    pub seen: Option<(std::time::SystemTime, u64)>,
}

/// When a file was last written, and its size.
pub fn stamp(p: &Path) -> Option<(std::time::SystemTime, u64)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The file of every scan that's in the row or that Undo or Redo could put there.
fn known(s: &Session) -> std::collections::HashSet<String> {
    let steps = s.undo.iter().chain(&s.redo);
    let rows = steps.clone().map(|t| &t.sheets).chain([&s.sheets]);
    let raws = steps.map(|t| &t.sources).chain([&s.sources]).flatten().flat_map(|o| &o.raws);
    rows.flatten().chain(raws).map(|x| x.file.clone()).collect()
}

/// Forgets the copies whose scans are gone for good.
fn tidy_edits(s: &mut Session) {
    let known = known(s);
    let (keep, out): (Vec<Edit>, Vec<Edit>) = s.edits.iter().cloned().partition(|e| e.copy.is_file() && (known.contains(&e.from.file) || e.now.as_ref().is_some_and(|n| known.contains(n))));
    for e in out {
        let _ = std::fs::remove_file(&e.copy);
    }
    s.edits = keep;
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "AnyGone")]
pub struct Gone {
    pub at: usize,
    pub sheets: Vec<Sheet>,
    /// What was made from them (flat pages, a stitched picture): goes when they come back.
    pub made: Vec<String>,
}

/// The first version kept only the place and the scans.
#[derive(Deserialize)]
#[serde(untagged)]
enum AnyGone {
    Now { at: usize, sheets: Vec<Sheet>, made: Vec<String> },
    First(usize, Vec<Sheet>),
}

impl From<AnyGone> for Gone {
    fn from(g: AnyGone) -> Self {
        match g {
            AnyGone::Now { at, sheets, made } => Gone { at, sheets, made },
            AnyGone::First(at, sheets) => Gone { at, sheets, made: vec![] },
        }
    }
}

pub fn dir() -> PathBuf {
    std::env::var_os("FLATTERSCAN_DATA").map(PathBuf::from).unwrap_or_else(|| dirs::data_dir().unwrap_or_default().join("FlatterScan"))
}

/// Where scans wait until they're saved.
pub fn waiting() -> PathBuf {
    dir().join("scans")
}

fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    let p = dir().join(name);
    let Ok(text) = std::fs::read_to_string(&p) else { return T::default() };
    serde_json::from_str(&text).unwrap_or_else(|_| {
        // Unreadable: set it aside rather than write over it.
        let _ = std::fs::rename(&p, p.with_extension("broken"));
        T::default()
    })
}

fn store<T: Serialize>(name: &str, v: &T) -> Result<()> {
    std::fs::create_dir_all(dir())?;
    let (p, new) = (dir().join(name), dir().join(format!("{name}.new")));
    std::fs::write(&new, serde_json::to_string_pretty(v)?)?;
    Ok(std::fs::rename(new, p)?)
}

pub fn settings() -> Settings {
    load("settings.json")
}

pub fn keep_settings(s: &Settings) -> Result<()> {
    store("settings.json", s)
}

pub fn session() -> Session {
    let listed = dir().join("session.json").is_file();
    let mut s: Session = load("session.json");
    let readable = dir().join("session.json").is_file();
    let set = settings();
    for g in std::mem::take(&mut s.gone) {
        s.undo.push(State { sheets: g.sheets, join: Join::None, white: set.white, level: set.level, smooth: set.smooth, ..Default::default() });
    }
    let there = |x: &Sheet| waiting().join(&x.file).is_file();
    s.sheets.retain(there);
    s.sources.retain(|o| o.raws.iter().all(there));
    let whole = |t: &State| t.sheets.iter().all(there) && t.sources.iter().all(|o| o.raws.iter().all(there));
    s.undo.retain(whole);
    s.redo.retain(whole);
    tidy_edits(&mut s);
    // Clear out scans nothing refers to any more. Not if the list itself is missing or
    // couldn't be read: then those files may be all there is.
    if listed && readable {
        let used = known(&s);
        for f in std::fs::read_dir(waiting()).into_iter().flatten().flatten() {
            if !used.contains(&f.file_name().to_string_lossy().into_owned()) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    s
}

pub fn keep_session(s: &Session) -> Result<()> {
    store("session.json", s)
}

/// A new file for a scan. Names sort by time.
pub fn new_file(ext: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(waiting())?;
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_micros()).unwrap_or(0);
    Ok((0..).map(|n| waiting().join(format!("{}.{ext}", t + n))).find(|p| !p.exists()).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas() {
        let glass = (2550, 3507);
        let mut s = Settings::default();
        assert_eq!(s.area(glass), glass);
        s.size = SIZES[2].name.into();
        s.sideways = true;
        assert_eq!((s.area(glass), s.can_lie()), ((2480, 3507), false));
        s.size = SIZES[6].name.into();
        assert_eq!((s.area(glass), s.can_lie()), ((1800, 1200), true));
        s.sideways = false;
        assert_eq!(s.area(glass), (1200, 1800));
    }

    #[test]
    fn older_session_still_loads() {
        let one = r#"{"file":"a.jpg","size":[1,2],"dpi":300,"turn":0,"area":null,"white":false,"level":0.4}"#;
        let s: Session = serde_json::from_str(&format!(r#"{{"sheets":[{one}],"gone":[[3,[{one}]]]}}"#)).unwrap();
        assert_eq!((s.sheets.len(), s.gone[0].at, s.gone[0].sheets.len()), (1, 3, 1));
    }

    #[test]
    fn older_settings_still_load() {
        let s: Settings = serde_json::from_str(r#"{"dpi":600,"unknown":1}"#).unwrap();
        assert_eq!((s.dpi, s.color, s.number), (600, true, 1));
    }
}
