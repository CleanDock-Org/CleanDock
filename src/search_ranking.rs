//! Portable filename search model. Local names/paths only; no file contents,
//! network requests or persistent search history.
use crate::types::FileEntry;
use std::cmp::Ordering;

/// Lower is better.
const EXACT: u8 = 0;
const PREFIX: u8 = 1;
const NAME_TOKENS: u8 = 2;
const PATH_TOKENS: u8 = 3;

/// Lowercase and collapse runs of whitespace so "Budget   2026" matches "budget 2026".
fn normalize(query: &str) -> String {
    query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Rank an already-lowercased name against a normalized, non-empty query.
fn name_score(name: &str, query: &str, tokens: &[&str]) -> Option<u8> {
    if name == query {
        Some(EXACT)
    } else if name.starts_with(query) {
        Some(PREFIX)
    } else if tokens.iter().all(|t| name.contains(t)) {
        Some(NAME_TOKENS)
    } else {
        None
    }
}

type Candidate<'a> = (u8, String, &'a FileEntry);

fn compare(a: &Candidate, b: &Candidate) -> Ordering {
    a.0.cmp(&b.0)
        .then_with(|| a.1.cmp(&b.1))
        .then_with(|| a.2.path.cmp(&b.2.path))
}

pub fn ranked_matches(entries: &[FileEntry], query: &str, limit: usize) -> Vec<FileEntry> {
    let query = normalize(query);
    if query.is_empty() || limit == 0 {
        return Vec::new();
    }
    let tokens: Vec<&str> = query.split(' ').collect();
    let mut matches: Vec<Candidate> = Vec::new();
    for entry in entries {
        let name = entry.name.to_lowercase();
        let score = match name_score(&name, &query, &tokens) {
            Some(s) => s,
            None => {
                // Path is only lowercased when the name did not match.
                let path = entry.path.to_string_lossy().to_lowercase();
                if tokens.iter().all(|t| path.contains(t)) {
                    PATH_TOKENS
                } else {
                    continue;
                }
            }
        };
        matches.push((score, name, entry));
    }
    // Only fully sort the part we return.
    if matches.len() > limit {
        matches.select_nth_unstable_by(limit - 1, compare);
        matches.truncate(limit);
    }
    matches.sort_by(compare);
    matches.into_iter().map(|(_, _, e)| e.clone()).collect()
}

/// Rank an application name against a query; an empty query matches everything.
pub fn app_rank(name: &str, query: &str) -> Option<u8> {
    let q = normalize(query);
    if q.is_empty() {
        return Some(EXACT);
    }
    let tokens: Vec<&str> = q.split(' ').collect();
    name_score(&name.to_lowercase(), &q, &tokens)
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
    fn names(r: &[FileEntry]) -> Vec<&str> {
        r.iter().map(|e| e.name.as_str()).collect()
    }
    #[test]
    fn filename_search_ranks_exact_and_prefix_before_path() {
        let entries = [
            file("notes.txt", "C:/Documents/Project/notes.txt"),
            file("Project.pdf", "C:/Downloads/Project.pdf"),
            file("Project", "C:/Desktop/Project"),
        ];
        let r = ranked_matches(&entries, "PROJECT", 10);
        assert_eq!(names(&r), vec!["Project", "Project.pdf", "notes.txt"]);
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
        assert!(ranked_matches(&entries, "   ", 10).is_empty());
        assert!(ranked_matches(&entries, "budget", 0).is_empty());
    }
    #[test]
    fn repeated_whitespace_in_query_is_ignored() {
        let entries = [file("Budget 2026.xlsx", "C:/Budget 2026.xlsx")];
        assert_eq!(ranked_matches(&entries, "  budget    2026 ", 10).len(), 1);
    }
    #[test]
    fn path_only_matches_are_found_last() {
        let entries = [
            file("a.txt", "C:/Work/Reports/a.txt"),
            file("reports.md", "C:/x/reports.md"),
        ];
        let r = ranked_matches(&entries, "reports", 10);
        assert_eq!(names(&r), vec!["reports.md", "a.txt"]);
    }
    #[test]
    fn limit_keeps_the_best_in_order() {
        let entries: Vec<FileEntry> = (0..50)
            .rev()
            .map(|i| file(&format!("f{i:02}"), &format!("C:/f{i:02}")))
            .collect();
        let r = ranked_matches(&entries, "f", 5);
        assert_eq!(names(&r), vec!["f00", "f01", "f02", "f03", "f04"]);
    }
    #[test]
    fn application_search_case_insensitive_and_multiword() {
        assert_eq!(app_rank("Visual Studio Code", "studio code"), Some(2));
        assert_eq!(app_rank("Visual Studio Code", "VISUAL"), Some(1));
        assert_eq!(app_rank("Calculator", "terminal"), None);
    }
    #[test]
    fn application_search_empty_query_matches_all() {
        assert_eq!(app_rank("Calculator", ""), Some(0));
        assert_eq!(app_rank("Calculator", "   "), Some(0));
        assert_eq!(app_rank("Calculator", "calculator"), Some(0));
    }
}
