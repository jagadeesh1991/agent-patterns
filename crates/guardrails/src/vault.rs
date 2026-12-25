use std::collections::HashMap;

use serde_json::Value;

use crate::find::{Kind, find};

/// Replaces values by placeholders and remembers them, for one request and its answer.
///
/// The same value always gets the same placeholder, so the model can still see that two are the same. The numbers
/// follow the order of the text, so a conversation that grows keeps its beginning, and prompt caching still works.
#[derive(Default)]
pub struct Vault {
    placeholders: HashMap<String, String>,
    counts: HashMap<Kind, usize>,
    /// Placeholder and value. Secrets are not in it: nothing in an answer needs them.
    personal: Vec<(String, String)>,
}

impl Vault {
    /// How many different values were hidden.
    pub fn len(&self) -> usize {
        self.placeholders.len()
    }

    pub fn is_empty(&self) -> bool {
        self.placeholders.is_empty()
    }

    pub fn hide(&mut self, text: &str) -> String {
        let mut hidden = String::with_capacity(text.len());
        let mut done = 0;
        for found in find(text) {
            hidden += &text[done..found.range.start];
            done = found.range.end;
            hidden += &self.placeholder(found.kind, &text[found.range]);
        }
        hidden + &text[done..]
    }

    fn placeholder(&mut self, kind: Kind, value: &str) -> String {
        if let Some(placeholder) = self.placeholders.get(value) {
            return placeholder.clone();
        }
        let count = self.counts.entry(kind).or_default();
        *count += 1;
        let placeholder = format!("[{}_{count}]", kind.label());
        self.placeholders
            .insert(value.to_owned(), placeholder.clone());
        if kind != Kind::Secret {
            self.personal.push((placeholder.clone(), value.to_owned()));
        }
        placeholder
    }

    /// Puts personal data back. A secret stays hidden.
    pub fn restore(&self, text: &str) -> String {
        let mut restored = String::with_capacity(text.len());
        let mut rest = text;
        // In one pass, so that a value that looks like a placeholder is not replaced again.
        while let Some(start) = rest.find('[') {
            restored += &rest[..start];
            rest = &rest[start..];
            let known = self
                .personal
                .iter()
                .find(|(placeholder, _)| rest.starts_with(placeholder.as_str()));
            let (replacement, length) = match known {
                Some((placeholder, value)) => (value.as_str(), placeholder.len()),
                None => ("[", 1),
            };
            restored += replacement;
            rest = &rest[length..];
        }
        restored + rest
    }

    /// Hides values in the system prompt and the messages of a request for the Messages API.
    ///
    /// Not in tool definitions, images and PDF files.
    pub fn hide_request(&mut self, body: &mut Value) {
        for part in ["system", "messages"] {
            if let Some(part) = body.get_mut(part) {
                blocks(part, &mut |text| *text = self.hide(text));
            }
        }
    }

    /// Restores the text and the tool inputs of an answer.
    pub fn restore_answer(&self, message: &mut Value) {
        if let Some(content) = message.get_mut("content") {
            blocks(content, &mut |text| *text = self.restore(text));
        }
    }
}

/// Visits the text in messages and content blocks, but not names, ids and binary data.
fn blocks(value: &mut Value, visit: &mut impl FnMut(&mut String)) {
    match value {
        Value::String(text) => visit(text),
        Value::Array(items) => items.iter_mut().for_each(|item| blocks(item, visit)),
        Value::Object(block) => {
            // The API rejects thinking that was changed.
            if matches!(
                block.get("type").and_then(Value::as_str),
                Some("thinking" | "redacted_thinking")
            ) {
                return;
            }
            let plain = block.get("type").is_some_and(|kind| kind == "text");
            for (key, value) in block {
                match key.as_str() {
                    "content" | "text" | "title" | "context" | "source" => blocks(value, visit),
                    // The data of a source is text only if its type says so.
                    "data" if plain => blocks(value, visit),
                    "input" => everything(value, visit),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn everything(value: &mut Value, visit: &mut impl FnMut(&mut String)) {
    match value {
        Value::String(text) => visit(text),
        Value::Array(items) => items.iter_mut().for_each(|item| everything(item, visit)),
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|field| everything(field, visit)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn personal_data_comes_back_and_secrets_do_not() {
        let mut vault = Vault::default();
        let hidden =
            vault.hide("ana@example.com, bo@example.com, ana@example.com, password: Tr0ub4dor&3");
        assert_eq!(
            hidden,
            "[EMAIL_1], [EMAIL_2], [EMAIL_1], password: [SECRET_1]"
        );
        assert_eq!(vault.len(), 3);
        assert_eq!(
            vault.restore("To [EMAIL_2] [x] [SECRET_1] ["),
            "To bo@example.com [x] [SECRET_1] ["
        );
    }

    #[test]
    fn number_ten_is_not_number_one() {
        let mut vault = Vault::default();
        let mails: Vec<_> = (1..=10).map(|i| format!("m{i}@example.com")).collect();
        vault.hide(&mails.join(" "));
        assert_eq!(
            vault.restore("[EMAIL_10] [EMAIL_1]"),
            "m10@example.com m1@example.com"
        );
    }

    #[test]
    fn it_visits_every_text_of_a_request_and_nothing_else() {
        let mail = "ana@example.com";
        let thinking = json!({"type": "thinking", "thinking": mail, "signature": "x"});
        let mut body = json!({
            "model": mail,
            "system": [{"type": "text", "text": mail}],
            "messages": [
                {"role": "user", "content": mail},
                {"role": "assistant", "content": [thinking, {"type": "tool_use", "id": mail, "name": "send", "input": {"to": [mail]}}]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": mail, "content": [{"type": "text", "text": mail}]},
                    {"type": "document", "source": {"type": "text", "media_type": "text/plain", "data": mail}},
                    {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": mail}},
                ]},
            ],
        });
        let mut vault = Vault::default();
        vault.hide_request(&mut body);
        assert_eq!(body.to_string().matches("[EMAIL_1]").count(), 5);
        // The model, two ids, the thinking and the image.
        assert_eq!(body.to_string().matches(mail).count(), 5);

        let mut answer = json!({"id": "[EMAIL_1]", "content": [
            {"type": "text", "text": "Sent to [EMAIL_1]"},
            {"type": "tool_use", "id": "1", "name": "send", "input": {"to": "[EMAIL_1]"}},
        ]});
        vault.restore_answer(&mut answer);
        assert_eq!(answer.to_string().matches(mail).count(), 2);
        assert_eq!(answer["id"], "[EMAIL_1]");
    }

    #[test]
    fn a_longer_conversation_keeps_its_beginning() {
        let body = |texts: &[&str]| json!({"messages": texts.iter().map(|text| json!({"role": "user", "content": text})).collect::<Vec<_>>()});
        let hide = |mut body: Value| {
            Vault::default().hide_request(&mut body);
            body
        };
        let short = hide(body(&["ana@example.com", "8.8.8.8"]));
        let long = hide(body(&[
            "ana@example.com",
            "8.8.8.8",
            "bo@example.com ana@example.com",
        ]));
        assert_eq!(short["messages"][0], long["messages"][0]);
        assert_eq!(short["messages"][1], long["messages"][1]);
        assert_eq!(long["messages"][2]["content"], "[EMAIL_2] [EMAIL_1]");
    }
}
