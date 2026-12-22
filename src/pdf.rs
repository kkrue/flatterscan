//! A plain PDF with one JPEG per page, sized from the resolution.
use anyhow::Result;
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, RgbImage};
use std::io::Write;

pub fn write_pdf(pages: &[&RgbImage], dpi: f32, quality: u8, out: &mut impl Write) -> Result<()> {
    let mut buf: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut at = Vec::new();
    let mut obj = |buf: &mut Vec<u8>, body: &[u8]| {
        at.push(buf.len());
        buf.extend(format!("{} 0 obj\n", at.len()).bytes());
        buf.extend(body);
        buf.extend(b"\nendobj\n");
    };
    obj(&mut buf, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 3 + i * 3)).collect();
    obj(&mut buf, format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()).as_bytes());
    for (i, p) in pages.iter().enumerate() {
        let n = 3 + i * 3;
        let (w, h) = (p.width() as f32 * 72.0 / dpi, p.height() as f32 * 72.0 / dpi);
        obj(&mut buf, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.2} {h:.2}] /Resources << /XObject << /I {} 0 R >> >> /Contents {} 0 R >>", n + 2, n + 1).as_bytes());
        let draw = format!("q {w:.2} 0 0 {h:.2} 0 0 cm /I Do Q");
        obj(&mut buf, format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()).as_bytes());
        let mut jpg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpg, quality).encode(p.as_raw(), p.width(), p.height(), ExtendedColorType::Rgb8)?;
        let mut body = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            p.width(), p.height(), jpg.len()
        )
        .into_bytes();
        body.extend(&jpg);
        body.extend(b"\nendstream");
        obj(&mut buf, &body);
    }
    let start = buf.len();
    buf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).bytes());
    for a in &at {
        buf.extend(format!("{a:010} 00000 n \n").bytes());
    }
    buf.extend(format!("trailer << /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n", at.len() + 1).bytes());
    out.write_all(&buf)?;
    Ok(())
}
