// Copyright (c) 2026 Nikki James Pack
// SPDX-License-Identifier: MIT

//! Remove descriptive metadata and embedded AI provenance from PNG/APNG, JPEG
//! and WebP images.
//!
//! [`strip`] works at the container level: it walks the chunks or segments of
//! an image and keeps only those needed to render it, using an allowlist.
//! Compressed image and frame data is copied unchanged and never re-encoded, so
//! pixels are identical before and after. The optional [`watermarks`] module
//! goes further and runs a local backend that alters pixels.
//!
//! See the README for exactly what is removed from each format and for known
//! limitations.
//!
//! # Example
//!
//! ```no_run
//! use ai_image_marker_stripper::{Options, strip};
//!
//! let input = std::fs::read("image.png")?;
//! let cleaned = strip(&input, Options::default())?;
//! println!("{} image; removed {:?}", cleaned.format, cleaned.removed);
//! std::fs::write("image.cleaned.png", &cleaned.bytes)?;
//! # Ok::<(), anyhow::Error>(())
//! ```
#![warn(missing_docs)]

pub mod watermarks;

mod process;

use anyhow::{Context, Result, bail, ensure};
use std::fmt;

/// Options controlling what [`strip`] removes.
///
/// The default removes all descriptive metadata but keeps colour profiles.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Also remove ICC colour profiles (PNG `iCCP`, JPEG ICC APP2 segments and
    /// WebP `ICCP`).
    ///
    /// Profiles can contain descriptive text, but removing them can change
    /// how colours are displayed.
    pub strip_color_profile: bool,
}

/// Image container format, detected from file contents rather than the file
/// extension.
///
/// Displays as `PNG`, `JPEG` or `WebP`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// PNG, including animated PNG (APNG).
    Png,
    /// JPEG (JFIF or EXIF), baseline or progressive.
    Jpeg,
    /// WebP, lossy or lossless, still or animated.
    WebP,
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP",
        })
    }
}

/// The result of cleaning an image.
#[derive(Debug)]
pub struct Cleaned {
    /// The complete cleaned image file, ready to be written to disk.
    pub bytes: Vec<u8>,
    /// The container format of [`bytes`](Self::bytes).
    pub format: Format,
    /// Names of the container blocks that were removed, in source order.
    ///
    /// Entries are chunk types (such as `tEXt` or `EXIF`), JPEG segment names
    /// (such as `APP1` or `COM`), chunks inside WebP animation frames (prefixed
    /// `ANMF/`), or `trailing data`. They describe containers, not whether the
    /// image was AI-generated. An empty list means nothing needed removing.
    pub removed: Vec<String>,
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Remove metadata containers from a PNG, JPEG or WebP image.
///
/// The format is detected from the leading bytes of `input`. The returned
/// image has the same format and decodes to identical pixels. Running `strip`
/// on its own output removes nothing further.
///
/// No size limit is imposed and the output is held in memory, so callers
/// handling untrusted input should bound its size first.
///
/// # Errors
///
/// Returns an error if the input is not PNG, JPEG or WebP, or if its container
/// structure is malformed or truncated. Examples include a bad PNG CRC, an
/// unknown critical PNG chunk, an invalid segment or chunk length, or a
/// missing image. Nothing is partially returned on error.
///
/// # Example
///
/// ```no_run
/// use ai_image_marker_stripper::{Options, strip};
///
/// let input = std::fs::read("photo.jpg")?;
/// let options = Options { strip_color_profile: true };
/// let cleaned = strip(&input, options)?;
/// for block in &cleaned.removed {
///     println!("removed {block}");
/// }
/// # Ok::<(), anyhow::Error>(())
/// ```
pub fn strip(input: &[u8], options: Options) -> Result<Cleaned> {
    if input.starts_with(PNG_SIGNATURE) {
        png(input, options)
    } else if input.starts_with(b"\xff\xd8") {
        jpeg(input, options)
    } else if input.starts_with(b"RIFF") && input.get(8..12) == Some(b"WEBP") {
        webp(input, options)
    } else {
        bail!("unsupported image: expected PNG, JPEG or WebP (detected by contents)")
    }
}

fn be32(bytes: &[u8]) -> usize {
    u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize
}

fn le32(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize
}

fn label(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn png(input: &[u8], options: Options) -> Result<Cleaned> {
    let mut result = Cleaned {
        bytes: PNG_SIGNATURE.to_vec(),
        format: Format::Png,
        removed: vec![],
    };
    let mut pos = PNG_SIGNATURE.len();
    let mut seen_header = false;
    let mut seen_image = false;
    while pos < input.len() {
        ensure!(input.len() - pos >= 12, "truncated PNG chunk at {pos}");
        let len = be32(&input[pos..]);
        ensure!(
            len <= 0x7fff_ffff && len <= input.len() - pos - 12,
            "invalid PNG chunk length at {pos}"
        );
        let end = pos + 12 + len;
        let kind = &input[pos + 4..pos + 8];
        ensure!(
            kind.iter().all(u8::is_ascii_alphabetic) && kind[2].is_ascii_uppercase(),
            "invalid PNG chunk type at {pos}"
        );
        let expected_crc = be32(&input[end - 4..end]) as u32;
        ensure!(
            crc32fast::hash(&input[pos + 4..end - 4]) == expected_crc,
            "PNG CRC mismatch in {}",
            label(kind)
        );
        if seen_header {
            ensure!(kind != b"IHDR", "duplicate PNG IHDR");
        } else {
            ensure!(
                kind == b"IHDR" && len == 13,
                "PNG must start with a 13-byte IHDR"
            );
            seen_header = true;
        }
        // An allowlist removes private/unknown ancillary data as well as named metadata.
        let keep = match kind {
            b"IHDR" | b"PLTE" | b"IDAT" | b"IEND" | b"tRNS" | b"cHRM" | b"gAMA" | b"sRGB"
            | b"sBIT" | b"bKGD" | b"cICP" | b"mDCV" | b"cLLI" | b"acTL" | b"fcTL" | b"fdAT" => true,
            b"iCCP" => !options.strip_color_profile,
            _ if kind[0].is_ascii_uppercase() => {
                bail!("unknown critical PNG chunk {}", label(kind))
            }
            _ => false,
        };
        if keep {
            result.bytes.extend_from_slice(&input[pos..end]);
        } else {
            result.removed.push(label(kind));
        }
        seen_image |= kind == b"IDAT";
        pos = end;
        if kind == b"IEND" {
            ensure!(len == 0 && seen_image, "invalid PNG IEND or missing IDAT");
            if pos < input.len() {
                result.removed.push("trailing data".into());
            }
            return Ok(result);
        }
    }
    bail!("PNG has no IEND")
}

fn is_restart_or_stuffing(code: u8) -> bool {
    code == 0 || (0xd0..=0xd7).contains(&code)
}

/// Return the position of the first marker after entropy-coded scan data that
/// is not byte stuffing (`FF00`) or a restart marker (`FFD0`–`FFD7`).
fn jpeg_scan_end(input: &[u8], mut pos: usize) -> Result<usize> {
    loop {
        ensure!(pos < input.len(), "JPEG scan has no end marker");
        if input[pos] != 0xff {
            pos += 1;
            continue;
        }
        let marker_start = pos;
        while input.get(pos) == Some(&0xff) {
            pos += 1;
        }
        let code = *input.get(pos).context("truncated JPEG scan marker")?;
        if !is_restart_or_stuffing(code) {
            return Ok(marker_start);
        }
        pos += 1;
    }
}

fn jpeg(input: &[u8], options: Options) -> Result<Cleaned> {
    let mut result = Cleaned {
        bytes: input[..2].to_vec(),
        format: Format::Jpeg,
        removed: vec![],
    };
    let mut pos = 2;
    let mut scanning = false;
    let mut saw_scan = false;
    loop {
        if scanning {
            let end = jpeg_scan_end(input, pos)?;
            result.bytes.extend_from_slice(&input[pos..end]);
            pos = end;
            scanning = false;
        }
        let start = pos;
        ensure!(
            input.get(pos) == Some(&0xff),
            "expected JPEG marker at {pos}"
        );
        while input.get(pos) == Some(&0xff) {
            pos += 1;
        }
        let code = *input.get(pos).context("truncated JPEG marker")?;
        pos += 1;
        if code == 0xd9 {
            ensure!(saw_scan, "JPEG has no image scan");
            result.bytes.extend_from_slice(&input[start..pos]);
            if pos < input.len() {
                result.removed.push("trailing data".into());
            }
            return Ok(result);
        }
        ensure!(
            code != 0xd8 && !is_restart_or_stuffing(code),
            "unexpected JPEG marker FF{code:02X}"
        );
        // TEM is a standalone marker with no length field.
        if code == 0x01 {
            result.bytes.extend_from_slice(&input[start..pos]);
            continue;
        }
        ensure!(input.len() - pos >= 2, "truncated JPEG segment length");
        let len = usize::from(u16::from_be_bytes([input[pos], input[pos + 1]]));
        ensure!(
            len >= 2 && len <= input.len() - pos,
            "invalid JPEG segment length"
        );
        let payload = &input[pos + 2..pos + len];
        let end = pos + len;

        // Keep only the fixed JFIF header, ICC profile segments and the fixed Adobe
        // colour transform header. Drop JFIF thumbnails and every other APP segment.
        let is_app = (0xe0..=0xef).contains(&code);
        let is_comment = code == 0xfe;
        let is_jfif = code == 0xe0 && payload.starts_with(b"JFIF\0") && payload.len() >= 14;
        let is_icc = code == 0xe2 && payload.starts_with(b"ICC_PROFILE\0") && payload.len() >= 14;
        let is_adobe = code == 0xee && payload.starts_with(b"Adobe") && payload.len() == 12;
        if is_jfif {
            // Rewrite as a bare 16-byte JFIF header with a zero-sized thumbnail.
            result.bytes.extend_from_slice(b"\xff\xe0\x00\x10");
            result.bytes.extend_from_slice(&payload[..12]);
            result.bytes.extend_from_slice(&[0, 0]);
            if payload.len() != 14 || payload[12..14] != [0, 0] {
                result.removed.push("APP0 JFIF thumbnail/extra data".into());
            }
        } else if (!is_app && !is_comment) || (is_icc && !options.strip_color_profile) || is_adobe {
            result.bytes.extend_from_slice(&input[start..end]);
        } else if is_comment {
            result.removed.push("COM".into());
        } else {
            result.removed.push(format!("APP{}", code - 0xe0));
        }
        pos = end;
        match code {
            0xda => {
                scanning = true;
                saw_scan = true;
            }
            // A DNL segment can interrupt a scan without starting a new one.
            0xdc if saw_scan => scanning = true,
            _ => {}
        }
    }
}

fn write_riff_chunk(out: &mut Vec<u8>, kind: &[u8], payload: &[u8]) -> Result<()> {
    let size = u32::try_from(payload.len())?;
    out.extend_from_slice(kind);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(payload);
    if size % 2 != 0 {
        out.push(0);
    }
    Ok(())
}

/// Filter a sequence of RIFF chunks, either the top level of a WebP file or
/// the chunks nested inside an animation frame (`in_frame`).
fn webp_chunks(
    input: &[u8],
    in_frame: bool,
    options: Options,
    removed: &mut Vec<String>,
) -> Result<Vec<u8>> {
    let mut out = vec![];
    let mut pos = 0;
    let mut seen_image = false;
    while pos < input.len() {
        ensure!(input.len() - pos >= 8, "truncated WebP chunk");
        let kind = &input[pos..pos + 4];
        let len = le32(&input[pos + 4..]);
        ensure!(len <= input.len() - pos - 8, "invalid WebP chunk length");
        let end = pos + 8 + len;
        let padding = len % 2;
        ensure!(input.len() - end >= padding, "missing WebP chunk padding");
        let payload = &input[pos + 8..end];
        match kind {
            b"VP8 " | b"VP8L" | b"ALPH" => {
                seen_image |= kind != b"ALPH";
                write_riff_chunk(&mut out, kind, payload)?;
            }
            b"VP8X" if !in_frame => {
                ensure!(pos == 0 && len == 10, "invalid WebP VP8X header");
                let mut header = payload.to_vec();
                header[0] &= !0x0c; // EXIF and XMP flags
                if options.strip_color_profile {
                    header[0] &= !0x20; // ICC flag
                }
                write_riff_chunk(&mut out, kind, &header)?;
            }
            b"ICCP" if !in_frame && !options.strip_color_profile => {
                write_riff_chunk(&mut out, kind, payload)?;
            }
            b"ANIM" if !in_frame => {
                ensure!(len == 6, "invalid WebP ANIM header");
                write_riff_chunk(&mut out, kind, payload)?;
            }
            b"ANMF" if !in_frame => {
                ensure!(len >= 16, "truncated WebP frame header");
                let mut frame = payload[..16].to_vec();
                frame.extend(webp_chunks(&payload[16..], true, options, removed)?);
                write_riff_chunk(&mut out, kind, &frame)?;
                seen_image = true;
            }
            _ => removed.push(format!(
                "{}{}",
                if in_frame { "ANMF/" } else { "" },
                label(kind)
            )),
        }
        pos = end + padding;
    }
    ensure!(
        seen_image,
        "WebP {}contains no image data",
        if in_frame { "frame " } else { "" }
    );
    Ok(out)
}

fn webp(input: &[u8], options: Options) -> Result<Cleaned> {
    let size = le32(&input[4..]);
    ensure!(
        size >= 4 && size <= input.len() - 8,
        "invalid WebP RIFF length"
    );
    let end = size + 8;
    let mut removed = vec![];
    let body = webp_chunks(&input[12..end], false, options, &mut removed)?;
    if end < input.len() {
        removed.push("trailing data".into());
    }
    let size = u32::try_from(body.len() + 4)?;
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&size.to_le_bytes());
    bytes.extend_from_slice(b"WEBP");
    bytes.extend(body);
    Ok(Cleaned {
        bytes,
        format: Format::WebP,
        removed,
    })
}
