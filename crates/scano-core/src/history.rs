use crate::config::AppConfig;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::{Path, PathBuf}};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryResultItem {
    pub provider_id: String,
    pub provider_name: String,
    pub translated_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: u64,
    pub timestamp_secs: u64,
    pub source_text: String,
    pub source_lang: String,
    pub target_lang: String,
    pub is_dict: bool,
    pub results: Vec<HistoryResultItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryStore {
    pub entries: Vec<HistoryEntry>,
}

impl HistoryStore {
    pub fn default_history_path() -> io::Result<PathBuf> {
        Ok(AppConfig::default_path()?.with_file_name("history.json"))
    }

    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        match fs::read(path) {
            Ok(data) => Ok(serde_json::from_slice(&data)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, serde_json::to_vec_pretty(self)?)
    }

    pub fn push(&mut self, entry: HistoryEntry, limit: usize) {
        if let Some(head) = self.entries.first_mut().filter(|head| {
            head.source_text == entry.source_text && head.target_lang == entry.target_lang
        }) {
            *head = entry;
        } else {
            self.entries.insert(0, entry);
        }
        self.entries.truncate(limit);
    }

    pub fn search(&self, query: &str) -> Vec<&HistoryEntry> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.entries.iter().collect();
        }
        let query = trimmed.to_lowercase();
        self.entries.iter().filter(|entry| {
            entry.source_text.to_lowercase().contains(&query)
                || entry.results.iter().any(|r| r.translated_text.to_lowercase().contains(&query))
        }).collect()
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u64, source: &str) -> HistoryEntry {
        HistoryEntry {
            id, timestamp_secs: 100 + id, source_text: source.into(),
            source_lang: "en".into(), target_lang: "fr".into(), is_dict: true,
            results: vec![HistoryResultItem {
                provider_id: "test".into(), provider_name: "Test".into(),
                translated_text: "Bonjour".into(),
            }],
        }
    }

    #[test]
    fn update_head_and_limit() {
        let mut store = HistoryStore::default();
        store.push(entry(1, "Hello"), 2);
        store.push(entry(2, "Hello"), 2);
        assert_eq!(store.entries, [entry(2, "Hello")]);
        let mut other = entry(3, "Hello");
        other.target_lang = "de".into();
        store.push(other.clone(), 2);
        assert_eq!(store.entries.len(), 2);
        store.push(entry(4, "Hi"), 2);
        assert_eq!(store.entries, [entry(4, "Hi"), other]);
        store.push(entry(5, "Hi"), 0);
        assert!(store.entries.is_empty());
    }

    #[test]
    fn search_and_clear() {
        let mut store = HistoryStore::default();
        store.push(entry(1, "Hello"), 5);
        assert_eq!(store.search("ELl").len(), 1);
        assert_eq!(store.search("JOUR").len(), 1);
        assert!(store.search("bye").is_empty());
        assert!(store.remove(1));
        assert!(!store.remove(1));
        assert!(store.entries.is_empty());
        store.push(entry(2, "World"), 5);
        store.clear();
        assert!(store.entries.is_empty());
    }

    #[test]
    fn json_round_trip() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("scano-history-{}.json", std::process::id()));
        let mut store = HistoryStore::load(&path)?;
        assert!(store.entries.is_empty());
        store.push(entry(1, "Hello"), 5);
        store.save(&path)?;
        let loaded = HistoryStore::load(&path)?;
        fs::remove_file(path)?;
        assert_eq!(loaded, store);
        Ok(())
    }
}
