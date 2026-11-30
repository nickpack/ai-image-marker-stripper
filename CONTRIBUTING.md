# Contributing

## Building and testing

Install a current stable [Rust](https://www.rust-lang.org/tools/install) toolchain, then:

```sh
cargo build --release --locked      # binary at target/release/ai-image-marker-stripper
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

Tests create all their images and metadata fixtures locally; no private images or generator accounts are needed. They compare decoded pixels for real PNG, JPEG and WebP images and cover animation, colour profiles, multi-scan JPEGs, malformed and truncated data, idempotence, overwrite protection and batch failures. Unit tests live under `tests/unit/` and are included into the modules they test.

The pixel-watermark tests use a fake `wmr` shell script to check process arguments, the download opt-in, metadata scrubbing, output validation, timeouts and failure handling. They do not run the real `wmr` engine or measure watermark removal. These tests and the symbolic-link tests are Unix-only.

### Manual checks against the real `wmr`

The automated tests never run the real backend, so check it by hand when changing the adapter or supporting a new `wmr` version. Last checked with `wmr` 1.17.1 on macOS (Apple Silicon):

- Every flag the adapter passes exists in `wmr remove --help` and `wmr synthid --help`, with the same 0.02–0.15 strength range.
- `--watermarks visible` removed the logo from the backend's `896x1200-test4-gemini36.png` sample and produced a valid RGB PNG with the original dimensions.
- `--watermarks visible` on an image with no logo saved a metadata-clean copy.
- `--watermarks invisible` without the model cached failed cleanly, suggesting `--allow-model-download`, and saved nothing.
- **Not yet checked:** regeneration end to end (`invisible` or `all` with the SDXL model downloaded), and any run on Windows or Linux.

## API documentation

Every public library item must be documented (`missing_docs` is enabled), and CI treats documentation warnings as errors:

```sh
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --open
```

[docs.rs](https://docs.rs/ai-image-marker-stripper) builds and hosts the documentation automatically for each version published to crates.io.

## Coverage

CI requires **100% line and function coverage** of everything in `src/`, with no exclusions other than test code under `tests/`:

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --version 0.8.7 --locked
cargo coverage

# Browsable report from the same run
cargo llvm-cov report --html --ignore-filename-regex '/tests/'
```

This is line and function coverage only. Region coverage is reported but not enforced, and branch coverage is not enabled. Dependencies and the external `wmr` backend are outside its scope.

## Continuous integration

`.github/workflows/ci.yml` runs on every push and pull request:

- **Linux and macOS:** formatting, Clippy, the documentation check and the coverage gate. Coverage reports are uploaded as workflow artifacts.
- **Windows:** Clippy and the test suite.
- **Minimum Rust version:** the test suite on Rust 1.88, the `rust-version` in `Cargo.toml`. Raise both together when a dependency or new language feature requires it.

## Releasing

Releases are built by `.github/workflows/release.yml`.

1. Update `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` picks up the change, and commit both.
2. Tag the commit with the same version prefixed by `v`, and push the tag:

   ```sh
   git tag v0.1.0
   git push origin v0.1.0
   ```

The workflow then:

1. checks that the tag matches the `Cargo.toml` version;
2. runs the tests on macOS, Linux (x64 and Arm64) and Windows;
3. builds a universal (Apple Silicon and Intel) macOS binary, static x64 and Arm64 Linux binaries, and an x64 Windows binary, and packages each with the README and licence;
4. publishes a GitHub release with automatically generated notes, all four packages and a `SHA256SUMS.txt`;
5. publishes the crate to crates.io.

Tags containing a hyphen, such as `v0.2.0-rc.1`, are published as pre-releases, which the README's "latest" download links skip. On crates.io they become pre-release versions, which Cargo only installs when asked for explicitly.

To test packaging without publishing, run the **Release** workflow manually from the Actions tab. It builds all the packages and attaches them to the workflow run as artifacts.

Package filenames contain no version number, so the README's download links always point at the latest release. Keep them in sync if you rename the packages.

The macOS binary is ad-hoc signed but not notarized, so browser downloads need the one-time step described in the README. Notarizing would need an Apple Developer ID certificate stored as repository secrets.

The Linux binaries target musl so they are fully static and run on any distribution; the workflow fails if one turns out dynamically linked. Arm64 is built on GitHub's native Arm runners rather than cross-compiled.

The Windows binary links the C runtime statically (see `.cargo/config.toml`), so users don't need the Visual C++ redistributable.

### crates.io

The workflow publishes using [trusted publishing](https://crates.io/docs/trusted-publishing), so no API token is stored in the repository. Trusted publishing can only be set up for a crate that already exists, so the first release is published by hand:

1. Check the package builds and its tests pass from the packaged files:

   ```sh
   cargo publish --dry-run
   ```

2. Log in with a crates.io API token and publish:

   ```sh
   cargo login
   cargo publish
   ```

3. On crates.io, open the crate's **Settings → Trusted Publishing** and add a GitHub publisher with owner `nickpack`, repository `ai-image-marker-stripper` and workflow `release.yml`. You can then revoke the API token.

For that first version, push the tag *after* publishing by hand, and expect the workflow's `crates-io` job to fail because the version already exists. The GitHub release is created before that job runs, so it is unaffected. From the next version on, the workflow publishes everything.

A crates.io version can never be overwritten or deleted, only yanked, so make sure the tag is right before pushing it. The package contents are set by `include` in `Cargo.toml`.

## References

- [PNG specification](https://www.w3.org/TR/png-3/)
- [WebP container specification](https://developers.google.com/speed/webp/docs/riff_container)
- [C2PA specification](https://spec.c2pa.org/specifications/specifications/2.5/specs/C2PA_Specification.html)
