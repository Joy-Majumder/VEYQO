//! End-to-end CLI test: runs the built `veyqo` binary in a temp project.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_veyqo")
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run veyqo")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn assert_ok(output: &Output, label: &str) -> String {
    let out = stdout(output);
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{label} failed\nstdout:\n{out}\nstderr:\n{err}"
    );
    out
}

fn temp_dir() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("veyqo-cli-flow-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn field<'a>(text: &'a str, prefix: &str) -> &'a str {
    text.lines()
        .find_map(|line| line.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("missing line starting with {prefix:?} in:\n{text}"))
        .split_whitespace()
        .next()
        .expect("value")
}

#[test]
fn cli_runs_verifies_and_approves_tasks_end_to_end() {
    let dir = temp_dir();

    assert_ok(&run(&dir, &["init"]), "init");
    let config_path = dir.join("veyqo.toml");
    let config = std::fs::read_to_string(&config_path).expect("read config");
    assert!(
        config.contains("commands = []"),
        "starter config has verification"
    );
    let config = config.replace(
        "commands = []",
        "commands = [\"echo verified > verification.txt\"]",
    );
    std::fs::write(&config_path, config).expect("write config");

    let out = assert_ok(
        &run(&dir, &["config", "check", "veyqo.toml"]),
        "config check",
    );
    assert!(out.contains("config OK"));
    let out = assert_ok(&run(&dir, &["config", "validate"]), "config validate");
    assert!(out.contains("config OK"));

    let out = assert_ok(&run(&dir, &["doctor"]), "doctor");
    assert!(
        out.contains("Result: 0 failure(s)"),
        "doctor output:\n{out}"
    );

    let out = assert_ok(
        &run(&dir, &["run", "Build a small TODO CLI in Rust"]),
        "run",
    );
    assert!(out.contains("Status: completed"), "run output:\n{out}");
    assert!(out.contains("verification: 1/1 command(s) passed"));
    assert!(out.contains("echo verified > verification.txt -> exit 0"));
    assert!(out.contains("Completed: 2, Failed: 0"));
    let marker = std::fs::read_to_string(dir.join("workspace").join("verification.txt"))
        .expect("verification file");
    assert_eq!(marker.trim(), "verified");

    let out = assert_ok(
        &run(
            &dir,
            &["task", "create", "Deploy v1", "--requires-approval"],
        ),
        "task create",
    );
    let task_id = field(&out, "Task created: ").to_owned();
    let run_id = field(&out, "Run: ").to_owned();

    let out = assert_ok(&run(&dir, &["runs", "resume", &run_id]), "runs resume");
    assert!(
        out.contains("Status: waiting_for_approval"),
        "resume output:\n{out}"
    );
    assert!(out.contains(&format!("veyqo approve {task_id}")));

    let out = assert_ok(&run(&dir, &["approve", &task_id]), "approve");
    assert!(out.contains("Status: completed"), "approve output:\n{out}");

    let out = assert_ok(&run(&dir, &["report"]), "report");
    assert!(out.contains("Completed: 1, Failed: 0"));

    let out = assert_ok(&run(&dir, &["runs", "list"]), "runs list");
    assert!(out.contains(&run_id));
    assert!(out.contains("completed"));

    let out = assert_ok(&run(&dir, &["task", "inspect", &task_id]), "task inspect");
    assert!(out.contains("Requires approval: true (approved: true)"));
    assert!(out.contains("Status: completed"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_models_and_model_backed_workflow() {
    let dir = temp_dir();
    let config = r#"
[project]
name = "model-flow"
workspace = "./workspace"

[boss]
name = "boss"
agent = "fake"
provider = "fake"
model = "fake-model"

[[employees]]
id = "dev"
role = "developer"
agent = "model"

[providers.deepseek]
kind = "openai-compatible"
base_url = "https://api.deepseek.com/v1"
api_key_env = "VEYQO_TEST_MISSING_DEEPSEEK_KEY"

[verification]
commands = ["echo verified > verification.txt"]
"#;
    let path = dir.join("veyqo.toml");
    std::fs::write(&path, config).expect("write config");

    let out = assert_ok(&run(&dir, &["config", "check"]), "config check");
    assert!(out.contains("config OK"));

    let out = assert_ok(&run(&dir, &["model", "list"]), "model list");
    assert!(out.contains("anthropic"), "model list output:\n{out}");
    assert!(out.contains("gemini"));
    assert!(out.contains("deepseek"));
    assert!(out.contains("CONFIGURED PROVIDERS"));

    let out = assert_ok(&run(&dir, &["model", "test"]), "model test");
    assert!(out.contains("Model replied"), "model test output:\n{out}");
    assert!(out.contains("Fake model plan"));

    let out = assert_ok(&run(&dir, &["doctor"]), "doctor");
    assert!(
        out.contains("Result: 0 failure(s)"),
        "doctor output:\n{out}"
    );
    assert!(out.contains("model fake-model via provider fake"));

    let out = assert_ok(&run(&dir, &["run", "Build a small TODO CLI"]), "run");
    assert!(out.contains("Status: completed"), "run output:\n{out}");
    let marker = std::fs::read_to_string(dir.join("workspace").join("verification.txt"))
        .expect("verification file");
    assert_eq!(marker.trim(), "verified");

    let _ = std::fs::remove_dir_all(&dir);
}
