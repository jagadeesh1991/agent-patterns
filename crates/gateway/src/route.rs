//! Which model gets the next try, and when.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use anthropic::types::messages::{Message, MessageCreateParams};
use tokio::time::{Instant, sleep, timeout};

use crate::budget::{Budget, NanoUsd, OverBudget};
use crate::price::{self, NoBound};
use crate::upstream::{Failure, Upstream};

#[derive(Clone, Copy, Debug)]
pub struct Policy {
    /// Tries per model.
    pub tries: u32,
    /// Also try the other models of the route.
    pub fallback: bool,
    /// Leave a model alone for `pause` once this many tries failed within ten seconds, and at least half of
    /// those that were started. 0 switches it off.
    pub failures_to_pause: u32,
    pub pause: Duration,
    /// The longest wait before a retry doubles from `first_wait` up to `longest_wait`.
    pub first_wait: Duration,
    pub longest_wait: Duration,
    /// For one try, and for the whole request.
    pub try_timeout: Duration,
    pub deadline: Duration,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            tries: 3,
            fallback: true,
            failures_to_pause: 5,
            pause: Duration::from_secs(20),
            first_wait: Duration::from_millis(500),
            longest_wait: Duration::from_secs(8),
            try_timeout: Duration::from_secs(300),
            deadline: Duration::from_secs(600),
        }
    }
}

#[derive(Debug)]
pub struct Answer {
    pub message: Message,
    pub model: String,
    /// Tries that were sent, over all models.
    pub tries: u32,
    pub cost: NanoUsd,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error(transparent)]
    OverBudget(#[from] OverBudget),
    #[error(transparent)]
    NoBound(#[from] NoBound),
    #[error("{message}")]
    Rejected {
        status: u16,
        kind: String,
        message: String,
    },
    #[error("no model could answer after {tries} tries")]
    Unavailable { tries: u32 },
}

const WINDOW: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Default)]
struct Health {
    /// Tries started and failed since `since`.
    ///
    /// Counting failures in a row would be wrong: an error comes at once and an answer takes seconds, so when
    /// many calls start together, the first results of a healthy model can all be errors.
    tries: u32,
    failures: u32,
    since: Option<Instant>,
    paused_until: Option<Instant>,
}

pub struct Router<U> {
    upstream: U,
    /// For each model that clients may ask for: the models to try, in order.
    routes: HashMap<String, Vec<String>>,
    policy: Policy,
    health: Mutex<HashMap<String, Health>>,
}

impl<U: Upstream> Router<U> {
    /// Each route is a list of models. Clients ask for the first; the others are its replacements.
    pub fn new(upstream: U, routes: impl IntoIterator<Item = Vec<String>>, policy: Policy) -> Self {
        let routes = routes
            .into_iter()
            .filter_map(|route| Some((route.first()?.clone(), route)))
            .collect();
        Self {
            upstream,
            routes,
            policy,
            health: Mutex::default(),
        }
    }

    pub async fn send(
        &self,
        budget: &Budget,
        params: &MessageCreateParams,
    ) -> Result<Answer, Refusal> {
        let asked = params.model.to_string();
        let route = self.routes.get(&asked).ok_or(NoBound::Model(asked))?;
        let models = if self.policy.fallback {
            &route[..]
        } else {
            &route[..1]
        };
        let end = Instant::now() + self.policy.deadline;
        let mut tries = 0;
        for model in models {
            let mut params = params.clone();
            params.model = model.as_str().into();
            let at_most = price::at_most(model, &params)?;
            for try_of_model in 0..self.policy.tries {
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(Refusal::Unavailable { tries });
                }
                if !self.may_try(model) {
                    break;
                }
                // Every try sets money aside, because each can be billed.
                let money = budget.reserve(at_most)?;
                tries += 1;
                let time = left.min(self.policy.try_timeout);
                let result = timeout(time, self.upstream.send(&params))
                    .await
                    .unwrap_or(Err(Failure::Unknown));
                let retry_after = match result {
                    Ok(message) => {
                        self.succeeded(model);
                        let cost = price::of(model, &message.usage).unwrap_or(at_most);
                        money.pay(cost);
                        return Ok(Answer {
                            message,
                            model: model.clone(),
                            tries,
                            cost,
                        });
                    }
                    Err(Failure::Rejected {
                        status,
                        kind,
                        message,
                    }) => {
                        money.release();
                        return Err(Refusal::Rejected {
                            status,
                            kind,
                            message,
                        });
                    }
                    Err(Failure::Unavailable { retry_after, .. }) => {
                        money.release();
                        retry_after
                    }
                    Err(Failure::Unknown) => {
                        drop(money); // Counts in full: it may have been billed.
                        None
                    }
                };
                self.failed(model);
                if try_of_model + 1 == self.policy.tries {
                    break;
                }
                let wait = self.wait(try_of_model, retry_after);
                // Waiting longer than this is worse than asking another model.
                if wait > self.policy.longest_wait || Instant::now() + wait >= end {
                    break;
                }
                sleep(wait).await;
            }
        }
        Err(Refusal::Unavailable { tries })
    }

    /// A random part of a growing time, so that clients that failed together don't return together. If the
    /// API says when to come back, never earlier than that.
    fn wait(&self, retry: u32, retry_after: Option<Duration>) -> Duration {
        let most = self
            .policy
            .first_wait
            .saturating_mul(1 << retry.min(16))
            .min(self.policy.longest_wait);
        let random = most.mul_f64(fastrand::f64());
        retry_after.map_or(random, |least| least + random.min(self.policy.first_wait))
    }

    fn may_try(&self, model: &str) -> bool {
        self.with_health(model, |health, policy| {
            let now = Instant::now();
            match health.paused_until {
                Some(until) if now < until => return false,
                // The pause is over. One request tests the model while the others stay away.
                Some(_) => health.paused_until = Some(now + policy.pause),
                None => {}
            }
            if health.since.is_none_or(|since| now - since > WINDOW) {
                *health = Health {
                    since: Some(now),
                    paused_until: health.paused_until,
                    ..Health::default()
                };
            }
            health.tries += 1;
            true
        })
    }

    fn succeeded(&self, model: &str) {
        self.with_health(model, |health, _| health.paused_until = None);
    }

    fn failed(&self, model: &str) {
        self.with_health(model, |health, policy| {
            health.failures += 1;
            let many =
                health.failures >= policy.failures_to_pause && health.failures * 2 >= health.tries;
            if policy.failures_to_pause > 0 && (many || health.paused_until.is_some()) {
                health.paused_until = Some(Instant::now() + policy.pause);
            }
        });
    }

    fn with_health<T>(&self, model: &str, change: impl FnOnce(&mut Health, &Policy) -> T) -> T {
        let mut all = self.health.lock().unwrap_or_else(PoisonError::into_inner);
        change(all.entry(model.to_owned()).or_default(), &self.policy)
    }
}
