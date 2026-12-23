# Rust workspace

This workspace contains the Rust tenant control plane described in
the repository's [architecture plan](../ARCHITECTURE.md). The `domain` crate
contains transport-independent tenant/payment types, default-deny policy
evaluation, and a pre-sign flow boundary. The control-plane binary exposes
tenant-authenticated policy, reservation, pre-sign claim, outcome, payment
summary, ledger, and pending-approval read routes. The local gateway's EVM
signer still runs in Node and can sign only after a durable reservation and
pre-sign claim succeed here.

Check the current workspace with:

```bash
cargo check --workspace
```

The tenant schema draft and restricted runtime-role setup are in `migrations/`.
A local PostgreSQL instance can be started from the repository root with
`docker compose up -d postgres` on port 54329. On an existing volume, apply the
runtime role once with `docker compose exec postgres sh
/docker-entrypoint-initdb.d/0002_runtime_role.sh`. Apply the reservation
metadata update on existing volumes with `docker compose exec postgres psql -U
x402guard -d x402guard -f
/docker-entrypoint-initdb.d/0003_reservation_metadata.sql`, followed by
`docker compose exec postgres psql -U x402guard -d x402guard -f
/docker-entrypoint-initdb.d/0004_approval_intents.sql`. This Compose file is for
local development only; it is not a production deployment.

The `approval_admin` binary lets a local tenant operator list and decide
requests using an operator database connection. The gateway can notify an
incoming Slack or Discord webhook when a payment waits for approval. The
dashboard reads the tenant-scoped Rust ledger, while approval decisions remain
operator-only. The Compose file can build the control plane, local gateway, and
sample paid seller for a Base Sepolia test run. Hosted customer sign-in, a
browser approval flow, secure integration-secret management, deployment
operations, and native Rust signing remain future work.
