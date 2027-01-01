//! Built-in agent adapter presets and adapter resolution.
//!
//! Presets are starting points. Any other agent can be added in `veyqo.toml`
//! with an `[adapters.<name>]` entry that gives a command and arguments, or a
//! model provider and model for a model-backed employee.

use std::path::Path;
use std::sync::Arc;

use veyqo_core::{Config, HarnessError};
use veyqo_models::provider_for;

use crate::{AgentAdapter, CommandAgent, FakeAgent, ModelAgent};

/// Names of the built-in adapter presets.
pub const PRESET_NAMES: &[&str] = &[
    "fake", "opencode", "codex", "claude", "gemini", "freebuff", "model",
];

/// What an adapter does for one task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterKind {
    /// Built-in fake agent for tests and offline runs.
    Fake,
    /// External command agent.
    Command {
        /// Program to run. It is looked up on `PATH`.
        program: String,
        /// Arguments with `{prompt}` / `{workspace}` placeholders.
        args: Vec<String>,
    },
    /// Model-backed agent that calls a model API directly.
    Model {
        /// Model provider name.
        provider: String,
        /// Model name.
        model: String,
        /// Optional base URL override.
        base_url: Option<String>,
        /// Optional API key environment variable.
        api_key_env: Option<String>,
    },
}

/// Resolved settings for one agent adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterSpec {
    /// Adapter name.
    pub name: String,
    /// What the adapter does.
    pub kind: AdapterKind,
}

/// Return the built-in preset for a name, if one exists.
pub fn preset(name: &str) -> Option<AdapterSpec> {
    if name == "fake" {
        return Some(AdapterSpec {
            name: "fake".to_owned(),
            kind: AdapterKind::Fake,
        });
    }
    let (program, args): (&str, &[&str]) = match name {
        "opencode" => ("opencode", &["run", "{prompt}"]),
        "codex" => ("codex", &["exec", "{prompt}"]),
        "claude" => ("claude", &["-p", "{prompt}"]),
        "gemini" => ("gemini", &["-p", "{prompt}"]),
        "freebuff" => ("freebuff", &["--print", "--prompt", "{prompt}"]),
        _ => return None,
    };
    Some(AdapterSpec {
        name: name.to_owned(),
        kind: AdapterKind::Command {
            program: program.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        },
    })
}

/// Resolve an adapter name against the config file.
///
/// A custom `[adapters.<name>]` entry wins over a preset. The special name
/// `model` uses the `[boss]` model provider and model. It needs `[boss]`
/// provider and model in the config.
pub fn resolve_adapter(name: &str, config: &Config) -> Result<AdapterSpec, HarnessError> {
    if let Some(entry) = config.adapters.get(name) {
        return spec_from_config(name, entry);
    }
    if name == "model" {
        let provider = config
            .boss
            .provider
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                HarnessError::Config(
                    "agent adapter \"model\" needs [boss] provider and model, or add [adapters.<name>] with provider and model"
                        .to_owned(),
                )
            })?;
        let model = config
            .boss
            .model
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                HarnessError::Config(
                    "agent adapter \"model\" needs [boss] model, or add [adapters.<name>] with provider and model"
                        .to_owned(),
                )
            })?;
        return Ok(AdapterSpec {
            name: "model".to_owned(),
            kind: AdapterKind::Model {
                provider: provider.to_owned(),
                model: model.to_owned(),
                base_url: config.boss.base_url.clone(),
                api_key_env: config.boss.api_key_env.clone(),
            },
        });
    }
    if let Some(spec) = preset(name) {
        return Ok(spec);
    }
    Err(HarnessError::Config(format!(
        "unknown agent adapter {name:?}; use a preset ({}) or add [adapters.{name}] with command and args, or provider and model",
        PRESET_NAMES.join(", ")
    )))
}

fn spec_from_config(
    name: &str,
    entry: &veyqo_core::AdapterConfig,
) -> Result<AdapterSpec, HarnessError> {
    let provider = entry
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(provider) = provider {
        if !entry.command.trim().is_empty() {
            return Err(HarnessError::Config(format!(
                "adapters.{name}: use either command or provider/model, not both"
            )));
        }
        let model = entry
            .model
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                HarnessError::Config(format!(
                    "adapters.{name}.model is required when provider is set"
                ))
            })?;
        return Ok(AdapterSpec {
            name: name.to_owned(),
            kind: AdapterKind::Model {
                provider: provider.to_owned(),
                model: model.to_owned(),
                base_url: entry.base_url.clone(),
                api_key_env: entry.api_key_env.clone(),
            },
        });
    }
    let program = entry.command.trim();
    if program.is_empty() {
        return Err(HarnessError::Config(format!(
            "adapters.{name}.command must not be empty"
        )));
    }
    Ok(AdapterSpec {
        name: name.to_owned(),
        kind: AdapterKind::Command {
            program: program.to_owned(),
            args: entry.args.clone(),
        },
    })
}

/// Build an agent adapter from its name and the project config.
pub fn build_adapter(name: &str, config: &Config) -> Result<Arc<dyn AgentAdapter>, HarnessError> {
    let spec = resolve_adapter(name, config)?;
    match spec.kind {
        AdapterKind::Fake => Ok(Arc::new(FakeAgent::new())),
        AdapterKind::Command { program, args } => {
            Ok(Arc::new(CommandAgent::new(name, program, args)))
        }
        AdapterKind::Model {
            provider,
            model,
            base_url,
            api_key_env,
        } => {
            let provider = provider_for(
                &provider,
                base_url.as_deref(),
                api_key_env.as_deref(),
                &config.providers,
            )?;
            Ok(Arc::new(
                ModelAgent::new(name, Arc::from(provider), model).with_tools(config.tools.clone()),
            ))
        }
    }
}

/// Return true if a program can be found on `PATH` or at an explicit path.
pub fn program_on_path(program: &str) -> bool {
    let path = Path::new(program);
    if path.components().count() > 1 {
        return path.is_file();
    }
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&paths).any(|dir| {
        dir.join(program).is_file()
            || (cfg!(windows) && dir.join(format!("{program}.exe")).is_file())
    })
}
