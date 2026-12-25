# code-search-mcp

An MCP server that gives a coding agent two read-only tools for Rust code:

- **`find_callers`** lists the functions that call a function, and separates sure callers from possible ones.
- **`search_code`** finds functions, types and constants by name or topic, and returns whole pieces of code.

It runs on your machine, needs no model, account or network, and notices edits.

## Does it beat grep?

200 questions of the form "Which functions use `X`?" about [ripgrep](https://github.com/BurntSushi/ripgrep) and its
libraries. The true answers come from rust-analyzer. Shares with 95% intervals:

| Way | Callers found | Answers that are right | Questions with an answer |
|---|---|---|---|
| grep for `Type::name` | 24% (18–30) | 88% (80–95) | 48 |
| grep for `name` | **100%** (98–100) | 42% (36–47) | 199 |
| `find_callers`, sure group | 55% (48–62) | **95%** (92–98) | 116 |
| `find_callers`, both groups | 94% (91–97) | 68% (63–73) | 190 |

- **grep misses almost nothing, but more than half of what it lists is wrong.** An agent must open each hit to know.
- **The sure group can be trusted, but it is not complete.** Most Rust calls look like `x.name()`, and the syntax
  doesn't say what `x` is.
- **If missing a caller is expensive, use grep or a compiler too.** This tool misses 6%: calls inside macros, and
  functions passed as values.

The first version called only `Type::name()` sure. On the development questions that found 5% of callers. Two more clues
raised it to 57%: `self.name()` gives the type away, and some names exist only once.

rust-analyzer is right every time, because it resolves types. It also has to analyze the whole project first, with
its dependencies. This server parses files only, so it also works on code that doesn't compile.

**Not measured:** whether an agent solves tasks better or cheaper with these tools. That needs a model.

Repeat it with `cargo run -p retrieval -- fetch --code-only`, then `cargo run -p retrieval -- callers test`.

## Install

```sh
cargo install --path crates/code-search-mcp
claude mcp add code-search -- code-search-mcp /path/to/your/project
```

Other clients start the same command with the directory as its argument. Without one it uses the current directory.

## Safety

- It reads `.rs` files that Git doesn't ignore, below one directory. It follows no links, writes nothing, and starts no
  other program.
- An answer has at most about 8,000 characters.
- **Code can contain instructions meant for your agent.** The server says so to the client, but it doesn't filter
  them. Don't point it at code you wouldn't let the agent read.

## How it works

It uses the official Rust SDK for MCP. [`code-index`](../code-index) parses the files with tree-sitter and ranks pieces of
code by keyword (BM25). Before each answer it compares file sizes and times, and reads the code again if something
changed. The tests start the real program and talk to it with the SDK's client.
