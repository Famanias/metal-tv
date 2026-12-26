use crate::models::GameEntry;
use std::collections::HashMap;
use std::path::Path;

const EMBEDDED_GAMES_JSON: &str = include_str!("../../../assets/games.json");

#[derive(Debug, Clone)]
pub struct GameDetector {
    by_exe: HashMap<String, String>,
}

impl GameDetector {
    pub fn from_embedded(custom_overrides: &HashMap<String, String>) -> Self {
        let mut by_exe = HashMap::new();
        if let Ok(entries) = serde_json::from_str::<Vec<GameEntry>>(EMBEDDED_GAMES_JSON) {
            for entry in entries {
                by_exe.insert(entry.exe.to_ascii_lowercase(), entry.name);
            }
        }
        for (exe, name) in custom_overrides {
            by_exe.insert(exe.to_ascii_lowercase(), name.clone());
        }
        Self { by_exe }
    }

    pub fn lookup_exe(&self, exe_or_path: &str) -> Option<&str> {
        let trimmed = exe_or_path.trim();
        if trimmed.is_empty() {
            return None;
        }
        let file_name = Path::new(trimmed)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(trimmed)
            .to_ascii_lowercase();
        self.by_exe.get(&file_name).map(String::as_str)
    }

    pub fn game_count(&self) -> usize {
        self.by_exe.len()
    }
}
