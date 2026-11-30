// Copyright (c) 2026 Nikki James Pack
// SPDX-License-Identifier: MIT

#![cfg(unix)]
mod common;
use common::*;
use std::{
    fs,
    io::Cursor,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

fn cli(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ai-image-marker-stripper"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

// A fake backend: these tests cover the process protocol, not removal efficacy.
fn backend(dir: &Path, body: &str) {
    let path = dir.join("fake backend.sh");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn fixture(dir: &Path) {
    fs::write(dir.join("input.png"), tagged_png()).unwrap();
    fs::write(dir.join("returned.png"), tagged_png()).unwrap();
}

const COPY_OUTPUT: &str = r#"
printf '%s\n' "$@" > "$0.args"
while [ "$#" -gt 0 ]; do
    if [ "$1" = "--output" ]; then shift; destination=$1; fi
    shift
done
cp "$(dirname "$0")/returned.png" "$destination"
"#;

#[test]
fn library_metadata_mode_never_uses_backend_and_rejects_bad_regen_settings() {
    use ai_image_marker_stripper::{
        Options, strip,
        watermarks::{self, Mode, Settings},
    };
    let input = strip(&tagged_png(), Options::default()).unwrap();
    for (mode, strength, success) in [
        (Mode::None, f32::NAN, true),
        (Mode::Invisible, f32::NAN, false),
        (Mode::All, 0.9, false),
    ] {
        let result = watermarks::process(
            &input,
            Settings {
                mode,
                strength,
                executable: Path::new("unused-missing-backend"),
                allow_download: false,
                timeout: std::time::Duration::from_secs(1),
                byte_limit: 1024 * 1024,
                options: Options::default(),
            },
        );
        assert_eq!(result.is_ok(), success);
        if let Ok(cleaned) = result {
            assert_eq!(cleaned.bytes, input.bytes);
        } else {
            assert!(result.unwrap_err().to_string().contains("strength"));
        }
    }
}

fn corrupt_png_pixels() -> Vec<u8> {
    let mut bytes = image(image::ImageFormat::Png);
    let mut pos = 8;
    while pos < bytes.len() {
        let size = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        if &bytes[pos + 4..pos + 8] == b"IDAT" {
            bytes[pos + 8] ^= 0xff;
            let crc = crc32fast::hash(&bytes[pos + 4..pos + 8 + size]);
            bytes[pos + 8 + size..pos + 12 + size].copy_from_slice(&crc.to_be_bytes());
            return bytes;
        }
        pos += 12 + size;
    }
    panic!("test PNG has no image data");
}

#[test]
fn pixel_validation_rejects_bad_headers_corrupt_pixels_and_huge_dimensions() {
    use ai_image_marker_stripper::{Cleaned, Format, Options, strip, watermarks};
    let invalid = Cleaned {
        format: Format::Jpeg,
        bytes: b"invalid header".to_vec(),
        removed: vec![],
    };
    assert!(
        watermarks::validate(&invalid)
            .unwrap_err()
            .to_string()
            .contains("dimensions")
    );
    let input = strip(&corrupt_png_pixels(), Options::default()).unwrap();
    assert!(
        watermarks::validate(&input)
            .unwrap_err()
            .to_string()
            .contains("cannot decode")
    );
    let plain = image(image::ImageFormat::Png);
    let mut header = plain[16..29].to_vec();
    header[..4].copy_from_slice(&40001u32.to_be_bytes());
    header[4..8].copy_from_slice(&1000u32.to_be_bytes());
    let huge = [
        plain[..8].to_vec(),
        png_chunk(b"IHDR", &header),
        plain[33..].to_vec(),
    ]
    .concat();
    let input = strip(&huge, Options::default()).unwrap();
    assert!(
        watermarks::validate(&input)
            .unwrap_err()
            .to_string()
            .contains("40 megapixels")
    );
}

#[test]
fn backend_outputs_must_be_regular_bounded_decodable_png_files() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    backend(dir.path(), COPY_OUTPUT);
    for (returned, message) in [
        (image(image::ImageFormat::Jpeg), "must produce PNG"),
        (corrupt_png_pixels(), "cannot decode"),
        (vec![0; 1024 * 1024 + 1], "exceeds size limit"),
    ] {
        fs::write(dir.path().join("returned.png"), returned).unwrap();
        let result = cli(
            dir.path(),
            &[
                "input.png",
                "--watermarks",
                "all",
                "--wmr",
                "./fake backend.sh",
                "--max-size-mib",
                "1",
            ],
        );
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(message),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!dir.path().join("input.cleaned.png").exists());
    }
    backend(
        dir.path(),
        &COPY_OUTPUT.replace(
            "cp \"$(dirname \"$0\")/returned.png\" \"$destination\"",
            "mkdir \"$destination\"",
        ),
    );
    let result = cli(
        dir.path(),
        &[
            "input.png",
            "--watermarks",
            "all",
            "--wmr",
            "./fake backend.sh",
        ],
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("regular file"));
}

#[test]
fn reconstruction_protocol_is_opt_in_and_final_metadata_is_stripped() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    backend(dir.path(), COPY_OUTPUT);
    let result = cli(
        dir.path(),
        &[
            "input.png",
            "--watermarks",
            "all",
            "--wmr",
            "./fake backend.sh",
        ],
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let arguments = fs::read_to_string(dir.path().join("fake backend.sh.args")).unwrap();
    let lines: Vec<_> = arguments.lines().collect();
    assert_eq!(lines[0], "remove");
    for required in [
        "--synthid-attack",
        "regen",
        "--no-regen-restore-detail",
        "--regen-no-download",
        "--no-update-check",
    ] {
        assert!(lines.contains(&required));
    }
    let output = fs::read(dir.path().join("input.cleaned.png")).unwrap();
    assert!(
        ai_image_marker_stripper::strip(&output, Default::default())
            .unwrap()
            .removed
            .is_empty()
    );
    assert_eq!(
        fs::read(dir.path().join("input.png")).unwrap(),
        tagged_png()
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("UNVERIFIED"));
    let result = cli(
        dir.path(),
        &[
            "input.png",
            "--watermarks",
            "invisible",
            "--wmr",
            "./fake backend.sh",
            "--allow-model-download",
            "--force",
        ],
    );
    assert!(result.status.success());
    let arguments = fs::read_to_string(dir.path().join("fake backend.sh.args")).unwrap();
    assert!(arguments.starts_with("synthid\n"));
    assert!(!arguments.contains("--regen-no-download"));
}

#[test]
fn dry_run_never_launches_backend_or_downloads_models() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let result = cli(
        dir.path(),
        &[
            "input.png",
            "--watermarks",
            "all",
            "--wmr",
            "./does-not-exist",
            "--allow-model-download",
            "--dry-run",
        ],
    );
    assert!(result.status.success());
    assert!(!dir.path().join("input.cleaned.png").exists());
    assert!(String::from_utf8_lossy(&result.stdout).contains("backend was not executed"));
}

#[test]
fn jpeg_webp_and_output_directory_use_png_outputs() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("out")).unwrap();
    backend(dir.path(), COPY_OUTPUT);
    fs::write(dir.path().join("returned.png"), tagged_png()).unwrap();
    for (name, format) in [
        ("input.jpg", image::ImageFormat::Jpeg),
        ("input.webp", image::ImageFormat::WebP),
    ] {
        fs::write(dir.path().join(name), image(format)).unwrap();
        let result = cli(
            dir.path(),
            &[
                name,
                "--watermarks",
                "all",
                "--wmr",
                "./fake backend.sh",
                "--output-dir",
                "out",
                "--force",
            ],
        );
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(dir.path().join("out/input.png").exists());
    }
}

#[test]
fn failed_missing_and_invalid_backend_outputs_never_replace_destination() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    fs::write(dir.path().join("input.cleaned.png"), b"existing output").unwrap();
    for script in ["exit 9", "exit 0", COPY_OUTPUT] {
        backend(dir.path(), script);
        fs::write(dir.path().join("returned.png"), b"not an image").unwrap();
        let result = cli(
            dir.path(),
            &[
                "input.png",
                "--watermarks",
                "invisible",
                "--wmr",
                "./fake backend.sh",
                "--force",
            ],
        );
        assert!(!result.status.success());
        assert_eq!(
            fs::read(dir.path().join("input.cleaned.png")).unwrap(),
            b"existing output"
        );
    }
    let result = cli(
        dir.path(),
        &[
            "input.png",
            "--watermarks",
            "all",
            "--wmr",
            "./missing",
            "--force",
        ],
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("cannot launch"));
}

#[test]
fn backend_failure_suggests_model_download_only_when_relevant() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    backend(dir.path(), "exit 1");
    for (extra, hinted) in [
        (&["--watermarks", "invisible"][..], true),
        (
            &["--watermarks", "all", "--allow-model-download"][..],
            false,
        ),
        (&["--watermarks", "visible"][..], false),
    ] {
        let mut args = vec!["input.png", "--wmr", "./fake backend.sh"];
        args.extend(extra);
        let result = cli(dir.path(), &args);
        assert!(!result.status.success());
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains("did not complete"), "{stderr}");
        assert_eq!(
            stderr.contains("--allow-model-download"),
            hinted,
            "{stderr}"
        );
    }
}

#[test]
fn visible_only_no_detection_saves_a_metadata_clean_png() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    backend(dir.path(), "exit 0");
    let result = cli(
        dir.path(),
        &[
            "input.png",
            "--watermarks",
            "visible",
            "--wmr",
            "./fake backend.sh",
        ],
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let output = fs::read(dir.path().join("input.cleaned.png")).unwrap();
    assert_eq!(
        image::load_from_memory(&output).unwrap().to_rgb8(),
        image::load_from_memory(&tagged_png()).unwrap().to_rgb8()
    );
}

#[test]
fn visible_only_no_detection_respects_the_size_limit() {
    use ai_image_marker_stripper::{
        Options, strip,
        watermarks::{self, Mode, Settings},
    };
    let dir = tempfile::tempdir().unwrap();
    backend(dir.path(), "exit 0");
    let input = strip(&image(image::ImageFormat::Png), Options::default()).unwrap();
    let error = watermarks::process(
        &input,
        Settings {
            mode: Mode::Visible,
            executable: &dir.path().join("fake backend.sh"),
            allow_download: false,
            strength: 0.1,
            timeout: std::time::Duration::from_secs(10),
            byte_limit: 10,
            options: Options::default(),
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("exceeds size limit"), "{error}");
}

#[test]
fn pixel_modes_refuse_transparency_high_depth_and_animation() {
    let dir = tempfile::tempdir().unwrap();
    let rgba = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2,
        2,
        image::Rgba([12, 34, 56, 78]),
    ));
    let gray16 = image::DynamicImage::ImageLuma16(image::ImageBuffer::from_pixel(
        2,
        2,
        image::Luma([200u16]),
    ));
    for (image, reason) in [(rgba, "transparent pixels"), (gray16, "8-bit")] {
        let mut out = Cursor::new(vec![]);
        image.write_to(&mut out, image::ImageFormat::Png).unwrap();
        fs::write(dir.path().join("input.png"), out.into_inner()).unwrap();
        let result = cli(
            dir.path(),
            &["input.png", "--watermarks", "all", "--dry-run"],
        );
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(reason));
    }
    let png = image(image::ImageFormat::Png);
    let apng = [
        png[..33].to_vec(),
        png_chunk(b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]),
        png[33..].to_vec(),
    ]
    .concat();
    fs::write(dir.path().join("input.png"), apng).unwrap();
    let result = cli(
        dir.path(),
        &["input.png", "--watermarks", "all", "--dry-run"],
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("still images"));
}

#[test]
fn opaque_alpha_is_removed_before_the_backend_runs() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    backend(
        dir.path(),
        &format!(r#"cp "$2" "$(dirname "$0")/received.png"{COPY_OUTPUT}"#),
    );
    // Many generators save fully opaque images as RGBA.
    let rgba = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        3,
        2,
        image::Rgba([12, 34, 56, 255]),
    ));
    let mut out = Cursor::new(vec![]);
    rgba.write_to(&mut out, image::ImageFormat::Png).unwrap();
    fs::write(dir.path().join("opaque.png"), out.into_inner()).unwrap();
    let result = cli(
        dir.path(),
        &[
            "opaque.png",
            "--watermarks",
            "visible",
            "--wmr",
            "./fake backend.sh",
        ],
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let received = image::open(dir.path().join("received.png")).unwrap();
    assert_eq!(received.color(), image::ColorType::Rgb8);
    assert_eq!(
        received.to_rgb8().get_pixel(0, 0),
        &image::Rgb([12, 34, 56])
    );
    assert!(dir.path().join("opaque.cleaned.png").exists());
}

#[test]
fn pixel_modes_reject_in_place_non_png_names_and_changed_dimensions() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    for extra in [vec!["--in-place"], vec!["--output", "wrong.jpg"]] {
        let mut arguments = vec!["input.png", "--watermarks", "all"];
        arguments.extend(extra);
        assert!(!cli(dir.path(), &arguments).status.success());
    }
    backend(dir.path(), COPY_OUTPUT);
    let wrong_size = image::DynamicImage::ImageRgb8(image::RgbImage::new(4, 4));
    let mut out = Cursor::new(vec![]);
    wrong_size
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    fs::write(dir.path().join("returned.png"), out.into_inner()).unwrap();
    let result = cli(
        dir.path(),
        &[
            "input.png",
            "--watermarks",
            "all",
            "--wmr",
            "./fake backend.sh",
        ],
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("dimensions"));
    assert!(!dir.path().join("input.cleaned.png").exists());
}

#[test]
fn reconstruction_timeout_and_strength_validation() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    backend(dir.path(), "exec sleep 10");
    let result = cli(
        dir.path(),
        &[
            "input.png",
            "--watermarks",
            "all",
            "--wmr",
            "./fake backend.sh",
            "--backend-timeout-secs",
            "1",
        ],
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("timeout"));
    assert!(!dir.path().join("input.cleaned.png").exists());
    for strength in ["NaN", "inf", "0", "1"] {
        assert!(
            !cli(dir.path(), &["input.png", "--regen-strength", strength])
                .status
                .success()
        );
    }
}
