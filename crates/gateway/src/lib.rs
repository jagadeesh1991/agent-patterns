//! Sits between your programs and the Claude API.
//!
//! - [`budget`]: money is set aside before a call, so that many calls at once can't overspend.
//! - [`price`]: what a request can cost at most, and what a reply did cost.
//! - [`upstream`]: one call to the API, and what a failure means.
//! - [`route`]: retries, other models, and leaving a broken model alone for a while.
//! - [`http`]: all of it behind `POST /v1/messages`, for clients in any language.

pub mod budget;
pub mod http;
pub mod price;
pub mod route;
pub mod upstream;
