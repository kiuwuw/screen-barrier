use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    SakugaBw,
    IceCyan,
    CrimsonFlash,
    GoldenAura,
    KawaiiPop,
    VioletVortex,
    BrutalImpact,
}

impl Theme {
    pub const ALL: [Theme; 7] = [
        Theme::SakugaBw,
        Theme::IceCyan,
        Theme::CrimsonFlash,
        Theme::GoldenAura,
        Theme::KawaiiPop,
        Theme::VioletVortex,
        Theme::BrutalImpact,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Theme::SakugaBw => "sakuga_bw",
            Theme::IceCyan => "ice_cyan",
            Theme::CrimsonFlash => "crimson_flash",
            Theme::GoldenAura => "golden_aura",
            Theme::KawaiiPop => "kawaii_pop",
            Theme::VioletVortex => "violet_vortex",
            Theme::BrutalImpact => "brutal_impact",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Theme::SakugaBw => "1. Rough Sakuga (Hitam Putih)",
            Theme::IceCyan => "2. Ice Cyan Katana",
            Theme::CrimsonFlash => "3. Crimson Black Flash",
            Theme::GoldenAura => "4. Golden Aura Burst",
            Theme::KawaiiPop => "5. Kawaii Chibi Pop",
            Theme::VioletVortex => "6. Violet Cosmic Vortex",
            Theme::BrutalImpact => "7. Brutal Fullscreen Impact (Layar Geter)",
        }
    }

    pub fn from_id(s: &str) -> Self {
        match s.trim() {
            "ice_cyan" => Theme::IceCyan,
            "crimson_flash" => Theme::CrimsonFlash,
            "golden_aura" => Theme::GoldenAura,
            "kawaii_pop" => Theme::KawaiiPop,
            "violet_vortex" => Theme::VioletVortex,
            "brutal_impact" => Theme::BrutalImpact,
            _ => Theme::SakugaBw,
        }
    }

    /// Returns (primary_core, secondary_accent, outline_or_rim)
    pub fn palette(self) -> ((u8, u8, u8), (u8, u8, u8), (u8, u8, u8)) {
        match self {
            Theme::SakugaBw => ((5, 5, 7), (255, 255, 255), (255, 255, 255)),
            Theme::IceCyan => ((14, 165, 233), (224, 242, 254), (56, 189, 248)),
            Theme::CrimsonFlash => ((8, 8, 12), (239, 68, 68), (254, 202, 202)),
            Theme::GoldenAura => ((234, 179, 8), (254, 249, 195), (249, 115, 22)),
            Theme::KawaiiPop => ((244, 114, 182), (125, 211, 252), (255, 255, 255)),
            Theme::VioletVortex => ((147, 51, 234), (240, 171, 252), (255, 255, 255)),
            Theme::BrutalImpact => ((5, 5, 8), (255, 255, 255), (239, 35, 60)),
        }
    }
}

fn config_file_path() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = PathBuf::from(appdata).join("screen-barrier");
        let _ = fs::create_dir_all(&dir);
        return dir.join("theme.txt");
    }
    PathBuf::from("screen-barrier-theme.txt")
}

pub fn load_theme() -> Theme {
    let path = config_file_path();
    if let Ok(raw) = fs::read_to_string(path) {
        return Theme::from_id(&raw);
    }
    Theme::SakugaBw
}

pub fn save_theme(theme: Theme) {
    let path = config_file_path();
    let _ = fs::write(path, theme.id());
}
