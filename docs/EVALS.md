# Evals and regression gate

An agent or a search gives different scores on different tasks, and sometimes on the same task. So "it went
from 71% to 74%" is not yet a finding. [`crates/evals`](../crates/evals) answers two questions: how sure is a
score, and did a change make it worse?

## How sure is a score?

`mean` returns the score and a 95% interval from a bootstrap: draw as many tasks again from the same list,
10,000 times, and see how much the mean moves. A test checks that such intervals contain the true value about
95% of the time.

**Repeated runs are not extra tasks.** Ten runs of one task tell you about that task. `from_runs` therefore
averages them first. Counting them as ten tasks would make the interval much too narrow.

## Did it get worse?

`difference` compares task by task. Some tasks are hard for every version, and comparing pairs removes that
variation. The test `pairing_finds_what_separate_intervals_hide` has a real improvement that two separate
intervals would miss.

`gate` then gives one of three verdicts:

| Verdict | Meaning | In CI |
|---|---|---|
| Pass | A drop larger than the tolerance is ruled out | passes |
| Regressed | The whole interval is below zero | fails |
| Unclear | Too few tasks to tell | fails |

Many gates know only two. Then "too few tasks to tell" passes, and a small eval set approves everything.

Leaving out a task that the baseline has is an error. Otherwise a change could pass by not running what it breaks.

## Does the gate work?

A gate that never fails looks the same as a gate that is broken. So CI also runs it on a sabotaged search, which no
longer splits `WalkBuilder` into `walk` and `builder`:

```
$ retrieval gate
keyword search: pass, change in points +0 (+0 to +0)
$ retrieval gate --sabotage
keyword search: REGRESSED, change in points -16 (-19 to -13)
```

CI fails if the sabotaged version gets through.

## Limits

- The gate covers keyword search only, because it is quick and needs no model download.
- That search is deterministic. The gate has not yet been used on a model whose answers vary.
- Percentile intervals are too narrow below about 20 tasks.
- With many comparisons, some will look significant by chance. Nothing corrects for that here.
- There is no LLM judge yet. It needs a paid model, and labels by a person to check it against.
