use crate::{AccentColors, desktop::WallpaperArea};
use image::{DynamicImage, Rgb, RgbImage, imageops};
use mcu_material_color::{Hct, MaterialDynamicColors as Roles, SchemeTonalSpot};
use slint::{Color, Image, Rgb8Pixel, SharedPixelBuffer};
use std::{ffi::OsString, os::windows::ffi::OsStringExt};
use windows_sys::Win32::{
    Foundation::S_OK,
    Graphics::Dwm::DwmGetColorizationColor,
    UI::WindowsAndMessaging::{SPI_GETDESKWALLPAPER, SystemParametersInfoW},
};

const DEFAULT_ACCENT: u32 = 0xff365947;
const GRADIENT_WIDTH: u32 = 480;
const GRADIENT_HEIGHT: u32 = 148;

pub fn system_accent() -> u32 {
    let mut color = DEFAULT_ACCENT;
    let mut opaque = 0;
    if unsafe { DwmGetColorizationColor(&mut color, &mut opaque) } == S_OK {
        color | 0xff000000
    } else {
        DEFAULT_ACCENT
    }
}

pub fn material_colors(seed: u32, dark: bool) -> AccentColors {
    let scheme = SchemeTonalSpot::new(Hct::from_int(seed), dark, 0.0);
    let resolve =
        |role: mcu_material_color::DynamicColor| Color::from_argb_encoded(role.get_argb(&scheme));
    AccentColors {
        surface: resolve(Roles::surface()),
        ink: resolve(Roles::on_surface()),
        muted: resolve(Roles::on_surface_variant()),
        line: resolve(Roles::outline_variant()),
        soft: resolve(Roles::surface_container()),
        selected: resolve(Roles::primary_container()),
        accent: resolve(Roles::primary()),
        on_accent: resolve(Roles::on_primary()),
    }
}

fn wallpaper(path: &str) -> Option<DynamicImage> {
    if !path.is_empty()
        && let Some(bitmap) = read_image(path.as_ref())
    {
        return Some(bitmap);
    }
    let mut path = [0u16; 260];
    if unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path.len() as u32,
            path.as_mut_ptr().cast(),
            0,
        )
    } == 0
    {
        return None;
    }
    let length = path.iter().position(|unit| *unit == 0)?;
    let path = OsString::from_wide(&path[..length]);
    read_image(path.as_ref())
}

fn read_image(path: &std::path::Path) -> Option<DynamicImage> {
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().ok()
}

fn sample_gradient() -> RgbImage {
    RgbImage::from_fn(GRADIENT_WIDTH, GRADIENT_HEIGHT, |x, y| {
        let wave = 47.0 + 16.0 * (x as f32 / 53.0).sin();
        let glow = ((x as f32 - 365.0).powi(2) + (y as f32 - 32.0).powi(2)) < 39.0f32.powi(2);
        if glow {
            Rgb([237, 186, 104])
        } else if (y as f32) < wave {
            Rgb([65, 105, 94])
        } else if (y as f32) < wave + 44.0 {
            Rgb([146, 172, 151])
        } else {
            Rgb([218, 224, 207])
        }
    })
}

pub fn slint_bitmap(bitmap: &RgbImage) -> Image {
    Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
        bitmap.as_raw(),
        bitmap.width(),
        bitmap.height(),
    ))
}

pub fn frost_bitmap(area: WallpaperArea, path: &str) -> Option<RgbImage> {
    let image = crop_wallpaper(wallpaper(path)?, &area)?;
    Some(imageops::blur(&image, 12.0))
}
pub fn can_load_wallpaper(path: &str) -> bool {
    image::ImageReader::open(path)
        .ok()
        .and_then(|reader| reader.with_guessed_format().ok())
        .and_then(|reader| reader.into_dimensions().ok())
        .is_some()
}

pub fn board_bitmap(path: &str) -> RgbImage {
    let source = wallpaper(path)
        .map(|image| {
            image
                .resize_to_fill(620, 400, imageops::FilterType::Triangle)
                .to_rgb8()
        })
        .unwrap_or_else(|| {
            imageops::resize(&sample_gradient(), 620, 400, imageops::FilterType::Triangle)
        });
    imageops::blur(&source, 19.)
}
fn crop_wallpaper(source: DynamicImage, area: &WallpaperArea) -> Option<RgbImage> {
    if area.width <= 0 || area.height <= 0 || area.monitor_width <= 0 || area.monitor_height <= 0 {
        return None;
    }
    let screen_width = area.monitor_width as f64;
    let screen_height = area.monitor_height as f64;
    let width = source.width();
    let height = source.height();
    let scale = (screen_width / f64::from(width)).max(screen_height / f64::from(height));
    let left = (f64::from(width) - screen_width / scale) / 2.0;
    let top = (f64::from(height) - screen_height / scale) / 2.0;
    let x = (left + f64::from(area.x) / scale)
        .floor()
        .clamp(0., f64::from(width - 1)) as u32;
    let y = (top + f64::from(area.y) / scale)
        .floor()
        .clamp(0., f64::from(height - 1)) as u32;
    let crop_width = ((f64::from(area.width) / scale).ceil() as u32).clamp(1, width - x);
    let crop_height = ((f64::from(area.height) / scale).ceil() as u32).clamp(1, height - y);
    let target_height = (258.0 * f64::from(area.height) / f64::from(area.width))
        .round()
        .clamp(1., 640.) as u32;
    Some(
        source
            .crop_imm(x, y, crop_width, crop_height)
            .resize_exact(258, target_height, imageops::FilterType::Triangle)
            .to_rgb8(),
    )
}

fn luminance(srgb: [f32; 3]) -> f32 {
    let linear = srgb.map(|x| {
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    });
    linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722
}
fn channels(c: Color) -> [f32; 3] {
    [c.red(), c.green(), c.blue()].map(|x| f32::from(x) / 255.)
}

// Preserve the selected background alpha. Adjust only text whose contrast would
// be insufficient over the worst possible light or dark wallpaper.
pub fn readable_ink(base: Color, ink: Color, transparency: i32) -> Color {
    let base = channels(base);
    let light = luminance(base) > 0.5;
    let fade = transparency.clamp(0, 30) as f32 / 100.;
    let bg = luminance(base.map(|c| c * (1. - fade) + if light { 0. } else { fade }));
    let target = if light { 0. } else { 255. };
    for step in 0..=20 {
        let [r, g, b] = [ink.red(), ink.green(), ink.blue()]
            .map(|v| (v as f32 + (target - v as f32) * step as f32 / 20.).round() as u8);
        let color = Color::from_rgb_u8(r, g, b);
        let fg = luminance(channels(color));
        if (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05) >= 4.5 {
            return color;
        }
    }
    Color::from_rgb_u8(target as u8, target as u8, target as u8)
}

pub fn readable_tint(base: Color, ink: Color, detail: Color, headline: Color) -> Color {
    let base_rgb = channels(base);
    let text = [ink, detail, headline].map(|c| luminance(channels(c)));
    for opacity in 86..100 {
        let alpha = opacity as f32 / 100.;
        let low = luminance(base_rgb.map(|c| c * alpha));
        let high = luminance(base_rgb.map(|c| c * alpha + 1. - alpha));
        if text.iter().all(|fg| {
            let closest = fg.clamp(low, high);
            (fg.max(closest) + 0.05) / (fg.min(closest) + 0.05) >= 4.5
        }) {
            return Color::from_argb_u8(
                (alpha * 255.).ceil() as u8,
                base.red(),
                base.green(),
                base.blue(),
            );
        }
    }
    base
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn card_text_stays_opaque_and_legible_on_mixed_wallpapers() {
        for dark in [false, true] {
            let paper = Color::from_argb_encoded(if dark { 0xff35322c } else { 0xfff3eee1 });
            let warning = Color::from_argb_encoded(if dark { 0xffefc490 } else { 0xff82501e });
            for seed in [DEFAULT_ACCENT, 0xff7356a4, 0xffc55132] {
                let palette = material_colors(seed, dark);
                for base in [palette.surface, paper] {
                    for text in [palette.ink, palette.muted, palette.accent, warning] {
                        for fade in [0, 14, 30] {
                            let adjusted = readable_ink(base, text, fade);
                            assert_eq!(adjusted.alpha(), 255);
                            let fg = luminance(channels(adjusted));
                            for wall in [0., 1.] {
                                let bg = luminance(
                                    channels(base).map(|c| c + (wall - c) * fade as f32 / 100.),
                                );
                                assert!((fg.max(bg) + 0.05) / (fg.min(bg) + 0.05) >= 4.5);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn color_roles_follow_seed_and_mode() {
        let light = material_colors(0xff7356a4, false);
        let dark = material_colors(0xff7356a4, true);
        let other = material_colors(0xff218771, false);
        assert_ne!(light.accent, other.accent);
        assert_ne!(light.surface, dark.surface);
        assert_ne!(light.on_accent, dark.on_accent);
    }
    #[test]
    fn desktop_samples_the_wallpaper_at_the_card_position() {
        let source = DynamicImage::ImageRgb8(RgbImage::from_fn(100, 100, |x, _| {
            if x < 50 {
                Rgb([0, 0, 0])
            } else {
                Rgb([255, 255, 255])
            }
        }));
        let area = WallpaperArea {
            x: 60,
            y: 10,
            width: 35,
            height: 40,
            monitor_width: 100,
            monitor_height: 100,
        };
        let crop = crop_wallpaper(source, &area).unwrap();
        assert_eq!(crop.width(), 258);
        assert_eq!(crop.get_pixel(130, 80).0, [255, 255, 255]);
    }

    #[test]
    fn tint_starts_at_86_percent_and_thickens_when_needed() {
        let light = Color::from_rgb_u8(252, 251, 247);
        let black = Color::from_rgb_u8(0, 0, 0);
        let muted = Color::from_rgb_u8(119, 119, 119);
        assert_eq!(readable_tint(light, black, black, black).alpha(), 220);
        assert!(readable_tint(light, black, muted, black).alpha() > 220);
    }
}
