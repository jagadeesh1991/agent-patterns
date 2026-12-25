# semantic-cache

Reuses the answer to an earlier question when a new one means the same, and refuses when that isn't safe. The question
behind it: **how often is the reused answer the answer to something else?**

**Often. With real questions, even the strictest setting gave 6% wrong answers and reused only 6% of what it could.** Use
it only where a wrong answer is cheap or a person sees the match.

## Result

Pairs of texts that people labeled as "same meaning" or not. Test pairs, never used to choose anything:

| Setting | Quora: reused | Quora: wrong | Swapped words: reused | Swapped words: wrong |
|---|---|---|---|---|
| Similarity 0.90 | 41.7% | 21.2% (19.5–23.1) | 94.9% | 54.7% (53.3–56.2) |
| Similarity 0.90, no difference | 30.5% | 15.6% (13.7–17.6) | 38.2% | 6.8% (5.4–8.6) |
| Similarity 0.98 | 7.3% | 10.3% (7.4–14.3) | 63.3% | 47.2% (45.3–49.1) |
| Similarity 0.98, no difference | 5.7% | **6.2%** (3.8–10.2) | 28.8% | **5.5%** (4.0–7.5) |

*Reused:* share of the pairs with the same meaning that were recognized. *Wrong:* share of the reused answers that
belong to another question, with the 95% range. *Quora:* 10,000 pairs of real questions. *Swapped words:* 5,000 pairs from
[PAWS](https://github.com/google-research-datasets/paws), made to fool models.

- **A vector hardly sees word order.** "From Rome to Paris" and "from Paris to Rome" are almost the same to it.
- **Simple rules help most where vectors fail.** The check for differences compares numbers, names, negations, opposites
  and word order. On swapped words, it cuts wrong answers from 54.7% to 6.8%.
- **A threshold doesn't carry over.** 0.98 was the lowest with at most 5% wrong on both development sets, where it gave
  2.9% on Quora. On the test pairs it gave 6.2%. The development number came from only 70 hits.
- **Read the numbers with care.** The model was partly trained on Quora pairs, which flatters it. The labels have mistakes,
  which does the opposite: even among pairs with exactly the same words, 4 of 20 are labeled as different.

All thresholds: [`results/semantic-cache.txt`](../../results/semantic-cache.txt). Repeat them, in about four minutes:

```sh
cargo run -p semantic-cache -- fetch    # the model and the pairs, checked against checksums
cargo run -p semantic-cache -- dev
cargo run -p semantic-cache -- test
```

**A note on the test:** the first test run used 3,000 Quora pairs and had only 72 hits. I enlarged both test sets and changed
nothing else.

## What must match exactly

Similarity counts only between questions of the same *scope*: same customer, model, system prompt and settings. These
requests are never answered from the cache:

| Request | Reason |
|---|---|
| Part of a conversation | "And the second one?" means something else each time |
| Has tools | An old reply must not repeat an action |
| Has "today", "latest" and similar words | The right answer changes |
| Has more than text | Only text is compared |

A hit also returns the earlier question, so that an interface can show "Answered before: …".

## Use it

```rust
let (scope, question) = Scope::of("team-a", &request)?;    // or the reason why it is unsuitable
let vector = embedder.embed(&[question.clone()])?.remove(0);
match cache.look_up(&scope, &question, &vector, Instant::now()) {
    Lookup::Hit { answer, question, similarity } => { /* reuse it */ }
    Lookup::Refused { question, difference } => { /* similar, but not safe: ask the model */ }
    Lookup::Miss => { /* ask the model, then cache.insert(..) */ }
}
```

## Limits

- Not connected to the [gateway](../gateway/README.md). With these results, it would have to be opt-in per route.
- The pairs show how often one comparison goes wrong. A cache compares with many earlier questions, so it has more chances to
  find a wrong one.
- How much money it saves depends on how often your users repeat themselves. That was not measured.
- The lists of negations, opposites and time words are short, and English only.
- Entries are kept in memory and compared one by one.
