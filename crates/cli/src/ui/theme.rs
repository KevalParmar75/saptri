use ratatui::style::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    ResearchDark,
    MidnightContrast,
    NordicSlate,
}

impl ThemeKind {
    pub fn all() -> &'static [ThemeKind] {
        &[Self::ResearchDark, Self::MidnightContrast, Self::NordicSlate]
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ResearchDark => "Saptri Dark",
            Self::MidnightContrast => "Midnight Contrast",
            Self::NordicSlate => "Nordic Slate",
        }
    }

    pub fn theme(self) -> Theme {
        match self {
            Self::ResearchDark => Theme::research_dark(),
            Self::MidnightContrast => Theme::midnight_contrast(),
            Self::NordicSlate => Theme::nordic_slate(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub bg: Color,
    pub surface: Color,
    pub surface_alt: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub accent: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub border: Color,
    pub border_focused: Color,
}

impl Theme {
    pub const fn research_dark() -> Self {
        Self {
            bg: Color::Rgb(0x0D, 0x10, 0x16),             // #0D1016
            surface: Color::Rgb(0x17, 0x1B, 0x23),        // #171B23
            surface_alt: Color::Rgb(0x1D, 0x23, 0x30),    // #1D2330
            text_primary: Color::Rgb(0xE8, 0xEA, 0xF0),   // #E8EAF0
            text_secondary: Color::Rgb(0x92, 0x9A, 0xAA), // #929AAA
            accent: Color::Rgb(0xA7, 0x8B, 0xFA),         // #A78BFA
            success: Color::Rgb(0x65, 0xC9, 0x95),        // #65C995
            warning: Color::Rgb(0xE9, 0xB8, 0x6B),        // #E9B86B
            error: Color::Rgb(0xEF, 0x73, 0x73),          // #EF7373
            border: Color::Rgb(0x29, 0x2F, 0x3B),         // #292F3B
            border_focused: Color::Rgb(0xA7, 0x8B, 0xFA), // #A78BFA
        }
    }

    pub const fn midnight_contrast() -> Self {
        Self {
            bg: Color::Rgb(0x09, 0x0B, 0x0F),
            surface: Color::Rgb(0x13, 0x17, 0x1F),
            surface_alt: Color::Rgb(0x1B, 0x21, 0x2C),
            text_primary: Color::Rgb(0xF3, 0xF5, 0xF9),
            text_secondary: Color::Rgb(0x9E, 0xA7, 0xB8),
            accent: Color::Rgb(0x60, 0xA5, 0xFA),
            success: Color::Rgb(0x4A, 0xDE, 0x80),
            warning: Color::Rgb(0xFB, 0xBF, 0x24),
            error: Color::Rgb(0xF8, 0x71, 0x71),
            border: Color::Rgb(0x2E, 0x36, 0x44),
            border_focused: Color::Rgb(0x60, 0xA5, 0xFA),
        }
    }

    pub const fn nordic_slate() -> Self {
        Self {
            bg: Color::Rgb(0x14, 0x18, 0x1E),
            surface: Color::Rgb(0x1E, 0x23, 0x2C),
            surface_alt: Color::Rgb(0x26, 0x2D, 0x38),
            text_primary: Color::Rgb(0xEC, 0xEF, 0xF4),
            text_secondary: Color::Rgb(0x8E, 0x99, 0xA8),
            accent: Color::Rgb(0x88, 0xC0, 0xD0),
            success: Color::Rgb(0xA3, 0xBE, 0x8C),
            warning: Color::Rgb(0xEB, 0xCB, 0x8B),
            error: Color::Rgb(0xBF, 0x61, 0x6A),
            border: Color::Rgb(0x38, 0x40, 0x4F),
            border_focused: Color::Rgb(0x88, 0xC0, 0xD0),
        }
    }
}
