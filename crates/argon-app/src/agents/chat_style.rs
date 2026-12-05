use std::sync::OnceLock;

use argon_core::{CHAT_ZOOM_DEFAULT, ChatCfg, ChatLineHeight};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::{
    App, ElementId, Pixels, Rems, SharedString, StyleRefinement, Styled as _, px, rems,
};

use super::safe_markdown::agent_markdown;
use crate::config_watch;

const BASE_REM: f32 = 16.;
pub const BODY_TEXT_PX: u32 = 15;
pub const BODY_TEXT: Rems = rems(BODY_TEXT_PX as f32 / BASE_REM);
const CODE_BLOCK_TEXT: Rems = rems(13. / BASE_REM);
const HEADING_SCALES: [f32; 2] = [1.3, 1.12];
const EMBEDDED_FAMILIES: [&str; 2] = ["IBM Plex Sans", "Lilex"];

#[derive(Debug, Clone, PartialEq)]
pub struct ChatStyle {
    pub font_family: SharedString,
    pub mono_font_family: SharedString,
    pub rem_size: Pixels,
    pub line_height: f32,
    pub zoom: u16,
}

static INSTALLED_FONTS: OnceLock<Vec<String>> = OnceLock::new();

fn installed_fonts(cx: &App) -> &'static [String] {
    INSTALLED_FONTS.get_or_init(|| {
        let mut fonts = cx.text_system().all_font_names();
        fonts.extend(EMBEDDED_FAMILIES.iter().map(|family| (*family).to_owned()));
        fonts.sort_unstable();
        fonts.dedup();
        fonts
    })
}

fn line_height_factor(line_height: ChatLineHeight) -> f32 {
    match line_height {
        ChatLineHeight::Compact => 1.45,
        ChatLineHeight::Normal => 1.6,
        ChatLineHeight::Relaxed => 1.8,
    }
}

fn pick_family(chosen: &str, fallback: &SharedString, installed: &[String]) -> SharedString {
    if !chosen.is_empty() && installed.iter().any(|family| family == chosen) {
        SharedString::from(chosen.to_owned())
    } else {
        fallback.clone()
    }
}

pub fn resolve(
    cfg: &ChatCfg,
    theme_font: &SharedString,
    theme_mono: &SharedString,
    installed: &[String],
) -> ChatStyle {
    let zoom = cfg.zoom();
    ChatStyle {
        font_family: pick_family(&cfg.font_family, theme_font, installed),
        mono_font_family: pick_family(&cfg.mono_font_family, theme_mono, installed),
        rem_size: rem_size(zoom),
        line_height: line_height_factor(cfg.line_height),
        zoom,
    }
}

fn rem_size(zoom: u16) -> Pixels {
    px(BASE_REM * f32::from(zoom) / 100.)
}

impl ChatStyle {
    pub fn with_zoom(self, zoom: u16) -> ChatStyle {
        ChatStyle {
            rem_size: rem_size(zoom),
            zoom,
            ..self
        }
    }
}

pub fn current(cx: &App) -> ChatStyle {
    let cfg = config_watch::current(cx).chat;
    let theme = cx.theme();
    let installed = if cfg.font_family.is_empty() && cfg.mono_font_family.is_empty() {
        INSTALLED_FONTS.get().map_or(&[][..], Vec::as_slice)
    } else {
        installed_fonts(cx)
    };
    resolve(&cfg, &theme.font_family, &theme.mono_font_family, installed)
}

pub fn font_choices(cx: &App) -> Vec<String> {
    installed_fonts(cx).to_vec()
}

pub fn transcript_width(width: f32) -> Rems {
    rems(width / BASE_REM)
}

pub fn zoom_by(steps: i16, cx: &mut App) {
    let chat = config_watch::current(cx).chat;
    let zoom = chat.zoomed(steps);
    if zoom != chat.zoom {
        config_watch::update(cx, |config| config.chat.zoom = zoom);
    }
}

pub fn reset_zoom(cx: &mut App) {
    if config_watch::current(cx).chat.zoom != CHAT_ZOOM_DEFAULT {
        config_watch::update(cx, |config| config.chat.zoom = CHAT_ZOOM_DEFAULT);
    }
}

pub fn markdown(id: impl Into<ElementId>, body: &str, style: &ChatStyle) -> TextView {
    let code_block = StyleRefinement::default()
        .font_family(style.mono_font_family.clone())
        .text_size(CODE_BLOCK_TEXT);
    agent_markdown(id, body)
        .inline_code_style(StyleRefinement::default().font_family(style.mono_font_family.clone()))
        .style(
            TextViewStyle {
                heading_base_font_size: style.rem_size * (BODY_TEXT_PX as f32 / BASE_REM),
                ..TextViewStyle::default()
            }
            .code_block(code_block)
            .heading_font_size(|level, base| {
                let scale = usize::from(level)
                    .checked_sub(1)
                    .and_then(|ix| HEADING_SCALES.get(ix))
                    .copied()
                    .unwrap_or(1.);
                base * scale
            }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme_fonts() -> (SharedString, SharedString) {
        ("IBM Plex Sans".into(), "Lilex".into())
    }

    fn installed() -> Vec<String> {
        ["Georgia", "IBM Plex Sans", "Lilex", "Cascadia Mono"]
            .map(str::to_owned)
            .to_vec()
    }

    #[test]
    fn empty_families_use_the_theme_fonts() {
        let (sans, mono) = theme_fonts();
        let style = resolve(&ChatCfg::default(), &sans, &mono, &installed());
        assert_eq!(style.font_family, sans);
        assert_eq!(style.mono_font_family, mono);
        assert_eq!(style.zoom, CHAT_ZOOM_DEFAULT);
        assert_eq!(style.rem_size, px(16.));
    }

    #[test]
    fn installed_families_are_used_and_missing_ones_fall_back() {
        let (sans, mono) = theme_fonts();
        let cfg = ChatCfg {
            font_family: "Georgia".into(),
            mono_font_family: "Fira Code".into(),
            ..ChatCfg::default()
        };
        let style = resolve(&cfg, &sans, &mono, &installed());
        assert_eq!(style.font_family.as_ref(), "Georgia");
        assert_eq!(style.mono_font_family, mono);
    }

    #[test]
    fn zoom_sets_the_rem_size() {
        let (sans, mono) = theme_fonts();
        let rem = |zoom| {
            let cfg = ChatCfg {
                zoom,
                ..ChatCfg::default()
            };
            resolve(&cfg, &sans, &mono, &installed()).rem_size
        };
        assert_eq!(rem(100), px(16.));
        assert_eq!(rem(150), px(24.));
        assert_eq!(rem(80), px(12.8));
        assert_eq!(rem(0), px(12.8));
        assert_eq!(rem(500), px(25.6));
    }

    #[test]
    fn line_heights_map_to_multipliers() {
        let (sans, mono) = theme_fonts();
        let factor = |line_height| {
            let cfg = ChatCfg {
                line_height,
                ..ChatCfg::default()
            };
            resolve(&cfg, &sans, &mono, &installed()).line_height
        };
        assert_eq!(factor(ChatLineHeight::Compact), 1.45);
        assert_eq!(factor(ChatLineHeight::Normal), 1.6);
        assert_eq!(factor(ChatLineHeight::Relaxed), 1.8);
    }
}
