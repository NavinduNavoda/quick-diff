//! Color tokens (spec §6.1) with a truecolor → xterm-256 fallback.

use std::collections::HashMap;

use ratatui::style::Color;

/// An RGB triple.
pub type Rgb = [u8; 3];

/// Every color token in the spec, in the same order as the table in §6.1.
pub const TOKENS: &[(&str, &str)] = &[
    ("bg", "#161826"),
    ("surface", "#232532"),
    ("text", "#e9e9ed"),
    ("dim", "#9397ab"),
    ("lineno", "#75798c"),
    ("border", "#3f424d"),
    ("popup_border", "#595d6c"),
    ("sel_dim", "#292b31"),
    ("accent", "#9184d9"),
    ("accent_300", "#d2cefd"),
    ("accent_400", "#b5abfc"),
    ("accent_800", "#423a6a"),
    ("accent_900", "#2b2741"),
    ("add", "#82cb9b"),
    ("del", "#ed8b8b"),
    ("mod", "#e2bf76"),
    ("str", "#a6d0b3"),
    ("add_bg", "#182c1f"),
    ("del_bg", "#381e1e"),
    ("empty_bg", "#1f212b"),
];

/// A named color theme: overrides for every token in `TOKENS`.
pub struct Palette {
    pub id: &'static str,
    pub name: &'static str,
    pub tokens: &'static [(&'static str, &'static str)],
}

/// The built-in themes, in picker order. The first is the default.
pub const PALETTES: &[Palette] = &[
    Palette {
        id: "quickdiff",
        name: "Quick Diff",
        tokens: TOKENS,
    },
    Palette {
        id: "one-dark",
        name: "One Dark",
        tokens: &[
            ("bg", "#282c34"),
            ("surface", "#21252b"),
            ("text", "#abb2bf"),
            ("dim", "#7f848e"),
            ("lineno", "#636d83"),
            ("border", "#3e4451"),
            ("popup_border", "#545b69"),
            ("sel_dim", "#2c313c"),
            ("accent", "#61afef"),
            ("accent_300", "#61afef"),
            ("accent_400", "#c678dd"),
            ("accent_800", "#2f4a63"),
            ("accent_900", "#2c3a4d"),
            ("add", "#98c379"),
            ("del", "#e06c75"),
            ("mod", "#e5c07b"),
            ("str", "#98c379"),
            ("add_bg", "#2e3b2e"),
            ("del_bg", "#402d31"),
            ("empty_bg", "#23272e"),
        ],
    },
    Palette {
        id: "night-owl",
        name: "Night Owl",
        tokens: &[
            ("bg", "#011627"),
            ("surface", "#0b2942"),
            ("text", "#d6deeb"),
            ("dim", "#637777"),
            ("lineno", "#4b6479"),
            ("border", "#1d3b53"),
            ("popup_border", "#5f7e97"),
            ("sel_dim", "#0b253a"),
            ("accent", "#82aaff"),
            ("accent_300", "#82aaff"),
            ("accent_400", "#c792ea"),
            ("accent_800", "#234d70"),
            ("accent_900", "#1d3b53"),
            ("add", "#addb67"),
            ("del", "#ef5350"),
            ("mod", "#f78c6c"),
            ("str", "#ecc48d"),
            ("add_bg", "#1f3632"),
            ("del_bg", "#31222f"),
            ("empty_bg", "#01111d"),
        ],
    },
    Palette {
        id: "github-dark",
        name: "GitHub Dark",
        tokens: &[
            ("bg", "#0d1117"),
            ("surface", "#161b22"),
            ("text", "#e6edf3"),
            ("dim", "#8b949e"),
            ("lineno", "#6e7681"),
            ("border", "#30363d"),
            ("popup_border", "#484f58"),
            ("sel_dim", "#161b22"),
            ("accent", "#2f81f7"),
            ("accent_300", "#d2a8ff"),
            ("accent_400", "#ff7b72"),
            ("accent_800", "#1c3150"),
            ("accent_900", "#172b45"),
            ("add", "#3fb950"),
            ("del", "#f85149"),
            ("mod", "#d29922"),
            ("str", "#a5d6ff"),
            ("add_bg", "#12261e"),
            ("del_bg", "#301b1f"),
            ("empty_bg", "#010409"),
        ],
    },
];

/// An RGB color at the terminal's depth (truecolor, or nearest xterm-256).
pub fn rgb_color(v: Rgb, truecolor: bool) -> Color {
    if truecolor {
        Color::Rgb(v[0], v[1], v[2])
    } else {
        Color::Indexed(nearest_256(v))
    }
}

/// The palette with this id, if there is one.
pub fn palette(id: &str) -> Option<&'static Palette> {
    PALETTES.iter().find(|p| p.id == id)
}

/// Resolved theme: every token as a ratatui color, already mapped to the
/// terminal's color depth.
#[derive(Debug, Clone)]
pub struct Theme {
    pub bg: Color,
    pub surface: Color,
    pub text: Color,
    pub dim: Color,
    pub lineno: Color,
    pub border: Color,
    pub popup_border: Color,
    pub sel_dim: Color,
    pub accent: Color,
    pub accent_300: Color,
    pub accent_400: Color,
    pub accent_800: Color,
    pub accent_900: Color,
    pub add: Color,
    pub del: Color,
    pub modc: Color,
    pub str_: Color,
    pub add_bg: Color,
    pub del_bg: Color,
    pub empty_bg: Color,
    /// Selection (accent at 30%) blended over each line background.
    pub sel_on_bg: Color,
    pub sel_on_add: Color,
    pub sel_on_cur: Color,
    /// Raw RGB of the accent, used for the terminal cursor color (OSC 12).
    pub accent_rgb: Rgb,
}

pub fn parse_hex(s: &str) -> Option<Rgb> {
    let s = s.trim().strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// `top` at `alpha` over `base`.
pub fn blend(top: Rgb, base: Rgb, alpha: f32) -> Rgb {
    let mix = |t: u8, b: u8| (t as f32 * alpha + b as f32 * (1.0 - alpha)).round() as u8;
    [
        mix(top[0], base[0]),
        mix(top[1], base[1]),
        mix(top[2], base[2]),
    ]
}

/// Nearest xterm-256 color index (6×6×6 cube or the 24-step gray ramp).
pub fn nearest_256(c: Rgb) -> u8 {
    const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let idx = |v: u8| -> usize {
        let mut best = 0;
        for (i, s) in STEPS.iter().enumerate() {
            if (*s as i32 - v as i32).abs() < (STEPS[best] as i32 - v as i32).abs() {
                best = i;
            }
        }
        best
    };
    let dist = |a: Rgb, b: Rgb| -> i32 {
        let d = |x: u8, y: u8| (x as i32 - y as i32).pow(2);
        d(a[0], b[0]) * 3 + d(a[1], b[1]) * 4 + d(a[2], b[2]) * 2
    };
    let (ri, gi, bi) = (idx(c[0]), idx(c[1]), idx(c[2]));
    let cube = [STEPS[ri], STEPS[gi], STEPS[bi]];
    let cube_idx = 16 + 36 * ri + 6 * gi + bi;
    let avg = (c[0] as u32 + c[1] as u32 + c[2] as u32) / 3;
    let gray_i = if avg < 8 { 0 } else { ((avg - 8) / 10).min(23) };
    let g = (8 + gray_i * 10) as u8;
    if dist(c, [g, g, g]) < dist(c, cube) {
        (232 + gray_i) as u8
    } else {
        cube_idx as u8
    }
}

impl Theme {
    /// The default theme plus `[theme]` overrides.
    #[cfg(test)]
    pub fn new(overrides: &HashMap<String, String>, truecolor: bool) -> Theme {
        Theme::named(PALETTES[0].id, overrides, truecolor)
    }

    /// A built-in theme (unknown ids fall back to the default), then the
    /// user's `[theme]` overrides on top.
    pub fn named(id: &str, overrides: &HashMap<String, String>, truecolor: bool) -> Theme {
        let mut map: HashMap<&str, Rgb> = TOKENS
            .iter()
            .map(|(k, v)| (*k, parse_hex(v).expect("valid default")))
            .collect();
        for (k, v) in palette(id).map(|p| p.tokens).unwrap_or(&[]) {
            if let (Some(slot), Some(rgb)) = (map.get_mut(k), parse_hex(v)) {
                *slot = rgb;
            }
        }
        for (k, v) in overrides {
            if let (Some(slot), Some(rgb)) = (map.get_mut(k.as_str()), parse_hex(v)) {
                *slot = rgb;
            }
        }
        let rgb = |k: &str| map[k];
        let c = |v: Rgb| -> Color {
            if truecolor {
                Color::Rgb(v[0], v[1], v[2])
            } else {
                Color::Indexed(nearest_256(v))
            }
        };
        let t = |k: &str| c(rgb(k));
        let sel = |base: &str| c(blend(rgb("accent"), rgb(base), 0.3));
        Theme {
            bg: t("bg"),
            surface: t("surface"),
            text: t("text"),
            dim: t("dim"),
            lineno: t("lineno"),
            border: t("border"),
            popup_border: t("popup_border"),
            sel_dim: t("sel_dim"),
            accent: t("accent"),
            accent_300: t("accent_300"),
            accent_400: t("accent_400"),
            accent_800: t("accent_800"),
            accent_900: t("accent_900"),
            add: t("add"),
            del: t("del"),
            modc: t("mod"),
            str_: t("str"),
            add_bg: t("add_bg"),
            del_bg: t("del_bg"),
            empty_bg: t("empty_bg"),
            sel_on_bg: sel("bg"),
            sel_on_add: sel("add_bg"),
            sel_on_cur: sel("sel_dim"),
            accent_rgb: rgb("accent"),
        }
    }

    /// Selection color over a given line background.
    pub fn selection_over(&self, bg: Color) -> Color {
        if bg == self.add_bg {
            self.sel_on_add
        } else if bg == self.sel_dim {
            self.sel_on_cur
        } else {
            self.sel_on_bg
        }
    }
}

/// Decide whether to use truecolor: `COLORTERM` is `truecolor`/`24bit`, or forced.
pub fn detect_truecolor(setting: &str) -> bool {
    match setting {
        "always" => true,
        "never" => false,
        _ => matches!(
            std::env::var("COLORTERM").as_deref(),
            Ok("truecolor") | Ok("24bit")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex() {
        assert_eq!(parse_hex("#9184d9"), Some([0x91, 0x84, 0xd9]));
        assert_eq!(parse_hex("9184d9"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
    }

    #[test]
    fn maps_to_256() {
        assert_eq!(nearest_256([0, 0, 0]), 16);
        assert_eq!(nearest_256([255, 255, 255]), 231);
        assert_eq!(nearest_256([255, 0, 0]), 196);
        // a dark gray lands on the gray ramp
        let g = nearest_256([0x16, 0x18, 0x26]);
        assert!(g >= 232 || g == 16 || g == 17, "{g}");
    }

    #[test]
    fn palettes_define_every_token() {
        for p in PALETTES {
            for (k, _) in TOKENS {
                let v = p.tokens.iter().find(|(t, _)| t == k);
                assert!(v.is_some(), "{} is missing {k}", p.id);
                assert!(parse_hex(v.unwrap().1).is_some(), "{} {k}", p.id);
            }
        }
        let a = Theme::named("one-dark", &HashMap::new(), true);
        assert_eq!(a.bg, Color::Rgb(0x28, 0x2c, 0x34));
        let n = Theme::named("night-owl", &HashMap::new(), true);
        assert_eq!(n.bg, Color::Rgb(0x01, 0x16, 0x27));
        let g = Theme::named("github-dark", &HashMap::new(), true);
        assert_eq!(g.bg, Color::Rgb(0x0d, 0x11, 0x17));
        // unknown ids fall back to the default; overrides still win
        let mut o = HashMap::new();
        o.insert("bg".to_string(), "#000000".to_string());
        assert_eq!(
            Theme::named("nope", &HashMap::new(), true).bg,
            Theme::new(&HashMap::new(), true).bg
        );
        assert_eq!(Theme::named("night-owl", &o, true).bg, Color::Rgb(0, 0, 0));
    }

    #[test]
    fn overrides_apply() {
        let mut o = HashMap::new();
        o.insert("accent".to_string(), "#ff0000".to_string());
        let t = Theme::new(&o, true);
        assert_eq!(t.accent, Color::Rgb(255, 0, 0));
        let t = Theme::new(&o, false);
        assert_eq!(t.accent, Color::Indexed(196));
    }
}
