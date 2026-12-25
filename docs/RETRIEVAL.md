# Finding code

**Question:** which search finds the right code for a model to read?

RAG (retrieval-augmented generation) means searching first and giving the model what was found. If the
search misses, the best model can't answer. So this experiment measures only the search. No model
writes answers here.

## The systems

```mermaid
flowchart LR
    C[Code] --> F[20-line windows] --> V1[Embeddings] --> S1[Basic]
    C --> P[Parser: one chunk per function] --> V2[Embeddings] --> S2[Code-aware]
    P --> K[BM25] --> S3[Keyword]
    V2 --> H((merge)) --> S4[Hybrid]
    K --> H
    P --> X[+ file and type name] --> H2((merge)) --> S5[Contextual]
    S5 --> M[+ second model] --> S7[Reranked]
    S5 --> G[+ call graph] --> S6[Graph]
```

| System | Code | Notes |
|---|---|---|
| Basic | [`chunk.rs`](../crates/retrieval/src/chunk.rs) `fixed`, [`embed.rs`](../crates/retrieval/src/embed.rs) | 20 lines, 5 of them shared with the chunk before. 10, 20 and 40 were tried on the development questions |
| Code-aware | `chunk.rs` `by_item` | tree-sitter finds functions, types, constants and macros. Items over 40 lines are split |
| Keyword | [`keyword.rs`](../crates/retrieval/src/keyword.rs) | BM25. `WalkBuilder` is indexed whole and as `walk`, `builder` |
| Hybrid | [`systems.rs`](../crates/retrieval/src/systems.rs) `merge` | Reciprocal rank fusion of the best 100 of each |
| Contextual | `chunk.rs` `with_context` | Adds a line such as `// ignore-0.4.25 walk WalkBuilder::hidden`. Usually a model writes this context; here it comes from the parser, for free |
| Reranked | `embed.rs` `Reranker` | A model reads the question together with each of the best 30 chunks of Contextual |
| Graph | `systems.rs` `Graph` | If the question asks who uses a function, callers go first |

The embedding model is all-MiniLM-L6-v2: small, general, and not trained mainly on code.
The reranker is ms-marco-MiniLM-L6-v2, trained on web searches.

## The questions

They come from the code, so no person or model chose what counts as right.

| Kind | Question | Answer | Source |
|---|---|---|---|
| Meaning | "Yields only entries which satisfy the given predicate…" | `filter_entry` | First sentence of its documentation |
| Name | "Where is `find_short` defined?" | that function | Parser |
| Usage | "Which functions use `Match::is_whitelist`?" | all users | rust-analyzer, which resolves names and types like the compiler |

- **All documentation comments are removed before indexing.** Otherwise the first kind would only be a search
  for an identical sentence.
- 100 questions of each kind are for development, and 200 for the test. They were picked by hash.
- Settings were chosen on the development questions. The published numbers are from the test questions.

## The score

Each system fills 8,000 characters with its best results. A function counts as found if its first ten
lines are there, or all of it if it is shorter.

The limit is on characters and not on the number of chunks. With "the best 10 chunks", larger chunks would win
by being larger.

## Result

Share found, with 95% intervals, on 200 questions of each kind:

| System | Meaning | Name | Usage |
|---|---|---|---|
| Basic | 43% (36–50) | 62% (55–68) | 35% (28–41) |
| Code-aware | 68% (62–75) | 94% (91–97) | 46% (40–53) |
| Keyword | 40% (33–47) | 99% (97–100) | 82% (76–86) |
| Hybrid | 61% (54–68) | 99% (97–100) | 71% (65–77) |
| Contextual | 67% (60–73) | 98% (96–100) | 66% (60–72) |
| Reranked | 63% (56–70) | 100% (99–100) | 68% (62–74) |
| Graph | 67% (60–73) | 98% (96–100) | 97% (94–99) |

Change against a simpler system, in points, compared question by question:

| Change | Meaning | Name | Usage |
|---|---|---|---|
| Basic → code-aware | +26 (+18 to +34) | +32 (+26 to +40) | +11 (+7 to +16) |
| Code-aware → keyword | −28 (−36 to −22) | +4 (+1 to +8) | +35 (+29 to +42) |
| Keyword → hybrid | +21 (+16 to +27) | 0 (−2 to +2) | −10 (−16 to −5) |
| Hybrid → contextual | +6 (+1 to +11) | 0 (−2 to +2) | −5 (−10 to 0) |
| Contextual → reranked | −4 (−9 to +2) | +2 (0 to +4) | +2 (−1 to +5) |
| Contextual → graph | 0 | 0 | +31 (+25 to +37) |

### What it means

1. **Chunk boundaries matter most.** The first step uses the same model and the same limit. Only the cuts
   changed.
2. **Hybrid is a compromise.** It is never clearly the best of its two parts: 61% against 68% on meaning, and 71%
   against 82% on usage. Its strength is that it is never bad. That makes it a sensible default when you don't
   know the question, and a poor one when you do.
3. **Context helps one kind and hurts another.** The added names help match a description. They also make a
   function look like a user of its own type.
4. **This reranker isn't worth its time.** It takes about 0.6 seconds per question on 4 cores, and only questions about names
   may gain. Its training on web searches is a likely reason, but that wasn't tested. A reranker trained on code may do better.
5. **So choose the search by the question.** The graph system does it for one kind, and gains 31 points there.
   Doing it for the others is the next step; an agent that picks its own tool is one way.

### And without RAG?

The searched code has 1,161,370 characters. At roughly 4 characters per token, that is 290,000 tokens for each
question, or about $1.16 at $4 per million input tokens before caching. The 8,000 characters used here cost less
than a cent. This is an estimate. Whether answers from the full code would be better has not been measured.

## Limits

- **One codebase, in one language,** with unusually good names and documentation.
- **The questions are not from users.** Documentation sentences are more precise than what people type. "Usage"
  questions have one fixed form, and the graph search looks for that form, so 97% is close to its best case.
- **The graph works by name.** It can't know the type of `x` in `x.build()`, and doesn't see calls inside macros.
- **One small embedding model.** It reads 256 tokens per chunk and ignores the rest. A model trained on code
  could change the order of the systems.
- **Finding is not answering.** The effect on a model's final answers needs a paid model, and is not measured.
- **Not built yet:** agentic search.

## Repeat it

```sh
cargo run -p retrieval -- fetch
cargo run -p retrieval -- test
```

The code versions are fixed in [`corpus/Cargo.lock`](../corpus/Cargo.lock), the models by their checksums. The questions
are in [`questions.json`](../crates/retrieval/questions.json); `retrieval questions` makes them again and needs
`rust-analyzer`. The score of every question is in [`results/retrieval.json`](../results/retrieval.json).

## Exercises

1. Send name and usage questions to keyword search, and the rest to embeddings. Decide from the text alone. Does it
   beat every single system? Use `retrieval dev`.
2. Give one of the two searches in `merge` more weight. Can hybrid beat both of its parts on meaning?
3. Halve `BUDGET`. Which system suffers most, and why?
