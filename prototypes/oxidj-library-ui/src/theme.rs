use eframe::egui::{self, Color32, Stroke, Visuals};

const THEME_KEY: &str = "ui_theme";
const CUSTOM_KEY: &str = "ui_custom_tokens";

/// Selectable, persisted semantic palettes; upstream attribution is bundled in the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    TokyoNight,
    TokyoDay,
    Catppuccin,
    Dracula,
    Ayu,
    Dainty,
    GitHub,
    AtomOneDark,
    Houston,
    NightOwl,
    Matcha,
    Custom,
}

/// Semantic colour roles; every painted colour in the UI derives from these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorTokens {
    pub background: Color32,
    pub surface: Color32,
    pub text: Color32,
    pub muted_text: Color32,
    pub primary: Color32,
    pub secondary: Color32,
    pub border: Color32,
    pub focus: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
}

/// Control height: exactly the WCAG 2.2 24 px target (W8 dense shell).
pub const CONTROL_HEIGHT: f32 = 24.0;
/// Track-table row height: the whole row is the (>= 24 px) hit target.
pub const ROW_HEIGHT: f32 = 24.0;
/// Track-table header height.
pub const HEADER_HEIGHT: f32 = 24.0;
/// Toolbar and decks-bar padding around one control row (32 px bars, W11:
/// 8 px outer inset like the side panels).
pub const BAR_MARGIN: egui::Margin = egui::Margin::symmetric(8, 4);
/// Status bar: one 24 px line, no vertical padding (W11).
pub const STATUS_MARGIN: egui::Margin = egui::Margin::symmetric(8, 0);
/// Inner margin of the side panels (8 px grid, W11).
pub const PANEL_MARGIN: egui::Margin = egui::Margin::symmetric(8, 8);
/// Corner radius of every control: buttons, fields, badges, chips, rows.
pub const RADIUS: f32 = 4.0;
/// Corner radius of windows and menus.
pub const WINDOW_RADIUS: f32 = 8.0;
/// Icon size inside a control.
pub const ICON_SIZE: f32 = 16.0;
/// Type scale: small (captions, badges, deck labels), body, heading, and the
/// deck BPM readout.
pub const SMALL_TEXT: f32 = 11.5;
pub const BODY_TEXT: f32 = 13.0;
pub const HEADING_TEXT: f32 = 15.0;
pub const DISPLAY_TEXT: f32 = 24.0;

/// Small proportional text, for painters.
pub fn small_font() -> egui::FontId {
    egui::FontId::proportional(SMALL_TEXT)
}

/// Small monospace text (clocks, tempo values), for painters.
pub fn small_mono() -> egui::FontId {
    egui::FontId::monospace(SMALL_TEXT)
}

/// Near-black or white, whichever reads better on `fill`.
pub fn ink_on(fill: Color32) -> Color32 {
    let contrast = |c| crate::decks::contrast(c, fill);
    let dark = Color32::from_rgb(0x10, 0x10, 0x18);
    if contrast(dark) >= 4.5 {
        dark
    } else if contrast(Color32::WHITE) >= contrast(Color32::BLACK) {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

/// `color` as text: moved towards the theme's text colour until it reads at
/// 4.5:1 on both panel fills. Status colours are tuned as accents, and some
/// palettes put them near 3.8:1.
pub fn ink(color: Color32, t: ColorTokens) -> Color32 {
    ink_over(color, &[t.background, t.surface], t)
}

/// Like [`ink`], on the given fills.
pub fn ink_over(color: Color32, fills: &[Color32], t: ColorTokens) -> Color32 {
    let reads = |c: Color32| {
        fills
            .iter()
            .all(|fill| crate::decks::contrast(c, *fill) >= 4.5)
    };
    (0..=20)
        .map(|step| color.lerp_to_gamma(t.text, step as f32 / 20.0))
        .find(|c| reads(*c))
        .unwrap_or(t.text)
}
/// Opacity of the primary tint behind selected rows; kept low so text stays >= 4.5:1.
const SELECTION_TINT: f32 = 0.20;
/// Opacity of the surface tint on odd table rows (W11 zebra, subtler than
/// the full surface used for hover).
pub const ZEBRA_TINT: f32 = 0.5;
/// Opacity of the border token for decorative separators (W11 hairlines);
/// control outlines keep the full >= 3:1 border.
const HAIRLINE_TINT: f32 = 0.5;

/// Selected row / active toggle fill: the primary tint egui also uses.
pub fn selection_fill(t: ColorTokens) -> Color32 {
    t.primary.linear_multiply(SELECTION_TINT)
}

/// Decorative separator colour (panel edges, table header rule).
pub fn hairline(t: ColorTokens) -> Color32 {
    t.border.linear_multiply(HAIRLINE_TINT)
}

/// Odd-row zebra fill of the track table.
pub fn zebra(t: ColorTokens) -> Color32 {
    t.surface.linear_multiply(ZEBRA_TINT)
}

impl ThemeMode {
    /// Picker order retains the original three choices first.
    pub const ALL: [Self; 12] = [
        Self::TokyoNight,
        Self::TokyoDay,
        Self::Custom,
        Self::Catppuccin,
        Self::Dracula,
        Self::Ayu,
        Self::Dainty,
        Self::GitHub,
        Self::AtomOneDark,
        Self::Houston,
        Self::NightOwl,
        Self::Matcha,
    ];

    /// The preset palette (Custom starts from Tokyo Night).
    pub fn tokens(self) -> ColorTokens {
        match self {
            Self::TokyoNight => ColorTokens {
                background: Color32::from_rgb(0x1a, 0x1b, 0x26),
                surface: Color32::from_rgb(0x24, 0x25, 0x36),
                text: Color32::from_rgb(0xc0, 0xca, 0xf5),
                muted_text: Color32::from_rgb(0xa9, 0xb1, 0xd6),
                primary: Color32::from_rgb(0xbb, 0x9a, 0xf7),
                secondary: Color32::from_rgb(0x7d, 0xcf, 0xff),
                border: Color32::from_rgb(0x6b, 0x73, 0x94),
                focus: Color32::from_rgb(0x7d, 0xcf, 0xff),
                success: Color32::from_rgb(0x9e, 0xce, 0x6a),
                warning: Color32::from_rgb(0xe0, 0xaf, 0x68),
                error: Color32::from_rgb(0xf7, 0x76, 0x8e),
            },
            Self::TokyoDay => ColorTokens {
                background: Color32::from_rgb(0xe1, 0xe2, 0xe7),
                surface: Color32::from_rgb(0xf4, 0xf4, 0xf5),
                text: Color32::from_rgb(0x2f, 0x50, 0xa0),
                muted_text: Color32::from_rgb(0x55, 0x64, 0x85),
                primary: Color32::from_rgb(0x98, 0x54, 0xf1),
                secondary: Color32::from_rgb(0x00, 0x5a, 0x78),
                border: Color32::from_rgb(0x73, 0x7a, 0xa2),
                focus: Color32::from_rgb(0x00, 0x71, 0x97),
                success: Color32::from_rgb(0x58, 0x75, 0x39),
                warning: Color32::from_rgb(0x8c, 0x6c, 0x3d),
                error: Color32::from_rgb(0xc6, 0x43, 0x43),
            },
            // Catppuccin Mocha palette, copyright 2021 Catppuccin (MIT):
            // https://github.com/catppuccin/palette/blob/main/palette.json
            Self::Catppuccin => ColorTokens {
                background: Color32::from_rgb(0x1e, 0x1e, 0x2e),
                surface: Color32::from_rgb(0x31, 0x32, 0x44),
                text: Color32::from_rgb(0xcd, 0xd6, 0xf4),
                muted_text: Color32::from_rgb(0xba, 0xc2, 0xde),
                primary: Color32::from_rgb(0xcb, 0xa6, 0xf7),
                secondary: Color32::from_rgb(0x89, 0xdc, 0xeb),
                border: Color32::from_rgb(0x93, 0x99, 0xb2),
                focus: Color32::from_rgb(0x89, 0xdc, 0xeb),
                success: Color32::from_rgb(0xa6, 0xe3, 0xa1),
                warning: Color32::from_rgb(0xf9, 0xe2, 0xaf),
                error: Color32::from_rgb(0xf3, 0x8b, 0xa8),
            },
            Self::Dracula => ColorTokens::from_hex([
                0x282a36, 0x343746, 0xf8f8f2, 0xd6acff, 0xbd93f9, 0x8be9fd, 0xbd93f9, 0x8be9fd,
                0x50fa7b, 0xf1fa8c, 0xff6e6e,
            ]),
            Self::Ayu => ColorTokens::from_hex([
                0x10141c, 0x141821, 0xfcf8ec, 0xc4d6fe, 0xe6b450, 0x39bae6, 0x5a6673, 0xe6b450,
                0x70bf56, 0xffb454, 0xf26d78,
            ]),
            Self::Dainty => ColorTokens::from_hex([
                0x161b31, 0x1c2137, 0xdadbed, 0xa3a5b8, 0x8099f4, 0x93b1eb, 0x6f7287, 0x8099f4,
                0x61c0ae, 0xbfae73, 0xe99a9a,
            ]),
            Self::GitHub => ColorTokens::from_hex([
                0x24292e, 0x2f363d, 0xe1e4e8, 0xd1d5da, 0xb392f0, 0x79b8ff, 0x959da5, 0x79b8ff,
                0x85e89d, 0xffdf5d, 0xf97583,
            ]),
            Self::AtomOneDark => ColorTokens::from_hex([
                0x282c34, 0x21252b, 0xabb2bf, 0xabb2bf, 0xc678dd, 0x61afef, 0x828997, 0x61afef,
                0x98c379, 0xe5c07b, 0xe06c75,
            ]),
            Self::Houston => ColorTokens::from_hex([
                0x17191e, 0x23262d, 0xeef0f9, 0xbfc1c9, 0xcc75f4, 0x54b9ff, 0x858b98, 0x00daef,
                0x4bf3c8, 0xffd493, 0xf4587e,
            ]),
            Self::NightOwl => ColorTokens::from_hex([
                0x011627, 0x0b253a, 0xd6deeb, 0x89a4bb, 0xc792ea, 0x82aaff, 0x5f7e97, 0x7fdbca,
                0xc5e478, 0xffeb95, 0xef5350,
            ]),
            Self::Matcha => ColorTokens::from_hex([
                0x273136, 0x323e45, 0xd1ded3, 0xd9d4b8, 0xa4b07e, 0xd9d4b8, 0xa4b07e, 0xd9d4b8,
                0xa4b07e, 0xc0ae69, 0xc6a685,
            ]),
            Self::Custom => Self::TokyoNight.tokens(),
        }
    }

    /// Replace custom tokens with the selected preset.
    pub fn reset_custom_tokens(preset: Self) -> ColorTokens {
        preset.tokens()
    }

    /// Human-readable preset name shown in the theme picker.
    pub fn label(self) -> &'static str {
        match self {
            Self::TokyoNight => "Tokyo Night",
            Self::TokyoDay => "Tokyo Day",
            Self::Catppuccin => "Catppuccin",
            Self::Dracula => "Dracula",
            Self::Ayu => "Ayu",
            Self::Dainty => "Dainty",
            Self::GitHub => "GitHub",
            Self::AtomOneDark => "Atom One Dark",
            Self::Houston => "Houston",
            Self::NightOwl => "Night Owl",
            Self::Matcha => "Matcha",

            Self::Custom => "Custom",
        }
    }

    fn persisted_name(self) -> &'static str {
        match self {
            Self::TokyoNight => "tokyo-night",
            Self::TokyoDay => "tokyo-day",
            Self::Catppuccin => "catppuccin",
            Self::Dracula => "dracula",
            Self::Ayu => "ayu",
            Self::Dainty => "dainty",
            Self::GitHub => "github",
            Self::AtomOneDark => "atom-one-dark",
            Self::Houston => "houston",
            Self::NightOwl => "night-owl",
            Self::Matcha => "matcha",

            Self::Custom => "custom",
        }
    }

    fn from_persisted(value: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|m| Some(m.persisted_name()) == value)
            .unwrap_or_default()
    }

    /// Restore the persisted mode and custom palette (Tokyo Night when absent).
    pub fn load(storage: Option<&dyn eframe::Storage>) -> (Self, ColorTokens) {
        let mode = Self::from_persisted(storage.and_then(|s| s.get_string(THEME_KEY)).as_deref());
        let tokens = storage
            .and_then(|s| s.get_string(CUSTOM_KEY))
            .and_then(|raw| ColorTokens::decode(&raw))
            .unwrap_or_else(|| Self::TokyoNight.tokens());
        (mode, tokens)
    }

    /// Persist the mode and the custom palette.
    pub fn save(self, tokens: ColorTokens, storage: &mut dyn eframe::Storage) {
        storage.set_string(THEME_KEY, self.persisted_name().to_owned());
        storage.set_string(CUSTOM_KEY, tokens.encode());
    }

    /// Apply the palette to egui visuals, the shared metrics, and publish the tokens.
    pub fn apply(self, tokens: ColorTokens, ctx: &egui::Context) {
        let t = if self == Self::Custom {
            tokens
        } else {
            self.tokens()
        };
        let mut visuals = match self {
            Self::TokyoDay => Visuals::light(),
            _ => Visuals::dark(),
        };
        visuals.panel_fill = t.background;
        visuals.window_fill = t.surface;
        visuals.window_stroke = Stroke::new(1.0_f32, t.border);
        visuals.extreme_bg_color = t.background;
        visuals.faint_bg_color = t.surface;
        visuals.override_text_color = Some(t.text);
        visuals.weak_text_color = Some(t.muted_text);
        visuals.hyperlink_color = t.secondary;
        visuals.selection.bg_fill = selection_fill(t);
        visuals.selection.stroke = Stroke::new(1.0_f32, t.focus);
        for widget in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.bg_fill = t.surface;
            widget.weak_bg_fill = t.surface;
            widget.bg_stroke.color = t.border;
            widget.fg_stroke.color = t.text;
            widget.corner_radius = egui::CornerRadius::same(RADIUS as u8);
        }
        visuals.window_corner_radius = egui::CornerRadius::same(WINDOW_RADIUS as u8);
        visuals.menu_corner_radius = visuals.window_corner_radius;
        // Controls need a visible outline (WCAG 1.4.11, >= 3:1): egui's
        // default inactive stroke is 0 px, which made buttons and text fields
        // indistinguishable from labels.
        visuals.widgets.inactive.bg_stroke.width = 1.0;
        visuals.widgets.hovered.bg_stroke.width = 1.0;
        // Focused/pressed: 2 px focus-coloured ring, distinct from 1 px hover.
        visuals.widgets.active.bg_stroke.width = 2.0;
        visuals.widgets.hovered.bg_fill = t.surface;
        visuals.widgets.hovered.bg_stroke.color = t.focus;
        visuals.widgets.active.bg_fill = t.surface;
        visuals.widgets.active.bg_stroke.color = t.focus;
        visuals.widgets.open.bg_fill = t.surface;
        visuals.widgets.open.bg_stroke.color = t.focus;
        // W11: separators and panel edges are one light hairline; they are
        // decoration, not control boundaries (those keep `border`).
        visuals.widgets.noninteractive.bg_stroke.color = hairline(t);
        ctx.set_visuals(visuals);
        apply_metrics(ctx);
        publish_tokens(ctx, t);
    }
}

/// Shared sizing: control height, padding, spacing rhythm and the type scale.
pub fn apply_metrics(ctx: &egui::Context) {
    ctx.global_style_mut(|style| {
        let spacing = &mut style.spacing;
        spacing.interact_size.y = CONTROL_HEIGHT;
        spacing.button_padding = egui::vec2(8.0, 3.0);
        spacing.item_spacing = egui::vec2(6.0, 4.0);
        spacing.combo_height = 240.0;
        spacing.slider_width = 160.0;
        use egui::{FontId, TextStyle};
        for (text_style, size) in [
            (TextStyle::Small, SMALL_TEXT),
            (TextStyle::Body, BODY_TEXT),
            (TextStyle::Button, BODY_TEXT),
            (TextStyle::Monospace, 12.0),
            (TextStyle::Heading, HEADING_TEXT),
        ] {
            if let Some(font) = style.text_styles.get_mut(&text_style) {
                *font = FontId::new(size, font.family.clone());
            }
        }
    });
}

/// Make the active semantic tokens readable by painters that only get a `Ui`.
pub fn publish_tokens(ctx: &egui::Context, tokens: ColorTokens) {
    ctx.data_mut(|d| {
        *d.get_temp_mut_or_insert_with(egui::Id::NULL.with(TOKENS_ID), || tokens) = tokens
    });
}

/// The tokens last published by [`ThemeMode::apply`]; Tokyo Night otherwise.
pub fn current_tokens(ctx: &egui::Context) -> ColorTokens {
    ctx.data(|d| d.get_temp(egui::Id::NULL.with(TOKENS_ID)))
        .unwrap_or_else(|| ThemeMode::TokyoNight.tokens())
}

const TOKENS_ID: &str = "oxidj_theme_tokens";

impl ColorTokens {
    /// Adapted upstream RGB (see THIRD-PARTY-THEMES.md), in this order:
    /// background, surface, text, muted, primary, secondary, border, focus,
    /// success, warning, error.
    fn from_hex(values: [u32; 11]) -> Self {
        let c = values.map(|v| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8));
        Self {
            background: c[0],
            surface: c[1],
            text: c[2],
            muted_text: c[3],
            primary: c[4],
            secondary: c[5],
            border: c[6],
            focus: c[7],
            success: c[8],
            warning: c[9],
            error: c[10],
        }
    }

    fn encode(self) -> String {
        self.as_array()
            .iter()
            .map(|c| format!("{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()))
            .collect::<Vec<_>>()
            .join(",")
    }
    fn decode(raw: &str) -> Option<Self> {
        let values: Vec<Color32> = raw
            .split(',')
            .map(|part| {
                if part.len() != 6 || !part.is_ascii() {
                    return None;
                }
                Some(Color32::from_rgb(
                    u8::from_str_radix(&part[0..2], 16).ok()?,
                    u8::from_str_radix(&part[2..4], 16).ok()?,
                    u8::from_str_radix(&part[4..6], 16).ok()?,
                ))
            })
            .collect::<Option<_>>()?;
        if values.len() != 11 {
            return None;
        }
        Some(Self {
            background: values[0],
            surface: values[1],
            text: values[2],
            muted_text: values[3],
            primary: values[4],
            secondary: values[5],
            border: values[6],
            focus: values[7],
            success: values[8],
            warning: values[9],
            error: values[10],
        })
    }
    fn as_array(self) -> [Color32; 11] {
        [
            self.background,
            self.surface,
            self.text,
            self.muted_text,
            self.primary,
            self.secondary,
            self.border,
            self.focus,
            self.success,
            self.warning,
            self.error,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct MemoryStorage(HashMap<String, String>);

    impl eframe::Storage for MemoryStorage {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_owned(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }

    #[test]
    fn default_is_tokyo_night_with_purple_and_cyan_accents() {
        assert_eq!(ThemeMode::default(), ThemeMode::TokyoNight);
        assert_eq!(
            ThemeMode::default().tokens().primary,
            Color32::from_rgb(0xbb, 0x9a, 0xf7)
        );
        assert_eq!(
            ThemeMode::default().tokens().secondary,
            Color32::from_rgb(0x7d, 0xcf, 0xff)
        );
        assert_ne!(
            ThemeMode::TokyoDay.tokens().background,
            ThemeMode::TokyoNight.tokens().background
        );
    }

    fn contrast_ratio(foreground: Color32, background: Color32) -> f32 {
        fn luminance(color: Color32) -> f32 {
            let channel = |value: u8| {
                let value = f32::from(value) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
        }

        let (lighter, darker) = {
            let foreground = luminance(foreground);
            let background = luminance(background);
            if foreground >= background {
                (foreground, background)
            } else {
                (background, foreground)
            }
        };
        (lighter + 0.05) / (darker + 0.05)
    }

    #[test]
    fn semantic_palette_colors_meet_contrast_thresholds_on_both_fills() {
        for mode in ThemeMode::ALL {
            let tokens = mode.tokens();
            for (name, color) in [
                ("text", tokens.text),
                ("muted text", tokens.muted_text),
                ("hyperlink", tokens.secondary),
            ] {
                for fill in [tokens.background, tokens.surface] {
                    let ratio = contrast_ratio(color, fill);
                    assert!(
                        ratio >= 4.5,
                        "{} {} contrast on {:?}: {ratio:.2}:1",
                        mode.label(),
                        name,
                        fill
                    );
                }
            }
            for (name, color) in [("primary", tokens.primary), ("focus", tokens.focus)] {
                for fill in [tokens.background, tokens.surface] {
                    let ratio = contrast_ratio(color, fill);
                    assert!(
                        ratio >= 3.0,
                        "{} {} contrast on {:?}: {ratio:.2}:1",
                        mode.label(),
                        name,
                        fill
                    );
                }
            }
        }
    }

    /// Status colours used as text read at 4.5:1 on both fills in every theme.
    #[test]
    fn status_ink_reads_on_both_fills_and_keeps_colours_that_already_do() {
        for mode in ThemeMode::ALL {
            let t = mode.tokens();
            for color in [t.success, t.warning, t.error, t.primary, t.muted_text] {
                let ink = ink(color, t);
                let worst = |c| contrast_ratio(c, t.background).min(contrast_ratio(c, t.surface));
                assert!(worst(ink) >= 4.5, "{} {color:?} {ink:?}", mode.label());
                if worst(color) >= 4.5 {
                    assert_eq!(ink, color, "{}", mode.label());
                }
            }
        }
    }

    #[test]
    fn control_outlines_and_selection_meet_contrast_thresholds() {
        for mode in ThemeMode::ALL {
            let tokens = mode.tokens();
            for fill in [tokens.background, tokens.surface] {
                let ratio = contrast_ratio(tokens.border, fill);
                assert!(ratio >= 3.0, "{} border {ratio:.2}:1", mode.label());
            }
            // Selection tint composited over the panel background.
            let blend = |c: u8, b: u8| {
                (f32::from(c) * SELECTION_TINT + f32::from(b) * (1.0 - SELECTION_TINT)).round()
                    as u8
            };
            let (p, b) = (tokens.primary, tokens.background);
            let selected = Color32::from_rgb(
                blend(p.r(), b.r()),
                blend(p.g(), b.g()),
                blend(p.b(), b.b()),
            );
            let ratio = contrast_ratio(tokens.text, selected);
            assert!(ratio >= 4.5, "{} selected text {ratio:.2}:1", mode.label());
        }
    }

    /// W11: text and muted text stay >= 4.5:1 on the new table fills
    /// (zebra over the background, hover = surface) and text on the
    /// selection tint used by selected rows and active toggles.
    #[test]
    fn w11_row_fills_keep_text_contrast() {
        let over = |c: Color32, a: f32, b: Color32| {
            let m = |c: u8, b: u8| (f32::from(c) * a + f32::from(b) * (1.0 - a)).round() as u8;
            Color32::from_rgb(m(c.r(), b.r()), m(c.g(), b.g()), m(c.b(), b.b()))
        };
        for mode in ThemeMode::ALL {
            let t = mode.tokens();
            let zebra = over(t.surface, ZEBRA_TINT, t.background);
            for (name, fg, fill) in [
                ("text on zebra", t.text, zebra),
                ("muted on zebra", t.muted_text, zebra),
                ("muted on hover", t.muted_text, t.surface),
                (
                    "text on selection",
                    t.text,
                    over(t.primary, SELECTION_TINT, t.background),
                ),
                // B2c: the muted "low" confidence badge (16 % muted tint).
                (
                    "text on muted badge",
                    t.text,
                    over(t.muted_text, 0.16, t.background),
                ),
                (
                    "text on muted badge (surface)",
                    t.text,
                    over(t.muted_text, 0.16, t.surface),
                ),
            ] {
                let ratio = contrast_ratio(fg, fill);
                assert!(ratio >= 4.5, "{} {name} {ratio:.2}:1", mode.label());
            }
        }
    }

    #[test]
    fn applied_metrics_give_controls_target_size_and_readable_small_text() {
        let ctx = egui::Context::default();
        ThemeMode::TokyoNight.apply(ThemeMode::TokyoNight.tokens(), &ctx);
        let style = ctx.global_style();
        assert!(style.spacing.interact_size.y >= 24.0);
        assert_eq!(style.visuals.widgets.inactive.bg_stroke.width, 1.0);
        let small = &style.text_styles[&egui::TextStyle::Small];
        assert!(small.size >= 11.0, "small text {}", small.size);
    }

    #[test]
    fn both_palettes_define_focus_and_status_tokens() {
        for mode in ThemeMode::ALL {
            let tokens = mode.tokens();
            if mode == ThemeMode::TokyoDay {
                assert_ne!(tokens.focus, tokens.secondary);
            }
            assert_ne!(tokens.success, tokens.background);
            assert_ne!(tokens.warning, tokens.background);
            assert_ne!(tokens.error, tokens.background);
        }
    }

    #[test]
    fn applied_visuals_use_shared_surface_border_and_focus_tokens() {
        for mode in ThemeMode::ALL {
            let ctx = egui::Context::default();
            mode.apply(mode.tokens(), &ctx);
            let style = ctx.global_style();
            let visuals = &style.visuals;
            let tokens = mode.tokens();
            assert_eq!(visuals.panel_fill, tokens.background);
            assert_eq!(visuals.window_fill, tokens.surface);
            assert_eq!(visuals.window_stroke.color, tokens.border);
            for widget in [
                &visuals.widgets.noninteractive,
                &visuals.widgets.inactive,
                &visuals.widgets.hovered,
                &visuals.widgets.active,
                &visuals.widgets.open,
            ] {
                assert_eq!(widget.bg_fill, tokens.surface);
                assert_eq!(widget.weak_bg_fill, tokens.surface);
                assert_eq!(widget.fg_stroke.color, tokens.text);
            }
            assert_eq!(visuals.widgets.hovered.bg_stroke.color, tokens.focus);
            assert_eq!(visuals.widgets.active.bg_stroke.color, tokens.focus);
            assert_eq!(visuals.widgets.open.bg_stroke.color, tokens.focus);
        }
    }

    #[test]
    fn catppuccin_round_trips_and_applies_tokens() {
        let mut storage = MemoryStorage::default();
        let mode = ThemeMode::from_persisted(Some("catppuccin"));
        assert_eq!(mode, ThemeMode::Catppuccin);
        let custom = ThemeMode::TokyoDay.tokens();
        mode.save(custom, &mut storage);
        assert_eq!(ThemeMode::load(Some(&storage)), (mode, custom));
        let ctx = egui::Context::default();
        mode.apply(custom, &ctx);
        assert_eq!(current_tokens(&ctx), mode.tokens());
        assert_eq!(
            ctx.global_style().visuals.panel_fill,
            mode.tokens().background
        );
    }

    #[test]
    fn requested_presets_are_distinct_and_persist() {
        let mut storage = MemoryStorage::default();
        let custom = ThemeMode::TokyoNight.tokens();
        let mut modes = Vec::new();
        for name in [
            "catppuccin",
            "dracula",
            "ayu",
            "dainty",
            "github",
            "atom-one-dark",
            "houston",
            "night-owl",
            "matcha",
        ] {
            let mode = ThemeMode::from_persisted(Some(name));
            assert_ne!(mode, ThemeMode::TokyoNight, "missing preset {name}");
            assert!(!modes.contains(&mode), "duplicate preset {name}");
            mode.save(custom, &mut storage);
            assert_eq!(ThemeMode::load(Some(&storage)), (mode, custom));
            modes.push(mode);
        }
    }

    #[test]
    fn theme_selection_round_trips_through_persistent_storage() {
        let mut storage = MemoryStorage::default();
        let custom = ThemeMode::TokyoNight.tokens();
        ThemeMode::TokyoDay.save(custom, &mut storage);
        assert_eq!(
            ThemeMode::load(Some(&storage)),
            (ThemeMode::TokyoDay, custom)
        );
        assert_eq!(
            ThemeMode::load(None),
            (ThemeMode::TokyoNight, ThemeMode::TokyoNight.tokens())
        );
        assert_eq!(
            ThemeMode::from_persisted(Some("unknown")),
            ThemeMode::TokyoNight
        );
    }

    #[test]
    fn edited_custom_palette_persists_and_can_reset_to_either_preset() {
        let mut storage = MemoryStorage::default();
        let mut edited = ThemeMode::TokyoNight.tokens();
        edited.primary = Color32::from_rgb(0x12, 0x34, 0x56);
        ThemeMode::Custom.save(edited, &mut storage);
        assert_eq!(ThemeMode::load(Some(&storage)), (ThemeMode::Custom, edited));
        assert_eq!(
            ThemeMode::TokyoNight.tokens(),
            ThemeMode::default().tokens()
        );
        assert_ne!(edited, ThemeMode::TokyoNight.tokens());
        assert_ne!(ThemeMode::TokyoDay.tokens(), ThemeMode::TokyoNight.tokens());
    }

    #[test]
    fn edited_custom_palette_can_reset_to_each_preset() {
        let mut edited_night = ThemeMode::TokyoNight.tokens();
        edited_night.primary = Color32::from_rgb(0x12, 0x34, 0x56);
        edited_night.background = Color32::from_rgb(0x65, 0x43, 0x21);
        assert_ne!(edited_night, ThemeMode::TokyoNight.tokens());
        let reset_night = ThemeMode::reset_custom_tokens(ThemeMode::TokyoNight);
        assert_eq!(reset_night, ThemeMode::TokyoNight.tokens());

        let mut edited_day = ThemeMode::TokyoNight.tokens();
        edited_day.primary = Color32::from_rgb(0x12, 0x34, 0x56);
        edited_day.background = Color32::from_rgb(0x65, 0x43, 0x21);
        assert_ne!(edited_day, ThemeMode::TokyoDay.tokens());
        let reset_day = ThemeMode::reset_custom_tokens(ThemeMode::TokyoDay);
        assert_eq!(reset_day, ThemeMode::TokyoDay.tokens());
    }

    #[test]
    fn custom_token_encoding_round_trips_and_rejects_invalid_data() {
        let mut custom = ThemeMode::TokyoNight.tokens();
        custom.primary = Color32::from_rgb(1, 2, 3);
        assert_eq!(ColorTokens::decode(&custom.encode()), Some(custom));
        assert_eq!(ColorTokens::decode("invalid"), None);
        assert_eq!(ColorTokens::decode("aé000"), None);
    }
}
