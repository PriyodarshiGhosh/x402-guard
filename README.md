# x402-guard

**Spending limits and payment receipts for AI agents using x402.**

x402 lets software pay for APIs over HTTP. This repository contains a local TypeScript x402 payer and proxy, plus an early Rust/PostgreSQL tenant control plane. In the Docker test setup, the control plane reserves tenant budget and records payment outcomes while the local Node gateway holds the test wallet key and signs payments. See [ARCHITECTURE.md](ARCHITECTURE.md) for the intended product architecture and remaining work.

> Early testnet prototype. This repository currently demonstrates Base Sepolia test USDC; it is not audited or intended to protect production funds.

## What it does

- Sets per-payment and rolling hourly/daily spend limits.
- Stops repeated requests to the same endpoint with a circuit breaker.
- Pauses first-time recipients and unusual price increases for human approval.
- Records attempts, decisions, transaction hashes, and agent/task/customer IDs in SQLite.
- Exports the ledger to CSV.
- Can send approval notifications to Slack or Discord via an incoming webhook.

The TypeScript payer wraps [`@x402/fetch`](https://www.npmjs.com/package/@x402/fetch) and checks payments through `@x402/core`'s `onBeforePaymentCreation` hook. It reads a test wallet key from `.env` and signs locally; never use a funded mainnet key with this prototype. In control-plane mode, the Rust service owns tenant policy, durable budget reservations, approvals, and receipts, while the customer-run gateway keeps the wallet key locally. The example policy uses Base Sepolia USDC, a $0.05 per-payment cap, $5 rolling hourly budget, $20 rolling daily budget, and a repeat limit of three endpoint attempts per 10 seconds.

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

## Rust product path

The multi-tenant Rust control plane is under `rust/`. To start PostgreSQL and apply the local runtime-role, reservation, and approval migrations, run:

```bash
scripts/rust-local.sh up
```

The helper is safe to rerun and does not remove the database volume. Use `scripts/rust-local.sh check` to format-check and compile the workspace, and `scripts/rust-local.sh run` to start the service on port 4025.

For a local smoke setup, copy `rust/policies/base-sepolia.example.json` to a private working file and replace the all-zero recipient with the seller's `PAY_TO` address. Bootstrap one tenant with the local admin database connection:

```bash
cp rust/policies/base-sepolia.example.json /tmp/x402guard-policy.json
DATABASE_URL=postgres://x402guard:local-development-only@127.0.0.1:54329/x402guard cargo run --manifest-path rust/Cargo.toml -p x402-guard-control-plane --bin bootstrap_tenant -- demo owner@example.com development /tmp/x402guard-policy.json
```

The bootstrap command prints a gateway credential once. Keep it private. Update the tenant policy to allow the seller address from `.env` by adding a new immutable policy version:

```bash
scripts/set-tenant-policy.sh demo development owner@example.com
```

The helper starts from the Base Sepolia example policy, replaces the recipient allowlist with that seller address, and removes its temporary policy file afterward.

Run the control plane with the restricted runtime role:

```bash
DATABASE_URL=postgres://x402guard_runtime:local-runtime-only@127.0.0.1:54329/x402guard cargo run --manifest-path rust/Cargo.toml -p x402-guard-control-plane --bin x402-guard-control-plane
```

It exposes liveness at `/healthz`, database readiness at `/readyz`, and tenant-authenticated policy, reservation, payment-ledger, summary, and pending-approval endpoints. Local Compose credentials are for development only.

The Rust API has fail-closed reservation routes: `POST /api/v1/gateway/reservations`, `POST /api/v1/gateway/reservations/{id}/signing`, and `POST /api/v1/gateway/reservations/{id}/outcome`. It enforces tenant-scoped per-payment/hour/day limits and endpoint repeat limits and persists reservations/outcomes. A first-time recipient or price spike creates a tenant-scoped approval request.

The local proxy can use the Rust control plane as its authoritative budget store. Set both `CONTROL_PLANE_URL` and the one-time `GATEWAY_TOKEN` in your private `.env`; leave both unset to run the original TypeScript/SQLite demo. The proxy reserves against Postgres and claims the reservation before the existing local EVM signer can create a payment. Settlement outcomes go back to Postgres, and the dashboard reads that tenant's Rust ledger. Customer wallet keys stay in the local gateway process. A pending approval appears in the dashboard and can notify Slack/Discord. An operator can decide in the dashboard with a separate `APPROVAL_REVIEW_TOKEN` plus their tenant account email, or use the `approval_admin` CLI. A gateway credential alone cannot approve a payment.

On a database volume that already has PostgreSQL running, apply migrations 0003 and 0004 with `scripts/rust-local.sh migrate`.

For the local approval flow, list pending requests and decide one using the email of an owner/admin/operator who belongs to that tenant:

```bash
DATABASE_URL=postgres://x402guard:local-development-only@127.0.0.1:54329/x402guard cargo run --manifest-path rust/Cargo.toml -p x402-guard-control-plane --bin approval_admin -- list owner@example.com
DATABASE_URL=postgres://x402guard:local-development-only@127.0.0.1:54329/x402guard cargo run --manifest-path rust/Cargo.toml -p x402-guard-control-plane --bin approval_admin -- decide APPROVAL_UUID approve owner@example.com
```

After approval, the gateway must retry the identical reservation request with the same idempotency key. The approval is bound to a hash of the original payment proposal; changing its amount or destination requires a new approval.

Reservation JSON uses `amount_atomic` as a decimal string, for example `"10000"` for 0.01 USDC. The gateway must call `/signing` successfully before it invokes a signer. If the signer or settlement result is uncertain, record `pending`; that reservation stays counted until a terminal `settled` or `failed` outcome.

### Docker test deployment

The repository includes Docker build targets for the Rust control plane and local payer gateway. Keep `.env` private and set `EVM_PRIVATE_KEY` to a dedicated Base Sepolia test key. Bootstrap a tenant once with the steps above, then save the printed token as `GATEWAY_TOKEN` in `.env`. Compose configures the gateway to reach the control plane at `http://control-plane:4025` over the private Compose network; `CONTROL_PLANE_URL` in `.env` is for running the gateway directly on the host. Start the services with:

```bash
docker compose up -d --build control-plane gateway
```

The command also starts the sample paid seller. Its default price is $0.01; set `SELLER_PRICE=0.03` in `.env` to trigger the configured price-spike approval after the existing $0.01 settlements. The browser dashboard defaults to the internal seller URL, and the Rust control plane allows that exact HTTP hostname only in this local Compose setup. Open [http://127.0.0.1:4024/dashboard](http://127.0.0.1:4024/dashboard) with the default ports. If a host port is already occupied, set `PROXY_PORT` or `CONTROL_PLANE_PORT` in `.env` to an available port; for example, `PROXY_PORT=4027` makes the dashboard available at `http://127.0.0.1:4027/dashboard`. Compose's internal service ports stay unchanged. The first time you approve or deny a payment, enter an owner/admin/operator email and the separate review token from `.env`. Create the review token with `openssl rand -hex 32`; do not reuse the gateway token. Set `APPROVAL_WEBHOOK_URL` for Slack or Discord notifications. To include a dashboard link in that message, set `DASHBOARD_PUBLIC_BASE_URL` to an HTTPS tunnel or deployment URL that protects access.

The CLI remains available for approval review:

```bash
docker compose exec -e DATABASE_URL=postgres://x402guard:local-development-only@postgres:5432/x402guard control-plane /app/approval_admin list owner@example.com
docker compose exec -e DATABASE_URL=postgres://x402guard:local-development-only@postgres:5432/x402guard control-plane /app/approval_admin decide APPROVAL_UUID approve owner@example.com
```

The Compose file exposes PostgreSQL, seller, and gateway only on localhost and uses development passwords. It is a local test deployment; a hosted service still needs customer sign-in, operator browser approvals, a durable integration secret store, HTTPS termination, backups, deployment secrets, and security review. The wallet signer currently runs in the Node gateway while Rust owns tenant policy, durable reservations, and the shared receipt ledger; the native Rust signer rewrite remains a separate milestone.

## Use as a local agent proxy

Start the proxy in another terminal:

```bash
npm run start:proxy
```

Open the local dashboard at [http://127.0.0.1:4024/dashboard](http://127.0.0.1:4024/dashboard). It shows spend and receipts, supports search/filter/CSV export, and includes a form for starting a guarded paid request. The wallet key stays in the proxy process and is never sent to the page. Start the proxy with `APPROVAL_UI_ENABLED=1` to review first-time vendor and price-spike requests in the browser; otherwise the proxy asks for approval in its Terminal. Keep `APPROVAL_PUBLIC_BASE_URL` blank when using the local approval inbox.

Send a paid request through `http://127.0.0.1:4024/fetch`:

```bash
curl -X POST http://127.0.0.1:4024/fetch -H 'content-type: application/json' -d '{"url":"http://localhost:4021/paid","agent_id":"research-agent","task_id":"weather-summary","customer_id":"customer-42"}'
```

With the legacy local SQLite guard, the first payment to a recipient asks for approval in the payer terminal by default. In Rust control-plane mode, approval appears in the tenant dashboard and can be decided by an authorized operator.

## Receipts

```bash
npm run receipts:csv
```

This writes `receipts.csv`. Set `AGENT_ID`, `TASK_ID`, and `CUSTOMER_ID` in `.env` as defaults, or pass them per proxy request. Set `BUDGET_GROUP_ID` to share a rolling budget across agents, and `LEDGER_PATH` to select a different SQLite file.

## Slack or Discord approval notifications

Set `APPROVAL_WEBHOOK_URL` in `.env` to an incoming Slack or Discord webhook. In the Rust control-plane deployment, set `DASHBOARD_PUBLIC_BASE_URL` to an HTTPS-accessible dashboard URL to include a review link in the notification. For the legacy remote approval flow, use `APPROVAL_PUBLIC_BASE_URL`. Never commit `.env` or share webhook URLs.

## Fail-closed behavior

In Rust control-plane mode, the wallet hook continues only after the tenant policy allows the payment, PostgreSQL commits a reservation, and the pre-sign claim succeeds. If approval, the database, or policy checks fail, no payment is signed. Uncertain settlement remains pending and continues counting against the tenant's budget.

## Requirements and setup

- Node.js 22.13 or newer (uses Node's built-in SQLite module)
- A Base Sepolia wallet with test USDC for the demo

Copy `.env.example` to `.env` and configure the test wallet. Never put a funded mainnet key in this project. The SQLite database, `.env`, build output, and CSV export are ignored by Git.

## Project status

The repository includes a runnable TypeScript Base Sepolia demo and an early Rust tenant control plane wired to the local Node gateway, dashboard, approvals, and Docker Compose test deployment. The Docker/PostgreSQL/Rust-backed path still needs a complete live end-to-end run with local test wallet and tenant credentials. The wallet signing adapter is still Node/TypeScript rather than native Rust. There is no customer signup/login or tenant provisioning UI, production deployment, mainnet support claim, or security audit. See [SESSION_HANDOFF.md](SESSION_HANDOFF.md) for the latest implementation and local troubleshooting context.

Issues and feedback are welcome, especially from developers building agents that make x402 payments.

## License

MIT. See [LICENSE](LICENSE).
