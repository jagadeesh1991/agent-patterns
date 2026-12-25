//! One call to the API, and what a failure means.

use std::future::Future;
use std::time::Duration;

use anthropic::types::messages::{Message, MessageCreateParams};
use anthropic::{CallError, Client};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The request itself is wrong. No other try can help.
    Rejected {
        status: u16,
        kind: String,
        message: String,
    },
    /// This model can't serve it now. The API answered with an error, so nothing was billed.
    Unavailable {
        status: u16,
        retry_after: Option<Duration>,
    },
    /// No answer came. The work may have been done and billed.
    Unknown,
}

pub trait Upstream: Send + Sync {
    fn send(
        &self,
        params: &MessageCreateParams,
    ) -> impl Future<Output = Result<Message, Failure>> + Send;
}

/// Use a client with `max_retries(0)`. Otherwise it retries inside each try of the gateway, and money and
/// time are spent that the gateway doesn't see.
impl Upstream for Client {
    async fn send(&self, params: &MessageCreateParams) -> Result<Message, Failure> {
        self.messages()
            .create(params)
            .await
            .map_err(|error| match error {
                CallError::Api(error) => match error.status().as_u16() {
                    // The API gave up while it was working.
                    408 | 504 => Failure::Unknown,
                    // An error inside a reply that had begun successfully.
                    status if status < 400 => Failure::Unknown,
                    status if status == 429 || status >= 500 => Failure::Unavailable {
                        status,
                        retry_after: error.retry_after(),
                    },
                    status => Failure::Rejected {
                        status,
                        kind: error
                            .error_type()
                            .map_or("api_error".into(), ToString::to_string),
                        message: error
                            .message()
                            .unwrap_or("The API refused the request")
                            .to_owned(),
                    },
                },
                CallError::Request(error) => Failure::Rejected {
                    status: 400,
                    kind: "invalid_request_error".into(),
                    message: error.to_string(),
                },
                _ => Failure::Unknown,
            })
    }
}
