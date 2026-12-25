use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use gateway::budget::{Budget, USD};
use gateway::http::{self, Gateway, app, hash};
use gateway::price::is_priced;
use gateway::route::{Policy, Router};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    listen: String,
    routes: Vec<Vec<String>>,
    team: Vec<Team>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Team {
    name: String,
    key_sha256: String,
    budget_usd: u32,
    #[serde(default)]
    hide_private_data: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let argument = std::env::args()
        .nth(1)
        .context("Usage: gateway <config.toml>, or: gateway hash < key.txt")?;
    if argument == "hash" {
        // From standard input, because arguments end up in the history of the shell.
        println!(
            "{}",
            hash(std::io::read_to_string(std::io::stdin())?.trim())
        );
        return Ok(());
    }
    let text =
        std::fs::read_to_string(&argument).with_context(|| format!("Can't read {argument}"))?;
    let config: Config = toml::from_str(&text)?;
    for route in &config.routes {
        for model in route {
            ensure!(is_priced(model), "There is no price for the model {model}");
        }
    }
    let mut teams = HashMap::new();
    for team in config.team {
        let budget = Budget::new(u64::from(team.budget_usd) * USD);
        let hide = team.hide_private_data;
        ensure!(
            teams
                .insert(team.key_sha256, http::Team { budget, hide })
                .is_none(),
            "The key of {} is used twice",
            team.name
        );
    }
    let policy = Policy::default();
    let client = anthropic::ClientBuilder::from_env()
        .max_retries(0)
        .timeout(policy.try_timeout + Duration::from_secs(5))
        .build()?;
    let app = app(Gateway {
        router: Router::new(client, config.routes, policy),
        teams,
    });
    let listener = tokio::net::TcpListener::bind(&config.listen).await?;
    println!("Listening on http://{}", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(async { drop(tokio::signal::ctrl_c().await) })
        .await?;
    Ok(())
}
