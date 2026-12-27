use crate::AccentColors;
use mcu_material_color::{Hct, MaterialDynamicColors as Roles, SchemeTonalSpot};
use slint::Color;
use windows_sys::Win32::{Foundation::S_OK, Graphics::Dwm::DwmGetColorizationColor};

const DEFAULT_ACCENT: u32 = 0xff365947;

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
}
