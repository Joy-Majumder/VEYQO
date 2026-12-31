//! Boss planner: turn an objective into a task plan.
//!
//! The Boss uses the configured model provider when one is set. Without a
//! model provider, VEYQO uses a small deterministic plan so the harness can
//! run offline with fake agents.

use veyqo_core::{Config, Employee, HarnessError};
use veyqo_models::{ModelProvider, ModelRequest, provider_for};

use crate::plan::{Plan, PlanTask, parse_plan_text};

/// Turns the owner objective into a task plan.
pub struct BossPlanner {
    provider: Option<Box<dyn ModelProvider>>,
    model: String,
    boss_name: String,
    max_tasks: usize,
}

impl BossPlanner {
    /// Build a planner from config. No network call is made until `plan`.
    pub fn from_config(config: &Config) -> Result<Self, HarnessError> {
        // Config validation requires boss.model when boss.provider is set.
        let provider = match &config.boss.provider {
            Some(provider) => Some(provider_for(
                provider,
                config.boss.base_url.as_deref(),
                config.boss.api_key_env.as_deref(),
                &config.providers,
            )?),
            None => None,
        };
        Ok(Self {
            provider,
            model: config.boss.model.clone().unwrap_or_default(),
            boss_name: config.boss.name.clone(),
            max_tasks: crate::plan::MAX_PLAN_TASKS,
        })
    }

    /// Return true when the planner needs no model provider.
    pub fn is_deterministic(&self) -> bool {
        self.provider.is_none()
    }

    /// Create a plan for the objective.
    pub async fn plan(
        &self,
        objective: &str,
        employees: &[Employee],
    ) -> Result<Plan, HarnessError> {
        let Some(provider) = &self.provider else {
            return Ok(self.deterministic_plan(objective, employees));
        };

        let system = format!(
            "You are the Boss in VEYQO, an AI workforce harness. \
             Turn the owner's objective into a small, dependency-aware task plan. \
             Reply with one JSON object only. No prose and no markdown.\n\
             JSON shape: {{\"summary\": string, \"tasks\": [{{\"key\": string, \"title\": string, \
             \"description\": string, \"acceptance_criteria\": [string], \
             \"required_capabilities\": [string], \"depends_on\": [string], \
             \"priority\": number, \"requires_approval\": boolean}}]}}\n\
             Rules:\n\
             - Use 1 to {max_tasks} tasks. Each key is a short unique id like \"research\" or \"implement\".\n\
             - depends_on lists keys of tasks that must finish first. Do not create cycles.\n\
             - required_capabilities must use capabilities from the employee list when possible.\n\
             - Set requires_approval to true for destructive, deployment, or production work.\n\
             - Acceptance criteria must be checkable.",
            max_tasks = self.max_tasks
        );

        let response = provider
            .generate(ModelRequest {
                model: self.model.clone(),
                system: Some(system),
                prompt: build_prompt(objective, employees),
                temperature: Some(0.2),
                max_tokens: Some(2000),
                json_response: true,
            })
            .await?;

        parse_plan_text(&response.text)
    }

    fn deterministic_plan(&self, objective: &str, employees: &[Employee]) -> Plan {
        let first_line = objective.lines().next().unwrap_or("Objective").trim();
        let short: String = first_line.chars().take(60).collect();
        let short = if short.is_empty() {
            "the objective".to_owned()
        } else {
            short
        };

        let has_reviewer = employees.iter().any(|employee| {
            employee.availability == veyqo_core::Availability::Available
                && employee.roles.iter().any(|role| role == "reviewer")
        });

        let mut tasks = vec![PlanTask {
            key: "work".to_owned(),
            title: format!("Work: {short}"),
            description: format!("Complete this objective:\n\n{objective}"),
            acceptance_criteria: vec![
                "The objective is addressed".to_owned(),
                "The agent reports a clear result".to_owned(),
            ],
            required_capabilities: Vec::new(),
            depends_on: Vec::new(),
            priority: 1,
            requires_approval: false,
        }];

        tasks.push(PlanTask {
            key: "review".to_owned(),
            title: format!("Review: {short}"),
            description: format!(
                "Review the work against this objective and report gaps:\n\n{objective}"
            ),
            acceptance_criteria: vec!["The result is reviewed against the objective".to_owned()],
            required_capabilities: if has_reviewer {
                vec!["reviewer".to_owned()]
            } else {
                Vec::new()
            },
            depends_on: vec!["work".to_owned()],
            priority: 0,
            requires_approval: false,
        });

        Plan {
            summary: format!("Deterministic two-step plan from {}", self.boss_name),
            tasks,
        }
    }
}

fn build_prompt(objective: &str, employees: &[Employee]) -> String {
    let mut prompt = format!("Objective:\n{objective}\n\nAvailable employees:\n");
    if employees.is_empty() {
        prompt.push_str("- none\n");
    }
    for employee in employees {
        let state = match employee.availability {
            veyqo_core::Availability::Available => "enabled",
            veyqo_core::Availability::Disabled => "disabled",
            veyqo_core::Availability::Busy => "busy",
            veyqo_core::Availability::Unhealthy => "unhealthy",
        };
        prompt.push_str(&format!(
            "- {}: role={}, capabilities={}, agent={} ({state})\n",
            employee.id,
            employee.roles.join(", "),
            employee.capabilities.join(", "),
            employee.adapter
        ));
    }
    prompt
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn deterministic_plan_uses_reviewer_when_present() {
        let config = Config::default();
        let planner = BossPlanner::from_config(&config).expect("planner");
        assert!(planner.is_deterministic());

        let employees = vec![Employee::new(
            "reviewer",
            "fake",
            vec!["reviewer".to_owned()],
            vec!["reviewer".to_owned()],
        )];
        let plan = planner
            .plan("Build an auth system", &employees)
            .await
            .expect("plan");
        assert_eq!(plan.tasks.len(), 2);
        assert_eq!(plan.tasks[1].depends_on, vec!["work"]);
        assert_eq!(plan.tasks[1].required_capabilities, vec!["reviewer"]);
    }

    #[tokio::test]
    async fn model_provider_plan_is_parsed() {
        let text = r#"
[boss]
provider = "fake"
model = "fake-model"
"#;
        let config = Config::from_toml_str(text).expect("config");
        let planner = BossPlanner::from_config(&config).expect("planner");
        assert!(!planner.is_deterministic());
        let plan = planner
            .plan("Build an auth system", &[])
            .await
            .expect("plan");
        assert_eq!(plan.summary, "Fake model plan");
        assert_eq!(plan.tasks[0].key, "work");
    }
}
