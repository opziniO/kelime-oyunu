use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// "09:10, 10:00, 10:50" -> vec!["09:10", "10:00", "10:50"]
pub fn parse_break_times(raw: &str) -> Vec<String> {
    raw.split([',', ';', '\n'])
        .map(|s| s.trim())
        .filter(|s| {
            let parts: Vec<&str> = s.split(':').collect();
            if parts.len() != 2 {
                return false;
            }
            let h = parts[0].parse::<u32>();
            let m = parts[1].parse::<u32>();
            matches!((h, m), (Ok(hh), Ok(mm)) if hh <= 23 && mm <= 59)
        })
        .map(|s| {
            let parts: Vec<&str> = s.split(':').collect();
            let hh = parts[0].parse::<u32>().unwrap_or(9);
            let mm = parts[1].parse::<u32>().unwrap_or(0);
            format!("{:02}:{:02}", hh, mm)
        })
        .collect()
}

fn systemd_user_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|c| c.join("systemd").join("user"))
}

fn binary_path_for_exec() -> String {
    if PathBuf::from("/usr/bin/kelime-oyunu").exists() {
        "/usr/bin/kelime-oyunu".to_string()
    } else if let Ok(exe) = std::env::current_exe() {
        exe.to_string_lossy().to_string()
    } else {
        "/usr/bin/kelime-oyunu".to_string()
    }
}

/// Pardus/Linux uzerinde systemd --user zamanlayicisini ayarlar.
/// Windows'ta veya systemd olmayan ortamda cokmeden bilgi mesaji doner.
pub fn apply_break_timer(enabled: bool, raw_times: &str) -> String {
    if !cfg!(target_os = "linux") {
        return "Ayar kaydedildi (otomatik zamanlayıcı yalnızca Pardus/Linux üzerinde aktiftir)."
            .to_string();
    }

    let Some(dir) = systemd_user_dir() else {
        return "Ayar kaydedildi (kullanıcı config klasörü bulunamadı).".to_string();
    };

    if !enabled {
        let _ = Command::new("systemctl")
            .args(["--user", "stop", "kelime-oyunu-teneffus.timer"])
            .output();
        let _ = Command::new("systemctl")
            .args(["--user", "disable", "kelime-oyunu-teneffus.timer"])
            .output();
        return "Teneffüste otomatik açılış KAPATILDI (zil gelse bile uygulama açılmayacak)."
            .to_string();
    }

    let times = parse_break_times(raw_times);
    if times.is_empty() {
        return "Geçerli zil saati bulunamadı! Örnek format: 09:10, 10:00, 10:50".to_string();
    }

    if let Err(e) = fs::create_dir_all(&dir) {
        return format!("Zamanlayıcı klasörü oluşturulamadı: {}", e);
    }

    let exec_bin = binary_path_for_exec();
    let display_val = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".to_string());
    let service_content = format!(
        "[Unit]\nDescription=Kelime Oyunu Teneffus Otomatik Acilisi\n\n[Service]\nType=simple\nEnvironment=DISPLAY={}\nExecStart=/usr/bin/flock -n %t/kelime-oyunu.lock \"{}\" --auto-launch\n",
        display_val, exec_bin
    );

    let mut calendar_lines = String::new();
    for t in &times {
        calendar_lines.push_str(&format!("OnCalendar=Mon..Fri *-*-* {}:00\n", t));
    }

    let timer_content = format!(
        "[Unit]\nDescription=Teneffus saatlerinde Kelime Oyununu otomatik baslatir\n\n[Timer]\n{}AccuracySec=5s\nPersistent=false\n\n[Install]\nWantedBy=timers.target\n",
        calendar_lines
    );

    let svc_path = dir.join("kelime-oyunu-teneffus.service");
    let tmr_path = dir.join("kelime-oyunu-teneffus.timer");

    if let Err(e) = fs::write(&svc_path, service_content) {
        return format!("Servis dosyası yazılamadı: {}", e);
    }
    if let Err(e) = fs::write(&tmr_path, timer_content) {
        return format!("Zamanlayıcı dosyası yazılamadı: {}", e);
    }

    let _ = Command::new("systemctl")
        .args(["--user", "daemon-reload"])
        .output();
    match Command::new("systemctl")
        .args(["--user", "enable", "--now", "kelime-oyunu-teneffus.timer"])
        .output()
    {
        Ok(out) if out.status.success() => {
            format!("Teneffüs zamanlayıcısı AKTİF ({} zil saati uygulandı).", times.len())
        }
        Ok(_) => "Ayar ve zil dosyaları kaydedildi (aktif masaüstü oturumunda devreye girer)."
            .to_string(),
        Err(_) => "Ayar kaydedildi (systemctl bulunamadı).".to_string(),
    }
}
