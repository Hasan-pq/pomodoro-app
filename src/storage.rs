//! Merkezi kalıcı depolama katmanı.
//!
//! Görevler, oturum geçmişi ve aktif görev tek bir JSON dosyasında
//! (`~/.local/share/pomodoro/data.json`) saklanır. Yazma işlemi önce geçici
//! dosyaya yazıp ardından `rename` ile atomik olarak yerine taşır; böylece
//! uygulama yazma sırasında kapansa bile eski veri bozulmaz.

use std::fs;
use std::path::{Path, PathBuf};

use crate::models::AppData;

/// Veri dosyasının yolu: Linux'ta `~/.local/share/pomodoro/data.json`.
pub fn data_file() -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join("pomodoro").join("data.json"))
}

/// Uygulama açılırken tüm kullanıcı verisini diskten okur.
/// Dosya yoksa ya da bozuksa paniklemek yerine boş `AppData` döner.
pub fn load_data() -> AppData {
    let Some(path) = data_file() else {
        return AppData::default();
    };
    load_data_from(&path).unwrap_or_else(|err| {
        eprintln!("pomodoro: veri yüklenemedi: {err}");
        AppData::default()
    })
}

/// Tüm kullanıcı verisini diske yazar (atomik: geçici dosya + rename).
pub fn save_data(data: &AppData) -> Result<(), String> {
    let Some(path) = data_file() else {
        return Err("veri dizini bulunamadı".to_string());
    };
    save_data_to(&path, data)
}

fn load_data_from(path: &Path) -> Result<AppData, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AppData::default());
        }
        Err(err) => return Err(format!("{} okunamadı: {err}", path.display())),
    };

    let mut data: AppData = serde_json::from_str(&text)
        .map_err(|err| format!("{} geçersiz JSON: {err}", path.display()))?;
    data.ensure_consistent();
    Ok(data)
}

fn save_data_to(path: &Path, data: &AppData) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("klasör oluşturulamadı ({}): {err}", parent.display()))?;
    }

    let json =
        serde_json::to_string_pretty(data).map_err(|err| format!("JSON'a çevrilemedi: {err}"))?;

    // Aynı klasörde geçici dosyaya yazıp rename et: aynı dosya sistemi üzerinde
    // rename atomiktir, yarım yazılmış dosya asla nihai yol olarak görünmez.
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, json)
        .map_err(|err| format!("geçici dosya yazılamadı ({}): {err}", tmp_path.display()))?;
    fs::rename(&tmp_path, path)
        .map_err(|err| format!("veri dosyası taşınamadı ({}): {err}", path.display()))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{SessionRecord, TaskItem};

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "pomodoro-test-{}-{}.json",
            name,
            std::process::id()
        ))
    }

    #[test]
    fn roundtrip_preserves_data() {
        let path = temp_path("roundtrip");
        let mut data = AppData {
            tasks: vec![TaskItem::new(1, "Rapor yaz".into(), 3, 1000)],
            sessions: vec![SessionRecord {
                id: 1,
                task_id: Some(1),
                phase: "focus".into(),
                started_at: 1000,
                duration_secs: 1500,
                completed: true,
            }],
            next_task_id: 2,
            next_session_id: 2,
            active_task_id: Some(1),
        };
        data.tasks[0].completed = 1;

        save_data_to(&path, &data).unwrap();
        let loaded = load_data_from(&path).unwrap();

        assert_eq!(loaded.tasks.len(), 1);
        assert_eq!(loaded.tasks[0].title, "Rapor yaz");
        assert_eq!(loaded.tasks[0].completed, 1);
        assert_eq!(loaded.sessions.len(), 1);
        assert_eq!(loaded.active_task_id, Some(1));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn missing_file_returns_default() {
        let path = temp_path("missing");
        let _ = fs::remove_file(&path);
        let loaded = load_data_from(&path).unwrap();
        assert!(loaded.tasks.is_empty());
        assert!(loaded.sessions.is_empty());
    }

    #[test]
    fn corrupt_file_returns_error() {
        let path = temp_path("corrupt");
        fs::write(&path, "{ bu gecerli json degil").unwrap();
        assert!(load_data_from(&path).is_err());
        let _ = fs::remove_file(&path);
    }
}
