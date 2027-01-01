//! Targeted context assembly for model-backed employees.
//!
//! Selects a small number of workspace files that match task keywords and
//! returns short excerpts under a character budget.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Total character budget for selected workspace context.
pub const MAX_CONTEXT_CHARS: usize = 6_000;
const MAX_CONTEXT_FILE_BYTES: u64 = 64 * 1024;
const MAX_SCAN_FILES: usize = 500;
const MAX_FILE_CONTEXT_CHARS: usize = 1_500;
const SKIP_DIRS: &[&str] = &[".git", ".veyqo", "node_modules", "target"];

const STOP_WORDS: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "that",
    "this",
    "from",
    "into",
    "your",
    "you",
    "are",
    "task",
    "build",
    "make",
    "add",
    "new",
    "create",
    "update",
    "write",
    "implement",
    "fix",
    "file",
    "files",
    "code",
    "project",
    "workspace",
    "using",
    "use",
    "run",
    "test",
    "tests",
    "please",
    "should",
    "must",
    "verify",
    "verification",
    "criteria",
    "acceptance",
    "objective",
    "result",
    "output",
    "complete",
];

/// Select small excerpts of workspace files that match task keywords.
///
/// Returns an empty string when `max_files` is zero, the workspace is
/// missing, or no file matches the task keywords.
pub fn assemble_context(
    workspace: &Path,
    task_text: &str,
    max_files: usize,
    max_chars: usize,
) -> String {
    if max_files == 0 || max_chars == 0 {
        return String::new();
    }
    let Ok(root) = workspace.canonicalize() else {
        return String::new();
    };
    if !root.is_dir() {
        return String::new();
    }
    let keywords = keywords(task_text);
    if keywords.is_empty() {
        return String::new();
    }
    let mut files = Vec::new();
    collect_files(&root, &mut files, MAX_SCAN_FILES);
    let mut scored: Vec<(usize, String, String)> = Vec::new();
    for path in files {
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        if metadata.len() == 0 || metadata.len() > MAX_CONTEXT_FILE_BYTES {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        if content.contains('\0') {
            continue;
        }
        let relative = display_relative(&root, &path);
        let lower_path = relative.to_ascii_lowercase();
        let lower_content = content.to_ascii_lowercase();
        let mut score = 0usize;
        for keyword in &keywords {
            if lower_path.contains(keyword) {
                score += 8;
            }
            score += lower_content.matches(keyword).count().min(3);
        }
        if score > 0 {
            scored.push((score, relative, content));
        }
    }
    if scored.is_empty() {
        return String::new();
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut out = String::from("Project context selected by VEYQO from the workspace:\n");
    let mut included = 0usize;
    for (_, relative, content) in scored {
        if included >= max_files {
            break;
        }
        let used = out.chars().count();
        let remaining = max_chars.saturating_sub(used);
        let header = format!("\n--- {relative} ---\n");
        let header_len = header.chars().count();
        if remaining <= header_len + 40 {
            break;
        }
        let budget = (remaining - header_len).min(MAX_FILE_CONTEXT_CHARS);
        let excerpt = excerpt(&content, budget);
        out.push_str(&header);
        out.push_str(&excerpt);
        if !excerpt.ends_with("... (truncated)") {
            out.push('\n');
        }
        included += 1;
    }
    if included == 0 { String::new() } else { out }
}

fn keywords(text: &str) -> Vec<String> {
    let mut set = BTreeSet::new();
    for word in text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        let word = word
            .trim_matches(|c: char| c == '_' || c == '-')
            .to_ascii_lowercase();
        if word.chars().count() >= 3 && !STOP_WORDS.contains(&word.as_str()) {
            set.insert(word);
        }
    }
    set.into_iter().take(24).collect()
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>, max: usize) {
    if out.len() >= max {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<_> = read_dir.filter_map(Result::ok).collect();
    children.sort_by_key(|entry| entry.file_name());
    for entry in children {
        if out.len() >= max {
            return;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            if let Some(name) = entry.file_name().to_str()
                && SKIP_DIRS.contains(&name)
            {
                continue;
            }
            collect_files(&path, out, max);
        } else if file_type.is_file() {
            out.push(path);
        }
    }
}

fn display_relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn excerpt(content: &str, budget: usize) -> String {
    if budget == 0 {
        return String::new();
    }
    let text = content.trim_end();
    let count = text.chars().count();
    if count <= budget {
        return text.to_owned();
    }
    let cut: String = text.chars().take(budget).collect();
    format!("{cut}\n... (truncated)")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_workspace(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "veyqo-context-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("src")).expect("dirs");
        std::fs::create_dir_all(dir.join("target")).expect("dirs");
        std::fs::create_dir_all(dir.join("docs")).expect("dirs");
        std::fs::write(
            dir.join("src/auth.rs"),
            "pub fn login(user: &str) -> bool { !user.is_empty() }\n",
        )
        .expect("write");
        std::fs::write(
            dir.join("docs/guide.md"),
            "The billing guide explains invoices and payments.\n",
        )
        .expect("write");
        std::fs::write(dir.join("target/huge_auth.txt"), "auth auth auth auth\n").expect("write");
        std::fs::write(dir.join("binary.dat"), [0u8, 1, 2, 3]).expect("write");
        dir
    }

    #[test]
    fn context_selects_relevant_files_and_respects_budget() {
        let dir = temp_workspace("select");
        let context = assemble_context(
            &dir,
            "Add authentication checks to the login flow",
            3,
            MAX_CONTEXT_CHARS,
        );
        assert!(context.contains("src/auth.rs"), "{context}");
        assert!(context.contains("pub fn login"), "{context}");
        assert!(!context.contains("billing guide"), "{context}");
        assert!(!context.contains("target/"), "{context}");
        assert!(!context.contains("binary.dat"), "{context}");

        let billing = assemble_context(&dir, "Update the billing documents", 3, MAX_CONTEXT_CHARS);
        assert!(billing.contains("docs/guide.md"), "{billing}");
        assert!(billing.contains("invoices"), "{billing}");

        let small = assemble_context(&dir, "Add authentication checks to the login flow", 3, 120);
        assert!(small.chars().count() <= 220, "{small}");
        assert!(assemble_context(&dir, "auth", 0, MAX_CONTEXT_CHARS).is_empty());
        assert!(assemble_context(&dir, "unrelated zebra phrase", 3, MAX_CONTEXT_CHARS).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
