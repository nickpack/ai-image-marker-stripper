// Copyright (c) 2026 Nikki James Pack
// SPDX-License-Identifier: MIT

//! Optional pixel-watermark processing through the external `wmr` backend.
//!
//! Metadata removal ([`strip`]) leaves pixel watermarks untouched. This module
//! hands the image to a separately installed
//! [`wmr`](https://github.com/froggeric/gemini-watermark-and-synthid-remover)
//! executable (1.17.1 or later), which can remove known visible Gemini logos
//! and attempt to disrupt invisible watermarks such as SynthID by lossy SDXL
//! regeneration. The output is always PNG.
//!
//! Effectiveness is unverified: this module does not detect watermarks and
//! cannot confirm that one has been removed.
//!
//! See the README for supported images, model downloads and other constraints.
//!
//! # Example
//!
//! ```no_run
//! use ai_image_marker_stripper::{Options, strip, watermarks::{self, Mode, Settings}};
//! use std::{path::Path, time::Duration};
//!
//! let input = strip(&std::fs::read("photo.jpg")?, Options::default())?;
//! let processed = watermarks::process(
//!     &input,
//!     Settings {
//!         mode: Mode::All,
//!         executable: Path::new("/usr/local/bin/wmr"),
//!         allow_download: false,
//!         strength: 0.10,
//!         timeout: Duration::from_secs(1800),
//!         byte_limit: 512 * 1024 * 1024,
//!         options: Options::default(),
//!     },
//! )?;
//! std::fs::write("photo.cleaned.png", &processed.bytes)?;
//! # Ok::<(), anyhow::Error>(())
//! ```
use crate::{Cleaned, Format, Options, process, strip};
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use image::GenericImageView;
use std::{
    fs::{self, File},
    io::{Cursor, Read},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

/// Which pixel operations to run.
///
/// The variant descriptions double as the CLI's `--watermarks` help text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Mode {
    /// Metadata only; leave pixels unchanged
    #[default]
    None,
    /// Ask wmr to locate and remove known visible Gemini logos
    Visible,
    /// Attempt invisible watermark disruption through lossy SDXL regeneration
    Invisible,
    /// Known visible Gemini logos followed by lossy SDXL regeneration
    All,
}

impl Mode {
    /// Whether this mode runs SDXL regeneration, and so uses
    /// [`Settings::strength`] and may need model weights.
    pub fn regenerates(self) -> bool {
        matches!(self, Self::Invisible | Self::All)
    }
}

/// Accepted values for [`Settings::strength`], inclusive.
pub const STRENGTH_RANGE: std::ops::RangeInclusive<f32> = 0.02..=0.15;

/// Largest image (in pixels) handed to the backend.
const MAX_PIXELS: u64 = 40_000_000;

/// Whether `strength` is a finite value within [`STRENGTH_RANGE`].
pub fn valid_strength(strength: f32) -> bool {
    strength.is_finite() && STRENGTH_RANGE.contains(&strength)
}

/// Configuration for [`process`].
pub struct Settings<'a> {
    /// Which pixel operations to run.
    pub mode: Mode,
    /// Path to the `wmr` executable. A bare name is looked up on `PATH`.
    pub executable: &'a Path,
    /// Let the backend download SDXL model weights (several GB) if they are
    /// not already cached. Only relevant to regenerating modes.
    pub allow_download: bool,
    /// SDXL regeneration strength. Must be within [`STRENGTH_RANGE`] when
    /// [`mode`](Self::mode) regenerates; ignored otherwise. Higher values
    /// change more of the image.
    pub strength: f32,
    /// How long to wait for the backend before stopping it and failing.
    pub timeout: Duration,
    /// Maximum size in bytes of the backend's output file.
    pub byte_limit: u64,
    /// Options for the metadata scrub applied to the backend's output.
    pub options: Options,
}

fn animated(input: &Cleaned) -> bool {
    // strip() already validated every chunk boundary in these bytes.
    let (mut pos, overhead, little_endian) = match input.format {
        Format::Png => (8, 12, false),
        Format::WebP => (12, 8, true),
        Format::Jpeg => return false,
    };
    while pos < input.bytes.len() {
        let kind_pos = if little_endian { pos } else { pos + 4 };
        let kind = &input.bytes[kind_pos..kind_pos + 4];
        if kind == b"acTL" || kind == b"ANMF" {
            return true;
        }
        let len_pos = if little_endian { pos + 4 } else { pos };
        let len = input.bytes[len_pos..len_pos + 4].try_into().unwrap();
        let len = if little_endian {
            u32::from_le_bytes(len)
        } else {
            u32::from_be_bytes(len)
        } as usize;
        pos += overhead + len + if little_endian { len % 2 } else { 0 };
    }
    false
}

fn decoded(bytes: &[u8]) -> Result<image::DynamicImage> {
    // Check the header first so a huge image is never decoded.
    let reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let (width, height) = reader
        .into_dimensions()
        .context("cannot read image dimensions")?;
    ensure!(
        u64::from(width) * u64::from(height) <= MAX_PIXELS,
        "watermark processing is limited to {} megapixels",
        MAX_PIXELS / 1_000_000
    );
    image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()?
        .decode()
        .context("cannot decode image for watermark processing")
}

/// Decode an image and check it is suitable for the backend.
///
/// An alpha channel is accepted only if every pixel is fully opaque, as many
/// generators save opaque images as RGBA. It is then removed, and the second
/// value of the result is `true`.
fn checked_image(input: &Cleaned) -> Result<(image::DynamicImage, bool)> {
    use image::ColorType::{L8, La8, Rgb8, Rgba8};
    ensure!(
        !animated(input),
        "watermark processing supports still images only; use --watermarks none for animation"
    );
    let image = decoded(&input.bytes)?;
    ensure!(
        matches!(image.color(), L8 | La8 | Rgb8 | Rgba8),
        "watermark backend supports 8-bit images only"
    );
    if !image.color().has_alpha() {
        return Ok((image, false));
    }
    ensure!(
        image.pixels().all(|(_, _, pixel)| pixel[3] == u8::MAX),
        "watermark backend does not preserve transparency; refusing an image with transparent pixels"
    );
    Ok((image::DynamicImage::ImageRgb8(image.to_rgb8()), true))
}

/// Check that an image is suitable for pixel processing, without launching
/// the backend or downloading anything.
///
/// [`process`] calls this itself; call it directly to reject unsuitable
/// images early, for example in a dry run.
///
/// # Errors
///
/// Returns an error if the image is animated, has any transparent pixels,
/// uses more than 8 bits per channel, exceeds 40 megapixels, or cannot be
/// decoded. A fully opaque alpha channel is accepted.
pub fn validate(input: &Cleaned) -> Result<()> {
    checked_image(input).map(|_| ())
}

fn encode_png(image: &image::DynamicImage) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

/// Run pixel processing through the local `wmr` backend, then remove metadata
/// from its output.
///
/// `input` should come from [`strip`]. The image is written to
/// a private temporary directory, the backend is run on it, and the result is
/// validated and returned as a PNG. Nothing outside the temporary directory is
/// written, so callers decide where to save the result.
///
/// With [`Mode::None`] this only re-runs the metadata scrub and never launches
/// an executable. With [`Mode::Visible`], if the backend finds no known logo
/// the original pixels are returned, re-encoded as PNG. A fully opaque alpha
/// channel is removed before the image is passed to the backend.
///
/// Progress is reported on standard error while the backend runs.
///
/// # Errors
///
/// Returns an error if:
///
/// - the image fails [`validate`], or `settings.strength` is out of range for
///   a regenerating mode
/// - the backend cannot be launched, exits unsuccessfully, or exceeds
///   `settings.timeout` (in which case it is killed)
/// - the backend produces no output (except as above for [`Mode::Visible`]),
///   or its output is not a regular file, exceeds `settings.byte_limit`, is not
///   a valid PNG, or has different dimensions from the input
pub fn process(input: &Cleaned, settings: Settings<'_>) -> Result<Cleaned> {
    if settings.mode == Mode::None {
        return strip(&input.bytes, settings.options);
    }
    ensure!(
        !settings.mode.regenerates() || valid_strength(settings.strength),
        "regeneration strength must be between {} and {}",
        STRENGTH_RANGE.start(),
        STRENGTH_RANGE.end()
    );
    let (image, alpha_removed) = checked_image(input)?;
    let directory = tempfile::Builder::new()
        .prefix("ai-image-marker-stripper-")
        .tempdir()?;
    let output = directory.path().join("processed.png");
    // Pass the original file through untouched unless the alpha channel had to
    // be removed, in which case the backend gets an RGB PNG.
    let source = if alpha_removed {
        let source = directory.path().join("input.png");
        fs::write(&source, encode_png(&image)?)?;
        source
    } else {
        let extension = match input.format {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::WebP => "webp",
        };
        let source = directory.path().join(format!("input.{extension}"));
        fs::write(&source, &input.bytes)?;
        source
    };
    let mut command = Command::new(settings.executable);
    command
        .arg(if settings.mode == Mode::Invisible {
            "synthid"
        } else {
            "remove"
        })
        .arg(&source)
        .arg("--output")
        .arg(&output)
        .arg("--no-update-check")
        // Metadata is scrubbed by the final strip() pass instead.
        .arg("--keep-provenance")
        .env("WMR_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null());
    if settings.mode.regenerates() {
        command
            .arg("--synthid-attack")
            .arg("regen")
            .arg("--regen-strength")
            .arg(settings.strength.to_string())
            // Restoring original detail can also restore the watermark signal.
            .arg("--no-regen-restore-detail");
        if !settings.allow_download {
            command.arg("--regen-no-download");
        }
    }
    eprintln!(
        "Running local watermark backend ({:?}); removal effectiveness is unverified",
        settings.mode
    );
    let mut child = command.spawn().with_context(|| {
        format!(
            "cannot launch {}: install wmr 1.17.1+ and select its executable with --wmr",
            settings.executable.display()
        )
    })?;
    process::wait(&mut child, settings.timeout).with_context(|| {
        let hint = if settings.mode.regenerates() && !settings.allow_download {
            " (if the SDXL model has not been downloaded yet, allow it with --allow-model-download)"
        } else {
            ""
        };
        format!("watermark backend did not complete; output was not saved{hint}")
    })?;
    if !output.try_exists()? {
        // In visible-only mode wmr exits successfully without writing a file
        // when it finds no supported logo. Re-encode so the result is still PNG.
        ensure!(
            settings.mode == Mode::Visible,
            "watermark backend returned no output"
        );
        let bytes = encode_png(&image)?;
        ensure!(
            bytes.len() as u64 <= settings.byte_limit,
            "watermark output exceeds size limit"
        );
        return strip(&bytes, settings.options);
    }
    ensure!(
        fs::symlink_metadata(&output)?.file_type().is_file(),
        "watermark backend output is not a regular file"
    );
    let file = File::open(&output)?;
    ensure!(
        file.metadata()?.len() <= settings.byte_limit,
        "watermark output exceeds size limit"
    );
    let mut bytes = vec![];
    file.take(settings.byte_limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= settings.byte_limit,
        "watermark output exceeds size limit"
    );
    let result = strip(&bytes, settings.options).context("invalid watermark backend output")?;
    ensure!(
        result.format == Format::Png,
        "watermark backend must produce PNG output"
    );
    let output_image = decoded(&result.bytes)?;
    ensure!(
        output_image.dimensions() == image.dimensions(),
        "watermark backend changed image dimensions; refusing output"
    );
    Ok(result)
}
