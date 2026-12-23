use crate::models::{BadgeId, SaveData, WordEntry};
use rand::Rng;

/// FACEIT-benzeri seviye esikleri:
/// 1450 Elo -> Level 7 (tasarimdaki mockup ile birebir!)
/// 4000+ Elo -> IELTS 9.5 (cok zor zirve kademe)
pub fn elo_to_level(elo: i32) -> u8 {
    match elo {
        i32::MIN..=499 => 1,
        500..=749 => 2,
        750..=949 => 3,
        950..=1149 => 4,
        1150..=1349 => 5,
        1350..=1449 => 6,
        1450..=1699 => 7,
        1700..=1999 => 8,
        2000..=2599 => 9,
        _ => 10,
    }
}

pub fn level_bounds(lvl: u8) -> (i32, i32) {
    match lvl {
        1 => (0, 499),
        2 => (500, 749),
        3 => (750, 949),
        4 => (950, 1149),
        5 => (1150, 1349),
        6 => (1350, 1449),
        7 => (1450, 1699),
        8 => (1700, 1999),
        9 => (2000, 2599),
        _ => (2600, 4000),
    }
}

pub fn level_progress(elo: i32) -> f32 {
    if elo >= 4000 {
        return 1.0;
    }
    let lvl = elo_to_level(elo);
    let (lo, hi) = level_bounds(lvl);
    let span = (hi - lo).max(1) as f32;
    ((elo - lo) as f32 / span).clamp(0.05, 1.0)
}

pub fn level_cefr(elo: i32) -> &'static str {
    if elo >= 4000 {
        return "IELTS 9.5";
    }
    match elo_to_level(elo) {
        1 => "A1",
        2 => "A2",
        3 => "A2+",
        4 => "B1",
        5 => "B1+",
        6 => "B2",
        7 => "B2+",
        8 => "C1",
        9 => "C2",
        _ => "C2+ / IELTS 8.5",
    }
}

pub fn ielts_estimate(elo: i32) -> &'static str {
    match elo {
        i32::MIN..=499 => "IELTS 3.5",
        500..=749 => "IELTS 4.0",
        750..=949 => "IELTS 4.5",
        950..=1149 => "IELTS 5.0",
        1150..=1349 => "IELTS 5.5",
        1350..=1449 => "IELTS 6.0",
        1450..=1699 => "IELTS 6.5",
        1700..=1999 => "IELTS 7.0",
        2000..=2599 => "IELTS 7.5",
        2600..=3299 => "IELTS 8.0",
        3300..=3799 => "IELTS 8.5",
        3800..=3999 => "IELTS 9.0",
        _ => "IELTS 9.5",
    }
}

/// CS2 Premier benzeri streak etkili ve yuksek Eloda cok acimasiz eksi veren puan hesabi.
pub fn compute_elo_delta(
    current_elo: i32,
    word_level: u8,
    correct: bool,
    streak: u32,
    wrong_streak: u32,
    used_hint: bool,
    timed_mode: bool,
) -> i32 {
    let player_level = elo_to_level(current_elo) as i32;
    let diff = word_level as i32 - player_level;

    if correct {
        let base = if current_elo < 1000 {
            34
        } else if current_elo < 1500 {
            28
        } else if current_elo < 2000 {
            20
        } else if current_elo < 2500 {
            14
        } else if current_elo < 3000 {
            9
        } else if current_elo < 3500 {
            5
        } else if current_elo < 3900 {
            3
        } else if current_elo < 4000 {
            2
        } else {
            1
        };

        let streak_bonus = if current_elo < 2500 {
            (streak.min(6) as i32) * 2
        } else if current_elo < 3500 {
            (streak.min(4) as i32)
        } else {
            0
        };

        let diff_bonus = (diff * 4).clamp(-6, 10);
        let timed_bonus = if timed_mode { 4 } else { 0 };
        let mut gain = (base + streak_bonus + diff_bonus + timed_bonus).max(1);
        if used_hint {
            gain = (gain / 2).max(1);
        }
        gain
    } else {
        // Bilerek acimasiz eksi ayari: 4k ustune cikmak neredeyse imkansiz olsun!
        let base_loss = if current_elo < 1000 {
            24
        } else if current_elo < 1500 {
            36
        } else if current_elo < 2000 {
            48
        } else if current_elo < 2500 {
            62
        } else if current_elo < 3000 {
            82
        } else if current_elo < 3500 {
            105
        } else if current_elo < 4000 {
            135
        } else {
            165
        };

        let streak_penalty = (wrong_streak.min(5) as i32) * 6;
        let easy_penalty = if diff < 0 { (-diff) * 6 } else { 0 };
        let hint_penalty = if used_hint { 8 } else { 0 };
        -(base_loss + streak_penalty + easy_penalty + hint_penalty)
    }
}

/// CS2 Premier mantigi: ne kadar seri bilirsen soru zorlugu o kadar yukari kayar;
/// ancak Level 1 oyuncusuna asla B2+ soru sorulmaz.
pub fn pick_weighted_word<'a>(
    words: &'a [WordEntry],
    save: &SaveData,
    last_word_en: Option<&str>,
) -> &'a WordEntry {
    let base_lvl = elo_to_level(save.elo);
    let streak_push = if save.streak >= 8 {
        2
    } else if save.streak >= 4 {
        1
    } else {
        0
    };
    let target_lvl = (base_lvl + streak_push).min(10);

    // Seviye penceresi: alt sinir (target - 1), ust sinir target (lvl 1 -> sadece lvl 1!)
    let min_lvl = if base_lvl == 1 && streak_push == 0 {
        1
    } else {
        target_lvl.saturating_sub(1).max(1)
    };
    let max_lvl = if base_lvl == 1 && streak_push == 0 {
        1
    } else if base_lvl <= 2 {
        (base_lvl + streak_push).min(3)
    } else {
        target_lvl
    };

    let mut candidates: Vec<(&WordEntry, f32)> = words
        .iter()
        .filter(|w| w.level >= min_lvl && w.level <= max_lvl)
        .filter(|w| last_word_en != Some(w.en.as_str()))
        .map(|w| {
            let ws = save.word_stats.get(&w.en);
            let mut weight = ws.map(|s| s.weight).unwrap_or(1.4);
            // Hic sorulmamis kelimelere kucuk oncelik ver
            if ws.is_none() {
                weight *= 1.35;
            }
            // Tam hedef seviyedeki kelimeleri one cikar
            if w.level == target_lvl {
                weight *= 1.4;
            }
            (w, weight.max(0.2))
        })
        .collect();

    if candidates.is_empty() {
        candidates = words.iter().map(|w| (w, 1.0)).collect();
    }

    let total: f32 = candidates.iter().map(|(_, wt)| *wt).sum();
    let mut rng = rand::thread_rng();
    let mut pick = rng.gen_range(0.0..total);
    for (word, wt) in &candidates {
        if pick <= *wt {
            return word;
        }
        pick -= *wt;
    }
    candidates[0].0
}

pub fn timed_seconds_for_elo(elo: i32) -> f32 {
    let lvl = elo_to_level(elo) as f32;
    (15.0 - (lvl - 1.0) * 0.85).clamp(7.0, 15.0)
}

/// Tum rozet kosullarini kontrol edip yeni acilan rozetleri dondurur.
pub fn refresh_badges(save: &mut SaveData) -> Vec<BadgeId> {
    let mut newly = Vec::new();
    let mut unlock = |b: BadgeId, unlocked: &mut Vec<BadgeId>| {
        if !unlocked.contains(&b) {
            unlocked.push(b);
            newly.push(b);
        }
    };

    unlock(BadgeId::Badge2026, &mut save.unlocked_badges);

    let lvl = elo_to_level(save.elo);
    if lvl < save.lowest_level {
        save.lowest_level = lvl;
    }
    if save.lowest_level <= 3 || lvl <= 3 {
        unlock(BadgeId::Schooler, &mut save.unlocked_badges);
    }

    if save.total_answered >= 1000 {
        unlock(BadgeId::Questions1000, &mut save.unlocked_badges);
    }

    if save.timed_correct >= 10 || save.timed_best_streak >= 5 {
        unlock(BadgeId::TimedMode, &mut save.unlocked_badges);
    }

    if let Some(rank) = save.last_known_rank {
        if rank <= 7 {
            unlock(BadgeId::Season7, &mut save.unlocked_badges);
        }
        if rank <= 4 {
            unlock(BadgeId::Season4, &mut save.unlocked_badges);
        }
        if rank == 1 {
            unlock(BadgeId::Season1, &mut save.unlocked_badges);
        }
    }

    newly
}

/// Sansurlu ipucu olusturucu (ornek: "ESPRİ" -> "E _ _ R İ")
pub fn mask_word(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let mut out = Vec::new();
    let mut letter_idx = 0usize;
    let total_letters = chars.iter().filter(|c| c.is_alphabetic()).count();

    for ch in chars {
        if ch.is_alphabetic() {
            let show = letter_idx == 0
                || (total_letters >= 5 && letter_idx == total_letters - 1)
                || (total_letters >= 8 && letter_idx == total_letters / 2);
            if show {
                out.push(ch.to_string());
            } else {
                out.push("_".to_string());
            }
            letter_idx += 1;
        } else if ch == ' ' {
            out.push("  ".to_string());
        } else {
            out.push(ch.to_string());
        }
    }
    out.join(" ")
}

/// Ornek cumledeki hedef kelimeyi ve turevlerini sansurler.
pub fn censor_sentence(sentence: &str, target: &str) -> String {
    let target_lower = target.to_lowercase();
    if target_lower.contains(' ') {
        // Cok kelimeli ifade ise dogrudan buyuk/kucuk harf duyarsiz sansurle
        let s_lower = sentence.to_lowercase();
        if let Some(pos) = s_lower.find(&target_lower) {
            let end = pos + target_lower.len();
            if sentence.is_char_boundary(pos) && sentence.is_char_boundary(end) {
                return format!("{}[***]{}", &sentence[..pos], &sentence[end..]);
            }
        }
        return sentence.to_string();
    }

    let char_count = target_lower.chars().count();
    let stem_chars = char_count.saturating_sub(2).max(3).min(char_count);
    let stem: String = target_lower.chars().take(stem_chars).collect();

    sentence
        .split_whitespace()
        .map(|tok| {
            let clean: String = tok
                .chars()
                .filter(|c| c.is_alphabetic())
                .collect::<String>()
                .to_lowercase();
            let punct: String = tok
                .chars()
                .filter(|c| !c.is_alphabetic() && *c != '\'')
                .collect();
            if !clean.is_empty() && (clean == target_lower || (clean.len() >= 4 && clean.starts_with(&stem))) {
                format!("_____{}", punct)
            } else {
                tok.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
