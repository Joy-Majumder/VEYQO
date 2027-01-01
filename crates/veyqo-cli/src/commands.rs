//! CLI command implementations.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow, bail};
use veyqo_agents::{AdapterKind, program_on_path, resolve_adapter};
use veyqo_core::{Config, Event, Run, RunId, RunStatus, Task, TaskId};
use veyqo_models::{ModelRequest, provider_env, provider_for};
use veyqo_orchestrator::{RunOutcome, RunResult};

use crate::output::{
    self, Check, CheckLevel, render_doctor, render_logs, render_report, render_runs_table,
    render_status, render_task_inspect, render_tasks_table, render_team_table,
};
use crate::progress::run_objective_with_progress;
use crate::project::{Project, latest_run, require_run, resolve_run};
use crate::theme::Theme;

/// Default configuration written by `veyqo init`.
const DEFAULT_CONFIG: &str = include_str!("../../../config/default.toml");

/// Create a starter config file.
pub fn cmd_init(config_path: &Path, force: bool, theme: &Theme) -> anyhow::Result<()> {
    if config_path.exists() && !force {
        bail!(
            "{} already exists (use --force to overwrite it)",
            config_path.display()
        );
    }
    if let Some(parent) = config_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(config_path, DEFAULT_CONFIG)
        .with_context(|| format!("cannot write {}", config_path.display()))?;
    println!(
        "{} {}",
        theme.tone(crate::theme::Tone::Success, "✓ Created"),
        config_path.display()
    );
    println!();
    println!("{}", theme.tone(crate::theme::Tone::Bold, "Next steps:"));
    let steps = [
        ("veyqo doctor", "check config, database, and adapters"),
        (
            "veyqo run \"Build a small TODO CLI in Rust\"",
            "plan and run an objective",
        ),
        ("veyqo tui", "open the live terminal dashboard"),
        ("veyqo server start", "open the web dashboard in a browser"),
    ];
    for (command, description) in steps {
        println!(
            "  {}  {}",
            theme.tone(crate::theme::Tone::Accent, &crate::theme::pad(command, 44)),
            theme.tone(crate::theme::Tone::Muted, description)
        );
    }
    Ok(())
}

/// Load and validate a configuration file.
///
/// Returns `Ok(())` when the file parses and passes all validation rules,
/// or `Err` with a human-readable message when it does not.
pub fn run_config_check(path: &str) -> Result<(), String> {
    Config::load(path).map_err(|err| err.to_string())?;
    Ok(())
}

/// Print the config check result and return the process exit code.
pub fn cmd_config_check(target: &Path, theme: &Theme) -> i32 {
    match run_config_check(&target.to_string_lossy()) {
        Ok(()) => {
            println!(
                "{}: {}",
                theme.tone(crate::theme::Tone::Success, "config OK"),
                target.display()
            );
            0
        }
        Err(error) => {
            eprintln!("config error: {error}");
            1
        }
    }
}

/// Check config, database, adapters, and model provider. Returns true when
/// there are no failures.
pub async fn cmd_doctor(config_path: &Path, theme: &Theme) -> anyhow::Result<bool> {
    let project = match Project::load(config_path) {
        Ok(project) => project,
        Err(error) => {
            let checks = vec![Check {
                level: CheckLevel::Fail,
                label: "Config".to_owned(),
                message: format!("{error:#}"),
            }];
            println!("{}", render_doctor(theme, &checks, 1, 0));
            return Ok(false);
        }
    };

    let mut checks = Vec::new();
    checks.push(Check {
        level: CheckLevel::Ok,
        label: "Config".to_owned(),
        message: format!(
            "{} (project {:?})",
            project.config_path.display(),
            project.config.project.name
        ),
    });

    let workspace = project.workspace();
    if workspace.is_dir() {
        checks.push(Check {
            level: CheckLevel::Ok,
            label: "Workspace".to_owned(),
            message: workspace.display().to_string(),
        });
    } else {
        checks.push(Check {
            level: CheckLevel::Warn,
            label: "Workspace".to_owned(),
            message: format!(
                "{} does not exist yet (it is created on the first run)",
                workspace.display()
            ),
        });
    }

    match project.database().await {
        Ok(db) => match db.list_runs().await {
            Ok(runs) => checks.push(Check {
                level: CheckLevel::Ok,
                label: "Database".to_owned(),
                message: format!("{} ({} run(s))", project.db_path.display(), runs.len()),
            }),
            Err(error) => checks.push(Check {
                level: CheckLevel::Fail,
                label: "Database".to_owned(),
                message: error.to_string(),
            }),
        },
        Err(error) => checks.push(Check {
            level: CheckLevel::Fail,
            label: "Database".to_owned(),
            message: format!("{error:#}"),
        }),
    }

    match &project.config.boss.provider {
        None => checks.push(Check {
            level: CheckLevel::Ok,
            label: "Boss planner".to_owned(),
            message:
                "deterministic (no model provider; set [boss] provider and model to use a model)"
                    .to_owned(),
        }),
        Some(provider) => {
            let model = project.config.boss.model.as_deref().unwrap_or("");
            let api_key_env = project.config.boss.api_key_env.as_deref();
            let providers = &project.config.providers;
            match provider_for(
                provider,
                project.config.boss.base_url.as_deref(),
                api_key_env,
                providers,
            ) {
                Ok(_) => checks.push(Check {
                    level: CheckLevel::Ok,
                    label: "Model provider".to_owned(),
                    message: format!("{provider} (model {model})"),
                }),
                Err(error) => checks.push(Check {
                    level: CheckLevel::Fail,
                    label: "Model provider".to_owned(),
                    message: error.to_string(),
                }),
            }
            let env = provider_env(provider, providers, api_key_env);
            if !env.key_vars.is_empty() {
                let set: Vec<&str> = env
                    .key_vars
                    .iter()
                    .map(String::as_str)
                    .filter(|name| env_var_is_set(name))
                    .collect();
                if !set.is_empty() {
                    checks.push(Check {
                        level: CheckLevel::Ok,
                        label: "API key".to_owned(),
                        message: format!("set in environment ({})", set.join(", ")),
                    });
                } else if env.optional {
                    checks.push(Check {
                        level: CheckLevel::Warn,
                        label: "API key".to_owned(),
                        message: format!(
                            "none of {} is set (optional for this provider)",
                            env.key_vars.join(", ")
                        ),
                    });
                } else {
                    checks.push(Check {
                        level: CheckLevel::Fail,
                        label: "API key".to_owned(),
                        message: format!("none of {} is set", env.key_vars.join(", ")),
                    });
                }
            }
        }
    }

    let mut adapter_names: BTreeSet<String> = BTreeSet::new();
    if !project.config.boss.agent.trim().is_empty() {
        adapter_names.insert(project.config.boss.agent.clone());
    }
    for employee in project
        .config
        .employees
        .iter()
        .filter(|employee| employee.enabled)
    {
        adapter_names.insert(employee.agent.clone());
    }
    for name in adapter_names {
        match resolve_adapter(&name, &project.config) {
            Ok(spec) => match spec.kind {
                AdapterKind::Fake => checks.push(Check {
                    level: CheckLevel::Ok,
                    label: format!("Adapter {name}"),
                    message: "built-in fake agent".to_owned(),
                }),
                AdapterKind::Command { program, .. } if program_on_path(&program) => {
                    checks.push(Check {
                        level: CheckLevel::Ok,
                        label: format!("Adapter {name}"),
                        message: format!("program {program:?} found on PATH"),
                    })
                }
                AdapterKind::Command { program, .. } => checks.push(Check {
                    level: CheckLevel::Fail,
                    label: format!("Adapter {name}"),
                    message: format!(
                        "program {program:?} not found on PATH (install it or set adapters.{name}.command)"
                    ),
                }),
                AdapterKind::Model {
                    provider,
                    model,
                    base_url,
                    api_key_env,
                } => match provider_for(
                    &provider,
                    base_url.as_deref(),
                    api_key_env.as_deref(),
                    &project.config.providers,
                ) {
                    Ok(_) => checks.push(Check {
                        level: CheckLevel::Ok,
                        label: format!("Adapter {name}"),
                        message: format!("model {model} via provider {provider}"),
                    }),
                    Err(error) => checks.push(Check {
                        level: CheckLevel::Fail,
                        label: format!("Adapter {name}"),
                        message: error.to_string(),
                    }),
                },
            },
            Err(error) => checks.push(Check {
                level: CheckLevel::Fail,
                label: format!("Adapter {name}"),
                message: error.to_string(),
            }),
        }
    }

    if project.config.tools.enabled {
        let missing: Vec<&str> = project
            .config
            .tools
            .mcp
            .iter()
            .filter(|(_, server)| server.enabled && !program_on_path(&server.command))
            .map(|(name, _)| name.as_str())
            .collect();
        if missing.is_empty() {
            let servers = project
                .config
                .tools
                .mcp
                .values()
                .filter(|server| server.enabled)
                .count();
            checks.push(Check {
                level: CheckLevel::Ok,
                label: "Tools".to_owned(),
                message: format!(
                    "enabled ({} allowed pattern(s), {servers} MCP server(s), max {} steps, {} context file(s))",
                    project.config.tools.allowed.len(),
                    project.config.tools.max_steps,
                    project.config.tools.context_files
                ),
            });
        } else {
            for name in missing {
                let command = &project.config.tools.mcp[name].command;
                checks.push(Check {
                    level: CheckLevel::Fail,
                    label: format!("Tools MCP {name}"),
                    message: format!("program {command:?} not found on PATH"),
                });
            }
        }
    }

    let count = project.config.verification.commands.len();
    if count == 0 {
        checks.push(Check {
            level: CheckLevel::Warn,
            label: "Verification".to_owned(),
            message: "no commands configured (add [verification] commands so the harness can check results)"
                .to_owned(),
        });
    } else {
        checks.push(Check {
            level: CheckLevel::Ok,
            label: "Verification".to_owned(),
            message: format!("{count} harness command(s) configured"),
        });
    }

    let failures = checks
        .iter()
        .filter(|check| check.level == CheckLevel::Fail)
        .count();
    let warnings = checks
        .iter()
        .filter(|check| check.level == CheckLevel::Warn)
        .count();
    println!("{}", render_doctor(theme, &checks, failures, warnings));
    Ok(failures == 0)
}

fn env_var_is_set(name: &str) -> bool {
    std::env::var(name)
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
}

/// List built-in and configured model providers with key status.
pub fn cmd_model_list(project: &Project, theme: &Theme) -> anyhow::Result<()> {
    use crate::theme::Tone;

    let config = &project.config;
    let current = config
        .boss
        .provider
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase);
    println!("{}", theme.tone(Tone::Bold, "MODEL PROVIDERS"));
    println!();
    let builtins = [
        ("fake", "offline test provider (no key)"),
        ("openai", "OpenAI API"),
        ("openrouter", "OpenRouter API"),
        ("anthropic", "Anthropic Messages API (Claude)"),
        ("gemini", "Google Gemini API"),
        ("ollama", "local Ollama server"),
        (
            "openai-compatible",
            "any OpenAI-compatible endpoint (needs base_url)",
        ),
    ];
    for (name, description) in builtins {
        let env = provider_env(name, &config.providers, None);
        let marker = if current.as_deref() == Some(name) {
            theme.tone(Tone::Accent, "*") + " "
        } else {
            "  ".to_owned()
        };
        println!(
            "{marker}{}  {}",
            theme.tone(Tone::Bold, &crate::theme::pad(name, 20)),
            theme.tone(Tone::Muted, description)
        );
        print_key_status(theme, &env.key_vars, env.optional);
    }
    if !config.providers.is_empty() {
        println!();
        println!("{}", theme.tone(Tone::Bold, "CONFIGURED PROVIDERS"));
        println!();
        for (name, provider) in &config.providers {
            let env = provider_env(name, &config.providers, None);
            let marker = if current.as_deref() == Some(name.to_ascii_lowercase().as_str()) {
                theme.tone(Tone::Accent, "*") + " "
            } else {
                "  ".to_owned()
            };
            println!(
                "{marker}{}  {}  {}",
                theme.tone(Tone::Bold, &crate::theme::pad(name, 20)),
                provider.kind,
                theme.tone(
                    Tone::Muted,
                    provider.base_url.as_deref().unwrap_or("(default base URL)")
                )
            );
            print_key_status(theme, &env.key_vars, env.optional);
        }
    }
    println!();
    println!(
        "{} {}",
        theme.tone(
            Tone::Muted,
            "Configure [boss] provider and model in veyqo.toml, then test with:"
        ),
        theme.tone(Tone::Accent, "veyqo model test")
    );
    Ok(())
}

fn print_key_status(theme: &Theme, key_vars: &[String], optional: bool) {
    use crate::theme::Tone;

    if key_vars.is_empty() {
        if optional {
            println!("      {}", theme.tone(Tone::Muted, "no API key needed"));
        }
        return;
    }
    let set: Vec<&str> = key_vars
        .iter()
        .map(String::as_str)
        .filter(|name| env_var_is_set(name))
        .collect();
    if !set.is_empty() {
        println!(
            "      {} {}",
            theme.tone(Tone::Success, "✓ key set:"),
            set.join(", ")
        );
    } else if optional {
        println!(
            "      {} no key set (optional; use {})",
            theme.tone(Tone::Warning, "!"),
            key_vars.join(" or ")
        );
    } else {
        println!(
            "      {} set one of: {}",
            theme.tone(Tone::Error, "x"),
            key_vars.join(", ")
        );
    }
}

/// Send a short prompt to a model provider to check the API setup.
pub async fn cmd_model_test(
    project: &Project,
    provider: Option<String>,
    model: Option<String>,
    base_url: Option<String>,
    api_key_env: Option<String>,
    prompt: String,
    theme: &Theme,
) -> anyhow::Result<()> {
    use crate::theme::Tone;

    let pick = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let provider = pick(provider.as_deref())
        .or_else(|| pick(project.config.boss.provider.as_deref()))
        .ok_or_else(|| {
            anyhow!(
                "no model provider set; set [boss] provider and model in the config, or pass --provider"
            )
        })?;
    let model = pick(model.as_deref())
        .or_else(|| pick(project.config.boss.model.as_deref()))
        .ok_or_else(|| {
            anyhow!("no model name set; set [boss] model in the config, or pass --model")
        })?;
    let base_url =
        pick(base_url.as_deref()).or_else(|| pick(project.config.boss.base_url.as_deref()));
    let api_key_env =
        pick(api_key_env.as_deref()).or_else(|| pick(project.config.boss.api_key_env.as_deref()));

    let client = provider_for(
        &provider,
        base_url.as_deref(),
        api_key_env.as_deref(),
        &project.config.providers,
    )?;
    println!(
        "{} {}",
        theme.tone(Tone::Muted, "Testing"),
        theme.tone(Tone::Bold, &format!("{provider} / {model}"))
    );
    let response = client
        .generate(ModelRequest {
            model,
            system: None,
            prompt,
            temperature: None,
            max_tokens: Some(64),
            json_response: false,
        })
        .await?;
    println!(
        "{} {}",
        theme.tone(Tone::Success, "✓ Model replied"),
        theme.tone(Tone::Muted, &format!("(model {})", response.model))
    );
    let reply = response.text.trim();
    let reply: String = reply.chars().take(600).collect();
    if !reply.is_empty() {
        println!("{}", reply);
    }
    if let Some(usage) = response.usage
        && let Some(total) = usage.total_tokens
    {
        println!("{}", theme.tone(Tone::Muted, &format!("Tokens: {total}")));
    }
    Ok(())
}

/// Show a short overview of stored runs.
pub async fn cmd_status(project: &Project, theme: &Theme) -> anyhow::Result<()> {
    let harness = project.harness().await?;
    let db = harness.db();
    let runs = db.list_runs().await?;
    let latest = latest_run(db).await?;
    let tasks = match &latest {
        Some(run) => db.list_tasks(run.id).await?,
        None => Vec::new(),
    };
    print!(
        "{}",
        render_status(theme, project, &runs, latest.as_ref(), &tasks)
    );
    Ok(())
}

/// Create a task in an existing run, or in a new manual run.
pub async fn cmd_task_create(
    project: &Project,
    title: String,
    description: String,
    run: Option<String>,
    requires_approval: bool,
    priority: Option<u8>,
    theme: &Theme,
) -> anyhow::Result<()> {
    let title = title.trim();
    if title.is_empty() {
        bail!("task title must not be empty");
    }
    let harness = project.harness().await?;
    let db = harness.db();

    let run = match run {
        Some(run_id) => require_run(db, &run_id).await?,
        None => {
            let mut new_run = Run::new(format!("Manual task: {title}"));
            db.save_run(&new_run).await?;
            let created = Event::new(new_run.id, "run_created")
                .with_data(serde_json::json!({ "objective": new_run.objective }).to_string());
            db.append_event(&created).await?;
            new_run.transition_to(RunStatus::Running)?;
            db.save_run(&new_run).await?;
            let started = Event::new(new_run.id, "run_started");
            db.append_event(&started).await?;
            new_run
        }
    };

    let mut task = Task::new(run.id, title, description.clone());
    let task_text = format!("{title}\n{description}");
    task.requires_approval =
        requires_approval || project.config.security.requires_approval_for(&task_text);
    if let Some(priority) = priority {
        task.priority = priority;
    }
    task.max_retries = project.config.resources.max_retries_per_task;
    task.timeout_seconds = Some(project.config.resources.task_timeout_seconds);
    db.save_task(&task).await?;
    let created = Event::new(run.id, "task_created")
        .with_task(task.id)
        .with_data(
            serde_json::json!({
                "title": task.title,
                "requires_approval": task.requires_approval,
            })
            .to_string(),
        );
    db.append_event(&created).await?;

    println!("Task created: {}", task.id);
    println!("Run: {} [{}]", run.id, run.status.as_str());
    if !run.status.is_terminal() {
        println!(
            "{} {}",
            theme.tone(crate::theme::Tone::Muted, "Execute it with:"),
            theme.tone(
                crate::theme::Tone::Accent,
                &format!("veyqo runs resume {}", run.id)
            )
        );
    }
    Ok(())
}

/// List tasks for a run.
pub async fn cmd_task_list(
    project: &Project,
    run_id: Option<&str>,
    theme: &Theme,
) -> anyhow::Result<()> {
    let harness = project.harness().await?;
    let db = harness.db();
    let run = resolve_run(db, run_id).await?;
    let tasks = db.list_tasks(run.id).await?;
    println!(
        "{} {} {}",
        theme.tone(crate::theme::Tone::Bold, "Run"),
        theme.tone(crate::theme::Tone::Muted, &run.id.to_string()),
        output::run_badge(theme, run.status)
    );
    if tasks.is_empty() {
        println!(
            "{}",
            theme.tone(crate::theme::Tone::Muted, "No tasks in this run.")
        );
        return Ok(());
    }
    println!();
    print!("{}", render_tasks_table(theme, &tasks));
    Ok(())
}

/// Show all stored fields for one task.
pub async fn cmd_task_inspect(
    project: &Project,
    task_id: &str,
    theme: &Theme,
) -> anyhow::Result<()> {
    let harness = project.harness().await?;
    let db = harness.db();
    let id: TaskId = task_id
        .parse()
        .map_err(|error| anyhow!("invalid task ID {task_id:?}: {error}"))?;
    let Some(task) = db.get_task(id).await? else {
        bail!("task not found: {id}");
    };
    let sessions = db.list_sessions(task.id).await?;
    print!("{}", render_task_inspect(theme, &task, &sessions));
    Ok(())
}

/// List configured employees.
pub fn cmd_team_list(project: &Project, theme: &Theme) -> anyhow::Result<()> {
    if project.config.employees.is_empty() {
        println!(
            "{}",
            theme.tone(
                crate::theme::Tone::Muted,
                "No employees configured. Add one with: veyqo team add <id> --role <role> --agent <agent>"
            )
        );
        return Ok(());
    }
    print!("{}", render_team_table(theme, &project.config.employees));
    Ok(())
}

/// Add an employee to the config file.
pub fn cmd_team_add(
    project: &Project,
    id: String,
    role: String,
    agent: String,
    capabilities: Vec<String>,
    theme: &Theme,
) -> anyhow::Result<()> {
    let id = id.trim();
    let role = role.trim();
    let agent = agent.trim();
    if id.is_empty() || role.is_empty() || agent.is_empty() {
        bail!("id, role, and agent must not be empty");
    }
    if project
        .config
        .employees
        .iter()
        .any(|employee| employee.id == id)
    {
        bail!("employee {id:?} already exists in the config");
    }
    if project.config.employees.len() as u32 >= project.config.workforce.max_employees {
        bail!(
            "workforce.max_employees ({}) is reached; raise it in the config first",
            project.config.workforce.max_employees
        );
    }

    let quote = |value: &str| serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned());
    let mut text = std::fs::read_to_string(&project.config_path)
        .with_context(|| format!("cannot read {}", project.config_path.display()))?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str("\n[[employees]]\n");
    text.push_str(&format!("id = {}\n", quote(id)));
    text.push_str(&format!("role = {}\n", quote(role)));
    text.push_str(&format!("agent = {}\n", quote(agent)));
    if !capabilities.is_empty() {
        let list: Vec<String> = capabilities
            .iter()
            .map(|value| quote(value.trim()))
            .collect();
        text.push_str(&format!("capabilities = [{}]\n", list.join(", ")));
    }
    text.push_str("enabled = true\n");

    let updated = Config::from_toml_str(&text)
        .context("the updated config is not valid; the file was not changed")?;
    if !updated.employees.iter().any(|employee| employee.id == id) {
        bail!("the updated config does not contain employee {id:?}; the file was not changed");
    }
    std::fs::write(&project.config_path, text)
        .with_context(|| format!("cannot write {}", project.config_path.display()))?;
    println!(
        "{} Employee {:?} added to {}. Run `veyqo doctor` to check its adapter.",
        theme.tone(crate::theme::Tone::Success, "✓"),
        id,
        project.config_path.display()
    );
    Ok(())
}

/// Plan and run an objective.
pub async fn cmd_run(
    project: &Project,
    objective: Option<String>,
    file: Option<PathBuf>,
    theme: &Theme,
) -> anyhow::Result<()> {
    let objective = match (objective, file) {
        (Some(text), None) => text,
        (None, Some(path)) => std::fs::read_to_string(&path)
            .with_context(|| format!("cannot read objective file {}", path.display()))?,
        (None, None) => bail!("give an objective in quotes or with --file <path>"),
        (Some(_), Some(_)) => bail!("give either an objective or --file, not both"),
    };
    let harness = project.harness().await?;
    let result = run_objective_with_progress(project, &harness, &objective, theme).await?;
    let tasks = harness.db().list_tasks(result.run.id).await?;
    if theme.ansi_enabled() {
        println!();
    }
    println!("{}", render_report(theme, &result.run, &tasks));
    print_outcome_hint(&result, theme);
    if result.outcome == RunOutcome::Failed {
        exit_failure();
    }
    Ok(())
}

fn exit_failure() -> ! {
    std::process::exit(1)
}

fn print_outcome_hint(result: &RunResult, theme: &Theme) {
    match &result.outcome {
        RunOutcome::WaitingForApproval { task_id } => {
            println!(
                "{} {}",
                theme.tone(crate::theme::Tone::Muted, "Next step:"),
                theme.tone(
                    crate::theme::Tone::Accent,
                    &format!("veyqo approve {task_id}")
                )
            );
            println!(
                "{} {}",
                theme.tone(crate::theme::Tone::Muted, "       or:"),
                theme.tone(
                    crate::theme::Tone::Accent,
                    &format!("veyqo reject {task_id}")
                )
            );
        }
        RunOutcome::Failed => {
            println!(
                "{} {}",
                theme.tone(crate::theme::Tone::Muted, "Run:"),
                result.run.id
            );
        }
        _ => {}
    }
}

/// List stored runs, newest first.
pub async fn cmd_runs_list(project: &Project, theme: &Theme) -> anyhow::Result<()> {
    let harness = project.harness().await?;
    let mut runs = harness.db().list_runs().await?;
    if runs.is_empty() {
        println!(
            "{}",
            theme.tone(
                crate::theme::Tone::Muted,
                "No runs yet. Start one with: veyqo run \"your objective\""
            )
        );
        return Ok(());
    }
    runs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    print!("{}", render_runs_table(theme, &runs));
    Ok(())
}

/// Show one run with its tasks and event count.
pub async fn cmd_runs_inspect(
    project: &Project,
    run_id: &str,
    theme: &Theme,
) -> anyhow::Result<()> {
    use crate::theme::{Tone, pad};

    let harness = project.harness().await?;
    let db = harness.db();
    let run = require_run(db, run_id).await?;
    println!("{}", theme.tone(Tone::Bold, "RUN"));
    println!();
    println!("{} {}", theme.tone(Tone::Muted, "Run:"), run.id);
    println!(
        "{} {}",
        theme.tone(Tone::Muted, "Objective:"),
        run.objective
    );
    println!(
        "{} {}",
        theme.tone(Tone::Muted, "Status:"),
        output::run_badge(theme, run.status)
    );
    println!(
        "{} {}",
        theme.tone(Tone::Muted, "Created:"),
        run.created_at.format("%Y-%m-%d %H:%M:%S UTC")
    );
    if let Some(started) = run.started_at {
        println!(
            "{} {}",
            theme.tone(Tone::Muted, "Started:"),
            started.format("%Y-%m-%d %H:%M:%S UTC")
        );
    }
    if let Some(finished) = run.finished_at {
        println!(
            "{} {}",
            theme.tone(Tone::Muted, "Finished:"),
            finished.format("%Y-%m-%d %H:%M:%S UTC")
        );
    }
    if let Some(error) = &run.error {
        println!(
            "{} {}",
            theme.tone(Tone::Muted, "Error:"),
            theme.tone(Tone::Error, error)
        );
    }

    let tasks = db.list_tasks(run.id).await?;
    println!();
    println!(
        "{}",
        theme.tone(Tone::Bold, &format!("TASKS · {}", tasks.len()))
    );
    println!();
    for task in &tasks {
        println!(
            "  {} {} {}",
            output::task_badge(theme, task.status),
            theme.tone(Tone::Muted, &pad(&task.id.to_string(), 36)),
            theme.tone(Tone::Bold, &task.title)
        );
    }
    let events = db.list_events(run.id).await?;
    println!();
    println!(
        "{} {} · {}",
        theme.tone(Tone::Muted, "Events:"),
        events.len(),
        theme.tone(Tone::Muted, &format!("veyqo logs {} --limit 20", run.id))
    );
    if !run.status.is_terminal() && run.status != RunStatus::WaitingForApproval {
        println!();
        println!(
            "{} {}",
            theme.tone(Tone::Muted, "Continue it with:"),
            theme.tone(Tone::Accent, &format!("veyqo runs resume {}", run.id))
        );
    }
    Ok(())
}

/// Continue an unfinished run.
pub async fn cmd_runs_resume(project: &Project, run_id: &str, theme: &Theme) -> anyhow::Result<()> {
    let harness = project.harness().await?;
    let id: RunId = run_id
        .parse()
        .map_err(|error| anyhow!("invalid run ID {run_id:?}: {error}"))?;
    harness.resume_run(id).await?;
    let result = harness.execute_run(id).await?;
    let tasks = harness.db().list_tasks(result.run.id).await?;
    println!("{}", render_report(theme, &result.run, &tasks));
    print_outcome_hint(&result, theme);
    if result.outcome == RunOutcome::Failed {
        exit_failure();
    }
    Ok(())
}

/// Show stored events for a run.
pub async fn cmd_logs(
    project: &Project,
    run_id: Option<&str>,
    limit: usize,
    theme: &Theme,
) -> anyhow::Result<()> {
    let harness = project.harness().await?;
    let db = harness.db();
    let run = resolve_run(db, run_id).await?;
    let events = db.list_events(run.id).await?;
    if events.is_empty() {
        println!("No events for run {}.", run.id);
        return Ok(());
    }
    let start = events.len().saturating_sub(limit.max(1));
    print!("{}", render_logs(theme, &events[start..]));
    Ok(())
}

/// Print the execution report for a run.
pub async fn cmd_report(
    project: &Project,
    run_id: Option<&str>,
    theme: &Theme,
) -> anyhow::Result<()> {
    let harness = project.harness().await?;
    let db = harness.db();
    let run = resolve_run(db, run_id).await?;
    let tasks = db.list_tasks(run.id).await?;
    print!("{}", render_report(theme, &run, &tasks));
    Ok(())
}

/// Approve or reject a task that waits for approval.
pub async fn cmd_decision(
    project: &Project,
    task_id: &str,
    approve: bool,
    theme: &Theme,
) -> anyhow::Result<()> {
    let id: TaskId = task_id
        .parse()
        .map_err(|error| anyhow!("invalid task ID {task_id:?}: {error}"))?;
    let harness = project.harness().await?;
    let result = if approve {
        harness.approve_task(id).await?
    } else {
        harness.reject_task(id).await?
    };
    let tasks = harness.db().list_tasks(result.run.id).await?;
    println!("{}", render_report(theme, &result.run, &tasks));
    print_outcome_hint(&result, theme);
    if approve && result.outcome == RunOutcome::Failed {
        exit_failure();
    }
    Ok(())
}

/// Cancel a run and its unfinished tasks.
pub async fn cmd_stop(project: &Project, run_id: &str, theme: &Theme) -> anyhow::Result<()> {
    let id: RunId = run_id
        .parse()
        .map_err(|error| anyhow!("invalid run ID {run_id:?}: {error}"))?;
    let harness = project.harness().await?;
    let run = harness.cancel_run(id).await?;
    println!(
        "{} Run {} cancelled.",
        theme.tone(crate::theme::Tone::Warning, "■"),
        run.id
    );
    if let Some(error) = &run.error {
        println!(
            "{} {}",
            theme.tone(crate::theme::Tone::Muted, "Note:"),
            error
        );
    }
    Ok(())
}

/// Pause a running run.
pub async fn cmd_pause(project: &Project, run_id: &str, theme: &Theme) -> anyhow::Result<()> {
    let id: RunId = run_id
        .parse()
        .map_err(|error| anyhow!("invalid run ID {run_id:?}: {error}"))?;
    let harness = project.harness().await?;
    let run = harness.pause_run(id).await?;
    println!(
        "{} Run {} paused.",
        theme.tone(crate::theme::Tone::Warning, "‖"),
        run.id
    );
    println!(
        "{} {}",
        theme.tone(crate::theme::Tone::Muted, "Continue it with:"),
        theme.tone(
            crate::theme::Tone::Accent,
            &format!("veyqo runs resume {}", run.id)
        )
    );
    Ok(())
}

/// Open the interactive terminal dashboard.
pub async fn cmd_tui(project: Project, theme: Theme) -> anyhow::Result<()> {
    crate::tui::run(project, theme).await
}
