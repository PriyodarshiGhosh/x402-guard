# Product architecture and delivery plan

## Product direction

Build a multi-tenant control plane for AI-agent payment policies, approvals, and receipts, paired with a customer-controlled Rust gateway that intercepts x402 requests and signs only after the applicable policy and budget checks pass.

The service must not receive or store a customer's wallet private key. A customer's gateway runs in their own machine, server, or cloud account and uses a signer they control. The hosted control plane stores policy, budget reservations, approval decisions, and receipts, but never signs a payment. This keeps wallet signing in the customer's trust boundary while allowing budgets to be shared across their agents.

The current TypeScript implementation remains the behavior reference until the Rust gateway reaches parity. Keep it runnable during the migration; remove it from the primary path only after the Rust version passes the same testnet scenarios.

## Customer experience

1. A customer creates a workspace and invites teammates.
2. They create an environment (for example, development or production) and configure a wallet address, supported network/token, payment limits, trusted vendors, and approval rules.
3. The dashboard issues a scoped gateway credential. It identifies the tenant and environment; callers do not get to choose their own `tenant_id`.
4. The customer runs the Rust gateway in their own environment and provides its credential and customer-controlled signer through their local secret manager.
5. Agents send paid HTTP requests through the gateway. Before signing, the gateway checks the tenant policy and asks the control plane to make an atomic budget reservation.
6. A first-time vendor or suspicious charge waits for a human decision in the dashboard or a tenant's Slack/Discord channel.
7. The gateway signs and retries only after approval. The settlement receipt and outcome are recorded under that tenant and environment.
8. Teammates can search activity, inspect the transaction, and export tenant-scoped receipts.

## System layout

```mermaid
flowchart LR
  Agent[Customer agent] --> Gateway[Customer Rust gateway]
  Gateway -->|request policy decision and reserve budget| API[Axum control plane]
  API --> DB[(PostgreSQL)]
  Gateway -->|x402 request with signed payment| Vendor[Paid API]
  Vendor -->|402 challenge and settlement receipt| Gateway
  Gateway -->|tenant-scoped receipt event| API
  User[Customer dashboard] --> API
  API --> Slack[Slack / Discord webhook]
```

### Trust boundaries

- **Customer gateway:** owns outbound x402 calls and has access to the customer's signer. Private keys stay here, outside the dashboard/control plane.
- **Control plane:** owns accounts, tenant policy, approvals, shared budget reservations, integrations, and receipts. It has no wallet signing capability.
- **Database:** contains tenant-scoped business data and encrypted integration secrets. Database queries are isolated by tenant in both application code and PostgreSQL row-level security.
- **Browser:** never receives wallet keys, webhook URLs, provider secrets, or unfiltered cross-tenant data.

If the gateway cannot verify its tenant credential, read the policy, reserve budget, or persist the required decision, it fails closed and does not sign. Reservation requests use idempotency keys so network retries cannot double-count or double-spend.

## Tenant model and data isolation

Use one PostgreSQL cluster with shared tables and a required `tenant_id` on every tenant-owned record. Enforce tenant isolation at two layers:

- Every repository method requires a tenant context and includes it in its SQL predicates.
- PostgreSQL row-level security checks a transaction-local tenant ID. The application connection role cannot bypass RLS.

Use tenant-aware foreign keys/unique constraints so records from one tenant cannot be linked to another tenant's project, agent, wallet, policy, integration, or payment. Background jobs and exports carry the tenant ID explicitly. Test the same account against two tenants and prove that reads, writes, approvals, and exports cannot cross the boundary.

Core entities:

- `tenants`, `memberships`, and roles (`owner`, `admin`, `operator`, `viewer`)
- `environments`, `projects`, and `agents`
- hashed, revocable `gateway_credentials` scoped to an environment
- `wallets` storing address/network/signer mode metadata only
- versioned `policies` and vendor allow/deny/approval rules
- `budget_reservations` and immutable `payment_attempts`/`receipts`
- `approval_requests` with expiry, decision, actor, and audit history
- tenant-scoped Slack/Discord integration records
- append-only `audit_events`

External API keys and webhook URLs are tenant-scoped secrets. Encrypt them with envelope encryption backed by a managed KMS in hosted deployments; do not log them or return them after creation. Gateway credentials are shown once, stored hashed, and rotatable/revocable.

## Proposed stack

- **Backend and gateway:** Rust, Tokio, Axum, Tower, `reqwest`, `serde`, `tracing`, and `rustls`.
- **Database:** PostgreSQL with SQLx migrations and connection pooling. Keep Postgres as the authoritative budget store so multiple agents share one atomic budget.
- **UI:** React + TypeScript (Vite) calling the Rust API. Rust is the policy/payment/backend language; using TypeScript in the browser keeps the UI straightforward and does not move signing or tenant policy out of Rust.
- **Notifications:** Slack and Discord incoming webhooks in the first hosted version. Store delivery state in a transactional outbox table and retry notifications without retrying a payment.
- **Local development:** Docker Compose for PostgreSQL and the services. Avoid Redis until measured load or a concrete queue need justifies it; PostgreSQL transactions and an outbox are enough for the first version.
- **Deployment:** publish versioned gateway/control-plane images. Host the control plane and managed PostgreSQL in one region first. Customers run the gateway container next to their agents and signer. Add a fully self-hosted control-plane option only after the hosted model is stable.

## x402 Rust integration decision

The x402 Foundation describes TypeScript, Python, and Go as its reference implementations, while Rust is an open-protocol implementation opportunity. [Foundation FAQ](https://github.com/x402-foundation/x402/blob/main/docs/faq.md)

There are two Rust directions to evaluate:

- The `x402-rs` crate family provides x402 types, EVM chain support, and `reqwest` payment middleware. Its published roadmap marks custom facilitator hooks as planned, so the key question for this product is whether the client has a stable pre-sign hook or requires a small adapter. [x402-rs](https://github.com/x402-rs/x402-rs) · [x402-reqwest API](https://docs.rs/x402-reqwest/latest/x402_reqwest/)
- `plug402` already documents a default-deny policy, pre-sign approval, and local receipt ledgers. It is currently at `0.1.0`, so treat it as an evaluation candidate, not as an assumed production dependency. Review its source, protocol vectors, signer ordering, concurrency behavior, and license before adoption. [plug402 crate docs](https://docs.rs/plug402/latest/plug402/) · [policy docs](https://docs.rs/plug402/latest/plug402/policy/)

**Phase 0 must settle this before money-flow code is built.** The acceptance test is that a policy denial and a database failure both prove the signer was never called; an approval permits one payment; and the same x402 v2 Base Sepolia request settles correctly. Keep our internal `PaymentExecutor` interface separate from the selected crate so we can replace or fork an adapter without changing tenants, policies, or receipts.

## API boundaries

Initial control-plane API surface (versioned under `/api/v1`):

- `POST /gateway/reservations` — authorize a proposed payment and reserve the shared budget before signing.
- `POST /gateway/reservations/{id}/signing` — claim the reservation immediately before invoking the local signer. This changes it to a non-expiring in-flight state so a crash cannot free budget for an uncertain signature.
- `POST /gateway/reservations/{id}/outcome` — record signed/failed/settled outcome and transaction receipt idempotently.
- `GET /gateway/policy` — fetch a signed/versioned policy for the authenticated environment.
- `GET /payments`, `GET /payments/{id}`, and `GET /reports/receipts.csv` — tenant-scoped dashboard history.
- `POST /approvals/{id}/decision` — approve or deny a pending request with actor/audit metadata.
- Tenant/admin routes for workspaces, memberships, environments, agents, policy versions, integrations, and credential rotation.

The gateway credential resolves the tenant and environment. Ignore or reject any caller-supplied tenant ID. Production gateways validate destinations and redirects against tenant policy and protect against URL/IP tricks; local development may allow localhost for the test seller.

## Build sequence and acceptance gates

### 0. Rust/x402 feasibility spike

- Evaluate `x402-rs` and `plug402` against our exact need: a policy check after receiving a 402 challenge and before signing.
- Verify Base Sepolia USDC EIP-3009 payment, receipts, cancellation/timeouts, and signer-never-called cases.
- Document the crate/version and any adapter/fork. Do not use mainnet funds.

**Done when:** a runnable Rust test harness sends one test payment; a denied request and simulated database failure each make zero signer calls.

### 1. Rust gateway parity

- Add a Rust workspace with policy/domain, persistence, x402 adapter, and Axum gateway crates.
- Port rolling budgets, per-request caps, endpoint loop breaker, vendor/price approval, fail-closed behavior, and receipts.
- Run a single-tenant Base Sepolia loop demo and export the same ledger fields as the TypeScript prototype.

**Done when:** testnet behavior matches the current three-settlements-then-block demo and the current TypeScript version remains available for comparison.

### 2. Tenant-aware control plane

- Move the authoritative ledger/budget state to PostgreSQL.
- Add user authentication, workspaces, roles, environments, projects/agents, scoped gateway credentials, tenant RLS, audit events, and migrations.
- Add tenant onboarding and policy configuration in the dashboard.

**Done when:** two test tenants can configure different policies and API credentials, and automated isolation checks prove one tenant cannot read/change the other.

### 3. Human workflows and receipts

- Add browser approval inbox, expiry, one-use decisions, Slack/Discord channel setup, delivery retries, receipt detail, CSV export, and agent/customer grouping.
- Record every decision and policy version used for a payment.

**Done when:** a new-vendor request pauses before signing, a teammate's decision resumes or denies it, and the tenant sees the matching receipt/audit trail.

### 4. Docker and deployment

- Provide Compose files for local development and the gateway image for customer deployment.
- Add health/readiness endpoints, structured logs, metrics, migrations, backup/restore instructions, secret rotation, and CI builds.
- Deploy a test environment with managed PostgreSQL; verify gateway outage, database outage, restart, and duplicate-event behavior.

**Done when:** a customer can install a gateway container, connect a test environment, and recover from restart without losing budget or receipt state.

### 5. Controlled pilot and production readiness

- Add multi-tenant load/concurrency checks and independent security review of policy-to-signing boundaries, auth/RLS, secrets, and approval links.
- Only after that, add opt-in Base mainnet support behind explicit tenant/network controls, conservative defaults, and documented incident response.

**Done when:** a small pilot tenant can run a bounded workload and support can trace every payment attempt, reservation, approval, and settlement.

## Keep out of v1

- The hosted control plane never signs transactions or stores raw wallet private keys.
- No mainnet by default, no unlimited allowances, and no policy check that can fail open.
- No cross-tenant analytics or shared wallet budgets unless a customer explicitly configures them inside one tenant.
- No Kubernetes, Redis, billing metering, organization-wide analytics, or marketplace until a real pilot requires them.
