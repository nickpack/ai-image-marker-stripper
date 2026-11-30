# ai-image-marker-stripper

A command-line tool that removes descriptive metadata and embedded AI provenance (EXIF, XMP, C2PA Content Credentials, generator prompts and more) from **PNG/APNG, JPEG and WebP** images. Image data is copied unchanged, so the cleaned image has exactly the same pixels as the original.

It can optionally pass images through a separately installed backend that attempts to remove visible Gemini logos and disrupt invisible pixel watermarks such as SynthID.

**There is no guarantee of removing every AI identifier.** Metadata removal leaves pixel watermarks untouched, and pixel-watermark processing is reported as `UNVERIFIED`: running it is not evidence that a particular detector will stop recognising a watermark.

- [Installation](#installation)
- [Usage](#usage)
- [Pixel-watermark processing](#pixel-watermark-processing)
- [What gets removed](#what-gets-removed)
- [Limits and behaviour](#limits-and-behaviour)
- [Using it as a Rust library](#using-it-as-a-rust-library)
- [Responsible use](#responsible-use)

## Installation

Download the latest version from the [Releases page](https://github.com/nickpack/ai-image-marker-stripper/releases/latest), or use the commands below. Each download contains a single program file plus this README and the licence; there is nothing else to install.

| Platform | Download |
| --- | --- |
| macOS (Apple Silicon and Intel) | `ai-image-marker-stripper-macos-universal.tar.gz` |
| Linux (x64, any distribution) | `ai-image-marker-stripper-linux-x86_64.tar.gz` |
| Linux (Arm64, any distribution) | `ai-image-marker-stripper-linux-aarch64.tar.gz` |
| Windows (x64; also runs on Arm under emulation) | `ai-image-marker-stripper-windows-x86_64.zip` |

### macOS

In Terminal:

```sh
curl -L https://github.com/nickpack/ai-image-marker-stripper/releases/latest/download/ai-image-marker-stripper-macos-universal.tar.gz | tar -xz
sudo mkdir -p /usr/local/bin
sudo mv ai-image-marker-stripper/ai-image-marker-stripper /usr/local/bin/
rm -r ai-image-marker-stripper
```

If you downloaded the archive with a web browser instead, macOS will refuse to run the program the first time because it isn't notarized by Apple. After extracting it, clear the download flag:

```sh
xattr -d com.apple.quarantine ai-image-marker-stripper
```

Alternatively, try to run it once, then choose **Open Anyway** in **System Settings → Privacy & Security**.

### Linux

The Linux binaries are statically linked, so they work on any distribution without extra libraries. This picks the right one for your machine:

```sh
curl -L "https://github.com/nickpack/ai-image-marker-stripper/releases/latest/download/ai-image-marker-stripper-linux-$(uname -m).tar.gz" | tar -xz
sudo install ai-image-marker-stripper/ai-image-marker-stripper /usr/local/bin/
rm -r ai-image-marker-stripper
```

To install without `sudo`, copy the binary to `~/.local/bin` instead and make sure that folder is on your `PATH`.

### Windows

In PowerShell:

```powershell
$zip = "$env:TEMP\ai-image-marker-stripper.zip"
Invoke-WebRequest https://github.com/nickpack/ai-image-marker-stripper/releases/latest/download/ai-image-marker-stripper-windows-x86_64.zip -OutFile $zip
Expand-Archive $zip -DestinationPath "$env:LOCALAPPDATA\Programs" -Force
$dir = "$env:LOCALAPPDATA\Programs\ai-image-marker-stripper"
$path = [Environment]::GetEnvironmentVariable("Path", "User")
if (-not ($path -split ";" -contains $dir)) {
    [Environment]::SetEnvironmentVariable("Path", "$path;$dir", "User")
}
```

Then open a new terminal window so the updated `PATH` takes effect.

If you downloaded the zip with a web browser and Windows warns about or blocks the program, unblock it with `Unblock-File "$env:LOCALAPPDATA\Programs\ai-image-marker-stripper\ai-image-marker-stripper.exe"`.

### With Cargo (any platform)

If you have [Rust](https://www.rust-lang.org/tools/install) 1.88 or later, you can build and install it from [crates.io](https://crates.io/crates/ai-image-marker-stripper) instead. This also works on platforms without a prebuilt download:

```sh
cargo install ai-image-marker-stripper --locked
```

To install the latest unreleased version from GitHub, use `cargo install --git https://github.com/nickpack/ai-image-marker-stripper --locked`.

### Check it works

```sh
ai-image-marker-stripper --version
```

Each release also includes `SHA256SUMS.txt`. To verify a download, compare its checksum with `shasum -a 256 <file>` on macOS, `sha256sum <file>` on Linux or `Get-FileHash <file>` in PowerShell.

### Updating and uninstalling

To update, repeat the installation steps; the new version replaces the old one. If you installed with Cargo, uninstall with `cargo uninstall ai-image-marker-stripper`. Otherwise, to uninstall, delete `/usr/local/bin/ai-image-marker-stripper` on macOS and Linux, or the `%LOCALAPPDATA%\Programs\ai-image-marker-stripper` folder on Windows (and remove it from your `PATH` under **Settings → System → About → Advanced system settings → Environment Variables**).

## Usage

```sh
ai-image-marker-stripper photo.png
```

```text
Wrote: photo.png -> photo.cleaned.png [PNG; 136 -> 73 bytes]
  Removed: tEXt, caBX, eXIf
```

This writes a cleaned copy, `photo.cleaned.png`, next to the original and lists what was removed. The original is left untouched, and existing files are never overwritten unless you ask. The image format is detected from the file contents, so a misnamed file is still handled correctly.

Common tasks:

```sh
# Preview what would be removed, without writing anything
ai-image-marker-stripper photo.png --dry-run

# Choose the output filename
ai-image-marker-stripper photo.jpg --output clean.jpg

# Clean several images into an existing folder, keeping their names
ai-image-marker-stripper photo1.png photo2.jpg photo3.webp --output-dir cleaned

# Also remove colour profiles (may change displayed colours)
ai-image-marker-stripper photo.webp --strip-color-profile

# Replace the original file instead of writing a copy
ai-image-marker-stripper photo.png --in-place

# Allow overwriting an existing output file
ai-image-marker-stripper photo.png --force
```

**Cleaning many files.** On macOS and Linux, use your shell's wildcards: `ai-image-marker-stripper *.png *.jpg --output-dir cleaned`. PowerShell does not expand wildcards for programs, so on Windows pass the file list explicitly:

```powershell
ai-image-marker-stripper (Get-ChildItem *.png, *.jpg).FullName --output-dir cleaned
```

Folders are not searched recursively. Put `--` before any filename that begins with a hyphen.

### Options

| Option | Description |
| --- | --- |
| `-o`, `--output <FILE>` | Output path. Only valid with a single input. |
| `--output-dir <DIR>` | Write cleaned copies into this existing folder, keeping the source filenames. |
| `--in-place` | Replace each input file. The original is only replaced once the cleaned file has been fully written. |
| `-f`, `--force` | Allow overwriting existing output files. |
| `-n`, `--dry-run` | Check the files and report what would be removed, without writing anything. |
| `--strip-color-profile` | Also remove ICC colour profiles. |
| `--max-size-mib <N>` | Refuse files larger than this many MiB (1–4096, default 512). |
| `--watermarks <MODE>` | Pixel-watermark processing: `none` (default), `visible`, `invisible` or `all`. See below. |
| `--wmr <PATH>` | Location of the `wmr` backend (default: `wmr` on your `PATH`). |
| `--allow-model-download` | Let the backend download its model weights (several GB) on first use. |
| `--regen-strength <N>` | Strength of invisible-watermark processing, 0.02–0.15 (default 0.10). |
| `--backend-timeout-secs <N>` | Stop the backend after this many seconds (default 1800). |

Run `ai-image-marker-stripper --help` for the full reference.

When processing several files, all the output paths are checked before anything is written. If a file then fails to clean, the others are still processed, the error is reported, and the exit status is nonzero.

## Pixel-watermark processing

Some generators hide a watermark in the pixels themselves (for example Google's SynthID), and some add a visible logo. Removing metadata doesn't affect either. The `--watermarks` option hands the image to [`wmr`](https://github.com/froggeric/gemini-watermark-and-synthid-remover), a separate third-party tool, before removing metadata from its output.

| Mode | What it does |
| --- | --- |
| `none` | Metadata removal only (the default). Pixels are unchanged. |
| `visible` | Removes known visible Gemini logos. Fast; no model download needed. |
| `invisible` | Attempts to disrupt invisible watermarks by regenerating the image with the SDXL model. Slow, and changes fine detail. |
| `all` | `visible` followed by `invisible`. |

`all` means both of the above operations, not that all watermark schemes are handled. None of these modes detects watermarks or identifies which generator made an image.

### Setting up the backend

1. Download `wmr` (a separate, MIT-licensed project) version 1.17.1 or later from its [releases page](https://github.com/froggeric/gemini-watermark-and-synthid-remover/releases) and extract it, keeping its files together.
2. Either put the `wmr` executable on your `PATH`, or pass its location with `--wmr`.
3. The `invisible` and `all` modes need the SDXL model weights (several GB). The first time, add `--allow-model-download` to let `wmr` download them; afterwards they are cached and processing runs entirely on your computer. No account with any AI service is needed.

```sh
# Check the image is suitable, without running the backend
ai-image-marker-stripper photo.jpg --watermarks all --dry-run

# Remove visible Gemini logos only
ai-image-marker-stripper photo.png --watermarks visible --wmr /path/to/wmr

# Both operations, downloading the model on first use
ai-image-marker-stripper photo.jpg --watermarks all --wmr /path/to/wmr --allow-model-download
```

### What to expect

- Output is always a **new PNG file** (for example `photo.cleaned.png`). `--in-place` and non-PNG output names are refused.
- Only still images with 8-bit colour, no transparent pixels and at most 40 megapixels are accepted. Animated, transparent and high-bit-depth images are refused rather than silently degraded. Images with an alpha channel that is fully opaque everywhere, as Gemini saves its PNGs, are accepted and the alpha channel is dropped.
- Regeneration can visibly alter texture, text, faces and other detail, and takes much longer than metadata removal. Higher `--regen-strength` values change more. The backend's option to copy original detail back is turned off, because doing so can also restore the watermark.
- Colour profiles may be lost.
- The backend's output is checked before saving: it must be a valid PNG with the original dimensions. If the backend fails, times out or produces invalid output, nothing is written.
- The backend's update check is disabled, and it only downloads models when you allow it; downloads and the model cache follow `wmr`'s own configuration. This tool never uploads images or contacts any vendor detection service.

### Effectiveness

This tool's automated tests check how it drives the backend, not whether watermarks are actually removed. The backend's authors report small-scale SynthID experiments; those are their claims, not measurements made by this project. If you want to evaluate effectiveness yourself, the [WAVES benchmark](https://wavesbench.github.io/) and the backend's [Gemini test images](https://github.com/froggeric/gemini-watermark-and-synthid-remover/tree/main/test-images) are public starting points, though benchmark watermarks differ from production SynthID.

For context: Gemini images carry SynthID; current OpenAI images can carry SynthID and C2PA; and the public SDXL pipeline adds its own separate watermark. This tool provides a general regeneration approach and Gemini-logo removal, not a validated remover for each vendor. See [Google SynthID](https://deepmind.google/models/synthid/), [OpenAI's provenance documentation](https://developers.openai.com/api/docs/guides/content-provenance) and the [SDXL watermarker source](https://github.com/huggingface/diffusers/blob/main/src/diffusers/pipelines/stable_diffusion_xl/watermark.py).

## What gets removed

Metadata is removed whether or not it relates to AI; the tool doesn't try to decide whether an image is AI-generated. It keeps an allowlist of the parts needed to display the image and removes everything else, so it also catches unknown or private metadata without needing a list of AI tools.

| Format | Removed | Kept |
| --- | --- | --- |
| PNG/APNG | Text (`tEXt`, `zTXt`, `iTXt`, including Stable Diffusion and ComfyUI prompts and workflows), EXIF (`eXIf`), C2PA (`caBX`), timestamps, physical resolution, and any other unrecognised optional chunk | Image data, palette, transparency, animation, colour and HDR information, ICC profile |
| JPEG | EXIF, XMP, IPTC, C2PA/JUMBF, comments, thumbnails and all other APP segments | Image data, the basic JFIF and Adobe colour headers, ICC profile |
| WebP | EXIF, XMP, C2PA and any other unrecognised chunk, including inside animation frames | Image and frame data, transparency, animation settings, ICC profile |

Any data appended after the end of the image is also removed. `--strip-color-profile` removes the ICC profile as well.

## Limits and behaviour

- **Metadata removal leaves pixel watermarks untouched**, and pixel-watermark processing is unverified. Neither can guarantee that an image is undetectable as AI-generated. Data hidden in the retained image structures could remain.
- **Orientation:** removing EXIF also removes the orientation flag, so photos that rely on it may appear rotated or mirrored. Pixels are not rotated.
- **Colour profiles** are kept by default because they affect how colours display. They can contain descriptive text; `--strip-color-profile` removes them, which may change displayed colours.
- **Content Credentials** (C2PA) are removed whether the image was AI-generated or photographed, and any signature no longer applies to the cleaned copy.
- **Other formats** (GIF, TIFF, HEIC/HEIF, AVIF, SVG and so on) are rejected. File-system attributes, extended attributes and sidecar files (such as `.xmp` files) are not touched. Output files are new files, so their timestamps are not preserved.
- **Damaged images:** the file structure and PNG checksums are validated, but compressed image data is not fully decoded, so a damaged image may still fail to open in a viewer.
- **Memory and network:** each file and its cleaned copy are held in memory. Metadata removal never uses the network or runs other programs.
- **Safe writes:** output is written to a temporary file and only moved into place when complete. `--in-place` keeps the original file's permissions and refuses to follow symbolic links. Output paths that point back at an input, or batches where two inputs would produce the same output name, are rejected before anything is written. An invalid input never replaces its original.

## Using it as a Rust library

The cleaning logic is also available as a Rust library on [crates.io](https://crates.io/crates/ai-image-marker-stripper):

```sh
cargo add ai-image-marker-stripper
```

```rust
use ai_image_marker_stripper::{Options, strip};

let input = std::fs::read("image.png")?;
let cleaned = strip(&input, Options::default())?;
println!("Removed: {:?}", cleaned.removed);
std::fs::write("image.cleaned.png", cleaned.bytes)?;
```

`strip` imposes no size limit, so check the size of untrusted input first. The optional `watermarks` module runs the same backend processing as the command line. See the [API documentation on docs.rs](https://docs.rs/ai-image-marker-stripper) for details.

## Responsible use

This tool is intended for privacy and metadata hygiene: for example, removing location data, device details, editing history or prompts before sharing an image, or reducing images to their pixels for archiving or testing.

Removing provenance information does not change where an image came from. Some laws, publishers and platforms require AI-generated or AI-edited images to be disclosed or labelled, and some prohibit removing provenance or watermarks. You are responsible for complying with any rules that apply to you and to the images you process. Don't use this tool to pass off AI-generated images as authentic in order to mislead people.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for building, testing and releasing.

## Licence

Copyright (c) 2026 Nikki James Pack. Licensed under the [MIT licence](LICENSE).
