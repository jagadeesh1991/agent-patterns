//! What must be exactly the same before two questions are compared at all.

use serde_json::Value;
use sha2::{Digest, Sha256};

/// A hash of who asks, and of the request without its question: model, system prompt, settings.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Scope([u8; 32]);

/// Why a request is never answered from the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsuitable {
    /// "And the second one?" means something else in each conversation.
    Conversation,
    /// The reply can start an action. An old reply must not repeat it.
    Tools,
    /// The question has more than text, or none.
    NotText,
    /// The right answer depends on when it is asked.
    Time,
}

/// Words that tie an answer to the moment.
const TIME: &[&str] = &[
    "today",
    "tonight",
    "tomorrow",
    "yesterday",
    "now",
    "currently",
    "latest",
    "recent",
    "recently",
    "newest",
    "upcoming",
];

impl Scope {
    /// Splits a request for the Messages API into its scope and its question. `team` keeps the answers of one
    /// customer away from another.
    pub fn of(team: &str, body: &Value) -> Result<(Self, String), Unsuitable> {
        let mut rest = body.clone();
        if rest["tools"]
            .as_array()
            .is_some_and(|tools| !tools.is_empty())
        {
            return Err(Unsuitable::Tools);
        }
        let question = match rest["messages"].as_array_mut().map(Vec::as_mut_slice) {
            Some([only]) if only["role"] == "user" => only["content"].take(),
            _ => return Err(Unsuitable::Conversation),
        };
        let Value::String(question) = question else {
            return Err(Unsuitable::NotText);
        };
        if super::normal(&question)
            .iter()
            .any(|word| TIME.contains(&word.as_str()))
        {
            return Err(Unsuitable::Time);
        }
        // The length keeps a team name from running into the request. Object keys are sorted.
        let text = format!("{}:{team}{rest}", team.len());
        Ok((Self(Sha256::digest(text).into()), question))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn body(question: Value) -> Value {
        json!({"model": "m", "max_tokens": 10, "messages": [{"role": "user", "content": question}]})
    }

    #[test]
    fn everything_but_the_question_counts() {
        let (scope, question) = Scope::of("a", &body(json!("Why?"))).unwrap();
        assert_eq!(question, "Why?");
        assert_eq!(Scope::of("a", &body(json!("How?"))).unwrap().0, scope);
        assert_ne!(Scope::of("b", &body(json!("Why?"))).unwrap().0, scope);
        for (field, value) in [
            ("model", json!("n")),
            ("system", json!("Be rude.")),
            ("max_tokens", json!(5)),
        ] {
            let mut other = body(json!("Why?"));
            other[field] = value;
            assert_ne!(Scope::of("a", &other).unwrap().0, scope, "{field}");
        }
    }

    #[test]
    fn some_requests_are_never_cached() {
        let refused = |body: &Value| Scope::of("a", body).unwrap_err();
        assert_eq!(
            refused(&body(json!("What is the latest version?"))),
            Unsuitable::Time
        );
        assert_eq!(
            refused(&body(json!([{"type": "image"}]))),
            Unsuitable::NotText
        );
        let mut tools = body(json!("Pay it"));
        tools["tools"] = json!([{"name": "pay"}]);
        assert_eq!(refused(&tools), Unsuitable::Tools);
        let mut talk = body(json!("And now?"));
        talk["messages"]
            .as_array_mut()
            .unwrap()
            .push(json!({"role": "assistant", "content": "Yes"}));
        assert_eq!(refused(&talk), Unsuitable::Conversation);
    }
}
