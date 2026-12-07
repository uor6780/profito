//! profito-typesafe: tiny client for the Typesafe (Jev) API.
//! One endpoint matters: `POST /v1/systemone` (typed questions about a `state`) plus `GET /v1/models`.
//! Docs: https://docs.typesafe.ai/llms.txt · Schema: https://api.typesafe.ai/openapi.json
//!
//! The API key is read from an environment variable, held in a type whose `Debug` never prints it,
//! and is only ever sent as the `Authorization` header. It is never logged.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no API key: set the {0} environment variable")]
    NoKey(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("Typesafe answered HTTP {0}: {1}")]
    Http(u16, String),
    #[error("unexpected response: {0}")]
    Decode(String),
}

/// An API key that cannot be printed by accident.
#[derive(Clone)]
pub struct Secret(String);
impl Secret {
    pub fn new(s: impl Into<String>) -> Self {
        Secret(s.into())
    }
    fn expose(&self) -> &str {
        &self.0
    }
}
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}
impl std::fmt::Display for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

/// One typed question. Serialises exactly as the API expects (`{"type":"noul","instructions":...}`).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Question {
    /// Yes/no: answer is the probability of "yes".
    Noul { instructions: String },
    /// Pick one of the named options.
    Choice { instructions: String, criteria: BTreeMap<String, String> },
    /// Rate on a scale; `criteria[i]` describes the value `i`.
    Score { instructions: String, criteria: Vec<String> },
}
impl Question {
    pub fn yes_no(instructions: impl Into<String>) -> Self {
        Question::Noul { instructions: instructions.into() }
    }
    pub fn score(instructions: impl Into<String>, levels: &[&str]) -> Self {
        Question::Score { instructions: instructions.into(), criteria: levels.iter().map(|s| s.to_string()).collect() }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemOneRequest {
    pub model: String,
    pub state: Value,
    pub questions: BTreeMap<String, Question>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Answer {
    Noul { noul: f64 },
    Choice { choice: String, confidence: Option<f64>, #[serde(default)] probabilities: BTreeMap<String, f64> },
    Score { score: f64, confidence: Option<f64>, #[serde(default)] probabilities: BTreeMap<String, f64> },
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct SystemOneResponse {
    pub model: String,
    pub answers: BTreeMap<String, Answer>,
    #[serde(default)]
    pub usage: Usage,
}
impl SystemOneResponse {
    pub fn yes_prob(&self, name: &str) -> Option<f64> {
        match self.answers.get(name)? {
            Answer::Noul { noul } => Some(*noul),
            _ => None,
        }
    }
    pub fn score(&self, name: &str) -> Option<f64> {
        match self.answers.get(name)? {
            Answer::Score { score, .. } => Some(*score),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    key: Secret,
}
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("base", &self.base).field("key", &self.key).finish()
    }
}

impl Client {
    pub fn new(base_url: &str, key: Secret, timeout: Duration) -> Result<Self, Error> {
        let http = reqwest::Client::builder().timeout(timeout).user_agent("profito/0.1").build().map_err(|e| Error::Network(e.to_string()))?;
        Ok(Self { http, base: base_url.trim_end_matches('/').to_string(), key })
    }
    /// Reads the key from `env_var`. Returns `Error::NoKey` when unset or empty.
    pub fn from_env(base_url: &str, env_var: &str, timeout: Duration) -> Result<Self, Error> {
        match std::env::var(env_var) {
            Ok(k) if !k.trim().is_empty() => Self::new(base_url, Secret::new(k.trim()), timeout),
            _ => Err(Error::NoKey(env_var.to_string())),
        }
    }

    async fn send(&self, rb: reqwest::RequestBuilder) -> Result<Value, Error> {
        let resp = rb.bearer_auth(self.key.expose()).send().await.map_err(|e| Error::Network(e.without_url().to_string()))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| Error::Network(e.without_url().to_string()))?;
        if !status.is_success() {
            let short: String = text.chars().take(200).collect();
            return Err(Error::Http(status.as_u16(), short));
        }
        serde_json::from_str(&text).map_err(|e| Error::Decode(e.to_string()))
    }

    /// `GET /v1/models` — also the cheapest way to check that the key works.
    pub async fn models(&self) -> Result<Value, Error> {
        self.send(self.http.get(format!("{}/v1/models", self.base))).await
    }

    /// `POST /v1/systemone`.
    pub async fn system_one(&self, req: &SystemOneRequest) -> Result<SystemOneResponse, Error> {
        let v = self.send(self.http.post(format!("{}/v1/systemone", self.base)).json(req)).await?;
        serde_json::from_value(v).map_err(|e| Error::Decode(e.to_string()))
    }

    /// Convenience for a single yes/no question; returns the probability of yes.
    pub async fn ask_yes_no(&self, model: &str, state: Value, instructions: &str) -> Result<f64, Error> {
        let req = SystemOneRequest { model: model.into(), state, questions: BTreeMap::from([("q".to_string(), Question::yes_no(instructions))]) };
        self.system_one(&req).await?.yes_prob("q").ok_or_else(|| Error::Decode("no noul answer".into()))
    }
}

/// Builds a request body used in docs/tests.
pub fn example_request() -> SystemOneRequest {
    SystemOneRequest { model: "jev-latest".into(), state: json!("hello"), questions: BTreeMap::from([("rug".to_string(), Question::yes_no("Is this a scam?"))]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_never_prints() {
        let s = Secret::new("sk-very-secret");
        assert!(!format!("{s:?}{s}").contains("secret"));
        let c = Client::new("https://api.typesafe.ai/", s, Duration::from_secs(1)).unwrap();
        let dbg = format!("{c:?}");
        assert!(!dbg.contains("secret"), "{dbg}");
        assert!(dbg.contains("https://api.typesafe.ai"));
    }

    #[test]
    fn missing_key_is_a_clear_error() {
        let e = Client::from_env("https://x", "PROFITO_TEST_KEY_THAT_DOES_NOT_EXIST", Duration::from_secs(1)).unwrap_err();
        assert!(matches!(e, Error::NoKey(ref n) if n == "PROFITO_TEST_KEY_THAT_DOES_NOT_EXIST"));
    }

    #[test]
    fn request_serialises_like_the_openapi_examples() {
        let mut req = example_request();
        req.questions.insert("momentum".into(), Question::score("How strong is the momentum?", &["Fading", "Flat", "Strong"]));
        let v = serde_json::to_value(&req).unwrap();
        assert_eq!(v["model"], "jev-latest");
        assert_eq!(v["questions"]["rug"], json!({"type": "noul", "instructions": "Is this a scam?"}));
        assert_eq!(v["questions"]["momentum"]["type"], "score");
        assert_eq!(v["questions"]["momentum"]["criteria"], json!(["Fading", "Flat", "Strong"]));
    }

    #[test]
    fn parses_documented_responses() {
        let r: SystemOneResponse = serde_json::from_value(json!({
            "model": "jev-latest",
            "answers": {
                "billing": {"type": "noul", "noul": 0.98},
                "tone": {"type": "choice", "choice": "calm", "confidence": 0.7, "probabilities": {"angry": 0.15, "calm": 0.8, "excited": 0.05}},
                "urgency": {"type": "score", "score": 1.7, "confidence": 0.55, "legend": {"0": "Can wait"}, "probabilities": {"0": 0.1, "1": 0.1, "2": 0.8}},
                "future": {"type": "somethingnew", "x": 1}
            },
            "usage": {"input_tokens": 120, "output_tokens": 12}
        })).unwrap();
        assert_eq!(r.yes_prob("billing"), Some(0.98));
        assert_eq!(r.score("urgency"), Some(1.7));
        assert_eq!(r.usage.input_tokens, 120);
        assert_eq!(r.answers["future"], Answer::Other);
        assert_eq!(r.yes_prob("urgency"), None);
    }
}
