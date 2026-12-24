use crate::models::{FirebaseConfig, PlayerRecord, SaveData, SchoolRanking};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

pub enum SyncResult {
    Success {
        players: Vec<PlayerRecord>,
        schools: Vec<SchoolRanking>,
        online: bool,
    },
    Offline {
        players: Vec<PlayerRecord>,
        schools: Vec<SchoolRanking>,
        reason: String,
    },
}

pub fn build_schools(players: &[PlayerRecord]) -> Vec<SchoolRanking> {
    let mut map: HashMap<String, (usize, i64, i32, u64)> = HashMap::new();
    for p in players {
        let school = if p.school.trim().is_empty() {
            "Belirtilmemiş Okul".to_string()
        } else {
            p.school.trim().to_string()
        };
        let entry = map.entry(school).or_insert((0, 0, i32::MIN, 0));
        entry.0 += 1;
        entry.1 += p.elo as i64;
        entry.2 = entry.2.max(p.elo);
        entry.3 += p.total_answered;
    }

    let mut schools: Vec<SchoolRanking> = map
        .into_iter()
        .map(|(school, (players, sum_elo, top_elo, total_answered))| SchoolRanking {
            school,
            players,
            avg_elo: (sum_elo / players.max(1) as i64) as i32,
            top_elo,
            total_answered,
        })
        .collect();

    schools.sort_by(|a, b| b.avg_elo.cmp(&a.avg_elo).then(b.top_elo.cmp(&a.top_elo)));
    schools
}

pub fn demo_leaderboard(local: &PlayerRecord) -> Vec<PlayerRecord> {
    let mut list = vec![
        local.clone(),
        PlayerRecord {
            player_id: "demo_1".into(),
            name: "Abdulrahham-el aziz".into(),
            school: "Hakkari Fen Lisesi".into(),
            elo: 4720,
            peak_elo: 5095,
            total_answered: 8240,
            total_correct: 7030,
            selected_badge: "1000_soru".into(),
        },
        PlayerRecord {
            player_id: "demo_2".into(),
            name: "Kamuran".into(),
            school: "İzmir Fen Lisesi".into(),
            elo: 1610,
            peak_elo: 1680,
            total_answered: 620,
            total_correct: 498,
            selected_badge: "timed".into(),
        },
        PlayerRecord {
            player_id: "demo_3".into(),
            name: "Mustafa".into(),
            school: "Atatürk Anadolu Lisesi".into(),
            elo: 1450,
            peak_elo: 1520,
            total_answered: 410,
            total_correct: 325,
            selected_badge: "2026".into(),
        },
        PlayerRecord {
            player_id: "demo_4".into(),
            name: "12/D Dil".into(),
            school: "Atatürk Anadolu Lisesi".into(),
            elo: 1180,
            peak_elo: 1240,
            total_answered: 255,
            total_correct: 192,
            selected_badge: "2026".into(),
        },
        PlayerRecord {
            player_id: "demo_5".into(),
            name: "İsmet".into(),
            school: "Cumhuriyet Anadolu Lisesi".into(),
            elo: 890,
            peak_elo: 1040,
            total_answered: 132,
            total_correct: 81,
            selected_badge: "schooler".into(),
        },
    ];
    list.sort_by(|a, b| b.elo.cmp(&a.elo));
    list
}

fn sanitize_key(raw: &str) -> String {
    raw.chars()
        .filter(|c| !matches!(c, '.' | '#' | '$' | '[' | ']' | '/'))
        .collect()
}

pub fn player_record_from_save(save: &SaveData) -> PlayerRecord {
    PlayerRecord {
        player_id: save.player_id.clone(),
        name: save.name.clone(),
        school: save.school.clone(),
        elo: save.elo,
        peak_elo: save.peak_elo,
        total_answered: save.total_answered,
        total_correct: save.total_correct,
        selected_badge: save.selected_badge.key().to_string(),
    }
}

/// Arka plan thread'inde calisir; okul interneti yavassa veya MEB filtresi engellerse UI asla donmaz.
pub fn spawn_sync(cfg: FirebaseConfig, local_record: PlayerRecord) -> Receiver<SyncResult> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let base_url = cfg.database_url.trim().trim_end_matches('/').to_string();
        if base_url.is_empty() || !base_url.starts_with("http") {
            let players = demo_leaderboard(&local_record);
            let schools = build_schools(&players);
            let _ = tx.send(SyncResult::Offline {
                players,
                schools,
                reason: "Çevrimdışı demo mod (firebase_config.json boş)".to_string(),
            });
            return;
        }

        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(6))
            .build();

        let safe_id = sanitize_key(&local_record.player_id);
        let put_url = format!("{}/players/{}.json", base_url, safe_id);
        let _ = agent.put(&put_url).send_json(&local_record);

        let get_url = format!("{}/players.json", base_url);
        match agent.get(&get_url).call() {
            Ok(resp) => match resp.into_json::<Option<HashMap<String, PlayerRecord>>>() {
                Ok(Some(map)) => {
                    let mut players: Vec<PlayerRecord> = map.into_values().collect();
                    if !players.iter().any(|p| p.player_id == local_record.player_id) {
                        players.push(local_record.clone());
                    }
                    players.sort_by(|a, b| b.elo.cmp(&a.elo));
                    let schools = build_schools(&players);
                    let _ = tx.send(SyncResult::Success {
                        players,
                        schools,
                        online: true,
                    });
                }
                Ok(None) => {
                    let players = vec![local_record];
                    let schools = build_schools(&players);
                    let _ = tx.send(SyncResult::Success {
                        players,
                        schools,
                        online: true,
                    });
                }
                Err(e) => {
                    let players = demo_leaderboard(&local_record);
                    let schools = build_schools(&players);
                    let _ = tx.send(SyncResult::Offline {
                        players,
                        schools,
                        reason: format!("Firebase yanıtı okunamadı ({})", e),
                    });
                }
            },
            Err(_) => {
                let players = demo_leaderboard(&local_record);
                let schools = build_schools(&players);
                let _ = tx.send(SyncResult::Offline {
                    players,
                    schools,
                    reason: "İnternet/MEB ağı bağlantısı yok — yerel sıralama gösteriliyor."
                        .to_string(),
                });
            }
        }
    });
    rx
}
