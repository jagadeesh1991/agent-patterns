//! Talks to the real program with the SDK's client, as an editor or agent would.

use std::{fs, path::Path};

use anyhow::Result;
use rmcp::{
    RoleClient, ServiceExt, model::CallToolRequestParams, service::RunningService,
    transport::TokioChildProcess,
};
use serde_json::json;

type Client = RunningService<RoleClient, ()>;

async fn start(directory: &Path) -> Result<Client> {
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_code-search-mcp"));
    command.arg(directory);
    Ok(().serve(TokioChildProcess::new(command)?).await?)
}

async fn ask(client: &Client, tool: &'static str, key: &str, value: &str) -> Result<String> {
    let mut arguments = serde_json::Map::new();
    arguments.insert(key.into(), json!(value));
    let request = CallToolRequestParams::new(tool).with_arguments(arguments);
    let result = client.call_tool(request).await?;
    let text = result.content.iter().filter_map(|c| c.as_text());
    Ok(text.map(|t| t.text.as_str()).collect())
}

const CODE: &str = "
pub struct Glob;
impl Glob {
    /// Compiles a pattern with wildcards.
    pub fn new() -> Self { inner.new(); Glob }
    pub fn again() -> Self { Self::new() }
}
pub fn direct() { Glob::new(); }
pub fn other() { Regex::new(); }
pub fn unknown(x: Factory) { x.new(); }
impl Factory { pub fn new(&self) {} }
";

#[tokio::test]
async fn the_client_sees_two_read_only_tools() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let client = start(dir.path()).await?;
    let mut tools = client.list_all_tools().await?;
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(names, ["find_callers", "search_code"]);
    for tool in &tools {
        let notes = tool.annotations.as_ref().expect("annotations");
        assert_eq!(notes.read_only_hint, Some(true));
    }
    client.cancel().await?;
    Ok(())
}

#[tokio::test]
async fn callers_are_sorted_by_certainty() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.rs"), CODE)?;
    let client = start(dir.path()).await?;
    let answer = ask(&client, "find_callers", "function", "Glob::new").await?;
    assert!(answer.contains("Defined: a.rs:5-5 Glob::new"), "{answer}");
    let (sure, possible) = answer.split_once("Possible callers").expect("two groups");
    assert!(sure.contains("Callers (2)"), "{answer}");
    assert!(sure.contains("a.rs:6-6 Glob::again"), "{answer}");
    assert!(sure.contains("a.rs:8-8 direct"), "{answer}");
    assert!(possible.contains("a.rs:10-10 unknown"), "{answer}");
    assert!(!answer.contains("a.rs:9-9"), "{answer}");
    let callers = answer.split_once("Callers").expect("callers").1;
    assert!(
        !callers.contains("Glob::new"),
        "not its own caller: {answer}"
    );
    assert!(answer.contains("call another `new`: 1."), "{answer}");

    let answer = ask(&client, "find_callers", "function", "missing").await?;
    assert!(answer.contains("No function `missing`"), "{answer}");
    client.cancel().await?;
    Ok(())
}

#[tokio::test]
async fn search_reads_documentation_and_sees_edits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.rs"), CODE)?;
    let client = start(dir.path()).await?;
    let answer = ask(&client, "search_code", "query", "wildcards").await?;
    assert!(answer.starts_with("a.rs:5-5 Glob::new"), "{answer}");

    fs::write(dir.path().join("b.rs"), "pub fn brand_new_thing() {}")?;
    let answer = ask(&client, "search_code", "query", "brand_new_thing").await?;
    assert!(answer.starts_with("b.rs:1-1 brand_new_thing"), "{answer}");

    fs::remove_file(dir.path().join("b.rs"))?;
    let answer = ask(&client, "search_code", "query", "brand_new_thing").await?;
    assert!(!answer.contains("b.rs"), "{answer}");
    client.cancel().await?;
    Ok(())
}

#[tokio::test]
async fn ignored_files_links_and_long_answers() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    fs::write(outside.path().join("s.rs"), "pub fn secret_outside() {}")?;
    std::os::unix::fs::symlink(outside.path(), dir.path().join("link"))?;
    std::os::unix::fs::symlink(outside.path().join("s.rs"), dir.path().join("l.rs"))?;
    fs::write(dir.path().join(".gitignore"), "built.rs\n")?;
    fs::write(dir.path().join("built.rs"), "pub fn secret_built() {}")?;
    fs::write(dir.path().join("bad.rs"), b"\xff\xfe not text")?;
    let many: String = (0..2_000)
        .map(|i| format!("pub fn many_{i}() {{ target(); }}\n"))
        .collect();
    fs::write(dir.path().join("many.rs"), many + "pub fn target() {}\n")?;
    let long = format!("pub const HUGE: &str = \"{}\";", "x".repeat(20_000));
    fs::write(dir.path().join("long.rs"), long)?;
    let client = start(dir.path()).await?;

    let answer = ask(&client, "search_code", "query", "secret").await?;
    assert!(answer.starts_with("Nothing found"), "{answer}");
    let answer = ask(&client, "search_code", "query", "HUGE").await?;
    assert!(answer.contains("too long to show: long.rs:1-1"), "{answer}");
    for (tool, key, value) in [
        ("search_code", "query", "many"),
        ("find_callers", "function", "target"),
    ] {
        let answer = ask(&client, tool, key, value).await?;
        assert!(answer.len() < 8_300, "{tool}: {}", answer.len());
        assert!(
            answer.contains(" more") || answer.contains(" results shown"),
            "{answer}"
        );
    }
    client.cancel().await?;
    Ok(())
}
