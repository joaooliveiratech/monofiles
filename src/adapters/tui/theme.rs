use ratatui::style::{Color, Style};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonoTheme {
    pub name: &'static str,
    pub is_light: bool,
    pub bg: Color,
    pub surface: Color,
    pub raised: Color,
    pub fg: Color,
    pub highlight: Color,
    pub selected: Color,
    pub selected_fg: Color,
    pub accent: Color,
    pub success: Color,
    pub error: Color,
    pub warning: Color,
    pub subtle: Color,
    pub border: Color,
    pub cyan: Color,
    pub orange: Color,
    pub magenta: Color,
    pub mono: Color,
    pub brand_accent: Color,
}

impl MonoTheme {
    /// Background for main canvas and panels.
    /// Dark themes inherit the terminal's native background (`Color::Reset`) to match
    /// the Mono TUI standard (`monogit`, `monobox`, `monostack`) and blend seamlessly
    /// with transparent or custom-themed terminals. Light themes paint an explicit
    /// background so dark foreground text stays crisp on dark terminals.
    pub fn canvas_bg(&self) -> Color {
        if self.is_light { self.bg } else { Color::Reset }
    }

    /// Background for top/bottom chrome bars (header & footer).
    pub fn bar_bg(&self) -> Color {
        if self.is_light {
            self.surface
        } else {
            Color::Reset
        }
    }

    /// Elevated surface for floating modals.
    pub fn modal_bg(&self) -> Color {
        self.surface
    }

    /// Subtle tinted surface for Markdown code blocks and inline code.
    pub fn code_bg(&self) -> Color {
        self.surface
    }

    pub fn base_style(&self) -> Style {
        Style::default().bg(self.canvas_bg()).fg(self.fg)
    }

    pub fn bar_style(&self) -> Style {
        Style::default().bg(self.bar_bg()).fg(self.fg)
    }

    /// Adapts RGB syntax highlight colors so they stay legible on both dark and light themes.
    pub fn adapt_syntax_color(&self, r: u8, g: u8, b: u8) -> Color {
        let luma = (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000;
        if self.is_light {
            if luma > 155 {
                let scale = 0.58;
                Color::Rgb(
                    (r as f32 * scale) as u8,
                    (g as f32 * scale) as u8,
                    (b as f32 * scale) as u8,
                )
            } else {
                Color::Rgb(r, g, b)
            }
        } else if luma < 115 {
            Color::Rgb(
                r.saturating_add(44),
                g.saturating_add(48),
                b.saturating_add(56),
            )
        } else {
            Color::Rgb(r, g, b)
        }
    }
}

pub const THEMES: &[MonoTheme] = &[
    MonoTheme {
        name: "Tokyo Night",
        is_light: false,
        bg: Color::Rgb(0x1a, 0x1b, 0x26),
        surface: Color::Rgb(0x24, 0x28, 0x3b),
        raised: Color::Rgb(0x29, 0x2e, 0x42),
        fg: Color::Rgb(0xc0, 0xca, 0xf5),
        highlight: Color::Rgb(0x7a, 0xa2, 0xf7),
        selected: Color::Rgb(0x36, 0x4a, 0x82),
        selected_fg: Color::Rgb(0xff, 0xff, 0xff),
        accent: Color::Rgb(0xbb, 0x9a, 0xf7),
        success: Color::Rgb(0x9e, 0xce, 0x6a),
        error: Color::Rgb(0xf7, 0x76, 0x8e),
        warning: Color::Rgb(0xe0, 0xaf, 0x68),
        subtle: Color::Rgb(0x56, 0x5f, 0x89),
        border: Color::Rgb(0x41, 0x48, 0x68),
        cyan: Color::Rgb(0x7d, 0xcf, 0xff),
        orange: Color::Rgb(0xff, 0x9e, 0x64),
        magenta: Color::Rgb(0xbb, 0x9a, 0xf7),
        mono: Color::Rgb(0xd7, 0xd7, 0xd7),
        brand_accent: Color::Rgb(0xb8, 0xff, 0x3d),
    },
    MonoTheme {
        name: "Tokyo Night Storm",
        is_light: false,
        bg: Color::Rgb(0x1f, 0x23, 0x35),
        surface: Color::Rgb(0x29, 0x2e, 0x42),
        raised: Color::Rgb(0x33, 0x39, 0x52),
        fg: Color::Rgb(0xc0, 0xca, 0xf5),
        highlight: Color::Rgb(0x7a, 0xa2, 0xf7),
        selected: Color::Rgb(0x36, 0x4a, 0x82),
        selected_fg: Color::Rgb(0xff, 0xff, 0xff),
        accent: Color::Rgb(0xbb, 0x9a, 0xf7),
        success: Color::Rgb(0x9e, 0xce, 0x6a),
        error: Color::Rgb(0xf7, 0x76, 0x8e),
        warning: Color::Rgb(0xe0, 0xaf, 0x68),
        subtle: Color::Rgb(0x63, 0x6d, 0xa6),
        border: Color::Rgb(0x41, 0x48, 0x68),
        cyan: Color::Rgb(0x7d, 0xcf, 0xff),
        orange: Color::Rgb(0xff, 0x9e, 0x64),
        magenta: Color::Rgb(0xc0, 0x99, 0xff),
        mono: Color::Rgb(0xe2, 0xe8, 0xf0),
        brand_accent: Color::Rgb(0x7d, 0xcf, 0xff),
    },
    MonoTheme {
        name: "Catppuccin Mocha",
        is_light: false,
        bg: Color::Rgb(0x18, 0x18, 0x25),
        surface: Color::Rgb(0x1e, 0x1e, 0x2e),
        raised: Color::Rgb(0x2a, 0x2b, 0x3d),
        fg: Color::Rgb(0xcd, 0xd6, 0xf4),
        highlight: Color::Rgb(0x89, 0xb4, 0xfa),
        selected: Color::Rgb(0x31, 0x32, 0x44),
        selected_fg: Color::Rgb(0xff, 0xff, 0xff),
        accent: Color::Rgb(0xcb, 0xa6, 0xf7),
        success: Color::Rgb(0xa6, 0xe3, 0xa1),
        error: Color::Rgb(0xf3, 0x8b, 0xa8),
        warning: Color::Rgb(0xf9, 0xe2, 0xaf),
        subtle: Color::Rgb(0x6c, 0x70, 0x86),
        border: Color::Rgb(0x45, 0x47, 0x5a),
        cyan: Color::Rgb(0x89, 0xdc, 0xeb),
        orange: Color::Rgb(0xfa, 0xb3, 0x87),
        magenta: Color::Rgb(0xf5, 0xc2, 0xe7),
        mono: Color::Rgb(0xcd, 0xd6, 0xf4),
        brand_accent: Color::Rgb(0xa6, 0xe3, 0xa1),
    },
    MonoTheme {
        name: "Catppuccin Macchiato",
        is_light: false,
        bg: Color::Rgb(0x1e, 0x20, 0x30),
        surface: Color::Rgb(0x24, 0x27, 0x3a),
        raised: Color::Rgb(0x30, 0x34, 0x4c),
        fg: Color::Rgb(0xca, 0xd3, 0xf5),
        highlight: Color::Rgb(0x8a, 0xad, 0xf4),
        selected: Color::Rgb(0x36, 0x3a, 0x4f),
        selected_fg: Color::Rgb(0xff, 0xff, 0xff),
        accent: Color::Rgb(0xc6, 0xa0, 0xf6),
        success: Color::Rgb(0xa6, 0xda, 0x95),
        error: Color::Rgb(0xed, 0x87, 0x96),
        warning: Color::Rgb(0xee, 0xd4, 0x9f),
        subtle: Color::Rgb(0x6e, 0x73, 0x8d),
        border: Color::Rgb(0x49, 0x4d, 0x64),
        cyan: Color::Rgb(0x91, 0xd7, 0xe3),
        orange: Color::Rgb(0xf5, 0xa9, 0x7f),
        magenta: Color::Rgb(0xf5, 0xbd, 0xe6),
        mono: Color::Rgb(0xca, 0xd3, 0xf5),
        brand_accent: Color::Rgb(0x8b, 0xd5, 0xca),
    },
    MonoTheme {
        name: "Dracula",
        is_light: false,
        bg: Color::Rgb(0x28, 0x2a, 0x36),
        surface: Color::Rgb(0x34, 0x37, 0x46),
        raised: Color::Rgb(0x44, 0x47, 0x5a),
        fg: Color::Rgb(0xf8, 0xf8, 0xf2),
        highlight: Color::Rgb(0xbd, 0x93, 0xf9),
        selected: Color::Rgb(0x44, 0x47, 0x5a),
        selected_fg: Color::Rgb(0xff, 0xff, 0xff),
        accent: Color::Rgb(0xff, 0x79, 0xc6),
        success: Color::Rgb(0x50, 0xfa, 0x7b),
        error: Color::Rgb(0xff, 0x55, 0x55),
        warning: Color::Rgb(0xf1, 0xfa, 0x8c),
        subtle: Color::Rgb(0x62, 0x72, 0xa4),
        border: Color::Rgb(0x44, 0x47, 0x5a),
        cyan: Color::Rgb(0x8b, 0xe9, 0xfd),
        orange: Color::Rgb(0xff, 0xb8, 0x6c),
        magenta: Color::Rgb(0xff, 0x79, 0xc6),
        mono: Color::Rgb(0xf8, 0xf8, 0xf2),
        brand_accent: Color::Rgb(0x50, 0xfa, 0x7b),
    },
    MonoTheme {
        name: "Nord",
        is_light: false,
        bg: Color::Rgb(0x2e, 0x34, 0x40),
        surface: Color::Rgb(0x3b, 0x42, 0x52),
        raised: Color::Rgb(0x43, 0x4c, 0x5e),
        fg: Color::Rgb(0xe5, 0xe9, 0xf0),
        highlight: Color::Rgb(0x88, 0xc0, 0xd0),
        selected: Color::Rgb(0x43, 0x4c, 0x5e),
        selected_fg: Color::Rgb(0xec, 0xef, 0xf4),
        accent: Color::Rgb(0xb4, 0x8e, 0xad),
        success: Color::Rgb(0xa3, 0xbe, 0x8c),
        error: Color::Rgb(0xbf, 0x61, 0x6a),
        warning: Color::Rgb(0xeb, 0xcb, 0x8b),
        subtle: Color::Rgb(0x61, 0x6e, 0x88),
        border: Color::Rgb(0x43, 0x4c, 0x5e),
        cyan: Color::Rgb(0x8f, 0xbc, 0xbb),
        orange: Color::Rgb(0xd0, 0x87, 0x70),
        magenta: Color::Rgb(0xb4, 0x8e, 0xad),
        mono: Color::Rgb(0xec, 0xef, 0xf4),
        brand_accent: Color::Rgb(0x88, 0xc0, 0xd0),
    },
    MonoTheme {
        name: "Gruvbox",
        is_light: false,
        bg: Color::Rgb(0x28, 0x28, 0x28),
        surface: Color::Rgb(0x3c, 0x38, 0x36),
        raised: Color::Rgb(0x50, 0x49, 0x45),
        fg: Color::Rgb(0xeb, 0xdb, 0xb2),
        highlight: Color::Rgb(0xfe, 0x80, 0x19),
        selected: Color::Rgb(0x50, 0x49, 0x45),
        selected_fg: Color::Rgb(0xfb, 0xf1, 0xc7),
        accent: Color::Rgb(0xd3, 0x86, 0x9b),
        success: Color::Rgb(0xb8, 0xbb, 0x26),
        error: Color::Rgb(0xfb, 0x49, 0x34),
        warning: Color::Rgb(0xfa, 0xbd, 0x2f),
        subtle: Color::Rgb(0x92, 0x83, 0x74),
        border: Color::Rgb(0x50, 0x49, 0x45),
        cyan: Color::Rgb(0x8e, 0xc0, 0x7c),
        orange: Color::Rgb(0xfe, 0x80, 0x19),
        magenta: Color::Rgb(0xd3, 0x86, 0x9b),
        mono: Color::Rgb(0xfb, 0xf1, 0xc7),
        brand_accent: Color::Rgb(0xb8, 0xbb, 0x26),
    },
    MonoTheme {
        name: "Kanagawa",
        is_light: false,
        bg: Color::Rgb(0x16, 0x16, 0x1d),
        surface: Color::Rgb(0x1f, 0x1f, 0x28),
        raised: Color::Rgb(0x2a, 0x2a, 0x37),
        fg: Color::Rgb(0xdc, 0xd7, 0xba),
        highlight: Color::Rgb(0x7e, 0x9c, 0xd8),
        selected: Color::Rgb(0x2d, 0x4f, 0x67),
        selected_fg: Color::Rgb(0xff, 0xff, 0xff),
        accent: Color::Rgb(0x95, 0x7f, 0xb8),
        success: Color::Rgb(0x98, 0xbb, 0x6c),
        error: Color::Rgb(0xe8, 0x24, 0x24),
        warning: Color::Rgb(0xe6, 0xc3, 0x84),
        subtle: Color::Rgb(0x72, 0x71, 0x69),
        border: Color::Rgb(0x36, 0x36, 0x46),
        cyan: Color::Rgb(0x7f, 0xb4, 0xca),
        orange: Color::Rgb(0xff, 0xa0, 0x66),
        magenta: Color::Rgb(0xd2, 0x7e, 0x99),
        mono: Color::Rgb(0xdc, 0xd7, 0xba),
        brand_accent: Color::Rgb(0xff, 0xa0, 0x66),
    },
    MonoTheme {
        name: "Rose Pine",
        is_light: false,
        bg: Color::Rgb(0x19, 0x17, 0x24),
        surface: Color::Rgb(0x1f, 0x1d, 0x2e),
        raised: Color::Rgb(0x26, 0x23, 0x3a),
        fg: Color::Rgb(0xe0, 0xde, 0xf4),
        highlight: Color::Rgb(0xeb, 0xbc, 0xba),
        selected: Color::Rgb(0x26, 0x23, 0x3a),
        selected_fg: Color::Rgb(0xff, 0xff, 0xff),
        accent: Color::Rgb(0xc4, 0xa7, 0xe7),
        success: Color::Rgb(0x9c, 0xcf, 0xd8),
        error: Color::Rgb(0xeb, 0x6f, 0x92),
        warning: Color::Rgb(0xf6, 0xc1, 0x77),
        subtle: Color::Rgb(0x6e, 0x6a, 0x86),
        border: Color::Rgb(0x40, 0x3d, 0x52),
        cyan: Color::Rgb(0x9c, 0xcf, 0xd8),
        orange: Color::Rgb(0xf6, 0xc1, 0x77),
        magenta: Color::Rgb(0xc4, 0xa7, 0xe7),
        mono: Color::Rgb(0xe0, 0xde, 0xf4),
        brand_accent: Color::Rgb(0xeb, 0x6f, 0x92),
    },
    MonoTheme {
        name: "Everforest",
        is_light: false,
        bg: Color::Rgb(0x23, 0x2a, 0x2e),
        surface: Color::Rgb(0x2d, 0x35, 0x3b),
        raised: Color::Rgb(0x37, 0x41, 0x45),
        fg: Color::Rgb(0xd3, 0xc6, 0xaa),
        highlight: Color::Rgb(0xa7, 0xc0, 0x80),
        selected: Color::Rgb(0x3d, 0x48, 0x4d),
        selected_fg: Color::Rgb(0xff, 0xff, 0xff),
        accent: Color::Rgb(0xd6, 0x99, 0xb6),
        success: Color::Rgb(0xa7, 0xc0, 0x80),
        error: Color::Rgb(0xe6, 0x7e, 0x80),
        warning: Color::Rgb(0xdb, 0xbc, 0x7f),
        subtle: Color::Rgb(0x7a, 0x84, 0x78),
        border: Color::Rgb(0x47, 0x52, 0x58),
        cyan: Color::Rgb(0x83, 0xc0, 0x92),
        orange: Color::Rgb(0xe6, 0x98, 0x75),
        magenta: Color::Rgb(0xd6, 0x99, 0xb6),
        mono: Color::Rgb(0xd3, 0xc6, 0xaa),
        brand_accent: Color::Rgb(0x83, 0xc0, 0x92),
    },
    MonoTheme {
        name: "Monokai",
        is_light: false,
        bg: Color::Rgb(0x27, 0x28, 0x22),
        surface: Color::Rgb(0x38, 0x3a, 0x30),
        raised: Color::Rgb(0x49, 0x48, 0x3e),
        fg: Color::Rgb(0xf8, 0xf8, 0xf2),
        highlight: Color::Rgb(0xa6, 0xe2, 0x2e),
        selected: Color::Rgb(0x49, 0x48, 0x3e),
        selected_fg: Color::Rgb(0xff, 0xff, 0xff),
        accent: Color::Rgb(0xf9, 0x26, 0x72),
        success: Color::Rgb(0xa6, 0xe2, 0x2e),
        error: Color::Rgb(0xf9, 0x26, 0x72),
        warning: Color::Rgb(0xe6, 0xdb, 0x74),
        subtle: Color::Rgb(0x75, 0x71, 0x5e),
        border: Color::Rgb(0x49, 0x48, 0x3e),
        cyan: Color::Rgb(0x66, 0xd9, 0xef),
        orange: Color::Rgb(0xfd, 0x97, 0x1f),
        magenta: Color::Rgb(0xae, 0x81, 0xff),
        mono: Color::Rgb(0xf8, 0xf8, 0xf2),
        brand_accent: Color::Rgb(0xa6, 0xe2, 0x2e),
    },
    MonoTheme {
        name: "One Dark",
        is_light: false,
        bg: Color::Rgb(0x28, 0x2c, 0x34),
        surface: Color::Rgb(0x32, 0x38, 0x42),
        raised: Color::Rgb(0x3e, 0x44, 0x52),
        fg: Color::Rgb(0xab, 0xb2, 0xbf),
        highlight: Color::Rgb(0x61, 0xaf, 0xef),
        selected: Color::Rgb(0x3e, 0x44, 0x52),
        selected_fg: Color::Rgb(0xff, 0xff, 0xff),
        accent: Color::Rgb(0xc6, 0x78, 0xdd),
        success: Color::Rgb(0x98, 0xc3, 0x79),
        error: Color::Rgb(0xe0, 0x6c, 0x75),
        warning: Color::Rgb(0xe5, 0xc0, 0x7b),
        subtle: Color::Rgb(0x5c, 0x63, 0x70),
        border: Color::Rgb(0x3e, 0x44, 0x52),
        cyan: Color::Rgb(0x56, 0xb6, 0xc2),
        orange: Color::Rgb(0xd1, 0x9a, 0x66),
        magenta: Color::Rgb(0xc6, 0x78, 0xdd),
        mono: Color::Rgb(0xd7, 0xda, 0xe0),
        brand_accent: Color::Rgb(0x98, 0xc3, 0x79),
    },
    MonoTheme {
        name: "Solarized Dark",
        is_light: false,
        bg: Color::Rgb(0x00, 0x2b, 0x36),
        surface: Color::Rgb(0x07, 0x36, 0x42),
        raised: Color::Rgb(0x0d, 0x4a, 0x59),
        fg: Color::Rgb(0x93, 0xa1, 0xa1),
        highlight: Color::Rgb(0x26, 0x8b, 0xd2),
        selected: Color::Rgb(0x0d, 0x4a, 0x59),
        selected_fg: Color::Rgb(0xfd, 0xf6, 0xe3),
        accent: Color::Rgb(0x6c, 0x71, 0xc4),
        success: Color::Rgb(0x85, 0x99, 0x00),
        error: Color::Rgb(0xdc, 0x32, 0x2f),
        warning: Color::Rgb(0xb5, 0x89, 0x00),
        subtle: Color::Rgb(0x58, 0x6e, 0x75),
        border: Color::Rgb(0x1c, 0x4d, 0x59),
        cyan: Color::Rgb(0x2a, 0xa1, 0x98),
        orange: Color::Rgb(0xcb, 0x4b, 0x16),
        magenta: Color::Rgb(0xd3, 0x36, 0x82),
        mono: Color::Rgb(0xee, 0xe8, 0xd5),
        brand_accent: Color::Rgb(0x2a, 0xa1, 0x98),
    },
    MonoTheme {
        name: "Catppuccin Latte",
        is_light: true,
        bg: Color::Rgb(0xef, 0xf1, 0xf5),
        surface: Color::Rgb(0xe6, 0xe9, 0xef),
        raised: Color::Rgb(0xdc, 0xe0, 0xe8),
        fg: Color::Rgb(0x4c, 0x4f, 0x69),
        highlight: Color::Rgb(0x1e, 0x66, 0xf5),
        selected: Color::Rgb(0xcc, 0xd0, 0xda),
        selected_fg: Color::Rgb(0x1e, 0x20, 0x30),
        accent: Color::Rgb(0x88, 0x39, 0xef),
        success: Color::Rgb(0x40, 0xa0, 0x2b),
        error: Color::Rgb(0xd2, 0x0f, 0x39),
        warning: Color::Rgb(0xdf, 0x8e, 0x1d),
        subtle: Color::Rgb(0x8c, 0x8f, 0xa1),
        border: Color::Rgb(0xbc, 0xc0, 0xcc),
        cyan: Color::Rgb(0x04, 0xa5, 0xe5),
        orange: Color::Rgb(0xfe, 0x64, 0x0b),
        magenta: Color::Rgb(0xea, 0x76, 0xcb),
        mono: Color::Rgb(0x4c, 0x4f, 0x69),
        brand_accent: Color::Rgb(0x17, 0x92, 0x99),
    },
];

pub fn theme_by_name(name: &str) -> &'static MonoTheme {
    THEMES
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(name))
        .unwrap_or(&THEMES[0])
}
