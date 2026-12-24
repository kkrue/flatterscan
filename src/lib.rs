//! FlatterScan: cleans up flatbed scans. Images in, images out. No windows, files,
//! database or settings of its own, so any app can use it.
//!
//! ```no_run
//! let a = image::open("scan1.jpg").unwrap().to_rgb8();
//! let b = image::open("scan2.jpg").unwrap().to_rgb8();
//! let out = flatterscan::book_pages(&[a, b], &flatterscan::BookOptions::default()).unwrap();
//! out.left.save("left.png").unwrap();
//! ```

mod book;
mod matching;
mod orient;
mod outline;
mod page;
mod pdf;
mod raster;
mod screen;
mod spine;
mod split;
mod stitch;
mod tidy;

pub use book::{book_pages, has_fold, is_picture, is_spread, same_spread, upright, BookOptions, BookPages};
pub use image;
pub use matching::Rigid;
pub use page::{cut_page, find_page, PageBox};
pub use outline::{find_edges, find_outline};
pub use pdf::write_pdf;
pub use split::{split_photos, Photo, SplitOptions};
pub use stitch::{stitch, StitchOptions, Stitched};
pub use screen::{descreen, screen_ruling};
pub use tidy::{page_without_lid, text_tilt, text_turns, whiten, Whitener};

/// The resolution a scanner wrote into a JPEG, if it did. `head` is the start
/// of the file; 18 bytes are enough.
pub fn stored_dpi(head: &[u8]) -> Option<f32> {
    let b = head.get(..18)?;
    if b[..4] != [0xFF, 0xD8, 0xFF, 0xE0] || &b[6..10] != b"JFIF" {
        return None;
    }
    let d = u16::from_be_bytes([b[14], b[15]]) as f32;
    let d = match b[13] {
        1 => d,
        2 => d * 2.54,
        _ => return None,
    };
    // 72 and 96 are usually a program's filler, not a scanner's setting.
    (d >= 100.0).then_some(d)
}
