//! A client for a model on this computer.

use std::{io, time::Duration};

use anthropic::{
    Client, ClientBuilder,
    transport::{AttemptOptions, Body, HttpClient, ReqwestClient, TransportError, http},
};
use futures::StreamExt;
use serde_json::Value;

pub fn client(url: &str) -> Result<Client, Box<dyn std::error::Error>> {
    Ok(ClientBuilder::new()
        .api_key("none")
        .base_url(url)
        .timeout(Duration::from_secs(1_200))
        .http_client(AddInput(ReqwestClient::new()))
        .build()?)
}

/// llama.cpp leaves out the empty `input` when it announces a tool call, but the API always sends it, and the SDK
/// insists on it. This adds it. The reply arrives in one piece then, which is fine here.
struct AddInput(ReqwestClient);

impl HttpClient for AddInput {
    async fn send(
        &self,
        request: http::Request<Body>,
        options: AttemptOptions,
    ) -> Result<http::Response<Body>, TransportError> {
        let (parts, body) = self.0.send(request, options).await?.into_parts();
        let mut bytes = Vec::new();
        let mut chunks = body.into_stream();
        while let Some(chunk) = chunks.next().await {
            bytes.extend_from_slice(
                &chunk.map_err(|error| TransportError::io(io::Error::other(error)))?,
            );
        }
        let text = String::from_utf8_lossy(&bytes);
        let text = text
            .split('\n')
            .map(add_input)
            .collect::<Vec<_>>()
            .join("\n");
        Ok(http::Response::from_parts(parts, Body::from(text)))
    }
}

fn add_input(line: &str) -> String {
    let event = line
        .strip_prefix("data: ")
        .and_then(|data| serde_json::from_str::<Value>(data).ok());
    match event {
        Some(mut event)
            if event["content_block"]["type"] == "tool_use"
                && event["content_block"]["input"].is_null() =>
        {
            event["content_block"]["input"] = serde_json::json!({});
            format!("data: {event}")
        }
        _ => line.to_owned(),
    }
}
