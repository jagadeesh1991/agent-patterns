//! Three of the engines, for a web page. Nothing here decides anything: it calls the same code as the programs.
//!
//! The page writes a JSON request to memory from [`allocate`] and calls [`run`]. No text leaves the browser.

use std::collections::BTreeMap;

use evals::{Verdict, gate};
use guardrails::Vault;
use semantic_cache::{Difference, differs};
use serde_json::{Value, json};

/// Drops larger than this must be ruled out, as in the gate that runs in CI.
const TOLERANCE: f64 = 0.02;
const MOST_TASKS: u64 = 1_000;

/// Answers `{"demo": "guardrails", "text": …}`, `{"demo": "cache", "a": …, "b": …}` or
/// `{"demo": "gate", "tasks": …, "passed": …, "broken": …, "repaired": …}`. `None` if the request is anything else.
pub fn answer(request: &str) -> Option<Value> {
    let request: Value = serde_json::from_str(request).ok()?;
    let text = |name: &str| request.get(name)?.as_str();
    match text("demo")? {
        "guardrails" => {
            let mut vault = Vault::default();
            let hidden = vault.hide(text("text")?);
            Some(json!({ "hidden": hidden, "count": vault.len() }))
        }
        "cache" => {
            let difference = differs(text("a")?, text("b")?).map(|difference| match difference {
                Difference::Number => "a number",
                Difference::Negation => "a negation",
                Difference::Opposite => "an opposite word",
                Difference::Name => "a name",
                Difference::Order => "the order of the words",
            });
            Some(json!({ "difference": difference }))
        }
        "gate" => {
            let count = |name: &str| request.get(name)?.as_u64();
            let tasks = count("tasks")?.clamp(1, MOST_TASKS);
            let passed = count("passed")?.min(tasks);
            let broken = count("broken")?.min(passed);
            let repaired = count("repaired")?.min(tasks - passed);
            let scores = |passes: &dyn Fn(u64) -> bool| -> BTreeMap<String, f64> {
                let score = |task| (format!("{task:04}"), f64::from(u8::from(passes(task))));
                (0..tasks).map(score).collect()
            };
            let old = scores(&|task| task < passed);
            let new = scores(&|task| task >= broken && task < passed + repaired);
            let (verdict, change) = match gate(&old, &new, TOLERANCE).ok()? {
                Verdict::Pass(change) => ("pass", change),
                Verdict::Regressed(change) => ("regressed", change),
                Verdict::Unclear(change) => ("unclear", change),
            };
            Some(json!({
                "verdict": verdict,
                "change": change.mean, "low": change.low, "high": change.high,
            }))
        }
        _ => None,
    }
}

/// Memory for `len` bytes. [`run`] frees it.
#[unsafe(no_mangle)]
pub extern "C" fn allocate(len: usize) -> *mut u8 {
    Box::into_raw(vec![0_u8; len].into_boxed_slice()).cast()
}

/// Answers the request in the memory from [`allocate`], as JSON: `null` if it isn't one. The result is the length in
/// the upper and the address in the lower 32 bits. Free it with [`release`].
///
/// # Safety
/// `request` and `len` must come from one call of [`allocate`], and be used only once.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn run(request: *mut u8, len: usize) -> u64 {
    // SAFETY: the caller got this address and length from `allocate`.
    let request = unsafe { take(request, len) };
    let answer = std::str::from_utf8(&request).ok().and_then(answer);
    let answer = Value::from(answer)
        .to_string()
        .into_bytes()
        .into_boxed_slice();
    let len = answer.len() as u64;
    let address = Box::into_raw(answer).cast::<u8>() as u32;
    (len << 32) | u64::from(address)
}

/// Frees an answer of [`run`].
///
/// # Safety
/// `answer` and `len` must come from one call of [`run`], and be used only once.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn release(answer: *mut u8, len: usize) {
    // SAFETY: the caller got this address and length from `run`.
    drop(unsafe { take(answer, len) });
}

#[cfg(target_arch = "wasm32")]
unsafe fn take(address: *mut u8, len: usize) -> Box<[u8]> {
    // SAFETY: both functions above get addresses that `Box::into_raw` returned for a slice of this length.
    unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(address, len)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guardrails_hide_what_the_visitor_types() {
        let request =
            r#"{"demo":"guardrails","text":"Write to ana@example.com, password: Tr0ub4dor&3"}"#;
        let expected = json!({"hidden": "Write to [EMAIL_1], password: [SECRET_1]", "count": 2});
        assert_eq!(answer(request), Some(expected));
    }

    #[test]
    fn the_cache_check_names_the_difference() {
        let ask = |a, b| answer(&json!({"demo": "cache", "a": a, "b": b}).to_string()).unwrap();
        let swapped = ask(
            "How do I fly from Rome to Paris?",
            "How do I fly from Paris to Rome?",
        );
        assert_eq!(swapped["difference"], "the order of the words");
        let same = ask("How do I cook rice?", "How can I cook rice?");
        assert_eq!(same["difference"], Value::Null);
    }

    #[test]
    fn the_gate_gives_all_three_verdicts() {
        let ask = |tasks: u64, broken: u64, repaired: u64| {
            let request = json!({"demo": "gate", "tasks": tasks, "passed": tasks / 2, "broken": broken, "repaired": repaired});
            answer(&request.to_string()).unwrap()["verdict"].clone()
        };
        assert_eq!(ask(400, 0, 20), "pass");
        assert_eq!(ask(400, 60, 0), "regressed");
        assert_eq!(ask(20, 1, 1), "unclear");
        // More than there are: cut to what is possible.
        assert_eq!(ask(20, 500, 500), "unclear");
    }

    #[test]
    fn other_requests_get_no_answer() {
        for request in ["", "{}", r#"{"demo":"x"}"#, r#"{"demo":"gate","tasks":-1}"#] {
            assert_eq!(answer(request), None, "{request}");
        }
    }
}
