//! Read-only filesystem tools restricted to the task workspace.

use std::fs;
use std::path::{Component, Path, PathBuf};

use async_trait::async_trait;
use serde_json::{Value, json};
use veyqo_core::HarnessError;

use crate::{MAX_TOOL_OUTPUT_CHARS, Tool, ToolContext, truncate_chars};

const MAX_READ_BYTES: u64 = 1024 * 1024;
const MAX_READ_LINES: usize = 200;
const MAX_LIST_ENTRIES: usize = 200;
const MAX_LIST_LIMIT: usize = 1000;
const MAX_SEARCH_FILE_BYTES: u64 = 256 * 1024;
const MAX_SEARCH_MATCHES: usize = 50;
const MAX_SEARCH_LIMIT: usize = 200;
const MAX_SEARCH_LINE_CHARS: usize = 240;
const SKIP_DIRS: &[&str] = &[".git", ".veyqo", "node_modules", "target"];

/// Return the canonical workspace root, or an error when it is missing.
pub(crate) fn workspace_root(workspace: &Path) -> Result<PathBuf, HarnessError> {
    workspace
        .canonicalize()
        .map_err(|error| HarnessError::InvalidInput {
            message: format!(
                "workspace {} is not accessible: {error}",
                workspace.display()
            ),
        })
}

/// Validate a path string as `relative-path`, so agents cannot escape the workspace.
pub(crate) fn safe_relative(input: &str, field: &str) -> Result<String, HarnessError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(HarnessError::InvalidInput {
            message: format!("{field} must not be empty"),
        });
    }
    if trimmed == "." || trimmed == "./" {
        return Ok(".".to_owned());
    }
    let path = Path::new(trimmed);
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(HarnessError::InvalidInput {
            message: format!("{field} must be a relative path inside the workspace"),
        });
    }
    let normalized = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    if normalized.is_empty() {
        return Err(HarnessError::InvalidInput {
            message: format!("{field} must name a file or folder"),
        });
    }
    Ok(normalized)
}

/// Resolve an input path to an existing canonical path inside the workspace.
fn resolve_existing(
    workspace: &Path,
    input: &str,
    field: &str,
) -> Result<(PathBuf, String), HarnessError> {
    let root = workspace_root(workspace)?;
    let relative = safe_relative(input, field)?;
    let candidate = root.join(&relative);
    let canonical = candidate
        .canonicalize()
        .map_err(|error| HarnessError::InvalidInput {
            message: format!("{field} {input:?} cannot be opened: {error}"),
        })?;
    if !canonical.starts_with(&root) {
        return Err(HarnessError::InvalidInput {
            message: format!("{field} {input:?} is outside the workspace"),
        });
    }
    Ok((canonical, relative))
}

fn string_arg<'a>(input: &'a Value, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str).map(str::trim)
}

fn u64_arg(input: &Value, key: &str) -> Result<Option<u64>, HarnessError> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| HarnessError::InvalidInput {
                message: format!("{key} must be a non-negative integer"),
            }),
    }
}

fn display_relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// `read_file`: read a UTF-8 file, with optional 1-based line range.
pub struct ReadFileTool;

#[async_trait]
impl Tool for ReadFileTool {
    fn name(&self) -> &str {
        "read_file"
    }

    fn description(&self) -> &str {
        "Read a UTF-8 text file inside the workspace. Optional start_line and end_line are 1-based and inclusive. Reads at most 200 lines per call."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Path relative to the workspace" },
                "start_line": { "type": "integer", "minimum": 1 },
                "end_line": { "type": "integer", "minimum": 1 }
            },
            "required": ["path"]
        })
    }

    async fn call(&self, context: &ToolContext, input: Value) -> Result<String, HarnessError> {
        let input_path = string_arg(&input, "path").unwrap_or("");
        let (path, relative) = resolve_existing(&context.workspace, input_path, "path")?;
        let metadata = fs::metadata(&path).map_err(|error| HarnessError::InvalidInput {
            message: format!("cannot inspect {relative:?}: {error}"),
        })?;
        if !metadata.is_file() {
            return Err(HarnessError::InvalidInput {
                message: format!("{relative:?} is not a file"),
            });
        }
        if metadata.len() > MAX_READ_BYTES {
            return Err(HarnessError::InvalidInput {
                message: format!(
                    "{relative:?} is too large ({} bytes; limit {MAX_READ_BYTES}); use search_files instead",
                    metadata.len()
                ),
            });
        }
        let text = fs::read_to_string(&path).map_err(|error| HarnessError::InvalidInput {
            message: format!("cannot read {relative:?} as UTF-8 text: {error}"),
        })?;
        let lines: Vec<&str> = text.lines().collect();
        if lines.is_empty() {
            return Ok(format!("{relative}: empty file"));
        }
        let start = u64_arg(&input, "start_line")?.unwrap_or(1);
        if start == 0 {
            return Err(HarnessError::InvalidInput {
                message: "start_line must be at least 1".into(),
            });
        }
        let start = usize::try_from(start).unwrap_or(usize::MAX);
        let requested_end = u64_arg(&input, "end_line")?;
        let end = match requested_end {
            Some(end) if end < start as u64 => {
                return Err(HarnessError::InvalidInput {
                    message: "end_line must not be before start_line".into(),
                });
            }
            Some(end) => usize::try_from(end).unwrap_or(usize::MAX),
            None => start.saturating_add(MAX_READ_LINES - 1),
        }
        .min(start.saturating_add(MAX_READ_LINES - 1));
        if start > lines.len() {
            return Ok(format!(
                "{relative}: no lines in range {start}.. (file has {} lines)",
                lines.len()
            ));
        }
        let end = end.min(lines.len());
        let mut out = format!("{relative}: lines {start}-{end} of {}\n", lines.len());
        for (offset, line) in lines[start - 1..end].iter().enumerate() {
            out.push_str(&format!("{:>5}| {}\n", start + offset, line));
        }
        Ok(truncate_chars(out.trim_end(), MAX_TOOL_OUTPUT_CHARS))
    }
}

/// `list_files`: list workspace files, skipping build and cache folders.
pub struct ListFilesTool;

#[async_trait]
impl Tool for ListFilesTool {
    fn name(&self) -> &str {
        "list_files"
    }

    fn description(&self) -> &str {
        "List files and folders inside the workspace. Skips .git, .veyqo, node_modules, and target. Folders end with a slash."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Folder relative to the workspace. Default: ." },
                "max_entries": { "type": "integer", "minimum": 1, "maximum": MAX_LIST_LIMIT }
            }
        })
    }

    async fn call(&self, context: &ToolContext, input: Value) -> Result<String, HarnessError> {
        let input_path = string_arg(&input, "path")
            .filter(|value| !value.is_empty())
            .unwrap_or(".");
        let (path, relative) = resolve_existing(&context.workspace, input_path, "path")?;
        if !path.is_dir() {
            return Err(HarnessError::InvalidInput {
                message: format!("{relative:?} is not a folder"),
            });
        }
        let max_entries = u64_arg(&input, "max_entries")?
            .map(|value| usize::try_from(value).unwrap_or(MAX_LIST_LIMIT))
            .unwrap_or(MAX_LIST_ENTRIES)
            .clamp(1, MAX_LIST_LIMIT);
        let root = workspace_root(&context.workspace)?;
        let mut entries = Vec::new();
        let complete = collect_entries(&root, &path, &mut entries, max_entries);
        if entries.is_empty() {
            return Ok(format!("{relative}: empty folder"));
        }
        let mut out = format!(
            "{relative}: {} entr{}\n",
            entries.len(),
            if entries.len() == 1 { "y" } else { "ies" }
        );
        for entry in entries {
            out.push_str(&entry);
            out.push('\n');
        }
        if !complete {
            out.push_str("... (truncated)\n");
        }
        Ok(truncate_chars(out.trim_end(), MAX_TOOL_OUTPUT_CHARS))
    }
}

fn collect_entries(root: &Path, dir: &Path, out: &mut Vec<String>, max: usize) -> bool {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return true;
    };
    let mut children: Vec<_> = read_dir.filter_map(Result::ok).collect();
    children.sort_by_key(|entry| entry.file_name());
    for entry in children {
        if out.len() >= max {
            return false;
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
            out.push(format!("{}/", display_relative(root, &path)));
            if !collect_entries(root, &path, out, max) {
                return false;
            }
        } else if file_type.is_file() {
            out.push(display_relative(root, &path));
        }
    }
    true
}

/// `search_files`: search text files for a literal string.
pub struct SearchFilesTool;

#[async_trait]
impl Tool for SearchFilesTool {
    fn name(&self) -> &str {
        "search_files"
    }

    fn description(&self) -> &str {
        "Search text files inside the workspace for a literal string (case-insensitive). Returns path, line number, and line text."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Text to search for" },
                "path": { "type": "string", "description": "File or folder relative to the workspace. Default: ." },
                "max_matches": { "type": "integer", "minimum": 1, "maximum": MAX_SEARCH_LIMIT }
            },
            "required": ["query"]
        })
    }

    async fn call(&self, context: &ToolContext, input: Value) -> Result<String, HarnessError> {
        let query = string_arg(&input, "query").unwrap_or("");
        if query.is_empty() {
            return Err(HarnessError::InvalidInput {
                message: "query must not be empty".into(),
            });
        }
        let input_path = string_arg(&input, "path")
            .filter(|value| !value.is_empty())
            .unwrap_or(".");
        let (path, relative) = resolve_existing(&context.workspace, input_path, "path")?;
        let max_matches = u64_arg(&input, "max_matches")?
            .map(|value| usize::try_from(value).unwrap_or(MAX_SEARCH_LIMIT))
            .unwrap_or(MAX_SEARCH_MATCHES)
            .clamp(1, MAX_SEARCH_LIMIT);
        let root = workspace_root(&context.workspace)?;
        let needle = query.to_ascii_lowercase();
        let mut matches = Vec::new();
        let complete = if path.is_file() {
            search_file(&root, &path, &needle, &mut matches, max_matches)
        } else if path.is_dir() {
            search_dir(&root, &path, &needle, &mut matches, max_matches)
        } else {
            return Err(HarnessError::InvalidInput {
                message: format!("{relative:?} is not a file or folder"),
            });
        };
        if matches.is_empty() {
            return Ok(format!("no matches for {query:?} in {relative}"));
        }
        let mut out = matches.join("\n");
        if !complete {
            out.push_str("\n... (truncated)");
        }
        Ok(truncate_chars(&out, MAX_TOOL_OUTPUT_CHARS))
    }
}

fn search_dir(
    root: &Path,
    dir: &Path,
    needle: &str,
    matches: &mut Vec<String>,
    max: usize,
) -> bool {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return true;
    };
    let mut children: Vec<_> = read_dir.filter_map(Result::ok).collect();
    children.sort_by_key(|entry| entry.file_name());
    for entry in children {
        if matches.len() >= max {
            return false;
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
            if !search_dir(root, &path, needle, matches, max) {
                return false;
            }
        } else if file_type.is_file() && !search_file(root, &path, needle, matches, max) {
            return false;
        }
    }
    true
}

fn search_file(
    root: &Path,
    path: &Path,
    needle: &str,
    matches: &mut Vec<String>,
    max: usize,
) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return true;
    };
    if metadata.len() == 0 || metadata.len() > MAX_SEARCH_FILE_BYTES {
        return true;
    }
    let Ok(content) = fs::read_to_string(path) else {
        return true;
    };
    if content.contains('\0') {
        return true;
    }
    let relative = display_relative(root, path);
    for (index, line) in content.lines().enumerate() {
        if matches.len() >= max {
            return false;
        }
        if !line.to_ascii_lowercase().contains(needle) {
            continue;
        }
        let trimmed = line.trim();
        let text = truncate_chars(trimmed, MAX_SEARCH_LINE_CHARS).replace('\n', " ");
        matches.push(format!("{relative}:{}: {text}", index + 1));
        if matches.len() >= max {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Toolbox;
    use veyqo_core::ToolsConfig;

    fn temp_workspace(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "veyqo-fs-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("src")).expect("dirs");
        std::fs::create_dir_all(dir.join("target")).expect("dirs");
        std::fs::write(
            dir.join("README.md"),
            "# Demo\n\nThis project has a todo list.\n",
        )
        .expect("write");
        std::fs::write(
            dir.join("src/lib.rs"),
            "pub fn hello() {}\n// TODO: add tests\n",
        )
        .expect("write");
        std::fs::write(dir.join("target/build.txt"), "ignored todo\n").expect("write");
        dir
    }

    async fn toolbox_allowed(allowed: Vec<String>) -> Toolbox {
        let config = ToolsConfig {
            enabled: true,
            allowed,
            ..ToolsConfig::default()
        };
        Toolbox::build(&config, Path::new("."))
            .await
            .expect("toolbox")
    }

    #[tokio::test]
    async fn read_file_returns_numbered_lines_and_range() {
        let dir = temp_workspace("read");
        let toolbox = toolbox_allowed(vec!["read_file".into()]).await;
        let out = toolbox
            .call("read_file", &dir, json!({"path": "README.md"}))
            .await
            .expect("read");
        assert!(out.contains("1| # Demo"), "{out}");
        assert!(out.contains("3| This project has a todo list."), "{out}");

        let ranged = toolbox
            .call(
                "read_file",
                &dir,
                json!({"path": "src/lib.rs", "start_line": 2, "end_line": 2}),
            )
            .await
            .expect("range");
        assert!(ranged.contains("2| // TODO: add tests"), "{ranged}");
        assert!(!ranged.contains("1| pub fn hello"), "{ranged}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn filesystem_tools_reject_escapes_and_missing_paths() {
        let dir = temp_workspace("escape");
        let toolbox = toolbox_allowed(vec!["read_file".into(), "list_files".into()]).await;
        for path in ["../outside.txt", "/etc/passwd", "src/../../outside.txt"] {
            let result = toolbox.call("read_file", &dir, json!({"path": path})).await;
            assert!(result.is_err(), "path {path} must be rejected");
        }
        assert!(
            toolbox
                .call("read_file", &dir, json!({"path": "missing.txt"}))
                .await
                .is_err()
        );
        assert!(
            toolbox
                .call("read_file", &dir, json!({"path": "src"}))
                .await
                .is_err()
        );
        assert!(toolbox.call("read_file", &dir, json!({})).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn read_file_rejects_symlink_escape() {
        use std::os::unix::fs::symlink;
        let dir = temp_workspace("symlink");
        let outside = std::env::temp_dir().join(format!(
            "veyqo-fs-outside-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::write(&outside, "secret").expect("write outside");
        symlink(&outside, dir.join("link.txt")).expect("symlink");
        let toolbox = toolbox_allowed(vec!["read_file".into()]).await;
        let result = toolbox
            .call("read_file", &dir, json!({"path": "link.txt"}))
            .await;
        assert!(result.is_err());
        let _ = std::fs::remove_file(&outside);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn list_files_skips_ignored_folders_and_marks_truncation() {
        let dir = temp_workspace("list");
        let toolbox = toolbox_allowed(vec!["list_files".into()]).await;
        let out = toolbox
            .call("list_files", &dir, json!({}))
            .await
            .expect("list");
        assert!(out.contains("README.md"), "{out}");
        assert!(out.contains("src/"), "{out}");
        assert!(out.contains("src/lib.rs"), "{out}");
        assert!(!out.contains("target"), "{out}");

        let limited = toolbox
            .call("list_files", &dir, json!({"max_entries": 1}))
            .await
            .expect("list");
        assert!(limited.contains("truncated"), "{limited}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn search_files_finds_matches_and_skips_ignored_folders() {
        let dir = temp_workspace("search");
        let toolbox = toolbox_allowed(vec!["search_files".into()]).await;
        let out = toolbox
            .call("search_files", &dir, json!({"query": "todo"}))
            .await
            .expect("search");
        assert!(
            out.contains("README.md:3: This project has a todo list."),
            "{out}"
        );
        assert!(out.contains("src/lib.rs:2: // TODO: add tests"), "{out}");
        assert!(!out.contains("target"), "{out}");

        let file_only = toolbox
            .call(
                "search_files",
                &dir,
                json!({"query": "todo", "path": "src/lib.rs"}),
            )
            .await
            .expect("search");
        assert!(file_only.contains("src/lib.rs:2"), "{file_only}");
        assert!(!file_only.contains("README"), "{file_only}");
        assert!(
            toolbox
                .call("search_files", &dir, json!({"query": ""}))
                .await
                .is_err()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
