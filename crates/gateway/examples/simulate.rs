//! Measures the gateway against an API that fails on purpose. Time is virtual, and nothing is sent.
//!
//! `cargo run -p gateway --example simulate`

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use anthropic::types::messages::{Message, MessageCreateParams, MessageParam};
use gateway::budget::{Budget, USD};
use gateway::price;
use gateway::route::{Policy, Refusal, Router};
use gateway::upstream::{Failure, Upstream};
use serde_json::json;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep};

const FIRST: &str = "claude-opus-5-6";
const SECOND: &str = "claude-opus-5-5";
const SEEDS: u64 = 10;
const REQUESTS: u32 = 6_000;
const PER_SECOND: u32 = 10;

#[derive(Clone, Copy)]
enum Fault {
    /// Nothing beyond the 2% of calls that fail in every scenario.
    None,
    /// The first model answers every call with an error, from minute 4 to 6.
    Errors,
    /// The first model never answers, from minute 4 to 6.
    Silence,
    /// The first model accepts 5 calls per second. 10 arrive.
    Limit,
    /// Both models answer with errors, from minute 4 to 5.
    Both,
}

struct FakeApi {
    fault: Fault,
    begin: Instant,
    random: Mutex<fastrand::Rng>,
    calls: Mutex<HashMap<String, u32>>,
    /// Calls accepted in each second, for the limit.
    accepted: Mutex<HashMap<u64, u32>>,
    reply: Message,
}

impl FakeApi {
    fn new(fault: Fault, seed: u64) -> Self {
        let reply = json!({"id": "msg", "type": "message", "role": "assistant", "model": FIRST,
            "stop_reason": "end_turn", "stop_sequence": null, "content": [],
            "usage": {"input_tokens": 2000, "output_tokens": 0}});
        Self {
            fault,
            begin: Instant::now(),
            random: Mutex::new(fastrand::Rng::with_seed(seed)),
            calls: Mutex::default(),
            accepted: Mutex::default(),
            reply: serde_json::from_value(reply).unwrap(),
        }
    }
}

impl Upstream for &FakeApi {
    async fn send(&self, params: &MessageCreateParams) -> Result<Message, Failure> {
        let model = params.model.to_string();
        *self.calls.lock().unwrap().entry(model.clone()).or_default() += 1;
        let (luck, speed, length) = {
            let mut random = self.random.lock().unwrap();
            (random.f64(), random.f64(), random.f64())
        };
        let now = self.begin.elapsed();
        let first = model == FIRST;
        let during = |from: u64, to: u64| (from * 60..to * 60).contains(&now.as_secs());
        let error = Err(Failure::Unavailable {
            status: 529,
            retry_after: None,
        });
        match self.fault {
            Fault::Errors if first && during(4, 6) => return error,
            Fault::Both if during(4, 5) => return error,
            Fault::Silence if first && during(4, 6) => std::future::pending().await,
            Fault::Limit if first => {
                let mut accepted = self.accepted.lock().unwrap();
                let this_second = accepted.entry(now.as_secs()).or_default();
                *this_second += 1;
                if *this_second > 5 {
                    let retry_after = Some(Duration::from_secs(1));
                    return Err(Failure::Unavailable {
                        status: 429,
                        retry_after,
                    });
                }
            }
            _ => {}
        }
        if luck < 0.02 {
            return error;
        }
        sleep(Duration::from_secs_f64(2.0 + 4.0 * speed)).await;
        let output = (params.max_tokens as f64 * (0.05 + 0.45 * length)) as i64;
        let mut reply = self.reply.clone();
        reply.usage.output_tokens = output;
        Ok(reply)
    }
}

fn request(characters: usize) -> MessageCreateParams {
    MessageCreateParams::new(FIRST, [MessageParam::user("a".repeat(characters))], 4_000)
}

struct Run {
    lost: f64,
    calls: f64,
    seconds: Vec<f64>,
}

async fn traffic(policy: Policy, fault: Fault, seed: u64) -> Run {
    fastrand::seed(seed);
    // Lives as long as the program, which is short.
    let api: &'static FakeApi = Box::leak(Box::new(FakeApi::new(fault, seed)));
    let router: &'static _ = Box::leak(Box::new(Router::new(
        api,
        [vec![FIRST.to_owned(), SECOND.to_owned()]],
        policy,
    )));
    let budget = Budget::new(1_000_000 * USD);
    let params = request(10); // The length has no effect here.
    let mut running = JoinSet::new();
    for _ in 0..REQUESTS {
        let (budget, params) = (budget.clone(), params.clone());
        running.spawn_local(async move {
            let begin = Instant::now();
            router
                .send(&budget, &params)
                .await
                .ok()
                .map(|_| begin.elapsed().as_secs_f64())
        });
        sleep(Duration::from_secs(1) / PER_SECOND).await;
    }
    let results = running.join_all().await;
    let seconds: Vec<f64> = results.into_iter().flatten().collect();
    let calls: u32 = api.calls.lock().unwrap().values().sum();
    let requests = f64::from(REQUESTS);
    Run {
        lost: 100.0 * (1.0 - seconds.len() as f64 / requests),
        calls: f64::from(calls) / requests,
        seconds,
    }
}

/// One run per seed, each on its own thread with its own clock.
fn runs<T: Send, F: Future<Output = T>>(run: impl Fn(u64) -> F + Sync) -> Vec<T> {
    let one = |seed| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build();
        tokio::task::LocalSet::new().block_on(&runtime.unwrap(), run(seed))
    };
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..SEEDS)
            .map(|seed| {
                scope.spawn({
                    let one = &one;
                    move || one(seed)
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect()
    })
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

fn spread(values: &[f64], unit: &str) -> String {
    let (low, high) = values.iter().fold((f64::MAX, f64::MIN), |(low, high), v| {
        (low.min(*v), high.max(*v))
    });
    format!("{:.2}{unit} ({low:.2}-{high:.2})", mean(values))
}

/// 100 programs send requests until the budget refuses one.
async fn spend(set_aside: bool, seed: u64) -> f64 {
    let api: &'static FakeApi = Box::leak(Box::new(FakeApi::new(Fault::None, seed)));
    let router: &'static _ = Box::leak(Box::new(Router::new(
        api,
        [vec![FIRST.to_owned()]],
        Policy::default(),
    )));
    let budget = Budget::new(LIMIT * USD);
    // The simple way: look at what is spent, call, and add the price afterwards.
    let simple = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut running = JoinSet::new();
    for _ in 0..100 {
        let (budget, simple, params) = (budget.clone(), simple.clone(), request(8_000)); // About 2,000 tokens.
        running.spawn_local(async move {
            loop {
                if set_aside {
                    match router.send(&budget, &params).await {
                        Ok(_) => {}
                        Err(Refusal::OverBudget(_)) => break,
                        Err(_) => sleep(Duration::from_secs(1)).await,
                    }
                } else {
                    if simple.get() >= LIMIT * USD {
                        break;
                    }
                    if let Ok(message) = (&api).send(&params).await {
                        simple.set(simple.get() + price::of(FIRST, &message.usage).unwrap());
                    }
                }
            }
        });
    }
    while running.join_next().await.is_some() {}
    let spent = if set_aside {
        budget.balance().spent
    } else {
        simple.get()
    };
    spent as f64 / USD as f64
}

const LIMIT: u64 = 20;

fn main() {
    let base = Policy {
        try_timeout: Duration::from_secs(20),
        deadline: Duration::from_secs(60),
        ..Policy::default()
    };
    let ways = [
        (
            "One try",
            Policy {
                tries: 1,
                fallback: false,
                failures_to_pause: 0,
                ..base
            },
        ),
        (
            "Retries",
            Policy {
                fallback: false,
                failures_to_pause: 0,
                ..base
            },
        ),
        (
            "Retries, second model",
            Policy {
                failures_to_pause: 0,
                ..base
            },
        ),
        ("All, with pause", base),
    ];
    let faults = [
        ("Normal day", Fault::None),
        ("Errors for 2 minutes", Fault::Errors),
        ("Silence for 2 minutes", Fault::Silence),
        ("Rate limit at half the traffic", Fault::Limit),
        ("Both models down for 1 minute", Fault::Both),
    ];
    println!("{REQUESTS} requests in 10 minutes, {SEEDS} runs. Lost: mean (lowest-highest run).");
    println!(
        "Calls: sent to the API per request. Seconds: until the answer, for requests that got one."
    );
    for (title, fault) in faults {
        println!(
            "\n{title:<32}{:>22}{:>8}{:>10}{:>11}",
            "lost", "calls", "median s", "slow 1% s"
        );
        for (name, policy) in ways {
            let runs = runs(|seed| traffic(policy, fault, seed));
            let lost = spread(&runs.iter().map(|run| run.lost).collect::<Vec<_>>(), "%");
            let calls = mean(&runs.iter().map(|run| run.calls).collect::<Vec<_>>());
            let mut seconds: Vec<f64> = runs.into_iter().flat_map(|run| run.seconds).collect();
            seconds.sort_by(f64::total_cmp);
            let at = |share: f64| seconds[(share * (seconds.len() - 1) as f64) as usize];
            println!(
                "  {name:<30}{lost:>22}{calls:>8.2}{:>10.1}{:>11.1}",
                at(0.5),
                at(0.99)
            );
        }
    }
    println!(
        "\nBudget of ${LIMIT}, 100 programs at once: dollars spent, mean (lowest-highest run)"
    );
    for (name, set_aside) in [
        ("Check, call, then count", false),
        ("Set aside first", true),
    ] {
        println!(
            "  {name:<30}{:>22}",
            spread(&runs(|seed| spend(set_aside, seed)), "")
        );
    }
}
