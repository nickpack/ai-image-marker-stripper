// Copyright (c) 2026 Nikki James Pack
// SPDX-License-Identifier: MIT

mod common;
use ai_image_marker_stripper::{Options, strip};
use common::*;
use image::{AnimationDecoder, ImageFormat};
use std::io::Cursor;

fn clean(input: &[u8]) -> ai_image_marker_stripper::Cleaned {
    strip(input, Options::default()).unwrap()
}

fn same_pixels(before: &[u8], after: &[u8]) {
    assert_eq!(
        image::load_from_memory(before).unwrap().to_rgba8(),
        image::load_from_memory(after).unwrap().to_rgba8()
    );
}

#[test]
fn png_removes_text_exif_c2pa_unknown_ancillary_and_trailers() {
    let tagged = tagged_png();
    let result = clean(&tagged);
    assert_eq!(
        result.removed,
        [
            "tEXt",
            "iTXt",
            "zTXt",
            "eXIf",
            "caBX",
            "prIv",
            "trailing data"
        ]
    );
    same_pixels(&image(ImageFormat::Png), &result.bytes);
    assert_eq!(result.bytes, image(ImageFormat::Png));
}

#[test]
fn jpeg_removes_every_app_metadata_family_and_comments() {
    let plain = image(ImageFormat::Jpeg);
    let mut tagged = plain[..2].to_vec();
    for code in 0xe0..=0xef {
        tagged.extend(jpeg_segment(code, b"AI metadata"));
    }
    tagged.extend(jpeg_segment(0xfe, b"prompt"));
    tagged.extend(&plain[2..]);
    tagged.extend(b"secret trailer");
    let result = clean(&tagged);
    assert_eq!(result.removed.len(), 18);
    assert_eq!(result.bytes, plain);
    same_pixels(&tagged, &result.bytes);
}

#[test]
fn jpeg_preserves_scans_stuffing_restarts_and_metadata_between_scans() {
    // Multiple scans, as used by progressive JPEG.
    let mut input = b"\xff\xd8".to_vec();
    let sos = jpeg_segment(0xda, &[1, 1, 0, 0, 63, 0]);
    let entropy = b"\x31\xff\x00\x42\xff\xd0\x43\xff\xff\xd1";
    input.extend(&sos);
    input.extend(entropy);
    input.extend(jpeg_segment(0xeb, b"JUMBF C2PA"));
    input.extend(jpeg_segment(0xfe, b"AI prompt"));
    input.extend(&sos);
    input.extend(entropy);
    input.extend(b"\xff\xd9");
    let result = clean(&input);
    let mut expected = b"\xff\xd8".to_vec();
    expected.extend(&sos);
    expected.extend(entropy);
    expected.extend(&sos);
    expected.extend(entropy);
    expected.extend(b"\xff\xd9");
    assert_eq!(result.bytes, expected);
    assert_eq!(result.removed, ["APP11", "COM"]);
}

#[test]
fn jpeg_preserves_tem_and_resumes_entropy_after_dnl() {
    let mut input = b"\xff\xd8\xff\x01".to_vec();
    input.extend(jpeg_segment(0xda, &[1, 1, 0, 0, 63, 0]));
    input.extend(b"\x12\xff\x00\x34");
    input.extend(jpeg_segment(0xdc, &[0, 2]));
    input.extend(b"\x56\xff\xd9");
    assert_eq!(clean(&input).bytes, input);
}

#[test]
fn jpeg_drops_jfif_thumbnail_but_keeps_color_transform() {
    let plain = image(ImageFormat::Jpeg);
    let mut input = plain[..2].to_vec();
    let mut jfif = b"JFIF\0\x01\x02\0\0\x01\0\x01\x01\x01".to_vec();
    jfif.extend(b"RGB");
    input.extend(jpeg_segment(0xe0, &jfif));
    let adobe = jpeg_segment(0xee, b"Adobe\0\x64\0\0\0\0\x01");
    input.extend(&adobe);
    input.extend(&plain[2..]);
    let result = clean(&input);
    assert_eq!(result.removed, ["APP0 JFIF thumbnail/extra data"]);
    assert!(result.bytes.windows(adobe.len()).any(|w| w == adobe));
    assert!(!result.bytes.windows(3).any(|w| w == b"RGB"));
}

#[test]
fn webp_removes_metadata_repairs_flags_and_riff_size() {
    let plain = image(ImageFormat::WebP);
    let mut chunks = riff_chunk(b"VP8X", &[0x0c, 0, 0, 0, 2, 0, 0, 1, 0, 0]);
    chunks.extend(&plain[12..]);
    for kind in [b"EXIF", b"XMP ", b"C2PA", b"junk"] {
        chunks.extend(riff_chunk(kind, b"AI metadata"));
    }
    let mut input = riff(&chunks);
    input.extend(b"trailing credentials");
    let result = clean(&input);
    assert_eq!(
        result.removed,
        ["EXIF", "XMP ", "C2PA", "junk", "trailing data"]
    );
    assert_eq!(result.bytes[20], 0);
    assert_eq!(
        u32::from_le_bytes(result.bytes[4..8].try_into().unwrap()) as usize + 8,
        result.bytes.len()
    );
    same_pixels(&plain, &result.bytes);
}

#[test]
fn color_profiles_are_optional_for_each_format() {
    for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
        let plain = image(format);
        let tagged = match format {
            ImageFormat::Png => [
                plain[..33].to_vec(),
                png_chunk(b"iCCP", b"profile\0\0opaque compressed profile"),
                plain[33..].to_vec(),
            ]
            .concat(),
            ImageFormat::Jpeg => [
                plain[..2].to_vec(),
                jpeg_segment(0xe2, b"ICC_PROFILE\0\x01\x01opaque profile"),
                plain[2..].to_vec(),
            ]
            .concat(),
            ImageFormat::WebP => riff(
                &[
                    riff_chunk(b"VP8X", &[0x20, 0, 0, 0, 2, 0, 0, 1, 0, 0]),
                    riff_chunk(b"ICCP", b"opaque profile"),
                    plain[12..].to_vec(),
                ]
                .concat(),
            ),
            _ => unreachable!(),
        };
        assert!(clean(&tagged).removed.is_empty());
        let stripped = strip(
            &tagged,
            Options {
                strip_color_profile: true,
            },
        )
        .unwrap();
        assert_eq!(stripped.removed.len(), 1);
        assert!(!stripped.bytes.windows(6).any(|w| w == b"opaque"));
        if format == ImageFormat::WebP {
            assert_eq!(stripped.bytes[20] & 0x20, 0);
        }
    }
}

#[test]
fn animated_webp_keeps_frames_and_strips_nested_unknown_chunks() {
    let plain = image(ImageFormat::WebP);
    let mut frame_header = [0u8; 16];
    frame_header[6] = 2; // width - 1
    frame_header[9] = 1; // height - 1
    frame_header[12] = 100; // duration
    frame_header[15] = 2; // replace the canvas without alpha blending
    let frame = [frame_header.to_vec(), plain[12..].to_vec()].concat();
    let tagged_frame = [
        frame.clone(),
        riff_chunk(b"XMP ", b"private frame metadata"),
    ]
    .concat();
    let header = riff_chunk(b"VP8X", &[0x02, 0, 0, 0, 2, 0, 0, 1, 0, 0]);
    let anim = riff_chunk(b"ANIM", &[0; 6]);
    let original = riff(&[header.clone(), anim.clone(), riff_chunk(b"ANMF", &frame)].concat());
    let tagged = riff(&[header, anim, riff_chunk(b"ANMF", &tagged_frame)].concat());
    let result = clean(&tagged);
    assert_eq!(result.removed, ["ANMF/XMP "]);
    assert_eq!(result.bytes, original);
    let frames = image::codecs::webp::WebPDecoder::new(Cursor::new(&result.bytes))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(
        frames[0].buffer(),
        &image::load_from_memory(&plain).unwrap().to_rgba8()
    );
}

#[test]
fn apng_preserves_animation_chunks_and_transparency() {
    let plain = image(ImageFormat::Png);
    let mut control = vec![];
    control.extend(0u32.to_be_bytes()); // sequence
    control.extend(3u32.to_be_bytes());
    control.extend(2u32.to_be_bytes());
    control.extend([0; 8]); // offsets
    control.extend([0, 1, 0, 10, 0, 0]); // delay and blend/dispose
    let original = [
        plain[..33].to_vec(),
        png_chunk(b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]),
        png_chunk(b"fcTL", &control),
        plain[33..].to_vec(),
    ]
    .concat();
    let tagged = [
        original[..33].to_vec(),
        png_chunk(b"tEXt", b"prompt\0AI"),
        original[33..].to_vec(),
    ]
    .concat();
    let result = clean(&tagged);
    assert_eq!(result.bytes, original);
    let frames = image::codecs::png::PngDecoder::new(Cursor::new(&result.bytes))
        .unwrap()
        .apng()
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(
        frames[0].buffer(),
        &image::load_from_memory(&plain).unwrap().to_rgba8()
    );
    let transparent = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2,
        2,
        image::Rgba([12, 34, 56, 78]),
    ));
    for format in [ImageFormat::Png, ImageFormat::WebP] {
        let mut encoded = Cursor::new(vec![]);
        transparent.write_to(&mut encoded, format).unwrap();
        same_pixels(encoded.get_ref(), &clean(encoded.get_ref()).bytes);
    }
}

#[test]
fn cleaning_is_idempotent() {
    for input in [
        tagged_png(),
        image(ImageFormat::Jpeg),
        image(ImageFormat::WebP),
    ] {
        let once = clean(&input);
        let twice = clean(&once.bytes);
        assert_eq!(once.bytes, twice.bytes);
        assert!(twice.removed.is_empty());
    }
}

#[test]
fn malformed_containers_are_rejected() {
    let mut bad_crc = image(ImageFormat::Png);
    bad_crc[20] ^= 1;
    assert!(
        strip(&bad_crc, Options::default())
            .unwrap_err()
            .to_string()
            .contains("CRC")
    );
    let plain = image(ImageFormat::Png);
    let unknown_critical = [
        plain[..33].to_vec(),
        png_chunk(b"ABCD", b"data"),
        plain[33..].to_vec(),
    ]
    .concat();
    assert!(strip(&unknown_critical, Options::default()).is_err());
    for bytes in [
        b"GIF89a".as_slice(),
        b"\xff\xd8\xff\xe1\0\x01",
        b"\xff\xd8\xff\xd9",
        b"RIFF\xff\xff\xff\xffWEBP",
        b"\x89PNG\r\n\x1a\n",
    ] {
        assert!(strip(bytes, Options::default()).is_err());
    }
    let nested = riff(&riff_chunk(b"ANMF", &[0; 15]));
    assert!(strip(&nested, Options::default()).is_err());
    let no_header = [&plain[..8], &png_chunk(b"IDAT", b"data")[..]].concat();
    let error = strip(&no_header, Options::default()).unwrap_err();
    assert!(error.to_string().contains("13-byte IHDR"), "{error}");
    let error = strip(b"\xff\xd8\xff\xd8", Options::default()).unwrap_err();
    assert!(
        error.to_string().contains("unexpected JPEG marker FFD8"),
        "{error}"
    );
}

#[test]
fn truncated_inputs_and_mutations_never_panic() {
    for original in [
        tagged_png(),
        image(ImageFormat::Jpeg),
        image(ImageFormat::WebP),
    ] {
        for end in 0..original.len() {
            let _ = strip(&original[..end], Options::default());
        }
        for index in 0..original.len() {
            let mut mutated = original.clone();
            mutated[index] ^= 0xff;
            let _ = strip(&mutated, Options::default());
        }
    }
}

#[test]
fn formats_display_their_names() {
    use ai_image_marker_stripper::Format;
    let names = [Format::Png, Format::Jpeg, Format::WebP].map(|f| f.to_string());
    assert_eq!(names, ["PNG", "JPEG", "WebP"]);
}
