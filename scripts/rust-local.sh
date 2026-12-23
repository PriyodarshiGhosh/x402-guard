#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

admin_url="${X402_GUARD_ADMIN_DATABASE_URL:-postgres://x402guard:local-development-only@127.0.0.1:54329/x402guard}"
runtime_url="${X402_GUARD_RUNTIME_DATABASE_URL:-postgres://x402guard_runtime:local-runtime-only@127.0.0.1:54329/x402guard}"

usage() {
  cat <<'EOF'
Usage: scripts/rust-local.sh <up|migrate|check|run|approvals>

  up         Start the local PostgreSQL container and apply local migrations
  migrate    Apply reservation and approval migrations to an existing volume
  check      Check Rust formatting and compile the workspace
  run        Start the local Rust control plane
  approvals  List local approval requests (set OPERATOR_EMAIL first)
EOF
}

apply_file() {
  docker compose exec -T postgres psql -v ON_ERROR_STOP=1 -U x402guard -d x402guard -f "/docker-entrypoint-initdb.d/$1"
}

case "${1:-}" in
  up)
    docker compose up -d postgres
    docker compose exec -T postgres sh /docker-entrypoint-initdb.d/0002_runtime_role.sh
    apply_file 0003_reservation_metadata.sql
    apply_file 0004_approval_intents.sql
    ;;
  migrate)
    apply_file 0003_reservation_metadata.sql
    apply_file 0004_approval_intents.sql
    ;;
  check)
    cargo fmt --manifest-path rust/Cargo.toml --all -- --check
    cargo check --manifest-path rust/Cargo.toml --workspace
    ;;
  run)
    DATABASE_URL="$runtime_url" cargo run --manifest-path rust/Cargo.toml -p x402-guard-control-plane --bin x402-guard-control-plane
    ;;
  approvals)
    : "${OPERATOR_EMAIL:?Set OPERATOR_EMAIL to the tenant owner email}"
    DATABASE_URL="$admin_url" cargo run --manifest-path rust/Cargo.toml -p x402-guard-control-plane --bin approval_admin -- list "$OPERATOR_EMAIL"
    ;;
  *)
    usage
    exit 2
    ;;
esac
