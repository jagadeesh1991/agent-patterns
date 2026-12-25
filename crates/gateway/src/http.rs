//! `POST /v1/messages`, in the format of the Claude API, so that its SDKs work unchanged.

use std::collections::HashMap;
use std::sync::Arc;

use anthropic::types::messages::MessageCreateParams;
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use guardrails::Vault;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::budget::{Budget, NanoUsd, USD};
use crate::route::{Refusal, Router};
use crate::upstream::Upstream;

/// Only a hash of each key is stored, so the configuration holds no secret.
pub fn hash(key: &str) -> String {
    Sha256::digest(key)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub struct Gateway<U> {
    pub router: Router<U>,
    /// By the hash of the key.
    pub teams: HashMap<String, Team>,
}

pub struct Team {
    pub budget: Budget,
    /// Hides secrets and personal data from the API.
    pub hide: bool,
}

pub fn app<U: Upstream + 'static>(gateway: Gateway<U>) -> axum::Router {
    axum::Router::new()
        .route("/v1/messages", post(messages::<U>))
        .route("/budget", get(budget::<U>))
        .with_state(Arc::new(gateway))
}

impl<U> Gateway<U> {
    fn team(&self, headers: &HeaderMap) -> Option<&Team> {
        let text = |name: &str| headers.get(name)?.to_str().ok();
        let key = text("x-api-key").or_else(|| text("authorization")?.strip_prefix("Bearer "))?;
        self.teams.get(&hash(key))
    }
}

async fn messages<U: Upstream + 'static>(
    State(gateway): State<Arc<Gateway<U>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(Team { budget, hide }) = gateway.team(&headers) else {
        return no_key();
    };
    let invalid = |message: &str| error(StatusCode::BAD_REQUEST, "invalid_request_error", message);
    let Ok(mut body) = serde_json::from_slice::<Value>(&body) else {
        return invalid("The body is not valid JSON");
    };
    if body["stream"] == true {
        return invalid("This gateway doesn't stream. Send the request without `stream`");
    }
    // Beta features can change the price.
    if headers.contains_key("anthropic-beta") {
        return invalid("This gateway doesn't pass on beta features. Remove `anthropic-beta`");
    }
    let mut vault = Vault::default();
    if *hide {
        vault.hide_request(&mut body);
    }
    let params: MessageCreateParams = match serde_json::from_value(body) {
        Ok(params) => params,
        Err(problem) => return invalid(&problem.to_string()),
    };
    match gateway.router.send(budget, &params).await {
        Ok(answer) => {
            let headers = [
                ("x-gateway-model", answer.model),
                ("x-gateway-tries", answer.tries.to_string()),
                ("x-gateway-cost-usd", usd(answer.cost)),
            ];
            let hidden = [("x-gateway-hidden", vault.len().to_string())];
            if vault.is_empty() {
                return (headers, hidden, Json(answer.message)).into_response();
            }
            match serde_json::to_value(&answer.message) {
                Ok(mut message) => {
                    vault.restore_answer(&mut message);
                    (headers, hidden, Json(message)).into_response()
                }
                Err(_) => error(StatusCode::BAD_GATEWAY, "api_error", "Unreadable answer"),
            }
        }
        Err(refusal) => {
            let message = refusal.to_string();
            match refusal {
                Refusal::OverBudget(_) => {
                    error(StatusCode::PAYMENT_REQUIRED, "billing_error", &message)
                }
                Refusal::NoBound(_) => invalid(&message),
                // The key of the gateway is wrong, not the key of the client.
                Refusal::Rejected {
                    status: 401 | 403, ..
                } => error(StatusCode::BAD_GATEWAY, "api_error", &message),
                Refusal::Rejected { status, kind, .. } => error(
                    StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST),
                    &kind,
                    &message,
                ),
                Refusal::Unavailable { .. } => {
                    error(StatusCode::SERVICE_UNAVAILABLE, "api_error", &message)
                }
            }
        }
    }
}

async fn budget<U: Upstream + 'static>(
    State(gateway): State<Arc<Gateway<U>>>,
    headers: HeaderMap,
) -> Response {
    let Some(Team { budget, .. }) = gateway.team(&headers) else {
        return no_key();
    };
    let balance = budget.balance();
    Json(json!({
        "limit_usd": usd(balance.limit), "spent_usd": usd(balance.spent), "reserved_usd": usd(balance.reserved),
    }))
    .into_response()
}

fn no_key() -> Response {
    error(
        StatusCode::UNAUTHORIZED,
        "authentication_error",
        "Unknown gateway key",
    )
}

/// `x-should-retry: false` keeps the client's SDK from repeating what the gateway has already repeated.
fn error(status: StatusCode, kind: &str, message: &str) -> Response {
    let body = json!({"type": "error", "error": {"type": kind, "message": message}});
    (status, [("x-should-retry", "false")], Json(body)).into_response()
}

fn usd(amount: NanoUsd) -> String {
    format!("{}.{:09}", amount / USD, amount % USD)
}
