// Copyright (c) 2026 Nikki James Pack
// SPDX-License-Identifier: MIT

use super::*;

#[test]
fn invalid_paths_and_strengths_return_errors() {
    let args = Args::try_parse_from(["ai-image-marker-stripper", "input.png"]).unwrap();
    assert!(destination(Path::new("/"), &args).is_err());
    let output_args =
        Args::try_parse_from(["ai-image-marker-stripper", "input.png", "--output-dir", "."])
            .unwrap();
    assert!(destination(Path::new("/"), &output_args).is_err());
    assert!(absolute_target(Path::new("/")).is_err());
    assert!(parse_strength("not-a-number").is_err());
    assert_eq!(parse_strength("0.02").unwrap(), 0.02);
    assert_eq!(parse_strength("0.15").unwrap(), 0.15);
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.png");
    assert!(process(&missing, &dir.path().join("out.png"), &args).is_err());
}
