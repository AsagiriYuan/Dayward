//! The archive stores only explicit choices. Automatic matches follow the display name.
use crate::{Board, MemberIcon, Row, store::Member};
use slint::{Color, ComponentHandle, Image, Model, ModelRc, VecModel};
mod platform;
pub use platform::Platform;

struct Definition {
    key: &'static str,
    title: &'static str,
    color: u32,
    aliases: &'static str,
    svg: &'static [u8],
}

macro_rules! icon {
    ($key:literal, $title:literal, $color:literal, $aliases:literal) => {
        Definition {
            key: $key,
            title: $title,
            color: $color,
            aliases: $aliases,
            svg: include_bytes!(concat!("../design/icons/members/", $key, ".svg")),
        }
    };
}

// More specific platform names take priority over generic categories.
static LIBRARY: &[Definition] = &[
    icon!("quark", "夸克网盘", 0x4656E1, "夸克 quark"),
    icon!(
        "baidupan",
        "百度网盘",
        0x2476E7,
        "百度网盘 百度云 百度盘 baidupan baiduwangpan"
    ),
    icon!("icloud", "iCloud", 0x1684D6, "icloud 苹果云"),
    icon!("onedrive", "OneDrive", 0x106FC8, "onedrive 微软云盘"),
    icon!(
        "googledrive",
        "云端硬盘",
        0x32965C,
        "googledrive googleone 谷歌云盘 谷歌网盘 云端硬盘"
    ),
    icon!(
        "bilibili",
        "哔哩哔哩",
        0xD93D78,
        "哔哩哔哩 哔哩 bilibili b站 b大会员"
    ),
    icon!(
        "tencentvideo",
        "腾讯视频",
        0x0C94B1,
        "腾讯视频 腾讯超级影视"
    ),
    icon!("iqiyi", "爱奇艺", 0x199B50, "爱奇艺 iqiyi"),
    icon!("youtube", "YouTube", 0xDE2437, "youtube 油管"),
    icon!("netflix", "Netflix", 0xD0202A, "netflix 奈飞 网飞"),
    icon!(
        "openai",
        "ChatGPT",
        0x128569,
        "chatgpt openai gptplus gptpro"
    ),
    icon!("deepseek", "DeepSeek", 0x4168E0, "deepseek 深度求索"),
    icon!("claude", "Claude", 0xC5623B, "claude anthropic"),
    icon!("googlegemini", "Gemini", 0x6459D6, "gemini 谷歌双子星"),
    icon!("github", "GitHub", 0x3D4650, "github"),
    icon!(
        "neteasecloudmusic",
        "网易云音乐",
        0xD9363D,
        "网易云音乐 网易云 neteasecloudmusic"
    ),
    icon!("spotify", "Spotify", 0x138747, "spotify"),
    icon!("applemusic", "Apple Music", 0xDE345B, "applemusic 苹果音乐"),
    icon!("steam", "Steam", 0x235E93, "steam"),
    icon!("notion", "Notion", 0x434246, "notion"),
    icon!("cloud", "网盘", 0x4278AD, "网盘 云盘 云存储"),
    icon!("video", "视频", 0x9464B4, "视频 影视 电影 优酷 芒果tv"),
    icon!("audio", "音乐", 0xC35070, "音乐 酷狗 酷我"),
    icon!("spark", "智能助手", 0x5473B4, "智能助手 豆包 通义千问 kimi"),
    icon!("star", "会员", 0xB37825, ""),
];

thread_local! {
    static ICONS:Vec<MemberIcon>=LIBRARY.iter().map(|item| MemberIcon {
        key:item.key.into(),title:item.title.into(),
        preset:match item.key {
            "cloud"|"audio"|"spark"|"video"|"star"=>"",
            "bilibili"=>"哔哩哔哩大会员",
            "openai"=>"ChatGPT Plus",
            _=>item.title,
        }.into(),
        art:Image::load_from_svg_data(item.svg).expect("valid embedded membership icon"),
        tint: Color::from_argb_encoded(0xff000000 | item.color),
        payload:Default::default(),
    }).collect();
}

// Keep legacy keys resolvable for old saves, without suggesting them for new memberships.
fn offered(key: &str) -> bool {
    !matches!(key, "steam" | "deepseek")
}

fn lookup(name: &str, key: &str) -> Option<usize> {
    if !key.is_empty() {
        return LIBRARY.iter().position(|icon| icon.key == key);
    }
    let normalized: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    LIBRARY.iter().position(|icon| {
        offered(icon.key)
            && icon
                .aliases
                .split_whitespace()
                .any(|s| normalized.contains(s))
    })
}

pub fn resolve(name: &str, key: &str) -> MemberIcon {
    match lookup(name, key) {
        Some(index) => ICONS.with(|icons| icons[index].clone()),
        None => MemberIcon {
            title: name
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('会')
                .to_ascii_uppercase()
                .to_string()
                .into(),
            ..Default::default()
        },
    }
}

pub fn for_member(member: &Member) -> MemberIcon {
    member
        .platform
        .as_ref()
        .and_then(|p| p.badge().ok())
        .unwrap_or_else(|| resolve(&member.name, &member.icon))
}

pub fn selection(ui: &Board) -> Result<(String, Option<Platform>), &'static str> {
    let icon = ui.get_draft_icon();
    if icon.key != "custom" {
        return Ok((ui.get_icon_key().into(), None));
    }
    Ok((
        String::new(),
        Some(Platform::from_draft(icon.title.as_str(), &icon)?),
    ))
}

pub fn update_options(ui: &Board, rows: &[Row]) {
    let mut seen = std::collections::HashSet::new();
    let mut options: Vec<_> = rows
        .iter()
        .map(|r| &r.badge)
        .filter(|b| b.key == "custom" && seen.insert((b.title.as_str(), b.payload.as_str())))
        .cloned()
        .collect();
    ICONS.with(|icons| options.extend(icons.iter().filter(|b| offered(b.key.as_str())).cloned()));
    ui.set_saved_icons(ModelRc::new(VecModel::from(options)));
}

fn same_platform(a: &MemberIcon, b: &MemberIcon) -> bool {
    a.key == b.key && (a.key != "custom" || (a.title == b.title && a.payload == b.payload))
}

// The temporary image must be selectable after navigating away from the picker.
// It disappears with the editor unless a member is saved with it.
fn with_draft(saved: ModelRc<MemberIcon>, draft: MemberIcon) -> ModelRc<MemberIcon> {
    if draft.key != "custom" || saved.iter().any(|icon| same_platform(&icon, &draft)) {
        return saved;
    }
    let mut icons = vec![draft];
    icons.extend(saved.iter());
    ModelRc::new(VecModel::from(icons))
}

fn presets(icons: ModelRc<MemberIcon>) -> ModelRc<MemberIcon> {
    let mut items = vec![MemberIcon {
        preset: "自定义会员".into(),
        ..Default::default()
    }];
    items.extend(icons.iter().filter(|icon| !icon.preset.is_empty()));
    ModelRc::new(VecModel::from(items))
}

fn preset_index(options: ModelRc<MemberIcon>, badge: MemberIcon) -> i32 {
    options
        .iter()
        .position(|item| same_platform(&item, &badge))
        .unwrap_or(0) as i32
}

fn auto_icon(name: &str, options: ModelRc<MemberIcon>) -> MemberIcon {
    let name = name.trim();
    // Never guess between two different uploads carrying the same platform name.
    let mut matches = options
        .iter()
        .filter(|p| p.key == "custom" && p.title.eq_ignore_ascii_case(name));
    if let Some(first) = matches.next()
        && matches.next().is_none()
    {
        return first;
    }
    resolve(name, "")
}

pub fn bind(ui: &Board) {
    ui.on_with_draft(with_draft);
    ui.on_presets(presets);
    ui.on_preset_index(preset_index);
    ui.on_auto_icon(|name, options| auto_icon(name.as_str(), options));
    ui.on_resolve_icon(|name, key| resolve(name.as_str(), key.as_str()));
    let weak = ui.as_weak();
    ui.on_choose_image(move || {
        let ui=weak.unwrap();
        let filter = "图标和图片 (*.png; *.jpg; *.jpeg; *.webp; *.bmp; *.ico)\0*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.ico\0";
        match crate::desktop::choose_file(ui.window(), "选择平台图标",filter,None) {
            Ok(Some(path)) => load_image(&ui,&path),
            Ok(None) => {},
            Err(e) => ui.set_message(e.to_string().into()),
        }
    });
    let weak = ui.as_weak();
    ui.on_apply_platform(move || {
        let ui = weak.unwrap();
        let mut draft = ui.get_platform_draft();
        match Platform::from_draft(ui.get_platform_name().as_str(), &draft) {
            Ok(platform) => {
                draft.title = platform.name.into();
                draft.preset = draft.title.clone();
                ui.invoke_pick_icon(draft);
            }
            Err(reason) => ui.set_message(reason.into()),
        }
    });
}

pub(super) fn load_image(ui: &Board, path: &std::path::Path) {
    match platform::read(path) {
        Ok(image) => {
            ui.set_platform_draft(image);
            ui.set_message("".into());
        }
        Err(reason) => ui.set_message(reason.into()),
    }
}

#[cfg(test)]
pub(crate) fn test_platform() -> Platform {
    let badge = platform::read(std::path::Path::new("design/icons/dayward-app-64.png")).unwrap();
    Platform::from_draft("云端书房", &badge).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_platform_choices_remain_readable() {
        for key in ["steam", "deepseek"] {
            assert_eq!(resolve("", key).key, key);
            assert!(lookup(key, "").is_none());
        }
    }
    #[test]
    fn platform_names_override_categories_and_manual_choices_follow_the_key() {
        for (name, key) in [
            ("夸克网盘 SVIP", "quark"),
            ("B 站大会员", "bilibili"),
            ("哔哩哔哩大会员", "bilibili"),
            ("Chat GPT Plus", "openai"),
            ("My OneDrive 云盘", "onedrive"),
            ("网易云音乐", "neteasecloudmusic"),
            ("私人网盘", "cloud"),
        ] {
            assert_eq!(LIBRARY[lookup(name, "").unwrap()].key, key);
        }
        assert_eq!(
            LIBRARY[lookup("ChatGPT Plus", "video").unwrap()].key,
            "video"
        );
        assert_eq!(resolve("  日历服务", "").title, "日");
        assert_eq!(resolve("alpha", "").title, "A");
        assert_eq!(resolve("", "unknown").title, "会");
    }

    #[test]
    fn built_in_icon_keys_are_unique_and_assets_decode() {
        let mut keys = std::collections::HashSet::new();
        for item in LIBRARY {
            assert!(keys.insert(item.key));
            assert!(resolve("", item.key).art.size().width > 0);
        }
    }
}
