# agent-patterns

AI engineering techniques for software development. Each one is compared with something simpler, on the
same questions, and the result is published whatever it shows.

| Subject | State | Finding |
|---|---|---|
| [Finding code (RAG)](docs/RETRIEVAL.md) | Measured | No single search is best. Cutting code at function boundaries helps everywhere; merging searches can hurt |
| [Evals and regression gate](docs/EVALS.md) | Works, runs in CI | A planted bug costs 16 points, and the gate blocks it |
| [MCP server for code search](crates/code-search-mcp/README.md) | Measured | Callers it calls sure are right 95% of the time, but are only 55% of all callers. grep finds nearly all, and 42% of its answers are right |
| [LLM gateway](crates/gateway/README.md) | Measured in a simulation | Retries hardly help in an outage. A second model does, if the gateway stops asking the silent one. If both are down for a minute, it loses 11% |
| [Semantic cache](crates/semantic-cache/README.md) | Measured | Even the strictest setting reuses a wrong answer 6% of the time. Similar isn't the same |
| [Guardrails](crates/guardrails/README.md) | Measured | Rules hide 96% of card numbers and 91% of API keys, but only 62% of passwords and almost no names or addresses |
| [Invoice agent that earns its permissions](crates/invoice-agent/README.md) | Measured | A person looks at 61% of the invoices instead of all, and almost nothing wrong gets through. But a note hidden in an invoice changes the entry in 80 of 100 tries |
| Structured output, agentic RAG | Not built | |

It is part of a [larger plan](https://github.com/jagadeesh1991/rust-agent-harness/blob/main/docs/PLAN.md) with
[twenty projects](https://github.com/jagadeesh1991/rust-agent-harness/blob/main/docs/PROJECTS.md), and ends in a software factory.

## Result: seven ways to find code

600 questions about [ripgrep](https://github.com/BurntSushi/ripgrep) and its libraries: 33,762 lines of
Rust. Each system gets room for 8,000 characters (about 2,000 tokens). The table shows the share of
answers found, with 95% intervals.

| System | What it adds | By meaning | By name | Who uses it? |
|---|---|---|---|---|
| Basic RAG | Fixed windows of 20 lines, embeddings | 43% (36–50) | 62% (55–68) | 35% (28–41) |
| Code-aware | One chunk per function | **68%** (62–75) | 94% (91–97) | 46% (40–53) |
| Keyword | BM25 in place of embeddings | 40% (33–47) | 99% (97–100) | 82% (76–86) |
| Hybrid | Both, merged by rank | 61% (54–68) | 99% (97–100) | 71% (65–77) |
| Contextual | File and type name on each chunk | 67% (60–73) | 98% (96–100) | 66% (60–72) |
| Reranked | A second model orders the best 30 results | 63% (56–70) | **100%** (99–100) | 68% (62–74) |
| Graph | Looks up callers for "who uses" questions | 67% (60–73) | 98% (96–100) | **97%** (94–99) |

- **Start with the chunks.** Cutting at function boundaries gains 26 points on meaning and 32 on names. It
  needs a parser and no better model.
- **Hybrid search is not free.** Compared with keywords alone, it gains 21 points on meaning and loses 10
  on usage, because half of its list comes from the search that is worse at the question.
- **Reranking did not pay off here.** A popular general model gains 2 points on names, shows no clear change elsewhere, and
  takes about 0.6 seconds per question on 4 CPU cores.
- **Use structure for questions about structure.** A call graph finds 97% of users. No text search passed 82%.

[Method, limits and how to repeat it](docs/RETRIEVAL.md)

## Run it

Everything is free and runs on a CPU: no API key and no account.

```sh
cargo run -p retrieval -- fetch    # ripgrep's code and two 90 MB models, checked against checksums
cargo run -p retrieval -- test     # about 8 minutes the first time, on 4 cores
cargo run -p retrieval -- gate     # does keyword search still score as well as the saved result?
```

Needs Rust 1.94.1 or later, a C compiler, `curl` and `tar`.

## Layout

| Path | Content |
|---|---|
| `crates/evals` | Scores with intervals, paired comparison, regression gate |
| `crates/code-index` | Parser, chunks, keyword search and callers, shared by the next two |
| `crates/code-search-mcp` | The MCP server |
| `crates/gateway` | The LLM gateway and its simulation |
| `crates/guardrails` | Hides secrets and personal data from a model |
| `crates/earned-trust` | Permissions that an agent earns with checked work |
| `crates/invoice-agent` | The agent, its invoices, the policies and the attacks |
| `crates/semantic-cache` | Reuses answers to similar questions |
| `crates/browser-demo` | Guardrails, the cache's word check, the gate and earned permissions as WebAssembly: [try them](https://agents.nayamgrid.com/guardrails#try) |
| `crates/local-models` | The two small models, shared by the cache and the next one |
| `crates/retrieval` | The seven systems, the questions, and the scoring |
| `corpus/` | Names the exact versions of the code that is searched |
| `results/` | Saved results, with the score of every question |

## Development

```sh
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Built with Claude Code. [MIT license](LICENSE); ripgrep is MIT or Unlicense, and is downloaded, not included.
