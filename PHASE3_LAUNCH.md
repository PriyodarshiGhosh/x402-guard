# Phase 3 launch kit

## 60-second recording

Use a fresh ledger so this clip always shows three small test payments followed by the fourth-call block. Keep `npm start` running for the seller on port 4021. In a second terminal, record the payer run:

```bash
APPROVAL_PUBLIC_BASE_URL= LEDGER_PATH=./phase3-recording-01.sqlite npm run demo:loop
```

Approve the first-recipient prompt in the terminal. The testnet demo makes three $0.01 payments; calls 4–15 are denied before signing. Keep the screen on the demo terminal and do not show `.env` or webhook URLs. Use a fresh `LEDGER_PATH` filename if you record another take.

| Time | Screen | Narration / caption |
| --- | --- | --- |
| 0–5 sec | Title: “A runaway agent loop can repeat paid requests” | “x402 makes it easy for an agent to pay for an API. What if its loop gets stuck?” |
| 5–13 sec | `npm run demo:loop`; show the first-recipient approval | “This is x402-guard, running on Base Sepolia test USDC.” |
| 13–28 sec | Calls 1–3 return HTTP 200 | “Three one-cent test payments settle.” |
| 28–43 sec | Calls 4–15 show “BLOCKED before signing” | “The fourth request hits the circuit breaker. The wallet signs no more payments.” |
| 43–52 sec | Show `npm run receipts:csv` and the three settled / twelve blocked rows | “The ledger keeps the receipts and the blocked attempts.” |
| 52–60 sec | End card: repo name, MIT, “What guardrail would you need?” | “I built this to explore agent payment safety. Are you running into this problem?” |

Keep the narration honest: this clip uses a local test seller and free test USDC; it does not claim production or mainnet usage.

## Draft X post

> I built x402-guard, a small local safety wrapper for x402 agent payments. In a Base Sepolia test, a loop requested the same one-cent endpoint 15 times: three payments settled, and call 4 onward was stopped before signing. It also keeps a local receipt ledger. MIT licensed. Are you seeing this kind of failure mode, or am I overthinking it?

## Draft Reddit post (r/AI_Agents)

> I built a small x402 payment guard after wondering what happens when an agent gets stuck retrying a paid endpoint. In a Base Sepolia demo, three one-cent test payments settled and the fourth repeat was blocked before signing; later attempts were logged too. It keeps a local SQLite ledger and can pause a first-time recipient for approval. I haven't tested this with production users. Is runaway spend a problem you're planning for, or is this overkill?

## Draft x402 community Slack post

> Sharing a small MIT project: x402-guard wraps the x402 fetch client and checks repeat calls, rolling spend budgets, and first-time recipients before signing. The Base Sepolia demo blocks call 4 after three one-cent payments and records outcomes in SQLite. Remote Slack/Discord approval is optional and still needs end-to-end testing. What guardrails would matter most in a real agent workflow?

Publish only after the GitHub repository is public and the recording has been reviewed for private keys, webhook URLs, and any personal notifications.
