mod elo;
mod firebase;
mod models;
mod sys_integration;

use eframe::egui;
use egui::{
    Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect, Rounding, Shape,
    Stroke, TextureHandle, Vec2,
};
use elo::{
    censor_sentence, compute_elo_delta, elo_to_level, ielts_estimate, level_cefr, level_progress,
    mask_word, pick_weighted_word, refresh_badges, timed_seconds_for_elo,
};
use firebase::{build_schools, demo_leaderboard, player_record_from_save, spawn_sync, SyncResult};
use models::{
    load_firebase_config, load_save, load_words, resolve_asset_path, save_to_disk, short_tr,
    tr_upper, BadgeId, FirebaseConfig, GameMode, PlayerRecord, SaveData, SchoolRanking, WordEntry,
};
use rand::seq::SliceRandom;
use rand::Rng;
use std::collections::HashMap;
use std::fs;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const IDLE_LIMIT_SECS: u64 = 180; // 3 dakika hareketsizlikte otomatik kapanis

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Onboarding,
    Game,
    Settings,
    Leaderboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeaderboardTab {
    Schools,
    Global,
}

#[derive(Debug, Clone)]
struct Question {
    word: WordEntry,
    mode: GameMode, // EngToTr, TrToEng, or FillBlank
    prompt: String,
    options: [String; 4],
    correct_idx: usize,
    hint_text: String,
    used_hint: bool,
    answered: Option<usize>,
    elo_delta: i32,
    asked_at: Instant,
    time_limit: Option<f32>,
    timed_out: bool,
}

struct WordGameApp {
    words: Vec<WordEntry>,
    save: SaveData,
    firebase_cfg: FirebaseConfig,
    screen: Screen,
    lb_tab: LeaderboardTab,
    current_q: Option<Question>,
    show_hint: bool,
    last_word_en: Option<String>,
    toast: Option<(String, Color32, Instant)>,

    // Assets
    bg_tex: Option<TextureHandle>,
    badge_tex: HashMap<BadgeId, TextureHandle>,
    assets_loaded: bool,

    // Activity & timers
    last_activity: Instant,
    session_tick: Instant,
    last_save_tick: Instant,
    next_q_timer: Option<Instant>,

    // Leaderboard sync
    sync_rx: Option<Receiver<SyncResult>>,
    lb_players: Vec<PlayerRecord>,
    lb_schools: Vec<SchoolRanking>,
    lb_status: String,
    lb_online: bool,

    // UI temporary states
    onboarding_err: String,
    break_status: String,
    confirm_reset: bool,
    show_weak_words: bool,
}

impl WordGameApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_turkish_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(egui::Visuals::light());

        let words = load_words();
        let save = load_save();
        let firebase_cfg = load_firebase_config();
        let screen = if save.onboarded && !save.school.trim().is_empty() {
            Screen::Game
        } else {
            Screen::Onboarding
        };

        let local_rec = player_record_from_save(&save);
        let lb_players = demo_leaderboard(&local_rec);
        let lb_schools = build_schools(&lb_players);

        let mut app = Self {
            words,
            save,
            firebase_cfg,
            screen,
            lb_tab: LeaderboardTab::Schools,
            current_q: None,
            show_hint: false,
            last_word_en: None,
            toast: None,
            bg_tex: None,
            badge_tex: HashMap::new(),
            assets_loaded: false,
            last_activity: Instant::now(),
            session_tick: Instant::now(),
            last_save_tick: Instant::now(),
            next_q_timer: None,
            sync_rx: None,
            lb_players,
            lb_schools,
            lb_status: "Yerel sıralama hazır (yenilemek için butona bas)".to_string(),
            lb_online: false,
            onboarding_err: String::new(),
            break_status: String::new(),
            confirm_reset: false,
            show_weak_words: false,
        };

        if app.save.settings.fullscreen {
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        }

        app.generate_next_question();
        app.trigger_sync();
        app
    }

    fn load_textures_if_needed(&mut self, ctx: &egui::Context) {
        if self.assets_loaded {
            return;
        }
        self.assets_loaded = true;

        // Arka plan: anitkabir.png veya anitkabir.jpg
        for rel in ["anitkabir.png", "anitkabir.jpg", "anitkabir.jpeg"] {
            if let Some(path) = resolve_asset_path(rel) {
                if let Ok(img) = image::open(&path) {
                    let rgba = img.to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                    self.bg_tex = Some(ctx.load_texture("bg_anitkabir", ci, egui::TextureOptions::LINEAR));
                    break;
                }
            }
        }

        // Rozet PNG'leri
        for b in BadgeId::ALL {
            let rel = format!("badges/{}", b.filename());
            if let Some(path) = resolve_asset_path(&rel) {
                if let Ok(img) = image::open(&path) {
                    let rgba = img.to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                    let tex = ctx.load_texture(
                        format!("badge_{}", b.key()),
                        ci,
                        egui::TextureOptions::LINEAR,
                    );
                    self.badge_tex.insert(b, tex);
                }
            }
        }
    }

    fn trigger_sync(&mut self) {
        let local = player_record_from_save(&self.save);
        self.sync_rx = Some(spawn_sync(self.firebase_cfg.clone(), local));
        self.lb_status = "Sıralama eşitleniyor...".to_string();
    }

    fn poll_sync(&mut self) {
        let received = self.sync_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(res) = received {
            match res {
                    SyncResult::Success {
                        players,
                        schools,
                        online,
                    } => {
                        self.lb_players = players;
                        self.lb_schools = schools;
                        self.lb_online = online;
                        self.lb_status = "Firebase ile senkronize (Canlı)".to_string();
                    }
                    SyncResult::Offline {
                        players,
                        schools,
                        reason,
                    } => {
                        self.lb_players = players;
                        self.lb_schools = schools;
                        self.lb_online = false;
                        self.lb_status = reason;
                    }
                }
                if let Some(pos) = self
                    .lb_players
                    .iter()
                    .position(|p| p.player_id == self.save.player_id)
                {
                    self.save.last_known_rank = Some(pos + 1);
                    let unlocked = refresh_badges(&mut self.save);
                    for b in unlocked {
                        self.push_toast(
                            format!("Yeni rozet açıldı: {}!", b.title()),
                            Color32::from_rgb(245, 176, 20),
                        );
                    }
                }
            self.sync_rx = None;
        }
    }

    fn push_toast(&mut self, msg: String, color: Color32) {
        if self.save.settings.notifications {
            self.toast = Some((msg, color, Instant::now()));
        }
    }

    fn generate_next_question(&mut self) {
        if self.words.is_empty() {
            return;
        }
        let word = pick_weighted_word(&self.words, &self.save, self.last_word_en.as_deref()).clone();
        self.last_word_en = Some(word.en.clone());

        let mut rng = rand::thread_rng();
        let selected_mode = self.save.settings.game_mode;
        let is_timed = selected_mode == GameMode::Timed;

        let effective_mode = match selected_mode {
            GameMode::Mixed | GameMode::Timed => match rng.gen_range(0..3) {
                0 => GameMode::EngToTr,
                1 => GameMode::TrToEng,
                _ => GameMode::FillBlank,
            },
            m => m,
        };

        // Benzer seviye yaniltici secenek havuzu
        let mut distractors: Vec<WordEntry> = self
            .words
            .iter()
            .filter(|w| w.en.to_lowercase() != word.en.to_lowercase())
            .filter(|w| (w.level as i32 - word.level as i32).abs() <= 2)
            .cloned()
            .collect();
        if distractors.len() < 3 {
            distractors = self
                .words
                .iter()
                .filter(|w| w.en.to_lowercase() != word.en.to_lowercase())
                .cloned()
                .collect();
        }
        distractors.shuffle(&mut rng);
        distractors.truncate(3);

        let censored_ex = censor_sentence(&word.example, &word.en);

        let (prompt, correct_str, distractor_strs, hint_text) = match effective_mode {
            GameMode::EngToTr => {
                let c_tr = short_tr(&word.tr);
                let d_tr: Vec<String> = distractors.iter().map(|d| short_tr(&d.tr)).collect();
                let hint = format!(
                    "İpucu ({}): {}  •  \"{}\"",
                    word.cefr,
                    mask_word(&tr_upper(&c_tr)),
                    censored_ex
                );
                (word.en.to_ascii_uppercase(), tr_upper(&c_tr), d_tr.into_iter().map(|s| tr_upper(&s)).collect(), hint)
            }
            GameMode::TrToEng => {
                let c_en = word.en.to_ascii_uppercase();
                let d_en: Vec<String> = distractors
                    .iter()
                    .map(|d| d.en.to_ascii_uppercase())
                    .collect();
                let hint = format!(
                    "İpucu ({}): {} ({} harf)  •  \"{}\"",
                    word.cefr,
                    mask_word(&c_en),
                    word.en.chars().filter(|c| c.is_alphabetic()).count(),
                    censored_ex
                );
                (tr_upper(&short_tr(&word.tr)), c_en, d_en, hint)
            }
            _ => {
                let c_en = word.en.to_ascii_uppercase();
                let d_en: Vec<String> = distractors
                    .iter()
                    .map(|d| d.en.to_ascii_uppercase())
                    .collect();
                let hint = format!(
                    "İpucu ({}): {} ({} harf)  •  Anlam: {}",
                    word.cefr,
                    mask_word(&c_en),
                    word.en.chars().filter(|c| c.is_alphabetic()).count(),
                    mask_word(&tr_upper(&short_tr(&word.tr)))
                );
                (censored_ex, c_en, d_en, hint)
            }
        };

        let mut opts = vec![correct_str.clone()];
        for d in distractor_strs {
            if !opts.contains(&d) {
                opts.push(d);
            }
        }
        while opts.len() < 4 {
            opts.push("—".to_string());
        }
        opts.truncate(4);
        opts.shuffle(&mut rng);
        let correct_idx = opts.iter().position(|o| o == &correct_str).unwrap_or(0);

        let arr = [
            opts[0].clone(),
            opts[1].clone(),
            opts[2].clone(),
            opts[3].clone(),
        ];

        self.show_hint = false;
        self.next_q_timer = None;
        self.current_q = Some(Question {
            word,
            mode: effective_mode,
            prompt,
            options: arr,
            correct_idx,
            hint_text,
            used_hint: false,
            answered: None,
            elo_delta: 0,
            asked_at: Instant::now(),
            time_limit: if is_timed {
                Some(timed_seconds_for_elo(self.save.elo))
            } else {
                None
            },
            timed_out: false,
        });
    }

    fn answer_question(&mut self, chosen: Option<usize>, timed_out: bool) {
        let Some(ref mut q) = self.current_q else {
            return;
        };
        if q.answered.is_some() || q.timed_out {
            return;
        }

        let is_correct = !timed_out && chosen == Some(q.correct_idx);
        let is_timed_mode = q.time_limit.is_some();

        let prev_streak = self.save.streak;
        let prev_wrong_streak = self.save.wrong_streak;

        if is_correct {
            self.save.streak += 1;
            self.save.wrong_streak = 0;
            if self.save.streak > self.save.best_streak {
                self.save.best_streak = self.save.streak;
            }
            if is_timed_mode {
                self.save.timed_correct += 1;
                if self.save.streak > self.save.timed_best_streak {
                    self.save.timed_best_streak = self.save.streak;
                }
            }
        } else {
            self.save.streak = 0;
            self.save.wrong_streak += 1;
        }

        let delta = compute_elo_delta(
            self.save.elo,
            q.word.level,
            is_correct,
            prev_streak,
            prev_wrong_streak,
            q.used_hint,
            is_timed_mode,
        );

        self.save.elo = (self.save.elo + delta).max(100);
        if self.save.elo > self.save.peak_elo {
            self.save.peak_elo = self.save.elo;
        }
        self.save.total_answered += 1;
        if is_correct {
            self.save.total_correct += 1;
        } else {
            self.save.total_wrong += 1;
        }

        let ws = self
            .save
            .word_stats
            .entry(q.word.en.clone())
            .or_default();
        ws.seen += 1;
        if is_correct {
            ws.correct += 1;
            ws.weight = (ws.weight * 0.78).max(0.35);
        } else {
            ws.wrong += 1;
            ws.weight = (ws.weight * 1.9 + 1.0).min(8.0);
        }

        q.answered = chosen.or(Some(usize::MAX));
        q.timed_out = timed_out;
        q.elo_delta = delta;

        let new_badges = refresh_badges(&mut self.save);
        if is_correct {
            if self.save.elo >= 4000 {
                self.push_toast(
                    format!("+{} ELO • IELTS 9.5 EFSANESİ!", delta),
                    Color32::from_rgb(185, 85, 255),
                );
            } else {
                self.push_toast(
                    format!("DOĞRU! +{} ELO (Seri x{})", delta, self.save.streak),
                    Color32::from_rgb(38, 166, 65),
                );
            }
        } else if timed_out {
            self.push_toast(
                format!("SÜRE DOLDU! {} ELO", delta),
                Color32::from_rgb(220, 48, 56),
            );
        } else {
            self.push_toast(
                format!("YANLIŞ! {} ELO", delta),
                Color32::from_rgb(220, 48, 56),
            );
        }

        for b in new_badges {
            self.push_toast(
                format!("ROZET KAZANILDI: {}!", b.title()),
                Color32::from_rgb(240, 175, 18),
            );
        }

        self.next_q_timer = Some(Instant::now() + Duration::from_millis(if is_correct { 950 } else { 1900 }));
        save_to_disk(&self.save);
    }

    fn save_now(&mut self) {
        let elapsed = self.session_tick.elapsed().as_secs();
        if elapsed > 0 {
            self.save.total_play_seconds += elapsed;
            self.session_tick = Instant::now();
        }
        save_to_disk(&self.save);
    }

    fn draw_background(&self, ctx: &egui::Context, rect: Rect) {
        let painter = ctx.layer_painter(egui::LayerId::background());
        if let Some(tex) = &self.bg_tex {
            // Aspect-fill (cover) so Anitkabir fills smartboard with zero distortion
            let tex_size = tex.size_vec2();
            let screen_ratio = rect.width() / rect.height().max(1.0);
            let tex_ratio = tex_size.x / tex_size.y.max(1.0);
            let uv = if screen_ratio > tex_ratio {
                let h = tex_ratio / screen_ratio;
                let y0 = (1.0 - h) * 0.5;
                Rect::from_min_max(Pos2::new(0.0, y0), Pos2::new(1.0, y0 + h))
            } else {
                let w = screen_ratio / tex_ratio;
                let x0 = (1.0 - w) * 0.5;
                Rect::from_min_max(Pos2::new(x0, 0.0), Pos2::new(x0 + w, 1.0))
            };
            painter.image(tex.id(), rect, uv, Color32::WHITE);
            painter.rect_filled(rect, Rounding::ZERO, Color32::from_rgba_unmultiplied(8, 10, 16, 85));
        } else {
            // Yedek karanlik yildizli gokyuzu
            painter.rect_filled(rect, Rounding::ZERO, Color32::from_rgb(16, 18, 24));
            for i in 0..90u32 {
                let fx = ((i.wrapping_mul(7919) % 1000) as f32) / 1000.0;
                let fy = ((i.wrapping_mul(3571) % 1000) as f32) / 1000.0;
                let r = if i % 7 == 0 { 1.9 } else { 1.1 };
                let a = if i % 5 == 0 { 180 } else { 95 };
                painter.circle_filled(
                    Pos2::new(rect.left() + fx * rect.width(), rect.top() + fy * rect.height()),
                    r,
                    Color32::from_rgba_unmultiplied(235, 240, 255, a),
                );
            }
            // Minimal Anitkabir silueti (gorsel koyulana kadar)
            let base_y = rect.bottom() - rect.height() * 0.14;
            let cx = rect.center().x;
            let mw = (rect.width() * 0.34).min(460.0);
            let mh = (rect.height() * 0.25).min(190.0);
            let body = Rect::from_min_max(
                Pos2::new(cx - mw * 0.5, base_y - mh),
                Pos2::new(cx + mw * 0.5, base_y),
            );
            painter.rect_filled(body, Rounding::ZERO, Color32::from_rgb(38, 41, 49));
            let col_w = mw / 14.0;
            for c in 0..8 {
                let x = body.left() + mw * 0.08 + c as f32 * col_w * 1.65;
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(x, body.top() + 18.0), Vec2::new(col_w * 0.58, mh - 18.0)),
                    Rounding::ZERO,
                    Color32::from_rgb(24, 26, 33),
                );
            }
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(rect.left(), base_y), Vec2::new(rect.width(), rect.bottom() - base_y)),
                Rounding::ZERO,
                Color32::from_rgb(27, 30, 38),
            );
        }
    }

    fn draw_top_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let bar_h = 62.0;
        let avail_w = ui.available_width();
        let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, bar_h), egui::Sense::hover());

        // Sol/orta beyaz hap + sagdaki kirmizi X ayrilimi (mockup'a birebir)
        let exit_size = 44.0;
        let pill_rect = Rect::from_min_max(
            bar_rect.min,
            Pos2::new(bar_rect.max.x - exit_size - 16.0, bar_rect.max.y),
        );
        ui.painter()
            .rect_filled(pill_rect, Rounding::same(31.0), Color32::from_rgb(252, 252, 254));

        // Sol: FACEIT halkasi + Elo sayisi
        let ring_center = Pos2::new(pill_rect.left() + 34.0, pill_rect.center().y);
        draw_faceit_ring(ui.painter(), ring_center, 22.0, self.save.elo);

        let elo_text_color = if self.save.elo >= 4000 {
            Color32::from_rgb(168, 52, 235)
        } else {
            Color32::from_rgb(247, 198, 24)
        };
        ui.painter().text(
            Pos2::new(pill_rect.left() + 68.0, pill_rect.center().y),
            Align2::LEFT_CENTER,
            format!("{}", self.save.elo),
            FontId::proportional(28.0),
            elo_text_color,
        );

        // IELTS kucuk etiketi (genis ekranda)
        if pill_rect.width() > 540.0 {
            let tag = format!("{}  •  {}", level_cefr(self.save.elo), ielts_estimate(self.save.elo));
            ui.painter().text(
                Pos2::new(pill_rect.left() + 160.0, pill_rect.center().y + 1.0),
                Align2::LEFT_CENTER,
                tag,
                FontId::proportional(14.0),
                Color32::from_rgb(110, 114, 126),
            );
        }

        // Sag ic gri hap: [ ≡ ]  [ ⚙ / X ]
        let ctrl_w = 104.0;
        let ctrl_h = 44.0;
        let ctrl_rect = Rect::from_min_size(
            Pos2::new(pill_rect.right() - ctrl_w - 14.0, pill_rect.center().y - ctrl_h * 0.5),
            Vec2::new(ctrl_w, ctrl_h),
        );
        ui.painter()
            .rect_filled(ctrl_rect, Rounding::same(22.0), Color32::from_rgb(203, 205, 210));

        // ≡ Siralama butonu
        let lb_rect = Rect::from_min_size(ctrl_rect.min, Vec2::new(ctrl_w * 0.5, ctrl_h));
        let lb_resp = ui.interact(lb_rect, egui::Id::new("top_lb_btn"), egui::Sense::click());
        let lbc = lb_rect.center();
        let stroke_col = if self.screen == Screen::Leaderboard {
            Color32::from_rgb(22, 104, 206)
        } else {
            Color32::from_rgb(35, 38, 45)
        };
        ui.painter().add(Shape::circle_stroke(lbc, 15.0, Stroke::new(1.8, stroke_col)));
        for dy in [-5.0, 0.0, 5.0] {
            ui.painter().line_segment(
                [Pos2::new(lbc.x - 7.5, lbc.y + dy), Pos2::new(lbc.x + 7.5, lbc.y + dy)],
                Stroke::new(2.0, stroke_col),
            );
        }
        if lb_resp.on_hover_text("Dünya & Okullar Arası Sıralama").clicked() {
            if self.screen == Screen::Leaderboard {
                self.screen = Screen::Game;
            } else {
                self.screen = Screen::Leaderboard;
                self.trigger_sync();
            }
        }

        // ⚙ Ayarlar / X Kapat butonu
        let set_rect = Rect::from_min_size(
            Pos2::new(ctrl_rect.left() + ctrl_w * 0.5, ctrl_rect.top()),
            Vec2::new(ctrl_w * 0.5, ctrl_h),
        );
        let set_resp = ui.interact(set_rect, egui::Id::new("top_set_btn"), egui::Sense::click());
        let sc = set_rect.center();
        if self.screen == Screen::Settings || self.screen == Screen::Leaderboard {
            // Mockup'taki daire ici X simgesi
            ui.painter().add(Shape::circle_stroke(sc, 15.0, Stroke::new(1.8, Color32::from_rgb(35, 38, 45))));
            ui.painter().line_segment(
                [Pos2::new(sc.x - 6.0, sc.y - 6.0), Pos2::new(sc.x + 6.0, sc.y + 6.0)],
                Stroke::new(2.2, Color32::from_rgb(35, 38, 45)),
            );
            ui.painter().line_segment(
                [Pos2::new(sc.x + 6.0, sc.y - 6.0), Pos2::new(sc.x - 6.0, sc.y + 6.0)],
                Stroke::new(2.2, Color32::from_rgb(35, 38, 45)),
            );
        } else {
            // Disli cark ikonu (⚙ yerine vector cizim - font bagimsiz!)
            let gcol = Color32::from_rgb(35, 38, 45);
            ui.painter().add(Shape::circle_stroke(sc, 8.5, Stroke::new(3.6, gcol)));
            for k in 0..8 {
                let ang = (k as f32) * std::f32::consts::PI / 4.0;
                let p1 = Pos2::new(sc.x + ang.cos() * 10.0, sc.y + ang.sin() * 10.0);
                let p2 = Pos2::new(sc.x + ang.cos() * 14.2, sc.y + ang.sin() * 14.2);
                ui.painter().line_segment([p1, p2], Stroke::new(4.2, gcol));
            }
            ui.painter().circle_filled(sc, 4.2, Color32::from_rgb(203, 205, 210));
        }
        if set_resp.on_hover_text("Ayarlar / Geri Dön").clicked() {
            if self.screen == Screen::Settings || self.screen == Screen::Leaderboard {
                self.screen = Screen::Game;
                self.confirm_reset = false;
                self.save_now();
            } else {
                self.screen = Screen::Settings;
            }
        }

        // En sag: Kirmizi X cikis butonu
        let exit_center = Pos2::new(bar_rect.max.x - exit_size * 0.5, bar_rect.center().y);
        let exit_rect = Rect::from_center_size(exit_center, Vec2::splat(exit_size));
        let exit_resp = ui.interact(exit_rect, egui::Id::new("top_exit_btn"), egui::Sense::click());
        let red_col = if exit_resp.hovered() {
            Color32::from_rgb(210, 32, 32)
        } else {
            Color32::from_rgb(235, 50, 48)
        };
        ui.painter().circle_filled(exit_center, exit_size * 0.5, red_col);
        ui.painter().line_segment(
            [Pos2::new(exit_center.x - 9.0, exit_center.y - 9.0), Pos2::new(exit_center.x + 9.0, exit_center.y + 9.0)],
            Stroke::new(4.2, Color32::WHITE),
        );
        ui.painter().line_segment(
            [Pos2::new(exit_center.x + 9.0, exit_center.y - 9.0), Pos2::new(exit_center.x - 9.0, exit_center.y + 9.0)],
            Stroke::new(4.2, Color32::WHITE),
        );
        if exit_resp.on_hover_text("Kaydet ve Çık").clicked() {
            self.save_now();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn draw_onboarding(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.14).max(20.0));
            egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 246))
                .rounding(Rounding::same(26.0))
                .inner_margin(egui::Margin::symmetric(36.0, 28.0))
                .show(ui, |ui| {
                    ui.set_max_width(500.0);
                    ui.heading(
                        egui::RichText::new("HOŞ GELDİN! • OKULUNU SEÇ")
                            .size(26.0)
                            .color(Color32::from_rgb(22, 24, 30))
                            .strong(),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Okullar arası sıralamaya girmek için bilgilerini doldur:")
                            .size(15.0)
                            .color(Color32::from_rgb(80, 84, 96)),
                    );
                    ui.add_space(18.0);

                    ui.label(egui::RichText::new("İSİM / KULLANICI ADI").strong().size(14.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.save.name)
                            .hint_text("Örn: AKİF")
                            .desired_width(420.0)
                            .font(FontId::proportional(19.0)),
                    );
                    ui.add_space(12.0);

                    ui.label(egui::RichText::new("DOĞUM TARİHİ (GG.AA.YYYY)").strong().size(14.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.save.birth_date)
                            .hint_text("Örn: 06.04.2009")
                            .desired_width(420.0)
                            .font(FontId::proportional(19.0)),
                    );
                    ui.add_space(12.0);

                    ui.label(egui::RichText::new("OKUL ADI (SIRALAMA İÇİN ZORUNLU)").strong().size(14.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.save.school)
                            .hint_text("Örn: Atatürk Anadolu Lisesi")
                            .desired_width(420.0)
                            .font(FontId::proportional(19.0)),
                    );

                    if !self.onboarding_err.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(&self.onboarding_err)
                                .color(Color32::from_rgb(210, 35, 35))
                                .strong(),
                        );
                    }

                    ui.add_space(20.0);
                    let btn = egui::Button::new(
                        egui::RichText::new("BAŞLA")
                            .size(21.0)
                            .color(Color32::WHITE)
                            .strong(),
                    )
                    .fill(Color32::from_rgb(19, 104, 206))
                    .rounding(Rounding::same(22.0))
                    .min_size(Vec2::new(220.0, 50.0));

                    if ui.add(btn).clicked() {
                        if self.save.name.trim().is_empty() {
                            self.onboarding_err = "Lütfen bir isim gir.".to_string();
                        } else if self.save.school.trim().len() < 3 {
                            self.onboarding_err = "Lütfen okul adını eksiksiz gir.".to_string();
                        } else {
                            self.save.name = tr_upper(self.save.name.trim());
                            self.save.school = self.save.school.trim().to_string();
                            self.save.onboarded = true;
                            self.onboarding_err.clear();
                            self.save_now();
                            self.trigger_sync();
                            self.screen = Screen::Game;
                        }
                    }
                });
        });
    }

    fn draw_game(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Kisa mod secim cubugu (Karişik / ENG->TR / TR->ENG / Boşluk / Süreye Karşı)
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let modes = [
                GameMode::Mixed,
                GameMode::EngToTr,
                GameMode::TrToEng,
                GameMode::FillBlank,
                GameMode::Timed,
            ];
            let total_w = ui.available_width();
            let chip_row_w = (total_w).min(680.0);
            ui.add_space(((total_w - chip_row_w) * 0.5).max(0.0));
            for m in modes {
                let active = self.save.settings.game_mode == m;
                let fill = if active {
                    Color32::from_rgb(245, 196, 26)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 200)
                };
                let txt_col = if active {
                    Color32::from_rgb(20, 22, 28)
                } else {
                    Color32::from_rgb(45, 48, 56)
                };
                let b = egui::Button::new(egui::RichText::new(m.label()).size(13.0).strong().color(txt_col))
                    .fill(fill)
                    .rounding(Rounding::same(16.0));
                if ui.add(b).clicked() && self.save.settings.game_mode != m {
                    self.save.settings.game_mode = m;
                    self.save_now();
                    self.generate_next_question();
                }
            }
            if self.save.streak >= 2 {
                ui.add_space(8.0);
                egui::Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(255, 130, 20, 230))
                    .rounding(Rounding::same(14.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(format!("SERİ x{}", self.save.streak))
                                .size(13.0)
                                .strong()
                                .color(Color32::WHITE),
                        );
                    });
            }
        });

        let Some(q) = self.current_q.clone() else {
            return;
        };

        // Sureye karsi geri sayim
        if let Some(limit) = q.time_limit {
            if q.answered.is_none() && !q.timed_out {
                let elapsed = q.asked_at.elapsed().as_secs_f32();
                let remain = (limit - elapsed).max(0.0);
                let frac = (remain / limit).clamp(0.0, 1.0);
                ui.add_space(8.0);
                let bar_w = (ui.available_width() * 0.44).clamp(280.0, 560.0);
                let (brect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 12.0), egui::Sense::hover());
                let inner = Rect::from_center_size(brect.center(), Vec2::new(bar_w, 10.0));
                ui.painter().rect_filled(inner, Rounding::same(5.0), Color32::from_rgba_unmultiplied(255, 255, 255, 160));
                let fill_col = if frac > 0.4 {
                    Color32::from_rgb(38, 175, 72)
                } else {
                    Color32::from_rgb(232, 52, 52)
                };
                let fg = Rect::from_min_size(inner.min, Vec2::new(inner.width() * frac, inner.height()));
                ui.painter().rect_filled(fg, Rounding::same(5.0), fill_col);
                if remain <= 0.0 {
                    self.answer_question(None, true);
                } else {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
            }
        }

        // Klavye kisayollari (1-4, H = ipucu, Space = sonraki)
        if q.answered.is_none() && !q.timed_out {
            if ctx.input(|i| i.key_pressed(egui::Key::Num1)) {
                self.answer_question(Some(0), false);
            } else if ctx.input(|i| i.key_pressed(egui::Key::Num2)) {
                self.answer_question(Some(1), false);
            } else if ctx.input(|i| i.key_pressed(egui::Key::Num3)) {
                self.answer_question(Some(2), false);
            } else if ctx.input(|i| i.key_pressed(egui::Key::Num4)) {
                self.answer_question(Some(3), false);
            } else if ctx.input(|i| i.key_pressed(egui::Key::H)) {
                self.toggle_hint();
            }
        } else if ctx.input(|i| i.key_pressed(egui::Key::Space) || i.key_pressed(egui::Key::Enter)) {
            self.generate_next_question();
        }

        // Ortadaki beyaz soru hapi + "?" ipucu butonu (mockup'a birebir)
        ui.add_space(16.0);
        let q_w = match q.mode {
            GameMode::FillBlank => (ui.available_width() * 0.78).clamp(360.0, 960.0),
            _ => (ui.available_width() * 0.44).clamp(340.0, 620.0),
        };
        let q_h = if q.mode == GameMode::FillBlank { 76.0 } else { 64.0 };
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), q_h), egui::Sense::hover());
        let pill_rect = Rect::from_center_size(row_rect.center(), Vec2::new(q_w, q_h));
        ui.painter().rect_filled(pill_rect, Rounding::same(q_h * 0.5), Color32::WHITE);

        let text_area_w = q_w - 74.0;
        let font_sz = match q.mode {
            GameMode::FillBlank => 18.0,
            _ if q.prompt.chars().count() > 14 => 28.0,
            _ => 38.0,
        };
        ui.painter().text(
            Pos2::new(pill_rect.left() + 26.0 + (text_area_w * 0.5) - 10.0, pill_rect.center().y),
            Align2::CENTER_CENTER,
            &q.prompt,
            FontId::proportional(font_sz),
            Color32::from_rgb(16, 18, 22),
        );

        let hint_btn_rect = Rect::from_center_size(
            Pos2::new(pill_rect.right() - 32.0, pill_rect.center().y),
            Vec2::new(44.0, 44.0),
        );
        let hint_resp = ui.interact(hint_btn_rect, egui::Id::new("hint_qmark"), egui::Sense::click());
        let qcol = if hint_resp.hovered() || self.show_hint {
            Color32::from_rgb(19, 104, 206)
        } else {
            Color32::from_rgb(170, 173, 180)
        };
        ui.painter().text(
            hint_btn_rect.center(),
            Align2::CENTER_CENTER,
            "?",
            FontId::proportional(34.0),
            qcol,
        );
        if hint_resp.on_hover_text("Sansürlü ipucu göster (Elo kazanımı yarıya iner)").clicked() {
            self.toggle_hint();
        }

        // Ipucu konusma balonu (mockup'taki gibi beyaz yuvarlak balon + ucgen kuyruk)
        if self.show_hint {
            ui.add_space(6.0);
            let bw = (ui.available_width() * 0.56).clamp(320.0, 740.0);
            let (brow, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), egui::Sense::hover());
            let brect = Rect::from_center_size(brow.center(), Vec2::new(bw, 42.0));
            // Kuyruk
            let tx = (hint_btn_rect.center().x).min(brect.right() - 24.0);
            ui.painter().add(Shape::convex_polygon(
                vec![
                    Pos2::new(tx - 9.0, brect.top() + 1.0),
                    Pos2::new(tx + 9.0, brect.top() + 1.0),
                    Pos2::new(tx, brect.top() - 10.0),
                ],
                Color32::WHITE,
                Stroke::NONE,
            ));
            ui.painter().rect_filled(brect, Rounding::same(21.0), Color32::WHITE);
            ui.painter().text(
                brect.center(),
                Align2::CENTER_CENTER,
                &q.hint_text,
                FontId::proportional(14.0),
                Color32::from_rgb(28, 30, 38),
            );
        } else {
            ui.add_space(16.0);
        }

        // Cevap verildikten sonra alt/orta geri bildirim kutusu (dogru anlam + ornek)
        if q.answered.is_some() || q.timed_out {
            ui.add_space(4.0);
            let delta_str = if q.elo_delta >= 0 {
                format!("+{} ELO", q.elo_delta)
            } else {
                format!("{} ELO", q.elo_delta)
            };
            let bg_col = if q.elo_delta >= 0 {
                Color32::from_rgba_unmultiplied(30, 148, 56, 235)
            } else {
                Color32::from_rgba_unmultiplied(210, 42, 46, 235)
            };
            ui.vertical_centered(|ui| {
                egui::Frame::none()
                    .fill(bg_col)
                    .rounding(Rounding::same(16.0))
                    .inner_margin(egui::Margin::symmetric(18.0, 8.0))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{}  •  {} = {}  ({})",
                                delta_str,
                                q.word.en.to_ascii_uppercase(),
                                q.word.tr,
                                q.word.cefr
                            ))
                            .size(16.0)
                            .strong()
                            .color(Color32::WHITE),
                        );
                    });
            });
        }

        // Anitkabir'i ortada ferah birakmak icin esnek bosluk
        let bottom_panel_h = (ui.available_height() * 0.48).clamp(215.0, 300.0);
        let spacer = (ui.available_height() - bottom_panel_h - 10.0).max(16.0);
        ui.add_space(spacer);

        // Alt 2x2 Kahoot karti (yarı saydam beyaz yuvarlak kutu — mockup'a birebir)
        let panel_rect = Rect::from_min_size(
            Pos2::new(ui.cursor().left(), ui.cursor().top()),
            Vec2::new(ui.available_width(), bottom_panel_h),
        );
        ui.painter().rect_filled(
            panel_rect,
            Rounding::same(28.0),
            Color32::from_rgba_unmultiplied(255, 255, 255, 226),
        );

        let pad = 20.0;
        let gap = 18.0;
        let bw = (panel_rect.width() - pad * 2.0 - gap) * 0.5;
        let bh = (panel_rect.height() - pad * 2.0 - gap) * 0.5;

        let colors = [
            Color32::from_rgb(224, 34, 62),  // Kirmizi - Ucgen
            Color32::from_rgb(245, 174, 16), // Sari - Baklava
            Color32::from_rgb(19, 108, 210), // Mavi - Daire
            Color32::from_rgb(30, 146, 22),  // Yesil - Kare
        ];

        for idx in 0..4 {
            let row = idx / 2;
            let col = idx % 2;
            let x = panel_rect.left() + pad + (col as f32) * (bw + gap);
            let y = panel_rect.top() + pad + (row as f32) * (bh + gap);
            let brect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(bw, bh));
            let resp = ui.interact(
                brect,
                egui::Id::new(format!("ans_btn_{}", idx)),
                egui::Sense::click(),
            );

            let mut fill = colors[idx];
            let mut border = Stroke::NONE;
            if q.answered.is_some() || q.timed_out {
                if idx == q.correct_idx {
                    fill = Color32::from_rgb(28, 168, 42);
                    border = Stroke::new(5.0, Color32::WHITE);
                } else if q.answered == Some(idx) {
                    fill = Color32::from_rgb(210, 28, 38);
                    border = Stroke::new(4.0, Color32::from_rgb(60, 10, 10));
                } else {
                    fill = Color32::from_rgba_unmultiplied(fill.r(), fill.g(), fill.b(), 105);
                }
            } else if resp.hovered() {
                fill = fill.gamma_multiply(1.08);
            }

            ui.painter().rect_filled(brect, Rounding::same(bh * 0.5), fill);
            if border.width > 0.0 {
                ui.painter().rect_stroke(brect, Rounding::same(bh * 0.5), border);
            }

            // Geometrik sembol (sol)
            let ic = Pos2::new(brect.left() + 48.0, brect.center().y);
            let r = (bh * 0.24).clamp(16.0, 24.0);
            match idx {
                0 => {
                    ui.painter().add(Shape::convex_polygon(
                        vec![
                            Pos2::new(ic.x, ic.y - r),
                            Pos2::new(ic.x + r, ic.y + r * 0.85),
                            Pos2::new(ic.x - r, ic.y + r * 0.85),
                        ],
                        Color32::WHITE,
                        Stroke::NONE,
                    ));
                }
                1 => {
                    ui.painter().add(Shape::convex_polygon(
                        vec![
                            Pos2::new(ic.x, ic.y - r),
                            Pos2::new(ic.x + r, ic.y),
                            Pos2::new(ic.x, ic.y + r),
                            Pos2::new(ic.x - r, ic.y),
                        ],
                        Color32::WHITE,
                        Stroke::NONE,
                    ));
                }
                2 => {
                    ui.painter().circle_filled(ic, r * 0.92, Color32::WHITE);
                }
                _ => {
                    ui.painter().rect_filled(
                        Rect::from_center_size(ic, Vec2::splat(r * 1.7)),
                        Rounding::same(3.0),
                        Color32::WHITE,
                    );
                }
            }

            // Secenek metni
            let opt_text = &q.options[idx];
            let fs = if opt_text.chars().count() > 20 {
                20.0
            } else if opt_text.chars().count() > 14 {
                24.0
            } else {
                29.0
            };
            ui.painter().text(
                Pos2::new(brect.center().x + 18.0, brect.center().y),
                Align2::CENTER_CENTER,
                opt_text,
                FontId::proportional(fs),
                Color32::WHITE,
            );

            if resp.clicked() {
                if q.answered.is_none() && !q.timed_out {
                    self.answer_question(Some(idx), false);
                } else {
                    self.generate_next_question();
                }
            }
        }
    }

    fn toggle_hint(&mut self) {
        self.show_hint = !self.show_hint;
        if self.show_hint {
            if let Some(ref mut q) = self.current_q {
                q.used_hint = true;
            }
        }
    }

    fn draw_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(12.0);
        let card_rect = ui.available_rect_before_wrap();
        egui::Frame::none()
            .fill(Color32::WHITE)
            .rounding(Rounding::same(26.0))
            .inner_margin(egui::Margin::symmetric(28.0, 20.0))
            .show(ui, |ui| {
                ui.set_min_height((card_rect.height() - 12.0).max(400.0));
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("AYARLAR")
                            .size(28.0)
                            .strong()
                            .color(Color32::from_rgb(16, 18, 22)),
                    );
                });
                ui.add_space(8.0);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.columns(2, |cols| {
                        // ================= SOL SUTUN (Anahtarlar & Otomasyon) =================
                        let left = &mut cols[0];
                        left.add_space(6.0);

                        if draw_toggle_row(left, "BİLDİRİMLER", &mut self.save.settings.notifications) {
                            self.save_now();
                        }
                        left.add_space(14.0);

                        if draw_toggle_row(
                            left,
                            "TENEFFÜSTE OTOMATİK AÇ",
                            &mut self.save.settings.auto_open_breaks,
                        ) {
                            self.break_status = sys_integration::apply_break_timer(
                                self.save.settings.auto_open_breaks,
                                &self.save.settings.break_times,
                            );
                            self.save_now();
                        }
                        left.add_space(14.0);

                        if draw_toggle_row(
                            left,
                            "3 DK HAREKETSİZLİKTE KAPAT",
                            &mut self.save.settings.auto_close_idle,
                        ) {
                            self.last_activity = Instant::now();
                            self.save_now();
                        }
                        left.add_space(14.0);

                        if draw_toggle_row(left, "TAM EKRAN (TAHTA MODU)", &mut self.save.settings.fullscreen) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                                self.save.settings.fullscreen,
                            ));
                            self.save_now();
                        }

                        left.add_space(18.0);
                        egui::Frame::none()
                            .fill(Color32::from_rgb(232, 234, 238))
                            .rounding(Rounding::same(16.0))
                            .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                            .show(left, |ui| {
                                ui.label(
                                    egui::RichText::new("TENEFFÜS ZİL SAATLERİ (SS:DD)")
                                        .size(13.0)
                                        .strong()
                                        .color(Color32::from_rgb(35, 38, 45)),
                                );
                                ui.add_space(6.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.save.settings.break_times)
                                        .desired_width(ui.available_width())
                                        .font(FontId::proportional(14.0)),
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("Zil Saatlerini Uygula")
                                                    .color(Color32::WHITE)
                                                    .strong(),
                                            )
                                            .fill(Color32::from_rgb(28, 152, 58))
                                            .rounding(Rounding::same(10.0)),
                                        )
                                        .clicked()
                                    {
                                        self.break_status = sys_integration::apply_break_timer(
                                            self.save.settings.auto_open_breaks,
                                            &self.save.settings.break_times,
                                        );
                                        self.save_now();
                                    }
                                });
                                if !self.break_status.is_empty() {
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(&self.break_status)
                                            .size(12.0)
                                            .color(Color32::from_rgb(45, 78, 52)),
                                    );
                                }
                            });

                        left.add_space(14.0);
                        left.horizontal(|ui| {
                            if ui.button("Zayıf Kelimeler (SM-2)").clicked() {
                                self.show_weak_words = !self.show_weak_words;
                            }
                            if !self.confirm_reset {
                                if ui.button("İlerlemeyi Sıfırla").clicked() {
                                    self.confirm_reset = true;
                                }
                            } else if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("EMİN MİSİN? SIFIRLA")
                                            .color(Color32::WHITE)
                                            .strong(),
                                    )
                                    .fill(Color32::from_rgb(212, 42, 42)),
                                )
                                .clicked()
                            {
                                let keep_name = self.save.name.clone();
                                let keep_school = self.save.school.clone();
                                let keep_settings = self.save.settings.clone();
                                self.save = SaveData::default();
                                self.save.name = keep_name;
                                self.save.onboarded = !keep_school.trim().is_empty();
                                self.save.school = keep_school;
                                self.save.settings = keep_settings;
                                self.confirm_reset = false;
                                self.save_now();
                                self.generate_next_question();
                            }
                        });

                        if self.show_weak_words {
                            left.add_space(8.0);
                            let mut weak: Vec<(&String, u32, f32)> = self
                                .save
                                .word_stats
                                .iter()
                                .filter(|(_, s)| s.wrong > 0)
                                .map(|(k, s)| (k, s.wrong, s.weight))
                                .collect();
                            weak.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal)));
                            egui::Frame::none()
                                .fill(Color32::from_rgb(245, 246, 248))
                                .rounding(Rounding::same(12.0))
                                .inner_margin(egui::Margin::same(10.0))
                                .show(left, |ui| {
                                    if weak.is_empty() {
                                        ui.label("Henüz yanlış yapılan kelime yok.");
                                    } else {
                                        for (w, wrong, _) in weak.iter().take(6) {
                                            ui.label(format!("• {} ({} yanlış)", w.to_ascii_uppercase(), wrong));
                                        }
                                    }
                                });
                        }

                        // ================= SAG SUTUN (Hesap, Rozetler, Oyun Gecmisi) =================
                        let right = &mut cols[1];
                        right.add_space(4.0);

                        // HESAP AYARLARI KARTI
                        egui::Frame::none()
                            .fill(Color32::from_rgb(198, 198, 200))
                            .rounding(Rounding::same(18.0))
                            .inner_margin(egui::Margin::symmetric(16.0, 12.0))
                            .show(right, |ui| {
                                ui.label(
                                    egui::RichText::new("HESAP AYARLARI:")
                                        .size(16.0)
                                        .strong()
                                        .color(Color32::from_rgb(20, 22, 26)),
                                );
                                ui.add_space(6.0);

                                ui.horizontal(|ui| {
                                    ui.add_sized([110.0, 26.0], egui::Label::new(egui::RichText::new("İSİM").strong().size(15.0)));
                                    if ui
                                        .add(
                                            egui::TextEdit::singleline(&mut self.save.name)
                                                .desired_width((ui.available_width() - 10.0).max(120.0))
                                                .font(FontId::proportional(16.0)),
                                        )
                                        .lost_focus()
                                    {
                                        self.save.name = tr_upper(self.save.name.trim());
                                        self.save_now();
                                    }
                                });
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.add_sized([110.0, 26.0], egui::Label::new(egui::RichText::new("DOĞUM YILI").strong().size(15.0)));
                                    if ui
                                        .add(
                                            egui::TextEdit::singleline(&mut self.save.birth_date)
                                                .desired_width((ui.available_width() - 10.0).max(120.0))
                                                .font(FontId::proportional(16.0)),
                                        )
                                        .lost_focus()
                                    {
                                        self.save_now();
                                    }
                                });
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.add_sized([110.0, 26.0], egui::Label::new(egui::RichText::new("OKUL").strong().size(15.0)));
                                    if ui
                                        .add(
                                            egui::TextEdit::singleline(&mut self.save.school)
                                                .desired_width((ui.available_width() - 10.0).max(120.0))
                                                .font(FontId::proportional(16.0)),
                                        )
                                        .lost_focus()
                                    {
                                        self.save_now();
                                    }
                                });

                                ui.add_space(10.0);
                                ui.horizontal_top(|ui| {
                                    ui.label(egui::RichText::new("ROZETLER").strong().size(15.0));
                                    ui.add_space(6.0);
                                    // Beyaz rozet grid kutusu
                                    egui::Frame::none()
                                        .fill(Color32::WHITE)
                                        .rounding(Rounding::same(14.0))
                                        .inner_margin(egui::Margin::same(8.0))
                                        .show(ui, |ui| {
                                            ui.set_min_width(220.0);
                                            for chunk in BadgeId::ALL.chunks(4) {
                                                ui.horizontal(|ui| {
                                                    for &badge in chunk {
                                                        let unlocked = self.save.unlocked_badges.contains(&badge);
                                                        let selected = self.save.selected_badge == badge;
                                                        let (brect, resp) = ui.allocate_exact_size(
                                                            Vec2::new(50.0, 62.0),
                                                            egui::Sense::click(),
                                                        );
                                                        let icon_rect = Rect::from_center_size(
                                                            Pos2::new(brect.center().x, brect.top() + 23.0),
                                                            Vec2::splat(38.0),
                                                        );
                                                        if selected {
                                                            ui.painter().rect_stroke(
                                                                brect.shrink(1.0),
                                                                Rounding::same(8.0),
                                                                Stroke::new(2.2, Color32::from_rgb(30, 120, 225)),
                                                            );
                                                        }
                                                        self.draw_badge_icon(ui.painter(), icon_rect, badge, unlocked);
                                                        ui.painter().text(
                                                            Pos2::new(brect.center().x, brect.bottom() - 8.0),
                                                            Align2::CENTER_CENTER,
                                                            badge.title(),
                                                            FontId::proportional(7.5),
                                                            if unlocked {
                                                                Color32::from_rgb(20, 22, 26)
                                                            } else {
                                                                Color32::from_rgb(150, 152, 160)
                                                            },
                                                        );
                                                        let tip = if unlocked {
                                                            format!("{} (Vitrinde göstermek için tıkla)", badge.title())
                                                        } else {
                                                            format!("KİLİTLİ: {}", badge.requirement())
                                                        };
                                                        if resp.on_hover_text(tip).clicked() && unlocked {
                                                            self.save.selected_badge = badge;
                                                            self.save_now();
                                                        }
                                                    }
                                                });
                                            }
                                        });

                                    // SECILEN kutusu
                                    ui.add_space(6.0);
                                    egui::Frame::none()
                                        .fill(Color32::from_rgb(174, 176, 182))
                                        .rounding(Rounding::same(14.0))
                                        .inner_margin(egui::Margin::same(8.0))
                                        .show(ui, |ui| {
                                            ui.vertical_centered(|ui| {
                                                ui.label(egui::RichText::new("SEÇİLEN").size(10.0).strong());
                                                let (srect, _) = ui.allocate_exact_size(Vec2::splat(66.0), egui::Sense::hover());
                                                self.draw_badge_icon(ui.painter(), srect, self.save.selected_badge, true);
                                                ui.label(
                                                    egui::RichText::new(self.save.selected_badge.title())
                                                        .size(9.0)
                                                        .strong(),
                                                );
                                            });
                                        });
                                });
                            });

                        right.add_space(12.0);
                        right.label(
                            egui::RichText::new("OYUN GEÇMİŞİ")
                                .size(16.0)
                                .strong()
                                .color(Color32::from_rgb(24, 26, 30)),
                        );
                        right.add_space(4.0);

                        // OYUN GECMISI KARTI
                        let mins = (self.save.total_play_seconds + self.session_tick.elapsed().as_secs()) / 60;
                        egui::Frame::none()
                            .fill(Color32::from_rgb(198, 198, 200))
                            .rounding(Rounding::same(18.0))
                            .inner_margin(egui::Margin::symmetric(16.0, 12.0))
                            .show(right, |ui| {
                                ui.label(
                                    egui::RichText::new(format!("OYNANAN SÜRE: {} DK", mins))
                                        .size(14.0)
                                        .strong(),
                                );
                                ui.label(
                                    egui::RichText::new("ÇÖZÜLEN SORU")
                                        .size(14.0)
                                        .strong(),
                                );
                                ui.add_space(4.0);

                                // Beyaz kutu: solda buyuk mavi-mor toplam, sagda yesil dogru & kirmizi yanlis
                                egui::Frame::none()
                                    .fill(Color32::WHITE)
                                    .rounding(Rounding::same(16.0))
                                    .inner_margin(egui::Margin::symmetric(16.0, 10.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(format!("{}", self.save.total_answered))
                                                    .size(46.0)
                                                    .strong()
                                                    .color(Color32::from_rgb(82, 92, 224)),
                                            );
                                            ui.add_space((ui.available_width() - 140.0).max(16.0));
                                            ui.vertical(|ui| {
                                                let gbox = egui::Frame::none()
                                                    .fill(Color32::from_rgb(122, 186, 62))
                                                    .rounding(Rounding::same(10.0))
                                                    .inner_margin(egui::Margin::symmetric(18.0, 4.0));
                                                gbox.show(ui, |ui| {
                                                    ui.label(
                                                        egui::RichText::new(format!("{}", self.save.total_correct))
                                                            .size(22.0)
                                                            .strong()
                                                            .color(Color32::WHITE),
                                                    );
                                                });
                                                ui.add_space(4.0);
                                                let rbox = egui::Frame::none()
                                                    .fill(Color32::from_rgb(220, 28, 48))
                                                    .rounding(Rounding::same(10.0))
                                                    .inner_margin(egui::Margin::symmetric(18.0, 4.0));
                                                rbox.show(ui, |ui| {
                                                    ui.label(
                                                        egui::RichText::new(format!("{}", self.save.total_wrong))
                                                            .size(22.0)
                                                            .strong()
                                                            .color(Color32::WHITE),
                                                    );
                                                });
                                            });
                                        });
                                    });

                                ui.add_space(8.0);
                                ui.label(egui::RichText::new("ELO").size(14.0).strong());
                                egui::Frame::none()
                                    .fill(Color32::WHITE)
                                    .rounding(Rounding::same(16.0))
                                    .inner_margin(egui::Margin::symmetric(16.0, 10.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let (rr, _) = ui.allocate_exact_size(Vec2::splat(58.0), egui::Sense::hover());
                                            draw_faceit_ring(ui.painter(), rr.center(), 26.0, self.save.elo);
                                            ui.label(
                                                egui::RichText::new(format!("{}", self.save.elo))
                                                    .size(38.0)
                                                    .strong()
                                                    .color(Color32::from_rgb(245, 196, 22)),
                                            );
                                            ui.add_space((ui.available_width() - 148.0).max(12.0));
                                            egui::Frame::none()
                                                .fill(Color32::from_rgb(206, 206, 208))
                                                .rounding(Rounding::same(12.0))
                                                .inner_margin(egui::Margin::symmetric(14.0, 6.0))
                                                .show(ui, |ui| {
                                                    ui.vertical_centered(|ui| {
                                                        ui.label(egui::RichText::new("ELO REKORU").size(11.0).strong());
                                                        ui.label(
                                                            egui::RichText::new(format!("{}", self.save.peak_elo))
                                                                .size(24.0)
                                                                .strong()
                                                                .color(Color32::from_rgb(218, 28, 48)),
                                                        );
                                                    });
                                                });
                                        });
                                    });
                            });
                    });
                });
            });
    }

    fn draw_leaderboard(&mut self, ui: &mut egui::Ui) {
        ui.add_space(12.0);
        let card_h = (ui.available_height() - 12.0).max(380.0);
        egui::Frame::none()
            .fill(Color32::WHITE)
            .rounding(Rounding::same(26.0))
            .inner_margin(egui::Margin::symmetric(28.0, 20.0))
            .show(ui, |ui| {
                ui.set_min_height(card_h);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("SIRALAMA")
                            .size(26.0)
                            .strong()
                            .color(Color32::from_rgb(16, 18, 22)),
                    );
                    ui.add_space(16.0);
                    let s_active = self.lb_tab == LeaderboardTab::Schools;
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("OKULLAR ARASI")
                                    .strong()
                                    .color(if s_active { Color32::WHITE } else { Color32::BLACK }),
                            )
                            .fill(if s_active { Color32::from_rgb(19, 104, 206) } else { Color32::from_rgb(225, 227, 232) })
                            .rounding(Rounding::same(14.0)),
                        )
                        .clicked()
                    {
                        self.lb_tab = LeaderboardTab::Schools;
                    }
                    let g_active = self.lb_tab == LeaderboardTab::Global;
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("DÜNYA / OYUNCULAR")
                                    .strong()
                                    .color(if g_active { Color32::WHITE } else { Color32::BLACK }),
                            )
                            .fill(if g_active { Color32::from_rgb(19, 104, 206) } else { Color32::from_rgb(225, 227, 232) })
                            .rounding(Rounding::same(14.0)),
                        )
                        .clicked()
                    {
                        self.lb_tab = LeaderboardTab::Global;
                    }
                    ui.add_space((ui.available_width() - 120.0).max(8.0));
                    if ui.button("Yenile").clicked() {
                        self.trigger_sync();
                    }
                });

                let status_col = if self.lb_online {
                    Color32::from_rgb(26, 148, 52)
                } else {
                    Color32::from_rgb(138, 106, 30)
                };
                ui.label(egui::RichText::new(&self.lb_status).size(13.0).color(status_col));
                ui.add_space(10.0);

                egui::ScrollArea::vertical().show(ui, |ui| match self.lb_tab {
                    LeaderboardTab::Schools => {
                        for (i, s) in self.lb_schools.iter().enumerate() {
                            let is_mine = s.school.eq_ignore_ascii_case(self.save.school.trim());
                            let bg = if is_mine {
                                Color32::from_rgb(226, 238, 255)
                            } else if i % 2 == 0 {
                                Color32::from_rgb(242, 243, 246)
                            } else {
                                Color32::WHITE
                            };
                            egui::Frame::none()
                                .fill(bg)
                                .rounding(Rounding::same(12.0))
                                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.add_sized(
                                            [42.0, 24.0],
                                            egui::Label::new(egui::RichText::new(format!("#{}", i + 1)).size(19.0).strong()),
                                        );
                                        ui.label(egui::RichText::new(&s.school).size(18.0).strong());
                                        ui.add_space((ui.available_width() - 280.0).max(12.0));
                                        ui.label(format!("{} öğrenci", s.players));
                                        ui.add_space(14.0);
                                        ui.label(format!("{} soru", s.total_answered));
                                        ui.add_space(14.0);
                                        ui.label(
                                            egui::RichText::new(format!("Ort: {} ELO", s.avg_elo))
                                                .size(16.0)
                                                .strong()
                                                .color(Color32::from_rgb(212, 152, 8)),
                                        );
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    }
                    LeaderboardTab::Global => {
                        for (i, p) in self.lb_players.iter().enumerate() {
                            let is_me = p.player_id == self.save.player_id;
                            let bg = if is_me {
                                Color32::from_rgb(226, 238, 255)
                            } else if i % 2 == 0 {
                                Color32::from_rgb(242, 243, 246)
                            } else {
                                Color32::WHITE
                            };
                            egui::Frame::none()
                                .fill(bg)
                                .rounding(Rounding::same(12.0))
                                .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.add_sized(
                                            [42.0, 24.0],
                                            egui::Label::new(egui::RichText::new(format!("#{}", i + 1)).size(19.0).strong()),
                                        );
                                        let (br, _) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::hover());
                                        self.draw_badge_icon(ui.painter(), br, BadgeId::from_key(&p.selected_badge), true);
                                        ui.vertical(|ui| {
                                            ui.label(egui::RichText::new(&p.name).size(16.0).strong());
                                            ui.label(egui::RichText::new(&p.school).size(12.0).color(Color32::from_rgb(100, 104, 116)));
                                        });
                                        ui.add_space((ui.available_width() - 220.0).max(12.0));
                                        let (rr, _) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::hover());
                                        draw_faceit_ring(ui.painter(), rr.center(), 15.0, p.elo);
                                        ui.label(
                                            egui::RichText::new(format!("{}", p.elo))
                                                .size(19.0)
                                                .strong()
                                                .color(Color32::from_rgb(212, 152, 8)),
                                        );
                                        ui.label(
                                            egui::RichText::new(ielts_estimate(p.elo))
                                                .size(12.0)
                                                .color(Color32::from_rgb(100, 104, 116)),
                                        );
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    }
                });
            });
    }

    fn draw_badge_icon(&self, painter: &egui::Painter, rect: Rect, badge: BadgeId, unlocked: bool) {
        if let Some(tex) = self.badge_tex.get(&badge) {
            let tint = if unlocked {
                Color32::WHITE
            } else {
                Color32::from_rgba_unmultiplied(120, 120, 120, 95)
            };
            painter.image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                tint,
            );
            return;
        }
        // PNG henuz konulmamissa temiz yedek vektorel rozet ciz
        let c = rect.center();
        let r = rect.width().min(rect.height()) * 0.45;
        let (bg, txt) = match badge {
            BadgeId::Schooler => (Color32::from_rgb(38, 174, 224), "S"),
            BadgeId::Season7 => (Color32::from_rgb(185, 22, 34), "7"),
            BadgeId::Season1 => (Color32::from_rgb(212, 162, 24), "1"),
            BadgeId::Season4 => (Color32::from_rgb(185, 22, 34), "4"),
            BadgeId::Badge2026 => (Color32::from_rgb(122, 74, 212), "26"),
            BadgeId::TimedMode => (Color32::from_rgb(38, 148, 52), "T"),
            BadgeId::Questions1000 => (Color32::from_rgb(198, 28, 38), "1K"),
        };
        let fill = if unlocked {
            bg
        } else {
            Color32::from_rgb(160, 162, 168)
        };
        painter.circle_filled(c, r, fill);
        painter.add(Shape::circle_stroke(c, r, Stroke::new(2.0, Color32::WHITE)));
        painter.text(
            c,
            Align2::CENTER_CENTER,
            txt,
            FontId::proportional((r * 0.9).max(9.0)),
            Color32::WHITE,
        );
    }
}

impl eframe::App for WordGameApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.load_textures_if_needed(ctx);
        self.poll_sync();

        // Otomatik soru gecisi
        if let Some(t) = self.next_q_timer {
            if Instant::now() >= t {
                if self.screen == Screen::Game {
                    self.generate_next_question();
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(120));
            }
        }

        // Periyodik oynama suresi kaydi (her 30 saniyede)
        if self.last_save_tick.elapsed() >= Duration::from_secs(30) {
            self.last_save_tick = Instant::now();
            self.save_now();
        }

        // 3 dakika hareketsizlikte otomatik kapanis (Ayarlar'dan acilip kapatilabilir!)
        if self.save.settings.auto_close_idle {
            let has_activity = ctx.input(|i| {
                i.pointer.any_down()
                    || i.pointer.any_pressed()
                    || i.pointer.any_released()
                    || i.pointer.delta().length_sq() > 4.0
                    || i.raw_scroll_delta.length_sq() > 0.0
                    || i.events.iter().any(|e| {
                        matches!(
                            e,
                            egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Touch { .. }
                        )
                    })
            });
            if has_activity {
                self.last_activity = Instant::now();
            }

            let elapsed = self.last_activity.elapsed().as_secs();
            if elapsed >= IDLE_LIMIT_SECS {
                self.save_now();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }

            let remaining = IDLE_LIMIT_SECS.saturating_sub(elapsed);
            if remaining <= 15 {
                egui::Area::new(egui::Id::new("idle_warning_area"))
                    .anchor(Align2::CENTER_BOTTOM, [0.0, -24.0])
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(Color32::from_rgba_unmultiplied(24, 26, 32, 235))
                            .rounding(Rounding::same(16.0))
                            .inner_margin(egui::Margin::symmetric(20.0, 10.0))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "İşlem yapılmadı, {} sn içinde kapanacak (dokunursan devam eder)",
                                        remaining
                                    ))
                                    .size(16.0)
                                    .strong()
                                    .color(Color32::WHITE),
                                );
                            });
                    });
            }
            ctx.request_repaint_after(Duration::from_secs(1));
        }

        let screen_rect = ctx.screen_rect();
        self.draw_background(ctx, screen_rect);

        egui::CentralPanel::default()
            .frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(18.0, 14.0)))
            .show(ctx, |ui| {
                self.draw_top_bar(ui, ctx);
                match self.screen {
                    Screen::Onboarding => self.draw_onboarding(ui),
                    Screen::Game => self.draw_game(ui, ctx),
                    Screen::Settings => self.draw_settings(ui, ctx),
                    Screen::Leaderboard => self.draw_leaderboard(ui),
                }
            });

        // Toast bildirimi
        let active_toast = self.toast.as_ref().and_then(|(msg, color, since)| {
            if since.elapsed() < Duration::from_secs(2) {
                Some((msg.clone(), *color))
            } else {
                None
            }
        });
        if let Some((msg, color)) = active_toast {
            egui::Area::new(egui::Id::new("toast_area"))
                .anchor(Align2::CENTER_TOP, [0.0, 86.0])
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(color)
                        .rounding(Rounding::same(18.0))
                        .inner_margin(egui::Margin::symmetric(18.0, 8.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(&msg)
                                    .size(15.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            );
                        });
                });
            ctx.request_repaint_after(Duration::from_millis(120));
        } else if self.toast.is_some() {
            self.toast = None;
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_now();
    }
}

fn draw_toggle_row(ui: &mut egui::Ui, label: &str, value: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_sized(
            [250.0, 30.0],
            egui::Label::new(
                egui::RichText::new(label)
                    .size(15.0)
                    .strong()
                    .color(Color32::from_rgb(16, 18, 22)),
            ),
        );
        let size = Vec2::new(56.0, 30.0);
        let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
        if resp.clicked() {
            *value = !*value;
            changed = true;
        }
        let bg = if *value {
            Color32::from_rgb(24, 214, 18)
        } else {
            Color32::from_rgb(190, 192, 198)
        };
        ui.painter().rect_filled(rect, Rounding::same(15.0), bg);
        let cx = if *value {
            rect.right() - 15.0
        } else {
            rect.left() + 15.0
        };
        ui.painter()
            .circle_filled(Pos2::new(cx, rect.center().y), 12.0, Color32::WHITE);
    });
    changed
}

fn draw_faceit_ring(painter: &egui::Painter, center: Pos2, radius: f32, elo: i32) {
    let lvl = elo_to_level(elo);
    let progress = level_progress(elo);
    painter.circle_filled(center, radius, Color32::from_rgb(20, 22, 26));
    let track_r = radius - 3.5;
    painter.add(Shape::circle_stroke(
        center,
        track_r,
        Stroke::new(3.5, Color32::from_rgb(56, 60, 68)),
    ));

    let ring_col = if elo >= 4000 {
        Color32::from_rgb(190, 72, 255)
    } else if lvl >= 9 {
        Color32::from_rgb(245, 58, 42)
    } else if lvl >= 4 {
        Color32::from_rgb(250, 198, 22)
    } else {
        Color32::from_rgb(225, 228, 235)
    };

    let segments = 32;
    let start_ang = -std::f32::consts::FRAC_PI_2;
    let span = std::f32::consts::TAU * progress;
    let pts: Vec<Pos2> = (0..=segments)
        .map(|k| {
            let a = start_ang + span * (k as f32 / segments as f32);
            Pos2::new(center.x + a.cos() * track_r, center.y + a.sin() * track_r)
        })
        .collect();
    painter.add(Shape::line(pts, Stroke::new(4.0, ring_col)));

    let label = if elo >= 4000 {
        "9.5".to_string()
    } else {
        format!("{}", lvl)
    };
    painter.text(
        center,
        Align2::CENTER_CENTER,
        label,
        FontId::proportional((radius * 0.72).max(11.0)),
        ring_col,
    );
}

fn install_turkish_fonts(ctx: &egui::Context) {
    let mut candidates = Vec::new();
    if let Some(p) = resolve_asset_path("fonts/font.ttf") {
        candidates.push(p);
    }
    for sys in [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
    ] {
        candidates.push(std::path::PathBuf::from(sys));
    }

    for path in candidates {
        if let Ok(bytes) = fs::read(&path) {
            let mut fonts = FontDefinitions::default();
            fonts
                .font_data
                .insert("tr_sans".to_owned(), FontData::from_owned(bytes));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "tr_sans".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("tr_sans".to_owned());
            ctx.set_fonts(fonts);
            return;
        }
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let is_auto_launch = args.iter().any(|a| a == "--auto-launch");

    // Eger teneffus zamanlayicisi calisti ama kullanici Ayarlar'dan kapattiysa sessizce cik!
    if is_auto_launch {
        let save = load_save();
        if !save.settings.auto_open_breaks {
            return Ok(());
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kelime Oyunu (Elo) — Pardus ETAP")
            .with_inner_size([1280.0, 720.0])
            .with_min_inner_size([860.0, 540.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Kelime Oyunu (Elo)",
        options,
        Box::new(|cc| Ok(Box::new(WordGameApp::new(cc)))),
    )
}
