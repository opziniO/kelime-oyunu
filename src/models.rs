use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordEntry {
    pub en: String,
    pub tr: String,
    pub level: u8,
    pub cefr: String,
    pub example: String,
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameMode {
    Mixed,
    EngToTr,
    TrToEng,
    FillBlank,
    Timed,
}

impl GameMode {
    pub fn label(self) -> &'static str {
        match self {
            GameMode::Mixed => "KARIŞIK",
            GameMode::EngToTr => "ENG → TR",
            GameMode::TrToEng => "TR → ENG",
            GameMode::FillBlank => "BOŞLUK",
            GameMode::Timed => "SÜREYE KARŞI",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BadgeId {
    Schooler,
    Season7,
    Season1,
    Season4,
    Badge2026,
    TimedMode,
    Questions1000,
}

impl BadgeId {
    pub const ALL: [BadgeId; 7] = [
        BadgeId::Schooler,
        BadgeId::Season7,
        BadgeId::Season1,
        BadgeId::Season4,
        BadgeId::Badge2026,
        BadgeId::TimedMode,
        BadgeId::Questions1000,
    ];

    pub fn filename(self) -> &'static str {
        match self {
            BadgeId::Schooler => "schooler.png",
            BadgeId::Season7 => "sezon_7.png",
            BadgeId::Season1 => "sezon_1.png",
            BadgeId::Season4 => "sezon_4.png",
            BadgeId::Badge2026 => "2026.png",
            BadgeId::TimedMode => "sureye_karsi.png",
            BadgeId::Questions1000 => "1000_soru.png",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            BadgeId::Schooler => "SCHOOLER",
            BadgeId::Season7 => "SEZON 7.Sİ",
            BadgeId::Season1 => "SEZON 1.Sİ",
            BadgeId::Season4 => "SEZON 4.SÜ",
            BadgeId::Badge2026 => "2026",
            BadgeId::TimedMode => "SÜREYE KARŞI",
            BadgeId::Questions1000 => "1.000 SORU",
        }
    }

    pub fn requirement(self) -> &'static str {
        match self {
            BadgeId::Schooler => "3. seviye ve altına düşenlere verilir.",
            BadgeId::Season7 => "Sıralamada ilk 7'ye girenlere verilir.",
            BadgeId::Season1 => "Sıralamada 1. olana verilir.",
            BadgeId::Season4 => "Sıralamada ilk 4'e girenlere verilir.",
            BadgeId::Badge2026 => "2026 sezonundaki herkese açık.",
            BadgeId::TimedMode => "Süreye Karşı modunda 10 doğru veya 5 seri yap.",
            BadgeId::Questions1000 => "Toplam 1.000 soru çözenlere verilir.",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            BadgeId::Schooler => "schooler",
            BadgeId::Season7 => "season_7",
            BadgeId::Season1 => "season_1",
            BadgeId::Season4 => "season_4",
            BadgeId::Badge2026 => "2026",
            BadgeId::TimedMode => "timed",
            BadgeId::Questions1000 => "1000_soru",
        }
    }

    pub fn from_key(key: &str) -> BadgeId {
        match key {
            "schooler" => BadgeId::Schooler,
            "season_7" => BadgeId::Season7,
            "season_1" => BadgeId::Season1,
            "season_4" => BadgeId::Season4,
            "timed" => BadgeId::TimedMode,
            "1000_soru" => BadgeId::Questions1000,
            _ => BadgeId::Badge2026,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordStats {
    pub seen: u32,
    pub correct: u32,
    pub wrong: u32,
    pub weight: f32,
}

impl Default for WordStats {
    fn default() -> Self {
        Self {
            seen: 0,
            correct: 0,
            wrong: 0,
            weight: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub notifications: bool,
    pub auto_open_breaks: bool,
    pub auto_close_idle: bool,
    pub fullscreen: bool,
    pub break_times: String,
    pub game_mode: GameMode,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            notifications: true,
            auto_open_breaks: true,
            auto_close_idle: true,
            fullscreen: false,
            break_times: "09:10, 10:00, 10:50, 11:40, 12:30, 14:00, 14:50".to_string(),
            game_mode: GameMode::Mixed,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveData {
    pub player_id: String,
    pub name: String,
    pub birth_date: String,
    pub school: String,
    pub onboarded: bool,
    pub elo: i32,
    pub peak_elo: i32,
    pub lowest_level: u8,
    pub total_answered: u64,
    pub total_correct: u64,
    pub total_wrong: u64,
    pub total_play_seconds: u64,
    pub streak: u32,
    pub best_streak: u32,
    pub wrong_streak: u32,
    pub timed_correct: u32,
    pub timed_best_streak: u32,
    pub last_known_rank: Option<usize>,
    pub selected_badge: BadgeId,
    pub unlocked_badges: Vec<BadgeId>,
    pub word_stats: HashMap<String, WordStats>,
    pub settings: AppSettings,
}

impl Default for SaveData {
    fn default() -> Self {
        let now_ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(2026);
        Self {
            player_id: format!("p_{:x}", now_ns),
            name: "OYUNCU".to_string(),
            birth_date: "01.01.2009".to_string(),
            school: String::new(),
            onboarded: false,
            elo: 1000,
            peak_elo: 1000,
            lowest_level: 4,
            total_answered: 0,
            total_correct: 0,
            total_wrong: 0,
            total_play_seconds: 0,
            streak: 0,
            best_streak: 0,
            wrong_streak: 0,
            timed_correct: 0,
            timed_best_streak: 0,
            last_known_rank: None,
            selected_badge: BadgeId::Badge2026,
            unlocked_badges: vec![BadgeId::Badge2026],
            word_stats: HashMap::new(),
            settings: AppSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FirebaseConfig {
    pub database_url: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerRecord {
    pub player_id: String,
    pub name: String,
    pub school: String,
    pub elo: i32,
    pub peak_elo: i32,
    pub total_answered: u64,
    pub total_correct: u64,
    pub selected_badge: String,
}

#[derive(Debug, Clone)]
pub struct SchoolRanking {
    pub school: String,
    pub players: usize,
    pub avg_elo: i32,
    pub top_elo: i32,
    pub total_answered: u64,
}

pub fn config_dir() -> PathBuf {
    let base = dirs::config_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("kelime-oyunu")
}

pub fn save_path() -> PathBuf {
    config_dir().join("save.json")
}

pub fn load_save() -> SaveData {
    let path = save_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(mut data) = serde_json::from_str::<SaveData>(&raw) {
            if !data.unlocked_badges.contains(&BadgeId::Badge2026) {
                data.unlocked_badges.push(BadgeId::Badge2026);
            }
            return data;
        }
    }
    SaveData::default()
}

pub fn save_to_disk(data: &SaveData) {
    let path = save_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(data) {
        let _ = fs::write(path, json);
    }
}

pub fn resolve_asset_path(rel: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    candidates.push(config_dir().join("assets").join(rel));
    candidates.push(PathBuf::from("assets").join(rel));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("assets").join(rel));
        }
    }
    candidates.push(PathBuf::from("/usr/share/kelime-oyunu/assets").join(rel));

    candidates.into_iter().find(|p| p.exists())
}

pub fn load_words() -> Vec<WordEntry> {
    if let Some(path) = resolve_asset_path("words.json") {
        if let Ok(raw) = fs::read_to_string(path) {
            if let Ok(words) = serde_json::from_str::<Vec<WordEntry>>(&raw) {
                if words.len() >= 10 {
                    return words;
                }
            }
        }
    }
    // Embedded fallback so even a standalone copied binary has the full pool
    let embedded = include_str!("../assets/words.json");
    serde_json::from_str::<Vec<WordEntry>>(embedded).unwrap_or_default()
}

pub fn load_firebase_config() -> FirebaseConfig {
    let cfg_override = config_dir().join("firebase_config.json");
    if let Ok(raw) = fs::read_to_string(&cfg_override) {
        if let Ok(cfg) = serde_json::from_str::<FirebaseConfig>(&raw) {
            return cfg;
        }
    }
    if let Some(path) = resolve_asset_path("firebase_config.json") {
        if let Ok(raw) = fs::read_to_string(path) {
            if let Ok(cfg) = serde_json::from_str::<FirebaseConfig>(&raw) {
                return cfg;
            }
        }
    }
    FirebaseConfig::default()
}

pub fn tr_upper(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for ch in s.chars() {
        match ch {
            'i' => out.push('İ'),
            'ı' => out.push('I'),
            'ğ' => out.push('Ğ'),
            'ü' => out.push('Ü'),
            'ş' => out.push('Ş'),
            'ö' => out.push('Ö'),
            'ç' => out.push('Ç'),
            _ => out.extend(ch.to_uppercase()),
        }
    }
    out
}

pub fn short_tr(meaning: &str) -> String {
    let first = meaning.split([';', ',']).next().unwrap_or(meaning).trim();
    if first.chars().count() > 26 {
        let mut s: String = first.chars().take(24).collect();
        s.push('…');
        s
    } else {
        first.to_string()
    }
}
