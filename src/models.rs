//! Uygulamanın kalıcı veri modelleri.
//!
//! - `TaskItem`: kullanıcının görev listesi elemanı.
//! - `SessionRecord`: tamamlanan bir Pomodoro oturumunun kaydı (istatistikler bundan üretilir).
//! - `AppData`: disk üzerinde `data.json` olarak saklanan tüm kullanıcı verisi.
//! - `ThemeMode`: Light / Dark / System tema seçimi (ayarlarla birlikte saklanır).

use serde::{Deserialize, Serialize};

/// Unix epoch'tan itibaren saniye (yerel saat diliminden bağımsız).
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Tahmini Pomodoro sayısı için üst sınır (UI'daki +/- kontrolleri de bunu kullanır).
pub const MAX_ESTIMATE: u32 = 20;

/// Tek bir görev.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TaskItem {
    pub id: u64,
    pub title: String,
    /// Kullanıcının bu görev için planladığı Pomodoro sayısı.
    pub estimated: u32,
    /// Bu göreve atanmış tamamlanmış odak oturumu sayısı.
    pub completed: u32,
    pub done: bool,
    pub created_at: u64,
    pub completed_at: Option<u64>,
}

impl TaskItem {
    pub fn new(id: u64, title: String, estimated: u32, now: u64) -> Self {
        Self {
            id,
            title,
            estimated: estimated.clamp(1, MAX_ESTIMATE),
            completed: 0,
            done: false,
            created_at: now,
            completed_at: None,
        }
    }

    /// 0.0 - 1.0 arası tamamlanma oranı.
    pub fn progress_ratio(&self) -> f32 {
        if self.estimated == 0 {
            return 0.0;
        }
        (self.completed as f32 / self.estimated as f32).clamp(0.0, 1.0)
    }
}

/// Tema tercihi. Serde'de `"light" | "dark" | "system"` olarak saklanır.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 3] = [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System];

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Light => "Açık",
            ThemeMode::Dark => "Koyu",
            ThemeMode::System => "Sistem",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
            ThemeMode::System => "system",
        }
    }
}

/// Bildirim sesi seçenekleri. Serde'de `"complete" | "bell" | "message" | "alarm" | "custom"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationSound {
    #[default]
    Complete,
    Bell,
    Message,
    Alarm,
    Custom,
}

impl NotificationSound {
    pub const ALL: [NotificationSound; 5] = [
        NotificationSound::Complete,
        NotificationSound::Bell,
        NotificationSound::Message,
        NotificationSound::Alarm,
        NotificationSound::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            NotificationSound::Complete => "Tamam",
            NotificationSound::Bell => "Zil",
            NotificationSound::Message => "Mesaj",
            NotificationSound::Alarm => "Alarm",
            NotificationSound::Custom => "Özel",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            NotificationSound::Complete => "complete",
            NotificationSound::Bell => "bell",
            NotificationSound::Message => "message",
            NotificationSound::Alarm => "alarm",
            NotificationSound::Custom => "custom",
        }
    }

    /// Freedesktop bildirim sesi adı (`notify-rust` `sound_name`). Özel dosya için `None`.
    pub fn sound_name(self) -> Option<&'static str> {
        match self {
            NotificationSound::Complete => Some("complete"),
            NotificationSound::Bell => Some("bell"),
            NotificationSound::Message => Some("message-new-instant"),
            NotificationSound::Alarm => Some("alarm-clock-elapsed"),
            NotificationSound::Custom => None,
        }
    }
}

/// Tamamlanan bir Pomodoro aşaması kaydı.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SessionRecord {
    pub id: u64,
    /// Oturum aktif bir göreve bağlıysa o görevin id'si.
    pub task_id: Option<u64>,
    /// "focus" | "short_break" | "long_break"
    pub phase: String,
    pub started_at: u64,
    pub duration_secs: u64,
    /// true: aşama doğal olarak tamamlandı (atlanmadı/sıfırlanmadı).
    pub completed: bool,
}

impl SessionRecord {
    pub fn is_focus(&self) -> bool {
        self.completed && self.phase == "focus"
    }
}

/// `~/.local/share/pomodoro/data.json` içine yazılan kök veri.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AppData {
    pub tasks: Vec<TaskItem>,
    pub sessions: Vec<SessionRecord>,
    pub next_task_id: u64,
    pub next_session_id: u64,
    pub active_task_id: Option<u64>,
}

impl AppData {
    /// Eski/bozuk dosyalarda id çakışması veya geçersiz aktif görev olmasın diye
    /// yükleme sonrası tutarlılığı sağlar.
    pub fn ensure_consistent(&mut self) {
        let max_task_id = self.tasks.iter().map(|task| task.id).max().unwrap_or(0);
        self.next_task_id = self.next_task_id.max(max_task_id + 1).max(1);

        let max_session_id = self.sessions.iter().map(|s| s.id).max().unwrap_or(0);
        self.next_session_id = self.next_session_id.max(max_session_id + 1).max(1);

        if let Some(active_id) = self.active_task_id {
            let active_exists = self
                .tasks
                .iter()
                .any(|task| task.id == active_id && !task.done);
            if !active_exists {
                self.active_task_id = None;
            }
        }
    }

    pub fn task(&self, id: u64) -> Option<&TaskItem> {
        self.tasks.iter().find(|task| task.id == id)
    }

    pub fn active_task(&self) -> Option<&TaskItem> {
        self.active_task_id.and_then(|id| self.task(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_consistent_fixes_ids_and_active_task() {
        let mut data = AppData {
            tasks: vec![TaskItem::new(5, "test".into(), 2, 100)],
            next_task_id: 1,
            next_session_id: 0,
            active_task_id: Some(99),
            ..Default::default()
        };
        data.ensure_consistent();
        assert_eq!(data.next_task_id, 6);
        assert_eq!(data.next_session_id, 1);
        assert_eq!(data.active_task_id, None);
    }

    #[test]
    fn theme_mode_serde_lowercase() {
        let json = serde_json::to_string(&ThemeMode::Light).unwrap();
        assert_eq!(json, "\"light\"");
        assert_eq!(
            serde_json::from_str::<ThemeMode>("\"system\"").unwrap(),
            ThemeMode::System
        );
    }

    #[test]
    fn notification_sound_serde_and_names() {
        assert_eq!(
            serde_json::to_string(&NotificationSound::Bell).unwrap(),
            "\"bell\""
        );
        assert_eq!(
            serde_json::from_str::<NotificationSound>("\"custom\"").unwrap(),
            NotificationSound::Custom
        );
        assert_eq!(NotificationSound::Complete.sound_name(), Some("complete"));
        assert_eq!(NotificationSound::Custom.sound_name(), None);
    }

    #[test]
    fn task_progress_ratio_clamped() {
        let mut task = TaskItem::new(1, "x".into(), 2, 0);
        task.completed = 1;
        assert_eq!(task.progress_ratio(), 0.5);
        task.completed = 5;
        assert_eq!(task.progress_ratio(), 1.0);
    }
}
