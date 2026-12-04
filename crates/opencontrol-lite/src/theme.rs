use slint::Color;

use crate::chart::ChartColors;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccentPreset {
    Indigo,
    Emerald,
    Cyan,
    Violet,
    Amber,
    Rose,
}

impl AccentPreset {
    pub const ALL: [Self; 6] = [
        Self::Indigo,
        Self::Emerald,
        Self::Cyan,
        Self::Violet,
        Self::Amber,
        Self::Rose,
    ];

    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "indigo" => Some(Self::Indigo),
            "emerald" => Some(Self::Emerald),
            "cyan" => Some(Self::Cyan),
            "violet" => Some(Self::Violet),
            "amber" => Some(Self::Amber),
            "rose" => Some(Self::Rose),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Indigo => "indigo",
            Self::Emerald => "emerald",
            Self::Cyan => "cyan",
            Self::Violet => "violet",
            Self::Amber => "amber",
            Self::Rose => "rose",
        }
    }

    pub fn index(self) -> i32 {
        match self {
            Self::Indigo => 0,
            Self::Emerald => 1,
            Self::Cyan => 2,
            Self::Violet => 3,
            Self::Amber => 4,
            Self::Rose => 5,
        }
    }

    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Indigo => [0x7C, 0x83, 0xFF],
            Self::Emerald => [0x10, 0xB9, 0x81],
            Self::Cyan => [0x06, 0xB6, 0xD4],
            Self::Violet => [0xA8, 0x55, 0xF7],
            Self::Amber => [0xF5, 0x9E, 0x0B],
            Self::Rose => [0xF4, 0x3F, 0x5E],
        }
    }

    pub fn color(self) -> Color {
        let [r, g, b] = self.rgb();
        Color::from_rgb_u8(r, g, b)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePreset {
    MidnightIndigo,
    ObsidianEmerald,
    NordFrost,
    CatppuccinMocha,
    CarbonOled,
    DaylightClean,
}

pub struct ThemePalette {
    pub dark_mode: bool,
    pub bg: Color,
    pub rail_bg: Color,
    pub card_bg: Color,
    pub border_col: Color,
    pub text_main: Color,
    pub text_muted: Color,
    pub chip_bg: Color,
    pub card_rgb: [u8; 3],
    pub grid_rgba: [u8; 4],
    pub mid_heat: [u8; 3],
    pub peak_heat: [u8; 3],
}

impl ThemePreset {
    pub const ALL: [Self; 6] = [
        Self::MidnightIndigo,
        Self::ObsidianEmerald,
        Self::NordFrost,
        Self::CatppuccinMocha,
        Self::CarbonOled,
        Self::DaylightClean,
    ];

    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "midnightIndigo" => Some(Self::MidnightIndigo),
            "obsidianEmerald" => Some(Self::ObsidianEmerald),
            "nordFrost" => Some(Self::NordFrost),
            "catppuccinMocha" => Some(Self::CatppuccinMocha),
            "carbonOled" => Some(Self::CarbonOled),
            "daylightClean" => Some(Self::DaylightClean),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::MidnightIndigo => "midnightIndigo",
            Self::ObsidianEmerald => "obsidianEmerald",
            Self::NordFrost => "nordFrost",
            Self::CatppuccinMocha => "catppuccinMocha",
            Self::CarbonOled => "carbonOled",
            Self::DaylightClean => "daylightClean",
        }
    }

    pub fn index(self) -> i32 {
        match self {
            Self::MidnightIndigo => 0,
            Self::ObsidianEmerald => 1,
            Self::NordFrost => 2,
            Self::CatppuccinMocha => 3,
            Self::CarbonOled => 4,
            Self::DaylightClean => 5,
        }
    }

    pub fn default_accent(self) -> AccentPreset {
        match self {
            Self::MidnightIndigo | Self::DaylightClean => AccentPreset::Indigo,
            Self::ObsidianEmerald => AccentPreset::Emerald,
            Self::NordFrost | Self::CarbonOled => AccentPreset::Cyan,
            Self::CatppuccinMocha => AccentPreset::Violet,
        }
    }

    pub fn palette(self) -> ThemePalette {
        match self {
            Self::MidnightIndigo => ThemePalette {
                dark_mode: true,
                bg: Color::from_rgb_u8(0x0B, 0x0E, 0x17),
                rail_bg: Color::from_rgb_u8(0x09, 0x0B, 0x12),
                card_bg: Color::from_rgb_u8(0x12, 0x16, 0x24),
                border_col: Color::from_rgb_u8(0x22, 0x29, 0x3D),
                text_main: Color::from_rgb_u8(0xF8, 0xFA, 0xFC),
                text_muted: Color::from_rgb_u8(0x94, 0xA3, 0xB8),
                chip_bg: Color::from_rgb_u8(0x1A, 0x20, 0x33),
                card_rgb: [0x12, 0x16, 0x24],
                grid_rgba: [42, 50, 76, 120],
                mid_heat: [0xC0, 0x84, 0xFC],
                peak_heat: [0xF4, 0x3F, 0x5E],
            },
            Self::ObsidianEmerald => ThemePalette {
                dark_mode: true,
                bg: Color::from_rgb_u8(0x0B, 0x0F, 0x14),
                rail_bg: Color::from_rgb_u8(0x08, 0x0B, 0x0F),
                card_bg: Color::from_rgb_u8(0x13, 0x19, 0x22),
                border_col: Color::from_rgb_u8(0x23, 0x2C, 0x3B),
                text_main: Color::from_rgb_u8(0xF8, 0xFA, 0xFC),
                text_muted: Color::from_rgb_u8(0x94, 0xA3, 0xB8),
                chip_bg: Color::from_rgb_u8(0x1A, 0x22, 0x2E),
                card_rgb: [0x13, 0x19, 0x22],
                grid_rgba: [35, 44, 59, 130],
                mid_heat: [0xF5, 0x9E, 0x0B],
                peak_heat: [0xF4, 0x3F, 0x5E],
            },
            Self::NordFrost => ThemePalette {
                dark_mode: true,
                bg: Color::from_rgb_u8(0x1B, 0x21, 0x2C),
                rail_bg: Color::from_rgb_u8(0x17, 0x1C, 0x26),
                card_bg: Color::from_rgb_u8(0x24, 0x2B, 0x38),
                border_col: Color::from_rgb_u8(0x33, 0x3D, 0x4F),
                text_main: Color::from_rgb_u8(0xEC, 0xEF, 0xF4),
                text_muted: Color::from_rgb_u8(0xA3, 0xB1, 0xC6),
                chip_bg: Color::from_rgb_u8(0x2E, 0x34, 0x40),
                card_rgb: [0x24, 0x2B, 0x38],
                grid_rgba: [59, 66, 82, 140],
                mid_heat: [0xEB, 0xCB, 0x8B],
                peak_heat: [0xBF, 0x61, 0x6A],
            },
            Self::CatppuccinMocha => ThemePalette {
                dark_mode: true,
                bg: Color::from_rgb_u8(0x18, 0x18, 0x25),
                rail_bg: Color::from_rgb_u8(0x11, 0x11, 0x1B),
                card_bg: Color::from_rgb_u8(0x1E, 0x1E, 0x2E),
                border_col: Color::from_rgb_u8(0x31, 0x32, 0x44),
                text_main: Color::from_rgb_u8(0xCD, 0xD6, 0xF4),
                text_muted: Color::from_rgb_u8(0xA6, 0xAD, 0xC8),
                chip_bg: Color::from_rgb_u8(0x28, 0x28, 0x3D),
                card_rgb: [0x1E, 0x1E, 0x2E],
                grid_rgba: [69, 71, 90, 130],
                mid_heat: [0xFA, 0xB3, 0x87],
                peak_heat: [0xF3, 0x8B, 0xA8],
            },
            Self::CarbonOled => ThemePalette {
                dark_mode: true,
                bg: Color::from_rgb_u8(0x00, 0x00, 0x00),
                rail_bg: Color::from_rgb_u8(0x00, 0x00, 0x00),
                card_bg: Color::from_rgb_u8(0x0B, 0x0E, 0x14),
                border_col: Color::from_rgb_u8(0x1C, 0x23, 0x30),
                text_main: Color::from_rgb_u8(0xF8, 0xFA, 0xFC),
                text_muted: Color::from_rgb_u8(0x94, 0xA3, 0xB8),
                chip_bg: Color::from_rgb_u8(0x12, 0x16, 0x20),
                card_rgb: [0x0B, 0x0E, 0x14],
                grid_rgba: [28, 35, 48, 140],
                mid_heat: [0xF5, 0x9E, 0x0B],
                peak_heat: [0xEF, 0x44, 0x44],
            },
            Self::DaylightClean => ThemePalette {
                dark_mode: false,
                bg: Color::from_rgb_u8(0xF4, 0xF6, 0xFA),
                rail_bg: Color::from_rgb_u8(0xEB, 0xEE, 0xF5),
                card_bg: Color::from_rgb_u8(0xFF, 0xFF, 0xFF),
                border_col: Color::from_rgb_u8(0xE2, 0xE8, 0xF0),
                text_main: Color::from_rgb_u8(0x0F, 0x17, 0x2A),
                text_muted: Color::from_rgb_u8(0x64, 0x74, 0x8B),
                chip_bg: Color::from_rgb_u8(0xF1, 0xF5, 0xF9),
                card_rgb: [0xFF, 0xFF, 0xFF],
                grid_rgba: [215, 222, 235, 180],
                mid_heat: [0xF5, 0x9E, 0x0B],
                peak_heat: [0xE1, 0x1D, 0x48],
            },
        }
    }

    pub fn chart_colors(self, accent: AccentPreset) -> ChartColors {
        let p = self.palette();
        ChartColors {
            bg: [p.card_rgb[0], p.card_rgb[1], p.card_rgb[2], 255],
            grid: p.grid_rgba,
            accent: accent.rgb(),
            mid_heat: p.mid_heat,
            peak_heat: p.peak_heat,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_and_accent_round_trip() {
        for preset in ThemePreset::ALL {
            assert_eq!(ThemePreset::from_name(preset.name()), Some(preset));
            let _ = preset.chart_colors(preset.default_accent());
        }
        for accent in AccentPreset::ALL {
            assert_eq!(AccentPreset::from_name(accent.name()), Some(accent));
        }
        assert!(ThemePreset::from_name("unknown").is_none());
        assert!(AccentPreset::from_name("unknown").is_none());
    }
}
