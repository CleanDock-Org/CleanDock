//! Portable filename search model. Local names/paths only; no file contents,
//! network requests or persistent search history.
use crate::types::FileEntry;

pub fn ranked_matches(entries: &[FileEntry], query: &str, limit: usize) -> Vec<FileEntry> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let tokens: Vec<_> = query.split_whitespace().collect();
    let mut matches = Vec::new();
    for entry in entries {
        let name = entry.name.to_lowercase();
        let path = entry.path.to_string_lossy().to_lowercase();
        let score = if name == query {
            0
        } else if name.starts_with(&query) {
            1
        } else if tokens.iter().all(|t| name.contains(t)) {
            2
        } else if tokens.iter().all(|t| path.contains(t)) {
            3
        } else {
            continue;
        };
        matches.push((score, name, entry));
    }
    matches.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.cmp(&b.1))
            .then(a.2.path.cmp(&b.2.path))
    });
    matches
        .into_iter()
        .take(limit)
        .map(|(_, _, e)| e.clone())
        .collect()
}
pub fn app_rank(name: &str, query: &str) -> Option<u8> {
    let q = query.trim().to_lowercase();
    let name = name.to_lowercase();
    if q.is_empty() || name == q {
        Some(0)
    } else if name.starts_with(&q) {
        Some(1)
    } else if q.split_whitespace().all(|t| name.contains(t)) {
        Some(2)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    fn file(name: &str, path: &str) -> FileEntry {
        FileEntry {
            name: name.into(),
            path: PathBuf::from(path),
            folder: false,
        }
    }
    #[test]
    fn filename_search_ranks_exact_and_prefix_before_path() {
        let entries = [
            file("notes.txt", "C:/Documents/Project/notes.txt"),
            file("Project.pdf", "C:/Downloads/Project.pdf"),
            file("Project", "C:/Desktop/Project"),
        ];
        let r = ranked_matches(&entries, "PROJECT", 10);
        assert_eq!(
            r.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["Project", "Project.pdf", "notes.txt"]
        );
    }
    #[test]
    fn filename_search_tokens_and_limits() {
        let entries = [
            file("Budget 2026.xlsx", "C:/Budget 2026.xlsx"),
            file("Budget 2025.xlsx", "C:/Budget 2025.xlsx"),
        ];
        assert_eq!(ranked_matches(&entries, "2026 budget", 10).len(), 1);
        assert_eq!(ranked_matches(&entries, "budget", 1).len(), 1);
        assert!(ranked_matches(&entries, "", 10).is_empty());
    }
    #[test]
    fn application_search_case_insensitive_and_multiword() {
        assert_eq!(app_rank("Visual Studio Code", "studio code"), Some(2));
        assert_eq!(app_rank("Visual Studio Code", "VISUAL"), Some(1));
        assert_eq!(app_rank("Calculator", "terminal"), None);
    }
}
