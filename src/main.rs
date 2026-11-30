// Copyright (c) 2026 Nikki James Pack
// SPDX-License-Identifier: MIT

use ai_image_marker_stripper::{Options, strip, watermarks};
use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

#[derive(Parser, Debug)]
#[command(
    version,
    about = "Remove image metadata and optionally process pixel watermarks through a local backend.",
    after_help = "Metadata-only mode preserves compressed pixels. Pixel modes require wmr 1.17.1+, produce PNG and cannot certify watermark removal. Regeneration changes image details. EXIF orientation is removed; images may display rotated."
)]
struct Args {
    /// One or more image files (format detected from contents)
    #[arg(required = true)]
    inputs: Vec<PathBuf>,
    /// Output path (single input only)
    #[arg(short, long, conflicts_with_all = ["output_dir", "in_place"])]
    output: Option<PathBuf>,
    /// Write cleaned copies into this existing directory, retaining source names
    #[arg(long, conflicts_with = "in_place")]
    output_dir: Option<PathBuf>,
    /// Replace input files atomically (explicitly destructive)
    #[arg(long)]
    in_place: bool,
    /// Allow replacing existing output files
    #[arg(short, long)]
    force: bool,
    /// Validate and report removals without writing files
    #[arg(short = 'n', long)]
    dry_run: bool,
    /// Also strip ICC colour profiles (may alter displayed colours)
    #[arg(long)]
    strip_color_profile: bool,
    /// Maximum input size in MiB (files are processed one at a time)
    #[arg(long, default_value_t = 512, value_parser = clap::value_parser!(u64).range(1..=4096))]
    max_size_mib: u64,
    /// Pixel-watermark processing (always followed by metadata stripping)
    #[arg(long, value_enum, default_value_t = watermarks::Mode::None)]
    watermarks: watermarks::Mode,
    /// Local wmr executable for visible-logo removal and SDXL regeneration
    #[arg(long, default_value = "wmr")]
    wmr: PathBuf,
    /// Let the backend download several GB of model weights on first use
    #[arg(long)]
    allow_model_download: bool,
    /// SDXL reconstruction strength, 0.02–0.15 (effectiveness is unverified)
    #[arg(long, default_value = "0.10", value_parser = parse_strength)]
    regen_strength: f32,
    /// Stop the watermark backend after this many seconds
    #[arg(long, default_value_t = 1800, value_parser = clap::value_parser!(u64).range(1..=86400))]
    backend_timeout_secs: u64,
}

impl Args {
    fn pixel_processing(&self) -> bool {
        self.watermarks != watermarks::Mode::None
    }
}

fn parse_strength(value: &str) -> std::result::Result<f32, String> {
    let strength: f32 = value.parse().map_err(|_| "strength must be a number")?;
    if watermarks::valid_strength(strength) {
        Ok(strength)
    } else {
        Err(format!(
            "strength must be between {} and {}",
            watermarks::STRENGTH_RANGE.start(),
            watermarks::STRENGTH_RANGE.end()
        ))
    }
}

/// The directory containing `path`, treating a bare filename as `.`.
fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn destination(input: &Path, args: &Args) -> Result<PathBuf> {
    if args.in_place {
        return Ok(input.to_owned());
    }
    if let Some(output) = &args.output {
        return Ok(output.clone());
    }
    if let Some(dir) = &args.output_dir {
        let filename = input.file_name().context("input has no filename")?;
        let path = dir.join(filename);
        return Ok(if args.pixel_processing() {
            path.with_extension("png")
        } else {
            path
        });
    }
    let mut name = input
        .file_stem()
        .context("input has no filename")?
        .to_os_string();
    name.push(".cleaned");
    if args.pixel_processing() {
        name.push(".png");
    } else if let Some(ext) = input.extension() {
        name.push(".");
        name.push(ext);
    }
    Ok(input.with_file_name(name))
}

/// Resolve `path` to an absolute path, even when the file doesn't exist yet.
fn absolute_target(path: &Path) -> Result<PathBuf> {
    Ok(parent_dir(path)
        .canonicalize()?
        .join(path.file_name().context("path has no filename")?))
}

fn process(input: &Path, output: &Path, args: &Args) -> Result<()> {
    let symlink_info = fs::symlink_metadata(input).context("cannot inspect input")?;
    ensure!(
        !symlink_info.file_type().is_symlink() || !args.in_place,
        "in-place editing of symbolic links is refused"
    );
    // Check before opening, as opening a FIFO or device can block.
    ensure!(
        fs::metadata(input)?.is_file(),
        "input must be a regular file"
    );
    let file = File::open(input).context("cannot open input")?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "input must be a regular file");
    let limit = args.max_size_mib * 1024 * 1024;
    ensure!(
        metadata.len() <= limit,
        "input exceeds --max-size-mib {}",
        args.max_size_mib
    );
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "input grew beyond size limit");
    let options = Options {
        strip_color_profile: args.strip_color_profile,
    };
    let mut cleaned = strip(&bytes, options)?;
    if args.pixel_processing() {
        if args.dry_run {
            watermarks::validate(&cleaned)?;
        } else {
            let mut processed = watermarks::process(
                &cleaned,
                watermarks::Settings {
                    mode: args.watermarks,
                    executable: &args.wmr,
                    allow_download: args.allow_model_download,
                    strength: args.regen_strength,
                    timeout: Duration::from_secs(args.backend_timeout_secs),
                    byte_limit: limit,
                    options,
                },
            )?;
            cleaned.removed.append(&mut processed.removed);
            cleaned.bytes = processed.bytes;
            cleaned.format = processed.format;
        }
    }
    if !args.dry_run {
        let mut temporary = tempfile::NamedTempFile::new_in(parent_dir(output))
            .context("cannot create temporary output")?;
        temporary.write_all(&cleaned.bytes)?;
        if args.in_place {
            temporary
                .as_file()
                .set_permissions(metadata.permissions())?;
        }
        temporary.as_file().sync_all()?;
        if args.in_place || args.force {
            temporary.persist(output).context("cannot replace output")?;
        } else {
            temporary
                .persist_noclobber(output)
                .context("cannot save output (already exists? use --force)")?;
        }
    }
    let sizes = if args.dry_run && args.pixel_processing() {
        format!(
            "PNG output planned; {} input bytes; output size unknown",
            bytes.len()
        )
    } else {
        format!(
            "{}; {} -> {} bytes",
            cleaned.format,
            bytes.len(),
            cleaned.bytes.len()
        )
    };
    println!(
        "{}{} -> {} [{}]",
        if args.dry_run {
            "Would write: "
        } else {
            "Wrote: "
        },
        input.display(),
        output.display(),
        sizes
    );
    if args.pixel_processing() {
        println!(
            "  Pixel processing: {:?}; watermark status: UNVERIFIED{}",
            args.watermarks,
            if args.dry_run {
                " (dry run; backend was not executed)"
            } else {
                ""
            }
        );
    }
    println!(
        "  Removed: {}",
        if cleaned.removed.is_empty() {
            "none (no removable container blocks found)".into()
        } else {
            cleaned.removed.join(", ")
        }
    );
    Ok(())
}

fn run(args: &Args) -> Result<bool> {
    ensure!(
        args.output.is_none() || args.inputs.len() == 1,
        "--output requires exactly one input"
    );
    if let Some(dir) = &args.output_dir {
        ensure!(dir.is_dir(), "--output-dir must be an existing directory");
    }
    let inputs: HashSet<PathBuf> = args
        .inputs
        .iter()
        .map(|p| {
            p.canonicalize()
                .with_context(|| format!("cannot resolve {}", p.display()))
        })
        .collect::<Result<_>>()?;
    let mut outputs = HashSet::new();
    let mut jobs = vec![];
    // Preflight the whole batch before writing anything, including name collisions.
    for input in &args.inputs {
        let output = destination(input, args)?;
        if args.pixel_processing() {
            ensure!(
                !args.in_place,
                "pixel processing saves new PNG copies; --in-place is available only with --watermarks none"
            );
            ensure!(
                output
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("png")),
                "pixel processing requires a .png output path"
            );
        }
        let absolute = absolute_target(&output)?;
        ensure!(
            outputs.insert(absolute.clone()),
            "multiple inputs target {}",
            output.display()
        );
        if !args.in_place {
            let existing_target = output.canonicalize().unwrap_or(absolute);
            ensure!(
                !inputs.contains(&existing_target),
                "output {} is also an input; use --in-place",
                output.display()
            );
            if output.try_exists()? && !args.force && !args.dry_run {
                bail!("output {} already exists; use --force", output.display());
            }
        }
        jobs.push((input, output));
    }
    let mut failed = false;
    for (input, output) in jobs {
        if let Err(error) = process(input, &output, args) {
            eprintln!("{}: {error:#}", input.display());
            failed = true;
        }
    }
    Ok(failed)
}

fn main() -> ExitCode {
    match run(&Args::parse()) {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("Error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/cli.rs"]
mod tests;
