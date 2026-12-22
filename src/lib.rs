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
mod pdf;
mod raster;
mod spine;
mod split;

pub use book::{book_pages, BookOptions, BookPages};
pub use image;
pub use matching::Rigid;
pub use pdf::write_pdf;
pub use split::{split_photos, Photo, SplitOptions};
