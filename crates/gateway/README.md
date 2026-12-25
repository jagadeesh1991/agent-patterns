# gateway

Sits between your programs and the Claude API:

- **Repeats** calls that failed, and waits as long as the API asks.
- **Switches** to another model when the first is down, and leaves a failing model alone for a while.
- **Stops a team at its budget**, also when a hundred calls run at once.

Programs keep their SDK. They change the address and the key.

## Does it help?

A simulation: 6,000 requests in ten minutes against an API that fails on purpose. Requests lost, mean of ten runs:

| Way | Errors | Silence | Rate limit | Both down |
|---|---|---|---|---|
| One try | 21.58% | 21.58% | 51.04% | 11.82% |
| Retries | 19.88% | 13.29% | 50.83% | 9.89% |
| Retries, second model | **0.00%** | 13.23% | **0.00%** | **9.76%** |
| All, with pause | **0.00%** | **0.00%** | **0.00%** | 11.00% |

Errors and silence hit the first model for 2 minutes. The rate limit accepts 5 of 10 calls per second. Both models are
down for 1 minute. In every scenario, 2% of the other calls fail too.

- **Retries alone hardly help in an outage**, because it lasts longer than a request can wait.
- **Silence is worse than errors.** Three tries of 20 seconds use up the 60 seconds a request has, so the second model is
  never asked. Pausing the silent model fixes that.
- **The pause has a price.** When both models are down, it loses 11.00% instead of 9.76%, because the gateway notices the
  recovery later.

And 100 programs that share a budget of $20:

| Way | Spent |
|---|---|
| Check the balance, call, then add the price | $23.01 |
| Set the highest possible price aside first | $19.90 |

All numbers, with ranges, calls and times: [`results/gateway.txt`](../../results/gateway.txt). Repeat them with
`cargo run -p gateway --example simulate`. It uses the real gateway code with a virtual clock, takes seconds, and gives the
same numbers each time. CI compares them.

**Not measured:** real outages. The failures are invented, and no real API was called.

## Run it

```sh
export ANTHROPIC_API_KEY=...    # the key of the gateway; the programs never see it
cargo run -p gateway -- crates/gateway/example.toml

curl http://127.0.0.1:8080/v1/messages -H 'x-api-key: demo-key' \
  -d '{"model": "claude-opus-5-6", "max_tokens": 1000, "messages": [{"role": "user", "content": "Hello"}]}'
curl http://127.0.0.1:8080/budget -H 'x-api-key: demo-key'
```

With an SDK, set `ANTHROPIC_BASE_URL=http://127.0.0.1:8080` and use the key of your team. Replies carry
`x-gateway-model`, `x-gateway-tries` and `x-gateway-cost-usd`. The [example configuration](example.toml) explains routes and
teams. It holds hashes of the keys, not the keys. Replace `demo-key` before others can reach the gateway, and put HTTPS in
front of it.

## How it works

```mermaid
flowchart LR
    P[program] -->|team key| B{money left for<br>the worst case?}
    B -->|no| R[402]
    B -->|set aside| M1[first model]
    M1 -->|answer| C[pay the real price]
    M1 -->|error| W[wait, up to 3 tries] --> M1
    M1 -->|still failing, or paused| M2[next model] --> C
```

| Decision | Reason |
|---|---|
| Set money aside before each try | A check alone lets every running call pass together |
| One token per byte as the upper limit | Safe without asking the API to count first; about four times too high for English |
| Refuse what has no upper limit | Web search, images, documents and fast mode can cost more than the request shows |
| A timeout counts as spent | The API may have done the work and billed it |
| Pause a model when half of the calls it was sent fail | See below |
| Don't retry a wrong request | It fails the same way each time |
| Tell the client's SDK not to retry | It would repeat what the gateway has already repeated |

**A bug that the simulation found.** The first version paused a model after five failures in a row. Errors come at once and
answers take seconds, so when 100 programs start together, the first results can all be errors, and a healthy model was shut
out. A test now repeats that case.

## Hide private data

With `hide_private_data = true`, a team's secrets and personal data are replaced before a request leaves, and personal data
comes back in the answer. What that catches and misses: [guardrails](../guardrails/README.md).

## Limits

- No streaming, images, documents, server tools or beta features. It refuses them instead of ignoring them.
- Balances are kept in memory: a restart sets them to zero, and two gateways don't share them.
- Prices are in [`src/price.rs`](src/price.rs) and must be updated by hand. Models without a price are refused.
- All models come from one provider.
- A team can use up its own budget with one bad program. There is no limit per program.
- `max_tokens` counts in full while a call runs, so a high value blocks other calls of the team.
