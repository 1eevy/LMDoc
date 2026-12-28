use crate::styles::escape_attr;
use std::io::Cursor;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct EmbeddedMedia {
    pub rel_id: String,
    pub target: String, // e.g., "media/image1.png"
    pub extension: String,
    pub bytes: Vec<u8>,
    pub width_emu: u64,
    pub height_emu: u64,
}

const EMU_PER_MM: f64 = 36_000.0;
const MAX_DECODE_PIXELS: u64 = 64_000_000;
const MAX_DECODE_BYTES: usize = 256 * 1024 * 1024;

/// Decodes a WebP image (VP8 / VP8L / VP8X, with or without alpha) in pure Rust
/// and re-encodes it as a standard PNG for universal MS Word / WPS compatibility.
pub fn transcode_webp_to_png(webp_bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(webp_bytes)).ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || (u64::from(w) * u64::from(h)) > MAX_DECODE_PIXELS {
        return None;
    }
    let buf_size = decoder.output_buffer_size()?;
    if buf_size == 0 || buf_size > MAX_DECODE_BYTES {
        return None;
    }
    let mut pixels = vec![0u8; buf_size];
    decoder.read_image(&mut pixels).ok()?;

    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, w, h);
        encoder.set_color(if decoder.has_alpha() {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        });
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&pixels).ok()?;
        writer.finish().ok()?;
    }
    Some((png_bytes, w, h))
}

/// Loads a local PNG/JPEG/GIF/WebP image and computes DrawingML EMU dimensions.
/// WebP inputs are automatically transcoded to PNG for legacy Word/WPS compatibility.
pub fn load_local_image(
    path: &Path,
    rel_id: String,
    index: usize,
    max_width_mm: f64,
    width_pct: Option<u8>,
) -> Option<EmbeddedMedia> {
    let bytes = std::fs::read(path).ok()?;
    load_image_from_bytes(bytes, rel_id, index, max_width_mm, width_pct)
}

/// Decodes a `data:image/...;base64,...` URI into `EmbeddedMedia`.
pub fn load_image_from_data_uri(
    data_uri: &str,
    rel_id: String,
    index: usize,
    max_width_mm: f64,
    width_pct: Option<u8>,
) -> Option<EmbeddedMedia> {
    let rest = data_uri.strip_prefix("data:image/")?;
    let (_mime, payload) = rest.split_once(";base64,")?;
    let bytes = decode_base64(payload)?;
    load_image_from_bytes(bytes, rel_id, index, max_width_mm, width_pct)
}

/// Inspects raw PNG/JPEG/GIF/WebP bytes, transcodes WebP to PNG, and scales dimensions
/// proportionally within `max_width_mm` (or to an explicit `width_pct` of `max_width_mm`).
pub fn load_image_from_bytes(
    mut bytes: Vec<u8>,
    rel_id: String,
    index: usize,
    max_width_mm: f64,
    width_pct: Option<u8>,
) -> Option<EmbeddedMedia> {
    let (mut ext, mut px_w, mut px_h) = inspect_image_dimensions(&bytes)?;
    if ext == "webp" {
        if let Some((png_bytes, w, h)) = transcode_webp_to_png(&bytes) {
            bytes = png_bytes;
            ext = "png";
            px_w = w;
            px_h = h;
        }
    }
    let target = format!("media/image{index}.{ext}");

    // Assume 96 DPI (1 px ≈ 9525 EMU) and proportionally cap height to A4 printable area
    let raw_w_emu = px_w as f64 * 9525.0;
    let raw_h_emu = px_h as f64 * 9525.0;
    let max_w_emu = max_width_mm.max(20.0) * EMU_PER_MM;
    let max_h_emu = 220.0 * EMU_PER_MM;

    let scale = if let Some(pct) = width_pct {
        let clamped = pct.clamp(15, 100) as f64 / 100.0;
        let target_w_emu = max_w_emu * clamped;
        let scale_w = target_w_emu / raw_w_emu;
        let scale_h = if raw_h_emu * scale_w > max_h_emu {
            max_h_emu / raw_h_emu
        } else {
            scale_w
        };
        scale_w.min(scale_h)
    } else {
        let scale_w = if raw_w_emu > max_w_emu {
            max_w_emu / raw_w_emu
        } else {
            1.0
        };
        let scale_h = if raw_h_emu > max_h_emu {
            max_h_emu / raw_h_emu
        } else {
            1.0
        };
        scale_w.min(scale_h)
    };
    let width_emu = (raw_w_emu * scale).round() as u64;
    let height_emu = (raw_h_emu * scale).round() as u64;

    Some(EmbeddedMedia {
        rel_id,
        target,
        extension: ext.to_string(),
        bytes,
        width_emu: width_emu.max(9525),
        height_emu: height_emu.max(9525),
    })
}

/// Emits a Word DrawingML `<w:drawing>` inline image run.
pub fn emit_inline_drawing(media: &EmbeddedMedia, doc_pr_id: usize, alt: &str) -> String {
    let cx = media.width_emu;
    let cy = media.height_emu;
    let rid = escape_attr(&media.rel_id);
    let descr = escape_attr(alt);
    format!(
        r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{doc_pr_id}" name="Picture {doc_pr_id}" descr="{descr}"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{doc_pr_id}" name="Picture {doc_pr_id}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    )
}

pub fn inspect_image_dimensions(bytes: &[u8]) -> Option<(&'static str, u32, u32)> {
    // PNG signature + IHDR chunk
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        if w > 0 && h > 0 {
            return Some(("png", w, h));
        }
    }
    // GIF87a / GIF89a header
    if bytes.len() >= 10 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        if w > 0 && h > 0 {
            return Some(("gif", w, h));
        }
    }
    // WebP (RIFF....WEBP -> VP8 / VP8L / VP8X)
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let chunk = &bytes[12..16];
        if chunk == b"VP8X" && bytes.len() >= 30 {
            let w = 1 + (bytes[24] as u32 | ((bytes[25] as u32) << 8) | ((bytes[26] as u32) << 16));
            let h = 1 + (bytes[27] as u32 | ((bytes[28] as u32) << 8) | ((bytes[29] as u32) << 16));
            if w > 0 && h > 0 {
                return Some(("webp", w, h));
            }
        } else if chunk == b"VP8L" && bytes.len() >= 25 && bytes[20] == 0x2F {
            let b0 = bytes[21] as u32;
            let b1 = bytes[22] as u32;
            let b2 = bytes[23] as u32;
            let b3 = bytes[24] as u32;
            let w = 1 + (b0 | ((b1 & 0x3F) << 8));
            let h = 1 + (((b1 & 0xC0) >> 6) | (b2 << 2) | ((b3 & 0x0F) << 10));
            if w > 0 && h > 0 {
                return Some(("webp", w, h));
            }
        } else if chunk == b"VP8 " && bytes.len() >= 30 && bytes[23..26] == [0x9D, 0x01, 0x2A] {
            let w = (u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF) as u32;
            let h = (u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF) as u32;
            if w > 0 && h > 0 {
                return Some(("webp", w, h));
            }
        }
    }
    // JPEG SOF marker scan (handles 0xFF fill bytes, standalone markers, and SOS safely)
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2usize;
        while i < bytes.len() {
            while i < bytes.len() && bytes[i] != 0xFF {
                i += 1;
            }
            while i < bytes.len() && bytes[i] == 0xFF {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            // Standalone markers without length payload (RST0-7, SOI, EOI, TEM)
            if marker == 0x01 || matches!(marker, 0xD0..=0xD9) {
                if marker == 0xD9 {
                    break;
                }
                continue;
            }
            // Start of Scan: image bitstream follows
            if marker == 0xDA {
                break;
            }
            if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
                if i + 7 > bytes.len() {
                    return None;
                }
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                if w > 0 && h > 0 {
                    return Some(("jpg", w, h));
                }
                return None;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > bytes.len() {
                break;
            }
            i += seg_len;
        }
    }
    None
}

/// Pure-Rust RFC 4648 base64 decoder (ignores ASCII whitespace).
pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;

    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_png_data_uri_into_embedded_media() {
        // Minimal valid 1x1 transparent PNG
        let uri = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
        let media = load_image_from_data_uri(uri, "rId10".to_string(), 1, 146.0, None)
            .expect("should decode valid 1x1 PNG data URI");
        assert_eq!(media.extension, "png");
        assert_eq!(media.target, "media/image1.png");
        assert_eq!(media.width_emu, 9525);
        assert_eq!(media.height_emu, 9525);

        let scaled = load_image_from_data_uri(uri, "rId11".to_string(), 2, 146.0, Some(50))
            .expect("should scale image to 50% content width");
        assert_eq!(scaled.width_emu, (146.0 * 0.5 * EMU_PER_MM).round() as u64);
        assert_eq!(scaled.height_emu, scaled.width_emu);
    }

    #[test]
    fn transcodes_webp_to_png_for_docx_compatibility() {
        // Encode a genuine 2x2 RGBA lossless WebP in memory via image-webp
        let rgba: [u8; 16] = [
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 128, 255, 255, 0, 255,
        ];
        let mut webp_bytes = Vec::new();
        image_webp::WebPEncoder::new(&mut webp_bytes)
            .encode(&rgba, 2, 2, image_webp::ColorType::Rgba8)
            .expect("should encode 2x2 RGBA WebP");
        assert_eq!(inspect_image_dimensions(&webp_bytes), Some(("webp", 2, 2)));

        let media = load_image_from_bytes(webp_bytes, "rId12".to_string(), 3, 146.0, None)
            .expect("should transcode WebP into EmbeddedMedia PNG");
        assert_eq!(media.extension, "png");
        assert_eq!(media.target, "media/image3.png");
        assert_eq!(&media.bytes[0..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(inspect_image_dimensions(&media.bytes), Some(("png", 2, 2)));
        assert_eq!(media.width_emu, 2 * 9525);
        assert_eq!(media.height_emu, 2 * 9525);
    }
}
