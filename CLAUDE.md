# agent-patterns

- All code is Rust. One crate per subject in `crates/`.
- The plan is `docs/PLAN.md` in the `rust-agent-harness` repository.
- Before committing: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- Tune only on the development questions. Run `retrieval test` for a result to publish, not to try things.
- Never state a result that was not measured. Report what got worse, too.
- Don't use paid models or services without the owner's yes.
