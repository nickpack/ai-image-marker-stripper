// Copyright (c) 2026 Nikki James Pack
// SPDX-License-Identifier: MIT

mod common;
use common::*;
use std::{
    fs,
    process::{Command, Output},
};

fn cli(dir: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ai-image-marker-stripper"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn default_copy_dry_run_and_overwrite_protection() {
    let dir = tempfile::tempdir().unwrap();
    let input = tagged_png();
    fs::write(dir.path().join("input.png"), &input).unwrap();
    assert!(
        cli(dir.path(), &["input.png", "--dry-run"])
            .status
            .success()
    );
    assert!(!dir.path().join("input.cleaned.png").exists());
    assert!(cli(dir.path(), &["input.png"]).status.success());
    let clean = fs::read(dir.path().join("input.cleaned.png")).unwrap();
    assert_eq!(fs::read(dir.path().join("input.png")).unwrap(), input);
    assert!(!cli(dir.path(), &["input.png"]).status.success());
    assert!(cli(dir.path(), &["input.png", "--force"]).status.success());
    assert!(
        cli(dir.path(), &["input.png", "--in-place"])
            .status
            .success()
    );
    assert_eq!(fs::read(dir.path().join("input.png")).unwrap(), clean);
}

#[test]
fn invalid_in_place_file_is_untouched_and_batch_continues() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("bad.png"), b"not an image").unwrap();
    fs::write(dir.path().join("good.png"), tagged_png()).unwrap();
    let result = cli(dir.path(), &["bad.png", "good.png", "--in-place"]);
    assert!(!result.status.success());
    assert_eq!(
        fs::read(dir.path().join("bad.png")).unwrap(),
        b"not an image"
    );
    assert!(
        ai_image_marker_stripper::strip(
            &fs::read(dir.path().join("good.png")).unwrap(),
            Default::default()
        )
        .unwrap()
        .removed
        .is_empty()
    );
    assert!(String::from_utf8_lossy(&result.stderr).contains("unsupported image"));
}

#[test]
fn preflight_rejects_output_collisions_and_source_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    for sub in ["a", "b", "out"] {
        fs::create_dir(dir.path().join(sub)).unwrap();
    }
    for file in ["a/image.png", "b/image.png"] {
        fs::write(dir.path().join(file), tagged_png()).unwrap();
    }
    assert!(
        !cli(
            dir.path(),
            &["a/image.png", "b/image.png", "--output-dir", "out"]
        )
        .status
        .success()
    );
    assert!(!dir.path().join("out/image.png").exists());
    assert!(
        !cli(
            dir.path(),
            &["a/image.png", "--output", "a/image.png", "--force"]
        )
        .status
        .success()
    );
    assert!(
        !cli(
            dir.path(),
            &["a/image.png", "b/image.png", "--output", "out.png"]
        )
        .status
        .success()
    );
    assert!(
        cli(dir.path(), &["a/image.png", "--output-dir", "out"])
            .status
            .success()
    );
    assert!(dir.path().join("out/image.png").exists());
}

#[test]
fn contents_determine_format_and_limits_are_enforced() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("renamed.bin"), tagged_png()).unwrap();
    assert!(cli(dir.path(), &["renamed.bin"]).status.success());
    fs::write(dir.path().join("large.png"), vec![0; 1024 * 1024 + 1]).unwrap();
    let result = cli(dir.path(), &["large.png", "--max-size-mib", "1"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("exceeds"));
    assert!(!dir.path().join("large.cleaned.png").exists());
}

#[test]
fn extensionless_clean_files_and_invalid_destinations() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("image"), image(image::ImageFormat::Png)).unwrap();
    let result = cli(dir.path(), &["image"]);
    assert!(result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("Removed: none"));
    assert!(dir.path().join("image.cleaned").exists());
    assert!(!cli(dir.path(), &["missing.png"]).status.success());
    assert!(
        !cli(dir.path(), &["image", "--output", "missing/out.png"])
            .status
            .success()
    );
    assert!(
        !cli(dir.path(), &["image", "--output-dir", "missing"])
            .status
            .success()
    );
    assert!(
        !cli(dir.path(), &["image", "--output", ".", "--force"])
            .status
            .success()
    );
}

#[test]
fn directories_are_not_accepted_as_inputs() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("folder.png")).unwrap();
    let result = cli(dir.path(), &["folder.png"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("regular file"));
}

#[cfg(unix)]
#[test]
fn in_place_refuses_symlinks_and_preserves_permissions() {
    use std::{
        ffi::OsStr,
        os::unix::fs::{PermissionsExt, symlink},
    };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("input.png");
    fs::write(&source, tagged_png()).unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o640)).unwrap();
    symlink("input.png", dir.path().join("link.png")).unwrap();
    assert!(
        !cli(dir.path(), &["link.png", "--in-place"])
            .status
            .success()
    );
    assert!(
        cli(dir.path(), &["input.png", "--in-place"])
            .status
            .success()
    );
    assert_eq!(
        fs::metadata(&source).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert_eq!(
        fs::read_link(dir.path().join("link.png"))
            .unwrap()
            .as_os_str(),
        OsStr::new("input.png")
    );
}
