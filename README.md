# x402-guard

A small local safety wrapper for x402 v2 payments on Base Sepolia. It wraps `@x402/fetch` and runs checks in `@x402/core`'s `onBeforePaymentCreation` hook, before an EVM payment is signed.

## What the lock checks

- **Budgets:** defaults to $0.05 per payment, $5 per agent in a rolling hour, and $20 per agent in a rolling day. Use the same `AGENT_ID` across cooperating sub-agents to share one budget.
- **Repeat breaker:** allows 3 attempts per normalized endpoint within 10 seconds; attempt 4 is blocked before signing. Query strings are removed from the endpoint key.
- **Price spike:** if a payment is over 3x the median of the last 10 settled payments to the same recipient and endpoint, it pauses for human approval.
- **New recipient approval:** the first payment to a recipient pauses for human approval. By default, type `APPROVE` in the paying terminal; any other answer denies it. Optionally, set up remote review links for Slack/Discord.
- **Ledger:** SQLite stores payment attempts, outcomes, transaction hashes, agent/task/customer IDs, and policy denials. SQLite lock waits are capped at 750 ms; database or policy errors abort payment creation.

The lock accepts Base Sepolia USDC only. x402 core's own $1 per-payment default remains active as another cap.

## Run

Requires Node.js 22.13+ (for built-in SQLite), `npm install`, and a funded Base Sepolia test wallet in `.env`.

```bash
npm run build
npm start
```

In another terminal, start the agent proxy:

```bash
npm run start:proxy
```

Agents can now send a JSON request to `http://127.0.0.1:4024/fetch`:

```bash
curl -X POST http://127.0.0.1:4024/fetch \
  -H 'content-type: application/json' \
  -d '{"url":"http://localhost:4021/paid","agent_id":"research-agent","task_id":"weather-summary","customer_id":"customer-42"}'
```

For a direct smoke request, `npm run pay` uses `X402_URL` from `.env`. The first payment to a recipient asks for approval. The client records the result in `spend.sqlite`.

## Show the loop breaker

With a few cents of **test USDC** in the wallet, run this in the payer terminal:

```bash
npm run demo:loop
```

It attempts the paid endpoint 15 times. The first 3 requests can pay; call 4 and later are denied before the client signs. Keep this pointed at Base Sepolia and use the dedicated test wallet.

## Receipt export

```bash
npm run receipts:csv
```

This writes `receipts.csv` in the current folder. Set `AGENT_ID`, `TASK_ID`, and `CUSTOMER_ID` in `.env` as defaults, or pass `agent_id`, `task_id`, and `customer_id` per proxy request. `BUDGET_GROUP_ID` is the shared rolling-budget key; keep it the same for all sub-agents that share a wallet. Set `LEDGER_PATH` to use another local SQLite file.

## Optional Slack / Discord alert

Set `APPROVAL_WEBHOOK_URL` to an incoming webhook URL in `.env`. The lock posts pending and final decisions. Keep the URL private.

For remote Approve/Deny links:

1. Start a Cloudflare Quick Tunnel to **only** the approval port and restrict it to your email (requires `cloudflared` 2026.9.2+):

   ```bash
   cloudflared tunnel --url http://127.0.0.1:4023 --allowed-mail you@example.com
   ```

2. Copy the printed `https://...trycloudflare.com` URL into `.env` as `APPROVAL_PUBLIC_BASE_URL`, and set your Slack or Discord `APPROVAL_WEBHOOK_URL` there.
3. Start or restart `npm run start:proxy`. Keep the tunnel running in its terminal.

Do not tunnel the paid proxy on port 4024. The approval page uses a random one-use token and expires after two minutes. If the public base URL is blank, approval stays in the local terminal.

## Fail-closed behavior

Only successful policy evaluation and a committed SQLite budget reservation allow the x402 hook to continue to signing. Invalid payment data, a policy error, SQLite busy timeout, or required webhook failure blocks payment creation. If the process exits while a payment is in an uncertain state, its `reserved` amount stays counted until a human resolves the ledger; this is conservative by design.
