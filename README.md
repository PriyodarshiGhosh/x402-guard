# x402-guard

**Spending limits and payment receipts for AI agents using x402.**

x402 lets software pay for APIs over HTTP. `x402-guard` is an open-source TypeScript wrapper that checks an agent's payment against local spending rules before the wallet signs it, then records the outcome in a local ledger.

> Early testnet prototype. This repository currently demonstrates Base Sepolia test USDC; it is not audited or intended to protect production funds.

## What it does

- Sets per-payment and rolling hourly/daily spend limits.
- Stops repeated requests to the same endpoint with a circuit breaker.
- Pauses first-time recipients and unusual price increases for human approval.
- Records attempts, decisions, transaction hashes, and agent/task/customer IDs in SQLite.
- Exports the ledger to CSV.
- Can send approval notifications to Slack or Discord via an incoming webhook.

The guard wraps [`@x402/fetch`](https://www.npmjs.com/package/@x402/fetch) and checks payments through `@x402/core`'s `onBeforePaymentCreation` hook. It does not custody funds. The demo is configured for Base Sepolia USDC, with a $0.05 per-payment cap, $5 rolling hourly budget, $20 rolling daily budget, and a repeat limit of three endpoint attempts per 10 seconds. These defaults can be changed in the source/configuration.

## Demo

The included loop demo sends three $0.01 test payments to a local x402 seller, then blocks call 4 onward before signing. It logs the settled and blocked attempts for receipt export.

```bash
npm install
cp .env.example .env
# Add a Base Sepolia test wallet private key to .env
npm run build
npm start
```

In another terminal:

```bash
npm run demo:loop
```

The demo uses testnet funds. Keep it on Base Sepolia and use a dedicated test wallet.

## Use as a local agent proxy

Start the proxy in another terminal:

```bash
npm run start:proxy
```

Send a paid request through `http://127.0.0.1:4024/fetch`:

```bash
curl -X POST http://127.0.0.1:4024/fetch -H 'content-type: application/json' -d '{"url":"http://localhost:4021/paid","agent_id":"research-agent","task_id":"weather-summary","customer_id":"customer-42"}'
```

The first payment to a recipient asks for approval in the payer terminal by default. For direct client testing, set `X402_URL` in `.env` and run `npm run pay`.

## Receipts

```bash
npm run receipts:csv
```

This writes `receipts.csv`. Set `AGENT_ID`, `TASK_ID`, and `CUSTOMER_ID` in `.env` as defaults, or pass them per proxy request. Set `BUDGET_GROUP_ID` to share a rolling budget across agents, and `LEDGER_PATH` to select a different SQLite file.

## Slack or Discord approval notifications

Set `APPROVAL_WEBHOOK_URL` in `.env` to an incoming webhook. For remote approval links, also set `APPROVAL_PUBLIC_BASE_URL` to the approval service's public URL. See the tunnel instructions and security notes below. Never commit `.env` or share webhook URLs.

## Fail-closed behavior

The payment hook continues to signing only after the policy check succeeds and the SQLite budget reservation is committed. Invalid payment data, policy errors, or a SQLite busy timeout block payment creation. If a process exits while a payment is in an uncertain state, its reservation remains counted until a human resolves the ledger.

## Requirements and setup

- Node.js 22.13 or newer (uses Node's built-in SQLite module)
- A Base Sepolia wallet with test USDC for the demo

Copy `.env.example` to `.env` and configure the test wallet. Never put a funded mainnet key in this project. The SQLite database, `.env`, build output, and CSV export are ignored by Git.

## Project status

This is a small, local-first prototype. It has been exercised against a local x402 seller on Base Sepolia. Slack/Discord approval delivery and remote approval links still need more end-to-end testing. There is no production deployment, mainnet support claim, security audit, or guarantee that every failure mode is covered.

Issues and feedback are welcome, especially from developers building agents that make x402 payments.

## License

MIT. See [LICENSE](LICENSE).
