//! Project paths and shared run lookup helpers for CLI commands.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context, anyhow};
use veyqo_core::{Config, Run, RunId};
use veyqo_orchestrator::Harness;
use veyqo_storage::Database;

/// Project paths and loaded configuration for one CLI call.
pub struct Project {
    pub config_path: PathBuf,
    pub config: Config,
    pub project_dir: PathBuf,
    pub db_path: PathBuf,
}

impl Project {
    /// Load and validate the config file at `config_path`.
    ///
    /// Relative paths resolve against the current directory. The database is
    /// stored at `<config dir>/.veyqo/veyqo.db`.
    pub fn load(config_path: &Path) -> anyhow::Result<Self> {
        if !config_path.is_file() {
            return Err(anyhow!(
                "no config file at {}; run `veyqo init` in your project folder first, or pass --config <path>",
                config_path.display()
            ));
        }
        let config = Config::load(config_path)
            .with_context(|| format!("cannot load config {}", config_path.display()))?;
        let absolute = if config_path.is_absolute() {
            config_path.to_path_buf()
        } else {
            std::env::current_dir()
                .context("cannot read current directory")?
                .join(config_path)
        };
        let project_dir = absolute
            .parent()
            .map(Path::to_path_buf)
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| PathBuf::from("."));
        let db_path = project_dir.join(".veyqo").join("veyqo.db");
        Ok(Self {
            config_path: absolute,
            config,
            project_dir,
            db_path,
        })
    }

    /// Open the database and build a harness for this project.
    pub async fn harness(&self) -> anyhow::Result<Harness> {
        let db = Database::open(&self.db_path)
            .await
            .with_context(|| format!("cannot open database {}", self.db_path.display()))?;
        Ok(Harness::new(
            self.config.clone(),
            db,
            self.project_dir.clone(),
        ))
    }

    /// Open the database without building a harness.
    pub async fn database(&self) -> anyhow::Result<Database> {
        Database::open(&self.db_path)
            .await
            .with_context(|| format!("cannot open database {}", self.db_path.display()))
    }

    /// Absolute path of the agent workspace.
    pub fn workspace(&self) -> PathBuf {
        join_clean(&self.project_dir, &self.config.project.workspace)
    }
}

/// Join a relative path onto a base path without `.` components.
pub fn join_clean(base: &Path, relative: &str) -> PathBuf {
    let path = Path::new(relative);
    if path.is_absolute() {
        return path.to_path_buf();
    }
    let mut joined = base.to_path_buf();
    for component in path.components() {
        if component != Component::CurDir {
            joined.push(component.as_os_str());
        }
    }
    joined
}

/// Return the newest run, if any.
pub async fn latest_run(db: &Database) -> anyhow::Result<Option<Run>> {
    let mut runs = db.list_runs().await?;
    runs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(runs.into_iter().next())
}

/// Parse a run ID and load the run.
pub async fn require_run(db: &Database, run_id: &str) -> anyhow::Result<Run> {
    let id: RunId = run_id
        .parse()
        .map_err(|error| anyhow!("invalid run ID {run_id:?}: {error}"))?;
    db.get_run(id)
        .await?
        .ok_or_else(|| anyhow!("run not found: {id}"))
}

/// Use the given run ID, or the latest run when none is given.
pub async fn resolve_run(db: &Database, run_id: Option<&str>) -> anyhow::Result<Run> {
    match run_id {
        Some(run_id) => require_run(db, run_id).await,
        None => latest_run(db)
            .await?
            .ok_or_else(|| anyhow!("no runs yet; start one with: veyqo run \"your objective\"")),
    }
}

/// Shorten long text on one line for tables and headers.
pub fn one_line(text: &str, limit: usize) -> String {
    let cleaned = text.split_whitespace().collect::<Vec<_>>().join(" ");
    crate::theme::truncate(&cleaned, limit)
}
