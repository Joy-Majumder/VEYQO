//! VEYQO command line interface.

mod commands;
mod output;
mod progress;
mod project;
mod server;
mod theme;
mod tui;

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::project::Project;
use crate::theme::Theme;

#[derive(Parser)]
#[command(
    name = "veyqo",
    version,
    about = "Coordinate a workforce of AI agents from one objective"
)]
struct Cli {
    /// Path to the VEYQO config file.
    #[arg(long, global = true, default_value = "veyqo.toml")]
    config: PathBuf,

    /// Disable color output (also respects NO_COLOR and TERM=dumb).
    #[arg(long, global = true)]
    no_color: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Create a starter veyqo.toml in the current directory.
    Init {
        /// Overwrite an existing config file.
        #[arg(long)]
        force: bool,
    },
    /// Check config, storage, adapters, and model provider settings.
    Doctor,
    /// Check or validate the config file.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Show a short overview of the latest run and stored runs.
    Status,
    /// Create, list, or inspect tasks.
    Task {
        #[command(subcommand)]
        command: TaskCommand,
    },
    /// List or add AI employees in the config file.
    Team {
        #[command(subcommand)]
        command: TeamCommand,
    },
    /// Plan and run an objective.
    Run {
        /// Objective text.
        objective: Option<String>,
        /// Read the objective from a text file.
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// List, inspect, or resume stored runs.
    Runs {
        #[command(subcommand)]
        command: RunsCommand,
    },
    /// Show stored events for a run.
    Logs {
        /// Run ID. Default: latest run.
        run_id: Option<String>,
        /// Show only the last N events.
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Print the execution report for a run.
    Report {
        /// Run ID. Default: latest run.
        run_id: Option<String>,
    },
    /// Approve a task that waits for approval and continue its run.
    Approve {
        /// Task ID.
        task_id: String,
    },
    /// Reject a task that waits for approval.
    Reject {
        /// Task ID.
        task_id: String,
    },
    /// Cancel a run and its unfinished tasks.
    Stop {
        /// Run ID.
        run_id: String,
    },
    /// Pause a running run. Continue it with `veyqo runs resume`.
    Pause {
        /// Run ID.
        run_id: String,
    },
    /// List model providers or test a model API connection.
    Model {
        #[command(subcommand)]
        command: ModelCommand,
    },
    /// Open the interactive dashboard (needs a terminal).
    Tui,
    /// Start, check, or stop the web dashboard server.
    Server {
        #[command(subcommand)]
        command: ServerCommand,
    },
}

#[derive(Subcommand)]
enum ServerCommand {
    /// Start the web dashboard server (stays in the foreground).
    Start {
        /// Port to listen on. Default: `server.port` from the config.
        #[arg(long)]
        port: Option<u16>,
        /// Address to bind. Default: `server.bind_address` from the config.
        #[arg(long)]
        bind: Option<String>,
    },
    /// Check whether the dashboard server answers.
    Status,
    /// Stop a dashboard server started from this project.
    Stop,
}

#[derive(Subcommand)]
enum ModelCommand {
    /// List built-in and configured model providers with API key status.
    List,
    /// Send a short prompt to a model provider to check the API setup.
    Test {
        /// Provider name. Default: `boss.provider` from the config.
        provider: Option<String>,
        /// Model name. Default: `boss.model` from the config.
        #[arg(long)]
        model: Option<String>,
        /// Base URL. Default: `boss.base_url` or the provider default.
        #[arg(long)]
        base_url: Option<String>,
        /// API key environment variable name. Default: `boss.api_key_env`.
        #[arg(long)]
        api_key_env: Option<String>,
        /// Prompt text to send.
        #[arg(
            long,
            default_value = "Reply with one short sentence that confirms the connection works."
        )]
        prompt: String,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Load and validate a config file.
    Check {
        /// Config file path. Default: the --config value.
        path: Option<PathBuf>,
    },
    /// Same as `config check`.
    Validate {
        /// Config file path. Default: the --config value.
        path: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum TaskCommand {
    /// Create a task. Without --run, a new manual run is created.
    Create {
        /// Short task title.
        title: String,
        /// Full task description.
        #[arg(long, default_value = "")]
        description: String,
        /// Add the task to an existing run.
        #[arg(long)]
        run: Option<String>,
        /// The owner must approve this task before it runs.
        #[arg(long)]
        requires_approval: bool,
        /// Higher values run first.
        #[arg(long)]
        priority: Option<u8>,
    },
    /// List tasks for a run. Default: latest run.
    List {
        /// Run ID. Default: latest run.
        #[arg(long)]
        run: Option<String>,
    },
    /// Show all stored fields for a task.
    Inspect {
        /// Task ID.
        task_id: String,
    },
}

#[derive(Subcommand)]
enum TeamCommand {
    /// List configured employees.
    List,
    /// Add an employee to the config file.
    Add {
        /// Unique employee ID.
        id: String,
        /// Role label, such as developer or reviewer.
        #[arg(long)]
        role: String,
        /// Agent adapter: fake, opencode, codex, claude, gemini, freebuff, or a custom adapter name.
        #[arg(long)]
        agent: String,
        /// Capability this employee can use. Repeat for more. Default: the role.
        #[arg(long = "capability")]
        capabilities: Vec<String>,
    },
}

#[derive(Subcommand)]
enum RunsCommand {
    /// List stored runs (newest first).
    List,
    /// Show one run with its tasks.
    Inspect {
        /// Run ID.
        run_id: String,
    },
    /// Continue an unfinished run.
    Resume {
        /// Run ID.
        run_id: String,
    },
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let theme = Theme::detect(cli.no_color);
    if let Err(error) = run(cli, theme).await {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli, theme: Theme) -> anyhow::Result<()> {
    let config_path = cli.config.clone();
    let Some(command) = cli.command else {
        print!("{}", output::render_banner(&theme));
        return Ok(());
    };

    match command {
        Command::Init { force } => commands::cmd_init(&config_path, force, &theme),
        Command::Doctor => {
            let ok = commands::cmd_doctor(&config_path, &theme).await?;
            if !ok {
                std::process::exit(1);
            }
            Ok(())
        }
        Command::Config { command } => match command {
            ConfigCommand::Check { path } | ConfigCommand::Validate { path } => {
                let target = path.unwrap_or(config_path);
                let code = commands::cmd_config_check(&target, &theme);
                if code != 0 {
                    std::process::exit(code);
                }
                Ok(())
            }
        },
        Command::Status => {
            let project = Project::load(&config_path)?;
            commands::cmd_status(&project, &theme).await
        }
        Command::Task { command } => {
            let project = Project::load(&config_path)?;
            match command {
                TaskCommand::Create {
                    title,
                    description,
                    run,
                    requires_approval,
                    priority,
                } => {
                    commands::cmd_task_create(
                        &project,
                        title,
                        description,
                        run,
                        requires_approval,
                        priority,
                        &theme,
                    )
                    .await
                }
                TaskCommand::List { run } => {
                    commands::cmd_task_list(&project, run.as_deref(), &theme).await
                }
                TaskCommand::Inspect { task_id } => {
                    commands::cmd_task_inspect(&project, &task_id, &theme).await
                }
            }
        }
        Command::Team { command } => {
            let project = Project::load(&config_path)?;
            match command {
                TeamCommand::List => commands::cmd_team_list(&project, &theme),
                TeamCommand::Add {
                    id,
                    role,
                    agent,
                    capabilities,
                } => commands::cmd_team_add(&project, id, role, agent, capabilities, &theme),
            }
        }
        Command::Run { objective, file } => {
            let project = Project::load(&config_path)?;
            commands::cmd_run(&project, objective, file, &theme).await
        }
        Command::Runs { command } => {
            let project = Project::load(&config_path)?;
            match command {
                RunsCommand::List => commands::cmd_runs_list(&project, &theme).await,
                RunsCommand::Inspect { run_id } => {
                    commands::cmd_runs_inspect(&project, &run_id, &theme).await
                }
                RunsCommand::Resume { run_id } => {
                    commands::cmd_runs_resume(&project, &run_id, &theme).await
                }
            }
        }
        Command::Logs { run_id, limit } => {
            let project = Project::load(&config_path)?;
            commands::cmd_logs(&project, run_id.as_deref(), limit, &theme).await
        }
        Command::Report { run_id } => {
            let project = Project::load(&config_path)?;
            commands::cmd_report(&project, run_id.as_deref(), &theme).await
        }
        Command::Approve { task_id } => {
            let project = Project::load(&config_path)?;
            commands::cmd_decision(&project, &task_id, true, &theme).await
        }
        Command::Reject { task_id } => {
            let project = Project::load(&config_path)?;
            commands::cmd_decision(&project, &task_id, false, &theme).await
        }
        Command::Stop { run_id } => {
            let project = Project::load(&config_path)?;
            commands::cmd_stop(&project, &run_id, &theme).await
        }
        Command::Pause { run_id } => {
            let project = Project::load(&config_path)?;
            commands::cmd_pause(&project, &run_id, &theme).await
        }
        Command::Model { command } => {
            let project = Project::load(&config_path)?;
            match command {
                ModelCommand::List => commands::cmd_model_list(&project, &theme),
                ModelCommand::Test {
                    provider,
                    model,
                    base_url,
                    api_key_env,
                    prompt,
                } => {
                    commands::cmd_model_test(
                        &project,
                        provider,
                        model,
                        base_url,
                        api_key_env,
                        prompt,
                        &theme,
                    )
                    .await
                }
            }
        }
        Command::Tui => {
            let project = Project::load(&config_path)?;
            commands::cmd_tui(project, theme).await
        }
        Command::Server { command } => {
            let project = Project::load(&config_path)?;
            match command {
                ServerCommand::Start { port, bind } => {
                    server::cmd_server_start(&project, bind, port, &theme).await
                }
                ServerCommand::Status => {
                    if !server::cmd_server_status(&project, &theme).await? {
                        std::process::exit(1);
                    }
                    Ok(())
                }
                ServerCommand::Stop => server::cmd_server_stop(&project, &theme).await,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn valid_config_passes_check() {
        // An empty TOML string uses safe defaults and is valid.
        let path =
            std::env::temp_dir().join(format!("veyqo-test-valid-{}.toml", std::process::id()));
        std::fs::write(&path, "").expect("write temp config");

        let result = commands::run_config_check(path.to_str().expect("valid path"));
        assert!(result.is_ok(), "empty config should be valid");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn invalid_config_fails_check() {
        let path =
            std::env::temp_dir().join(format!("veyqo-test-invalid-{}.toml", std::process::id()));
        // `max_concurrent_agents = 0` is rejected by validation.
        std::fs::write(&path, "[workforce]\nmax_concurrent_agents = 0\n")
            .expect("write temp config");

        let result = commands::run_config_check(path.to_str().expect("valid path"));
        assert!(result.is_err(), "zero concurrency should be rejected");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_config_file_fails_check() {
        let result = commands::run_config_check("/nonexistent/path/to/config.toml");
        assert!(result.is_err(), "missing file should be rejected");
    }

    #[test]
    fn unknown_field_is_rejected() {
        let path =
            std::env::temp_dir().join(format!("veyqo-test-unknown-{}.toml", std::process::id()));
        std::fs::write(&path, "[project]\nnaem = \"typo\"\n").expect("write temp config");

        let result = commands::run_config_check(path.to_str().expect("valid path"));
        assert!(result.is_err(), "unknown field should be rejected");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
