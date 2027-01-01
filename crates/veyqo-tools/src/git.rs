//! Read-only Git tools for the task workspace.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::process::Command;
use veyqo_core::HarnessError;

use crate::filesystem::safe_relative;
use crate::{MAX_TOOL_OUTPUT_CHARS, Tool, ToolContext, truncate_chars};

const GIT_TIMEOUT: Duration = Duration::from_secs(15);

async fn run_git(workspace: &Path, args: &[String]) -> Result<String, HarnessError> {
    let mut command = Command::new("git");
    command
        .args(args)
        .current_dir(workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(GIT_TIMEOUT, command.output())
        .await
        .map_err(|_| HarnessError::InvalidInput {
            message: format!("git {} timed out", args.join(" ")),
        })?
        .map_err(HarnessError::Io)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(HarnessError::InvalidInput {
            message: if stderr.is_empty() {
                format!("git {} failed with {}", args.join(" "), output.status)
            } else {
                stderr
            },
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned();
    if stdout.is_empty() {
        Ok("(no output)".to_owned())
    } else {
        Ok(truncate_chars(&stdout, MAX_TOOL_OUTPUT_CHARS))
    }
}

/// `git_status`: short branch and working tree status.
pub struct GitStatusTool;

#[async_trait]
impl Tool for GitStatusTool {
    fn name(&self) -> &str {
        "git_status"
    }

    fn description(&self) -> &str {
        "Show the short Git status and branch for the workspace."
    }

    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }

    async fn call(&self, context: &ToolContext, _input: Value) -> Result<String, HarnessError> {
        run_git(
            &context.workspace,
            &["status".into(), "--short".into(), "--branch".into()],
        )
        .await
    }
}

/// `git_diff`: unstaged or staged diff.
pub struct GitDiffTool;

#[async_trait]
impl Tool for GitDiffTool {
    fn name(&self) -> &str {
        "git_diff"
    }

    fn description(&self) -> &str {
        "Show the Git diff for the workspace. Set staged to true for staged changes. Optional path limits the diff to one file or folder."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "staged": { "type": "boolean" },
                "path": { "type": "string", "description": "Path relative to the workspace" }
            }
        })
    }

    async fn call(&self, context: &ToolContext, input: Value) -> Result<String, HarnessError> {
        let mut args: Vec<String> = vec!["diff".into()];
        if input.get("staged").and_then(Value::as_bool) == Some(true) {
            args.push("--staged".into());
        }
        if let Some(path) = input
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty())
        {
            let relative = safe_relative(path, "path")?;
            args.push("--".into());
            args.push(relative);
        }
        run_git(&context.workspace, &args).await
    }
}

/// `git_log`: recent commit list, one line per commit.
pub struct GitLogTool;

#[async_trait]
impl Tool for GitLogTool {
    fn name(&self) -> &str {
        "git_log"
    }

    fn description(&self) -> &str {
        "Show recent Git commits as one line each (oneline format). Default limit is 10, maximum 50."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
            }
        })
    }

    async fn call(&self, context: &ToolContext, input: Value) -> Result<String, HarnessError> {
        let limit = input
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(10)
            .clamp(1, 50);
        run_git(
            &context.workspace,
            &[
                "log".into(),
                "--oneline".into(),
                "-n".into(),
                limit.to_string(),
            ],
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Toolbox;
    use veyqo_core::ToolsConfig;

    fn git(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("run git");
        assert!(
            status.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&status.stderr)
        );
    }

    async fn git_repo(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "veyqo-git-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        git(&dir, &["init", "-q"]);
        git(&dir, &["config", "user.email", "test@example.test"]);
        git(&dir, &["config", "user.name", "Test"]);
        std::fs::write(dir.join("notes.txt"), "first line\n").expect("write");
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "first commit"]);
        dir
    }

    #[tokio::test]
    async fn git_tools_report_status_diff_and_log() {
        let dir = git_repo("basic").await;
        let config = ToolsConfig {
            enabled: true,
            allowed: vec!["git_*".into()],
            ..ToolsConfig::default()
        };
        let toolbox = Toolbox::build(&config, &dir).await.expect("toolbox");
        std::fs::write(dir.join("notes.txt"), "first line\nsecond line\n").expect("write");

        let status = toolbox
            .call("git_status", &dir, json!({}))
            .await
            .expect("status");
        assert!(status.contains("notes.txt"), "{status}");

        let diff = toolbox
            .call("git_diff", &dir, json!({}))
            .await
            .expect("diff");
        assert!(diff.contains("+second line"), "{diff}");

        let log = toolbox
            .call("git_log", &dir, json!({"limit": 5}))
            .await
            .expect("log");
        assert!(log.contains("first commit"), "{log}");

        let escape = toolbox
            .call("git_diff", &dir, json!({"path": "../outside"}))
            .await;
        assert!(escape.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn git_tools_report_a_clear_error_outside_a_repo() {
        let dir = std::env::temp_dir().join(format!(
            "veyqo-git-none-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        let config = ToolsConfig {
            enabled: true,
            allowed: vec!["git_status".into()],
            ..ToolsConfig::default()
        };
        let toolbox = Toolbox::build(&config, &dir).await.expect("toolbox");
        let error = toolbox
            .call("git_status", &dir, json!({}))
            .await
            .expect_err("must fail outside a repo");
        assert!(error.to_string().contains("git"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
