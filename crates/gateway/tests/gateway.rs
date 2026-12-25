//! The whole gateway, with a mock in place of the API. Time is virtual, so waiting costs nothing.

use std::collections::HashMap;
use std::time::Duration;

use anthropic::ClientBuilder;
use anthropic::transport::mock::MockHttpClient;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, Response};
use gateway::budget::{Balance, Budget, USD};
use gateway::http::{Gateway, Team, app, hash};
use gateway::route::{Policy, Router};
use serde_json::{Value, json};
use tokio::time::Instant;
use tower::ServiceExt;

const OPUS: &str = "claude-opus-5-6";
const SONNET: &str = "claude-sonnet-5-6";

struct Test {
    api: MockHttpClient,
    app: axum::Router,
    budget: Budget,
}

fn start(limit: u64, policy: Policy) -> Test {
    let api = MockHttpClient::new();
    let client = ClientBuilder::new()
        .api_key("secret-of-the-gateway")
        .http_client(api.clone())
        .max_retries(0);
    let budget = Budget::new(limit);
    let router = Router::new(
        client.build().unwrap(),
        [vec![OPUS.into(), SONNET.into()]],
        policy,
    );
    let teams = HashMap::from([true, false].map(|hide| {
        let key = if hide { "careful-key" } else { "team-key" };
        let budget = budget.clone();
        (hash(key), Team { budget, hide })
    }));
    Test {
        api,
        app: app(Gateway { router, teams }),
        budget,
    }
}

fn reply(model: &str) -> String {
    json!({"id": "msg_1", "type": "message", "role": "assistant", "model": model, "stop_reason": "end_turn",
        "stop_sequence": null, "content": [{"type": "text", "text": "Hi"}],
        "usage": {"input_tokens": 100, "output_tokens": 50}})
    .to_string()
}

fn failure(kind: &str) -> String {
    json!({"type": "error", "error": {"type": kind, "message": "No"}}).to_string()
}

fn hello() -> Value {
    json!({"model": OPUS, "max_tokens": 1000, "messages": [{"role": "user", "content": "Hello"}]})
}

impl Test {
    async fn send(&self, key: &str, body: Value) -> (u16, HeaderMap, Value) {
        let request = Request::post("/v1/messages")
            .header("x-api-key", key)
            .body(Body::from(body.to_string()));
        let response: Response<Body> = self.app.clone().oneshot(request.unwrap()).await.unwrap();
        let (head, body) = response.into_parts();
        let body = to_bytes(body, 1 << 20).await.unwrap();
        (
            head.status.as_u16(),
            head.headers,
            serde_json::from_slice(&body).unwrap(),
        )
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_is_passed_on_and_paid() {
    let test = start(USD, Policy::default());
    test.api.push_json(200, reply(OPUS));
    let (status, headers, body) = test.send("team-key", hello()).await;
    assert_eq!((status, &body["content"][0]["text"]), (200, &json!("Hi")));
    // 100 tokens at $4 and 50 at $20 per million.
    assert_eq!(headers["x-gateway-cost-usd"], "0.001400000");
    assert_eq!(
        test.budget.balance(),
        Balance {
            limit: USD,
            spent: 1_400_000,
            reserved: 0
        }
    );
    let sent = test.api.last_request();
    assert_eq!(
        sent.headers["authorization"],
        "Bearer secret-of-the-gateway"
    );
}

#[tokio::test(start_paused = true)]
async fn an_unknown_key_reaches_nothing() {
    let test = start(USD, Policy::default());
    assert_eq!(test.send("wrong", hello()).await.0, 401);
    assert!(test.api.requests().is_empty());
}

#[tokio::test(start_paused = true)]
async fn another_model_answers_when_the_first_is_down() {
    let test = start(USD, Policy::default());
    for _ in 0..3 {
        test.api.push_json(529, failure("overloaded_error"));
    }
    test.api.push_json(200, reply(SONNET));
    let (status, headers, _) = test.send("team-key", hello()).await;
    assert_eq!(status, 200);
    assert_eq!(
        (&headers["x-gateway-model"], &headers["x-gateway-tries"]),
        (&SONNET.parse().unwrap(), &"4".parse().unwrap())
    );
    assert_eq!(test.api.last_request().json()["model"], SONNET);
    // Errors cost nothing, and the answer costs the price of the model that gave it.
    assert_eq!(test.budget.balance().spent, 700_000);
}

#[tokio::test(start_paused = true)]
async fn a_wrong_request_is_not_repeated() {
    let test = start(USD, Policy::default());
    test.api.push_json(400, failure("invalid_request_error"));
    let (status, headers, body) = test.send("team-key", hello()).await;
    assert_eq!(
        (status, &body["error"]["type"]),
        (400, &json!("invalid_request_error"))
    );
    assert_eq!(headers["x-should-retry"], "false");
    assert_eq!(
        (test.api.requests().len(), test.budget.balance().spent),
        (1, 0)
    );
}

#[tokio::test(start_paused = true)]
async fn the_wrong_key_of_the_gateway_is_not_blamed_on_the_client() {
    let test = start(USD, Policy::default());
    test.api.push_json(401, failure("authentication_error"));
    assert_eq!(test.send("team-key", hello()).await.0, 502);
}

#[tokio::test(start_paused = true)]
async fn it_waits_as_long_as_the_api_asks() {
    let test = start(USD, Policy::default());
    let limited = Response::builder().status(429).header("retry-after", "7");
    test.api
        .push_response(limited.body(failure("rate_limit_error")).unwrap());
    test.api.push_json(200, reply(OPUS));
    let begin = Instant::now();
    assert_eq!(test.send("team-key", hello()).await.0, 200);
    assert!(begin.elapsed() >= Duration::from_secs(7));
}

#[tokio::test(start_paused = true)]
async fn it_does_not_wait_a_minute_when_another_model_is_free() {
    let test = start(USD, Policy::default());
    let limited = Response::builder().status(429).header("retry-after", "60");
    test.api
        .push_response(limited.body(failure("rate_limit_error")).unwrap());
    test.api.push_json(200, reply(SONNET));
    let begin = Instant::now();
    assert_eq!(
        test.send("team-key", hello()).await.1["x-gateway-model"],
        SONNET
    );
    assert!(begin.elapsed() < Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn a_try_without_an_answer_counts_as_spent() {
    let policy = Policy {
        tries: 1,
        fallback: false,
        ..Policy::default()
    };
    let test = start(USD, policy);
    test.api.push_stall();
    assert_eq!(test.send("team-key", hello()).await.0, 503);
    let Balance {
        spent, reserved, ..
    } = test.budget.balance();
    assert!(spent > 1000 * 20_000 && reserved == 0);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_hangs_up_leaves_no_money_set_aside() {
    let test = start(USD, Policy::default());
    test.api.push_stall();
    let hung_up =
        tokio::time::timeout(Duration::from_secs(1), test.send("team-key", hello())).await;
    assert!(hung_up.is_err());
    let Balance {
        spent, reserved, ..
    } = test.budget.balance();
    assert!(spent > 0 && reserved == 0);
}

#[tokio::test(start_paused = true)]
async fn an_empty_budget_stops_the_call_before_it_is_sent() {
    let test = start(USD / 100, Policy::default());
    let (status, _, body) = test.send("team-key", hello()).await;
    assert_eq!(
        (status, &body["error"]["type"]),
        (402, &json!("billing_error"))
    );
    assert!(test.api.requests().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_broken_model_is_left_alone_and_then_tested_again() {
    let policy = Policy {
        tries: 1,
        failures_to_pause: 2,
        ..Policy::default()
    };
    let test = start(USD, policy);
    for _ in 0..2 {
        test.api.push_json(500, failure("api_error"));
        test.api.push_json(200, reply(SONNET));
        test.send("team-key", hello()).await;
    }
    test.api.push_json(200, reply(SONNET));
    assert_eq!(
        test.send("team-key", hello()).await.1["x-gateway-tries"],
        "1"
    );
    tokio::time::advance(policy.pause).await;
    test.api.push_json(200, reply(OPUS));
    assert_eq!(
        test.send("team-key", hello()).await.1["x-gateway-model"],
        OPUS
    );
}

/// Errors come at once and answers take seconds. A version that counted failures in a row failed here.
#[tokio::test(start_paused = true)]
async fn a_few_quick_errors_do_not_pause_a_busy_model() {
    let test = start(
        100 * USD,
        Policy {
            tries: 1,
            failures_to_pause: 2,
            ..Policy::default()
        },
    );
    let mut waiting = tokio::task::JoinSet::new();
    for _ in 0..10 {
        test.api.push_stall();
        let request = Request::post("/v1/messages").header("x-api-key", "team-key");
        waiting.spawn(
            test.app
                .clone()
                .oneshot(request.body(Body::from(hello().to_string())).unwrap()),
        );
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    for _ in 0..3 {
        test.api.push_json(529, failure("overloaded_error"));
        test.api.push_json(200, reply(SONNET));
        assert_eq!(
            test.send("team-key", hello()).await.1["x-gateway-tries"],
            "2"
        );
    }
    test.api.push_json(200, reply(OPUS));
    assert_eq!(
        test.send("team-key", hello()).await.1["x-gateway-model"],
        OPUS
    );
}

#[tokio::test(start_paused = true)]
async fn what_the_gateway_cannot_do_is_refused_and_not_ignored() {
    let test = start(USD, Policy::default());
    for (field, value) in [
        ("stream", json!(true)),
        ("speed", json!("fast")),
        ("model", json!("claude-unknown")),
    ] {
        let mut body = hello();
        body[field] = value;
        assert_eq!(test.send("team-key", body).await.0, 400, "{field}");
    }
    assert!(test.api.requests().is_empty());
}

#[test]
fn the_example_configuration_has_the_right_hash() {
    assert!(include_str!("../example.toml").contains(&hash("demo-key")));
}

#[tokio::test(start_paused = true)]
async fn private_data_stays_here_and_comes_back_in_the_answer() {
    let test = start(USD, Policy::default());
    let answer = reply(OPUS).replace("Hi", "I wrote to [EMAIL_1], not to [SECRET_1]");
    test.api.push_json(200, answer.clone());
    test.api.push_json(200, answer);
    let mut body = hello();
    body["messages"][0]["content"] = "Write to ana@example.com, password: Tr0ub4dor&3".into();

    let (status, headers, message) = test.send("careful-key", body.clone()).await;
    assert_eq!(
        (status, &headers["x-gateway-hidden"]),
        (200, &"2".parse().unwrap())
    );
    assert_eq!(
        message["content"][0]["text"],
        "I wrote to ana@example.com, not to [SECRET_1]"
    );
    test.send("team-key", body).await;

    let sent: Vec<_> = test
        .api
        .requests()
        .iter()
        .map(|request| request.json().to_string())
        .collect();
    assert!(
        sent[0].contains("Write to [EMAIL_1], password: [SECRET_1]"),
        "{}",
        sent[0]
    );
    assert!(
        sent[1].contains("ana@example.com"),
        "it is off for this team"
    );
}
