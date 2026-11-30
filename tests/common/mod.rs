// Copyright (c) 2026 Nikki James Pack
// SPDX-License-Identifier: MIT

#![allow(dead_code)]
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use std::io::Cursor;

pub fn image(format: ImageFormat) -> Vec<u8> {
    let pixels = RgbImage::from_fn(3, 2, |x, y| Rgb([(x * 80) as u8, (y * 100) as u8, 120]));
    let mut out = Cursor::new(vec![]);
    DynamicImage::ImageRgb8(pixels)
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

pub fn png_chunk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = (payload.len() as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(payload);
    out.extend(crc32fast::hash(&out[4..]).to_be_bytes());
    out
}

pub fn tagged_png() -> Vec<u8> {
    let plain = image(ImageFormat::Png);
    let mut out = plain[..33].to_vec();
    for kind in [b"tEXt", b"iTXt", b"zTXt", b"eXIf", b"caBX", b"prIv"] {
        out.extend(png_chunk(kind, b"parameters\0AI prompt and provenance"));
    }
    out.extend(&plain[33..]);
    out.extend(b"appended private metadata");
    out
}

pub fn jpeg_segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0xff, marker];
    out.extend(((payload.len() + 2) as u16).to_be_bytes());
    out.extend(payload);
    out
}

pub fn riff_chunk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend((payload.len() as u32).to_le_bytes());
    out.extend(payload);
    if !payload.len().is_multiple_of(2) {
        out.push(0);
    }
    out
}

pub fn riff(chunks: &[u8]) -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    out.extend(((chunks.len() + 4) as u32).to_le_bytes());
    out.extend(b"WEBP");
    out.extend(chunks);
    out
}
