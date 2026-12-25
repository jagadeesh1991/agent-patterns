# guardrails

Hides secrets and personal data before a request reaches an AI model, and puts the personal data back into the answer. The
question behind it: **what still gets through?**

**Names and addresses do, almost always. Where a rule exists, 95% of the values were hidden.** So this layer
lowers the risk of a leak, but it doesn't make a text anonymous.

```text
Program:  Write to ana@example.com, password: Tr0ub4dor&3
Model:    Write to [EMAIL_1], password: [SECRET_1]
Answer:   I wrote to [EMAIL_1]
Program:  I wrote to ana@example.com
```

## Result

2,891 finance documents in English that I didn't write and didn't use to improve the rules
([source](https://huggingface.co/datasets/gretelai/synthetic_pii_finance_multilingual), synthetic, Apache-2.0):

| Kind | Values | Hidden | Alarms, shape only | Alarms, with proof |
|---|---|---|---|---|
| API key | 54 | 90.7% | 413, with passwords | 83, with passwords |
| Password | 47 | 61.7% | | |
| Email address | 277 | 96.8% | 495 | 497 |
| IBAN | 69 | 100.0% | 92 | 3 |
| Card number | 82 | 96.3% | 334 | 13 |
| US social security number | 79 | 93.7% | 532 | 5 |
| IP address | 123 | 98.4% | 639 | 17 |
| Date of birth | 116 | 94.0% | 6 | 6 |
| Phone number | 463 | 97.2% | 4,678 | 224 |
| **Name** | 3,730 | **0.2%** | | |
| **Street address** | 2,194 | **0.5%** | | |

*Hidden:* the whole value was replaced. *Alarms:* something was replaced that has no label. Many of these are real but
unlabeled: all email alarms that I looked at were email addresses.

- **Proof removes most false alarms.** Without email, alarms fall from 6,694 to 351, and 95.3% of the values are still hidden
  instead of 96.0%. In 14.7 million bytes of real Rust code, they fall from 8,251 to 67.
- **Passwords are the weak spot.** Many stand in a text without the word "password", and then nothing gives them away.
- **Rules can't find names.** That needs a language model, which has its own mistakes. Not done yet.

All numbers, also for the kinds without a rule: [`results/guardrails.txt`](../../results/guardrails.txt). Repeat them:

```sh
cargo run -p retrieval -- fetch --code-only                  # the Rust code
cargo run -p guardrails --example measure -- fetch           # the documents, checked against checksums
cargo run -p guardrails --example measure -- dev miss        # lists each mistake
cargo run -p guardrails --example measure -- test
```

## What counts as proof

| Kind | Proof, or a word such as "card" right before it |
|---|---|
| Card | Check digit, or groups of four digits |
| IBAN | Check digits, and the length that the country uses |
| Social security number | Dashes, and a number range that is in use |
| IP address | Public, and not just small numbers as in a version |
| Phone | International prefix or national format, and not a date |
| API key | The prefix of a known provider, a name such as `api_key`, or a long random text |
| Password | A name such as `password`, and a digit with two more kinds of characters |

## Decisions

| Decision | Reason |
|---|---|
| Personal data comes back, secrets don't | A person needs the address in the letter. Nobody needs the password in an answer |
| The same value gets the same placeholder | The model can still tell that two are the same |
| Numbers follow the order of the text | A growing conversation keeps its beginning, so prompt caching still works |
| Thinking blocks stay as they are | The API rejects changed ones |

## Use it

In the [gateway](../gateway/README.md), per team: `hide_private_data = true`. The header `x-gateway-hidden` says how many
values were hidden. Or as a library:

```rust
let mut vault = Vault::default();
vault.hide_request(&mut request);
let mut answer = send(request)?;
vault.restore_answer(&mut answer);
```

## Limits

- It reads the system prompt and the messages. Tool definitions, metadata, images and PDF files pass unread.
- A value that is split over two messages, or written in words, is not found.
- Not measured: whether answers get worse when the model sees placeholders.
- Rules and tests are for English. Social security numbers are the American ones.
- It doesn't stop prompt injection. That is a different project, the attack range.
