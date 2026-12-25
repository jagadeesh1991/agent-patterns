//! What a request can cost at most, and what a reply did cost.

use anthropic::types::messages::{MessageCreateParams, Usage};
use serde_json::Value;

use crate::budget::NanoUsd;

/// Billionths of a dollar per token: $4 per million tokens is 4,000.
#[derive(Clone, Copy, Debug)]
struct Price {
    input: NanoUsd,
    output: NanoUsd,
    cache_read: NanoUsd,
}

/// From the public price list, December 2026. A model without a price is refused: a budget can't hold
/// if the gateway has to guess.
fn price(model: &str) -> Option<Price> {
    Some(match model {
        "claude-opus-5-6" | "claude-opus-5-5" => Price {
            input: 4_000,
            output: 20_000,
            cache_read: 200,
        },
        "claude-sonnet-5-6" | "claude-sonnet-5-5" => Price {
            input: 2_000,
            output: 10_000,
            cache_read: 100,
        },
        _ => return None,
    })
}

pub fn is_priced(model: &str) -> bool {
    price(model).is_some()
}

/// Tokens the API adds itself, for example to describe how tools are called. Chosen with room to spare.
const HIDDEN_TOKENS: u64 = 2_000;

/// Fields whose cost is covered by [`at_most`]. Others can change the price (`speed`), or add tokens
/// that can't be counted beforehand (`container`, `mcp_servers`).
const FIELDS: &[&str] = &[
    "cache_control",
    "max_tokens",
    "messages",
    "metadata",
    "model",
    "output_config",
    "stop_sequences",
    "stream",
    "system",
    "thinking",
    "tool_choice",
    "tools",
];

/// Content that costs at most one token per byte. A small image or PDF can stand for many tokens.
const BLOCKS: &[&str] = &[
    "text",
    "thinking",
    "redacted_thinking",
    "tool_use",
    "tool_result",
];

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoBound {
    #[error("there is no price for the model `{0}`")]
    Model(String),
    #[error("the gateway can't tell what `{0}` costs at most")]
    Content(String),
    #[error("the request is not valid JSON")]
    Json,
}

/// The most this request can cost on `model`.
///
/// A token stands for at least one byte of text, so the number of bytes is an upper limit for the number
/// of tokens. It is about four times too high for English, which is the price for being safe without
/// asking the API to count first.
pub fn at_most(model: &str, params: &MessageCreateParams) -> Result<NanoUsd, NoBound> {
    let price = price(model).ok_or_else(|| NoBound::Model(model.to_owned()))?;
    let body = serde_json::to_value(params).map_err(|_| NoBound::Json)?;
    check(&body)?;
    let text = body.to_string();
    // Writing to the cache costs up to twice the normal price.
    let factor = if text.contains("\"cache_control\"") {
        2
    } else {
        1
    };
    let input = (text.len() as u64 + HIDDEN_TOKENS) * price.input * factor;
    let output = u64::try_from(params.max_tokens).unwrap_or(0) * price.output;
    Ok(input + output)
}

fn check(body: &Value) -> Result<(), NoBound> {
    let refuse = |what: &str| Err(NoBound::Content(what.to_owned()));
    for field in body
        .as_object()
        .into_iter()
        .flat_map(|fields| fields.keys())
    {
        if !FIELDS.contains(&field.as_str()) {
            return refuse(field);
        }
    }
    for tool in body["tools"].as_array().into_iter().flatten() {
        // Tools with another type run at the API, and add their results to the input.
        if let Some(kind) = tool["type"].as_str().filter(|kind| *kind != "custom") {
            return refuse(kind);
        }
    }
    let messages = body["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|message| &message["content"]);
    messages
        .chain([&body["system"]])
        .try_for_each(check_content)
}

fn check_content(content: &Value) -> Result<(), NoBound> {
    for block in content.as_array().into_iter().flatten() {
        let kind = block["type"].as_str().unwrap_or("unknown");
        if !BLOCKS.contains(&kind) {
            return Err(NoBound::Content(kind.to_owned()));
        }
        if kind == "tool_result" {
            check_content(&block["content"])?;
        }
    }
    Ok(())
}

/// What the reply cost. `None` if the model has no price.
pub fn of(model: &str, usage: &Usage) -> Option<NanoUsd> {
    let price = price(model)?;
    let count = |tokens: i64| u64::try_from(tokens).unwrap_or(0);
    let written = count(usage.cache_creation_input_tokens.unwrap_or(0));
    let one_hour = usage
        .cache_creation
        .as_ref()
        .map_or(0, |c| count(c.ephemeral_1h_input_tokens))
        .min(written);
    Some(
        count(usage.input_tokens) * price.input
            + count(usage.output_tokens) * price.output
            + count(usage.cache_read_input_tokens.unwrap_or(0)) * price.cache_read
            + (written - one_hour) * price.input * 5 / 4
            + one_hour * price.input * 2,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn params(change: impl FnOnce(&mut Value)) -> MessageCreateParams {
        let mut body = json!({"model": "claude-opus-5-6", "max_tokens": 1000,
            "messages": [{"role": "user", "content": "Hello"}]});
        change(&mut body);
        serde_json::from_value(body).unwrap()
    }

    fn usage(value: Value) -> Usage {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_reply_costs_what_the_price_list_says() {
        let million = usage(json!({"input_tokens": 1_000_000, "output_tokens": 1_000_000}));
        assert_eq!(of("claude-opus-5-6", &million), Some(24_000_000_000));
        assert_eq!(of("claude-sonnet-5-6", &million), Some(12_000_000_000));
        assert_eq!(of("unknown", &million), None);
        let cached = usage(
            json!({"input_tokens": 0, "output_tokens": 0, "cache_read_input_tokens": 1000,
            "cache_creation_input_tokens": 300,
            "cache_creation": {"ephemeral_5m_input_tokens": 200, "ephemeral_1h_input_tokens": 100}}),
        );
        assert_eq!(
            of("claude-opus-5-6", &cached),
            Some(200_000 + 200 * 5_000 + 100 * 8_000)
        );
    }

    #[test]
    fn the_limit_covers_every_way_to_be_billed() {
        let plain = at_most("claude-opus-5-6", &params(|_| ())).unwrap();
        assert!(plain > 1000 * 20_000 + HIDDEN_TOKENS * 4_000);
        let cached = params(|body| body["cache_control"] = json!({"type": "ephemeral"}));
        assert!(at_most("claude-opus-5-6", &cached).unwrap() > plain + HIDDEN_TOKENS * 4_000);
    }

    #[test]
    fn what_has_no_limit_is_refused() {
        let refused =
            |change: fn(&mut Value)| at_most("claude-opus-5-6", &params(change)).unwrap_err();
        let image =
            json!({"type": "image", "source": {"type": "url", "url": "https://example.com/a.png"}});
        assert_eq!(
            refused(|b| b["speed"] = json!("fast")),
            NoBound::Content("speed".into())
        );
        assert_eq!(
            refused(|b| b["tools"] = json!([{"type": "web_search_20260318", "name": "web_search"}])),
            NoBound::Content("web_search_20260318".into())
        );
        let hidden = params(|body| {
            body["messages"][0]["content"] =
                json!([{"type": "tool_result", "tool_use_id": "a", "content": [image]}]);
        });
        assert_eq!(
            at_most("claude-opus-5-6", &hidden).unwrap_err(),
            NoBound::Content("image".into())
        );
        assert_eq!(
            at_most("gpt", &params(|_| ())).unwrap_err(),
            NoBound::Model("gpt".into())
        );
    }
}
