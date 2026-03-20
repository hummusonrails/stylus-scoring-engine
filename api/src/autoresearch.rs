use crate::chain::ContractClient;
use crate::db::{Db, Experiment};
use crate::scoring;
use shared::{CorrelationPair, Direction, Entity, Rule, ScoringRequest};
use serde::{Deserialize, Serialize};

// strategy.md is at the workspace root; path is relative to this source file
const STRATEGY: &str = include_str!("../../strategy.md");

#[derive(Debug, Deserialize)]
pub struct ResearchRequest {
    pub test_entities: Vec<Entity>,
    pub correlations: Vec<CorrelationPair>,
    #[serde(default = "default_iterations")]
    pub iterations: u32,
    /// "claude" (default) or "gemini"
    #[serde(default = "default_provider")]
    pub provider: String,
}

fn default_iterations() -> u32 {
    5
}
fn default_provider() -> String {
    "claude".to_string()
}

fn calculate_metric(entities: &[Entity], rules: &[Rule], correlations: &[CorrelationPair]) -> f64 {
    if entities.is_empty() {
        return 0.0;
    }
    let scores: Vec<f64> = entities
        .iter()
        .map(|entity| {
            let req = ScoringRequest {
                entity: entity.clone(),
                rules: rules.to_vec(),
                correlations: correlations.to_vec(),
                iterations: 10,
            };
            scoring::evaluate(&req).score as f64
        })
        .collect();
    let n = scores.len() as f64;
    let mean = scores.iter().sum::<f64>() / n;
    let variance = scores.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / n;
    variance.sqrt()
}

fn extract_factor_names(entities: &[Entity]) -> Vec<String> {
    let mut names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for entity in entities {
        for key in entity.factors.keys() {
            names.insert(key.clone());
        }
    }
    names.into_iter().collect()
}

// ── Shared DTO ────────────────────────────────────────────────────────────────

// LLM returns direction as string; shared::Direction is an enum
#[derive(Deserialize)]
struct RuleDto {
    factor_name: String,
    weight: i64,
    threshold: i64,
    direction: String,
    penalty_or_bonus: i64,
}

impl From<RuleDto> for Rule {
    fn from(r: RuleDto) -> Self {
        Rule {
            factor_name: r.factor_name,
            weight: r.weight,
            threshold: r.threshold,
            direction: if r.direction == "Above" {
                Direction::Above
            } else {
                Direction::Below
            },
            penalty_or_bonus: r.penalty_or_bonus,
        }
    }
}

fn build_prompt(rules: &[Rule], metric: f64, factor_names: &[String]) -> eyre::Result<String> {
    let rules_json = serde_json::to_string_pretty(rules)?;
    let factors_list = factor_names.join(", ");
    Ok(format!(
        "## Strategy\n{STRATEGY}\n\n## Available Factor Names\n{factors_list}\n\n## Current Rules (JSON)\n{rules_json}\n\n## Current Metric (tier_spread)\n{metric:.4}\n\n## Task\nPropose an improved set of rules that will increase tier_spread.\nReturn ONLY a valid JSON array of Rule objects. No prose, no markdown, no code fences."
    ))
}

fn parse_rules_from_text(text: &str) -> eyre::Result<Vec<Rule>> {
    let dtos: Vec<RuleDto> = serde_json::from_str(text.trim())
        .map_err(|e| eyre::eyre!("parse error: {e}\nRaw: {text}"))?;
    Ok(dtos.into_iter().map(Rule::from).collect())
}

// ── Claude (Anthropic) ────────────────────────────────────────────────────────

#[derive(Serialize)]
struct ClaudeMessage {
    role: &'static str,
    content: String,
}

#[derive(Serialize)]
struct ClaudeRequest {
    model: &'static str,
    max_tokens: u32,
    messages: Vec<ClaudeMessage>,
}

#[derive(Deserialize)]
struct ClaudeContent {
    text: String,
}

#[derive(Deserialize)]
struct ClaudeResponse {
    content: Vec<ClaudeContent>,
}

async fn ask_claude(
    api_key: &str,
    rules: &[Rule],
    metric: f64,
    factor_names: &[String],
) -> eyre::Result<Vec<Rule>> {
    let prompt = build_prompt(rules, metric, factor_names)?;
    let body = ClaudeRequest {
        model: "claude-sonnet-4-6",
        max_tokens: 1024,
        messages: vec![ClaudeMessage {
            role: "user",
            content: prompt,
        }],
    };
    let resp = reqwest::Client::new()
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json::<ClaudeResponse>()
        .await?;
    let text = resp
        .content
        .into_iter()
        .next()
        .ok_or_else(|| eyre::eyre!("empty Claude response"))?
        .text;
    parse_rules_from_text(&text)
}

// ── Gemini (Google) ───────────────────────────────────────────────────────────

#[derive(Serialize)]
struct GeminiPart {
    text: String,
}

#[derive(Serialize)]
struct GeminiContent {
    parts: Vec<GeminiPart>,
}

#[derive(Serialize)]
struct GeminiRequest {
    contents: Vec<GeminiContent>,
}

#[derive(Deserialize)]
struct GeminiRespPart {
    text: String,
}

#[derive(Deserialize)]
struct GeminiRespContent {
    parts: Vec<GeminiRespPart>,
}

#[derive(Deserialize)]
struct GeminiCandidate {
    content: GeminiRespContent,
}

#[derive(Deserialize)]
struct GeminiResponse {
    candidates: Vec<GeminiCandidate>,
}

async fn ask_gemini(
    api_key: &str,
    rules: &[Rule],
    metric: f64,
    factor_names: &[String],
) -> eyre::Result<Vec<Rule>> {
    let prompt = build_prompt(rules, metric, factor_names)?;
    let body = GeminiRequest {
        contents: vec![GeminiContent {
            parts: vec![GeminiPart { text: prompt }],
        }],
    };
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:generateContent?key={api_key}"
    );
    let resp = reqwest::Client::new()
        .post(&url)
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json::<GeminiResponse>()
        .await?;
    let text = resp
        .candidates
        .into_iter()
        .next()
        .and_then(|c| c.content.parts.into_iter().next())
        .ok_or_else(|| eyre::eyre!("empty Gemini response"))?
        .text;
    parse_rules_from_text(&text)
}

// ── Dispatcher ────────────────────────────────────────────────────────────────

async fn ask_llm(
    provider: &str,
    api_key: &str,
    rules: &[Rule],
    metric: f64,
    factor_names: &[String],
) -> eyre::Result<Vec<Rule>> {
    match provider {
        "gemini" => ask_gemini(api_key, rules, metric, factor_names).await,
        _ => ask_claude(api_key, rules, metric, factor_names).await,
    }
}

pub async fn run(
    request: &ResearchRequest,
    db: &Db,
    contract: &ContractClient,
    api_key: &str,
) -> eyre::Result<Vec<Experiment>> {
    let mut experiments = Vec::new();
    let factor_names = extract_factor_names(&request.test_entities);

    let mut current_rules = db
        .list_rules()
        .map_err(|e| eyre::eyre!("db error: {e}"))?;
    if current_rules.is_empty() {
        return Err(eyre::eyre!(
            "no rules in DB; seed rules via POST /rules before running research"
        ));
    }
    let mut current_metric =
        calculate_metric(&request.test_entities, &current_rules, &request.correlations);

    for i in 0..request.iterations {
        tracing::info!(
            "research {}/{} [{}], tier_spread={:.4}",
            i + 1,
            request.iterations,
            request.provider,
            current_metric
        );

        let proposed = match ask_llm(
            &request.provider,
            api_key,
            &current_rules,
            current_metric,
            &factor_names,
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("llm error on iteration {}: {e}", i + 1);
                let id = db
                    .insert_experiment(current_metric, current_metric, "error", &format!("{e}"))
                    .map_err(|e| eyre::eyre!("db error: {e}"))?;
                experiments.push(
                    db.list_experiments()
                        .map_err(|e| eyre::eyre!("{e}"))?
                        .into_iter()
                        .find(|x| x.id == id)
                        .unwrap(),
                );
                continue;
            }
        };

        let new_metric =
            calculate_metric(&request.test_entities, &proposed, &request.correlations);
        let (status, description) = if new_metric > current_metric {
            (
                "kept",
                format!(
                    "tier_spread {current_metric:.4} → {new_metric:.4} ({} rules)",
                    proposed.len()
                ),
            )
        } else {
            (
                "discarded",
                format!("proposed {new_metric:.4} <= current {current_metric:.4}"),
            )
        };

        if status == "kept" {
            db.replace_rules(&proposed)
                .map_err(|e| eyre::eyre!("db error: {e}"))?;
            current_rules = proposed;
            current_metric = new_metric;
        }

        let id = db
            .insert_experiment(new_metric, current_metric, status, &description)
            .map_err(|e| eyre::eyre!("db error: {e}"))?;
        experiments.push(
            db.list_experiments()
                .map_err(|e| eyre::eyre!("{e}"))?
                .into_iter()
                .find(|x| x.id == id)
                .unwrap(),
        );
    }

    // Onchain verification via Stylus (non-fatal)
    if let Some(entity) = request.test_entities.first() {
        let req = ScoringRequest {
            entity: entity.clone(),
            rules: current_rules.clone(),
            correlations: request.correlations.clone(),
            iterations: 10,
        };
        match contract.evaluate(&req).await {
            Ok(resp) => {
                let desc = format!(
                    "onchain: score={}, tier={}, gas={}, final tier_spread={:.4}",
                    resp.score, resp.tier, resp.gas_used, current_metric
                );
                let id = db
                    .insert_experiment(current_metric, current_metric, "verified", &desc)
                    .map_err(|e| eyre::eyre!("db error: {e}"))?;
                experiments.push(
                    db.list_experiments()
                        .map_err(|e| eyre::eyre!("{e}"))?
                        .into_iter()
                        .find(|x| x.id == id)
                        .unwrap(),
                );
            }
            Err(e) => tracing::warn!("onchain verification skipped: {e}"),
        }
    }

    Ok(experiments)
}
