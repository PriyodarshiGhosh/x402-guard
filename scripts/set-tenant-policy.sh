#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 3 || $# -gt 4 ]]; then
  echo "usage: scripts/set-tenant-policy.sh <tenant-name> <environment-name> <owner-or-admin-email> [seller-pay-to]" >&2
  exit 2
fi

tenant_name="$1"
environment_name="$2"
operator_email="$3"
seller_pay_to="${4:-}"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ -z "$seller_pay_to" && -f "$repo_root/.env" ]]; then
  seller_pay_to="$(awk -F= '$1 == "PAY_TO" { sub(/\r$/, "", $2); print $2; exit }' "$repo_root/.env")"
fi
if [[ ! "$seller_pay_to" =~ ^0x[0-9a-fA-F]{40}$ ]]; then
  echo "seller-pay-to must be a 20-byte EVM address" >&2
  exit 2
fi

policy_file="$(mktemp "${TMPDIR:-/tmp}/x402guard-policy.XXXXXX.json")"
trap 'rm -f "$policy_file"' EXIT
python3 - "$repo_root/rust/policies/base-sepolia.example.json" "$policy_file" "$seller_pay_to" <<'PY'
import json
import sys

source, destination, pay_to = sys.argv[1:]
with open(source, encoding="utf-8") as handle:
    policy = json.load(handle)
policy["allowed_recipients"] = [pay_to]
with open(destination, "w", encoding="utf-8") as handle:
    json.dump(policy, handle, indent=2)
    handle.write("\n")
PY

DATABASE_URL="${X402_GUARD_ADMIN_DATABASE_URL:-postgres://x402guard:local-development-only@127.0.0.1:54329/x402guard}" \
  cargo run --manifest-path "$repo_root/rust/Cargo.toml" -p x402-guard-control-plane --bin policy_admin -- \
  set "$tenant_name" "$environment_name" "$operator_email" "$policy_file"
