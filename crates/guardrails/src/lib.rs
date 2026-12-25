//! Hides secrets and personal data before a request reaches a model, and puts personal data back into the answer.
//!
//! [`find()`] says what is in a text, [`Vault`] replaces it, and [`Vault::hide_request`] does so for a whole request
//! in the format of the Claude API.

mod find;
mod vault;

pub use find::{Found, Kind, find, find_shapes};
pub use vault::Vault;
