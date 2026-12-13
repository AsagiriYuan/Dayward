//! A member owns its thumbnail. Neither the source path nor image metadata enters the archive.
use crate::MemberIcon;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageFormat, ImageReader, RgbaImage, imageops};
use serde::{Deserialize, Serialize};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::{
    io::{Cursor, Read},
    path::Path,
};

const SIDE: u32 = 96;
const MAX_FILE: u64 = 8 * 1024 * 1024;
const BAD_IMAGE: &str = "无法读取图标，请选择有效的 PNG、JPG、WebP、BMP 或 ICO 文件。";

#[derive(Clone, Serialize, Deserialize)]
pub struct Platform {
    pub name: String,
    png: String,
}

// The ICO decoder accepts only RGBA PNGs. Decode embedded PNGs directly so
// opaque RGB and indexed icons work too. BMP-based ICOs use the normal decoder.
fn embedded_png(bytes: &[u8]) -> Option<&[u8]> {
    let header = bytes.strip_prefix(&[0, 0, 1, 0])?;
    let count = u16::from_le_bytes(header.get(..2)?.try_into().ok()?);
    header
        .get(2..)?
        .as_chunks::<16>()
        .0
        .iter()
        .take(count as usize)
        .filter_map(|entry| {
            let length = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
            let data = bytes.get(offset..offset.checked_add(length)?)?;
            if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
                return None;
            }
            let pixels = |size: u8| if size == 0 { 256 } else { u32::from(size) };
            Some((pixels(entry[0]) * pixels(entry[1]), data))
        })
        .max_by_key(|(area, _)| *area)
        .map(|(_, data)| data)
}

fn decode(bytes: &[u8], thumbnail: bool) -> Result<RgbaImage, &'static str> {
    let bytes = if thumbnail {
        bytes
    } else {
        embedded_png(bytes).unwrap_or(bytes)
    };
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| BAD_IMAGE)?;
    if thumbnail && reader.format() != Some(ImageFormat::Png) {
        return Err(BAD_IMAGE);
    }
    let (w, h) = reader.into_dimensions().map_err(|_| BAD_IMAGE)?;
    if thumbnail && (w, h) != (SIDE, SIDE) {
        return Err(BAD_IMAGE);
    }
    if w == 0 || h == 0 || w > 4096 || h > 4096 || u64::from(w) * u64::from(h) > 12_000_000 {
        return Err("图标尺寸过大或无效，请换用较小的图片。");
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| BAD_IMAGE)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(96 * 1024 * 1024);
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    let pixels = reader.decode().map_err(|_| BAD_IMAGE)?.into_rgba8();
    if !pixels.pixels().any(|pixel| pixel[3] > 0) {
        return Err("图标完全透明，请换一张图片。");
    }
    Ok(pixels)
}

fn badge(name: &str, png: &str, pixels: &RgbaImage) -> MemberIcon {
    MemberIcon {
        key: "custom".into(),
        title: name.into(),
        preset: name.into(),
        payload: png.into(),
        art: Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            pixels.as_raw(),
            SIDE,
            SIDE,
        )),
        ..Default::default()
    }
}

impl Platform {
    pub fn from_draft(name: &str, icon: &MemberIcon) -> Result<Self, &'static str> {
        let entry = Self {
            name: name.trim().to_owned(),
            png: icon.payload.to_string(),
        };
        entry.validate()?;
        Ok(entry)
    }
    fn validate(&self) -> Result<(), &'static str> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 32
            || self.name.chars().any(char::is_control)
        {
            return Err("请填写 1 至 32 个字符的平台名称。");
        }
        if self.png.is_empty() || self.png.len() > 64 * 1024 {
            return Err("请选择平台图标。");
        }
        Ok(())
    }
    pub fn badge(&self) -> Result<MemberIcon, &'static str> {
        self.validate()?;
        let bytes = STANDARD.decode(&self.png).map_err(|_| BAD_IMAGE)?;
        let pixels = decode(&bytes, true)?;
        Ok(badge(&self.name, &self.png, &pixels))
    }
}

pub(super) fn read(path: &Path) -> Result<MemberIcon, &'static str> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| BAD_IMAGE)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| BAD_IMAGE)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("图片超过 8 MB，请换用较小的文件。");
    }
    let mut image = decode(&bytes, false)?;
    let scale = SIDE as f64 / image.width().max(image.height()) as f64;
    let w = (image.width() as f64 * scale).round().max(1.) as u32;
    let h = (image.height() as f64 * scale).round().max(1.) as u32;
    // Filter premultiplied channels to avoid dark fringes around transparent logos.
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    let mut resized = imageops::resize(&image, w, h, imageops::FilterType::Lanczos3);
    for pixel in resized.pixels_mut() {
        let alpha = u16::from(pixel[3]).max(1);
        for channel in &mut pixel.0[..3] {
            *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
    let mut square = RgbaImage::new(SIDE, SIDE);
    imageops::overlay(
        &mut square,
        &resized,
        ((SIDE - w) / 2).into(),
        ((SIDE - h) / 2).into(),
    );
    // Bake an antialiased corner into opaque artwork so Slint never clips a jagged edge.
    for (x, y, p) in square.enumerate_pixels_mut() {
        let dx = (x.min(SIDE - 1 - x) as f32 - 19.5).min(0.);
        let dy = (y.min(SIDE - 1 - y) as f32 - 19.5).min(0.);
        p[3] = (p[3] as f32 * (20.5 - dx.hypot(dy)).clamp(0., 1.)).round() as u8;
    }
    if !square.pixels().any(|p| p[3] > 0) {
        return Err("图标没有可见内容。");
    }
    let mut png = Cursor::new(Vec::new());
    square
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|_| BAD_IMAGE)?;
    Ok(badge("", &STANDARD.encode(png.into_inner()), &square))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_formats_roundtrip_without_source_or_distortion() {
        let dir = tempfile::tempdir().unwrap();
        let block = image::RgbImage::from_pixel(80, 40, image::Rgb([234, 109, 55]));
        for ext in ["jpg", "webp", "png", "bmp", "ico"] {
            let path = dir.path().join(format!("示例.{ext}"));
            image::DynamicImage::ImageRgb8(block.clone())
                .save(&path)
                .unwrap();
            let draft = read(&path).unwrap_or_else(|reason| panic!("{ext} {reason}"));
            std::fs::remove_file(&path).unwrap();
            let data = Platform::from_draft("  书房  ", &draft).unwrap();
            assert_eq!(data.badge().unwrap().title, "书房");
            let pixels = decode(&STANDARD.decode(&data.png).unwrap(), true).unwrap();
            assert_eq!(pixels.get_pixel(48, 15)[3], 0);
            assert_eq!(pixels.get_pixel(48, 48)[3], 255);
            assert!(pixels.get_pixel(48, 48)[0] > 215);
        }
    }

    #[test]
    fn reject_invalid_names_transparent_or_large_inputs() {
        assert!(read(Path::new("design/icons/dayward-app.ico")).is_ok());
        assert!(embedded_png(&[0, 0, 1, 0, 255, 255]).is_none());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("图标.png");
        RgbaImage::new(64, 64).save(&path).unwrap();
        assert!(read(&path).is_err());
        std::fs::write(&path, b"not an image").unwrap();
        assert!(read(&path).is_err());
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_FILE + 1)
            .unwrap();
        assert!(read(&path).is_err());
        let valid = super::super::test_platform().badge().unwrap();
        for name in ["   ", "A\nB", &"a".repeat(33)] {
            assert!(Platform::from_draft(name, &valid).is_err());
        }
    }
}
