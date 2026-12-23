#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "usage: scripts/rotate-gateway-token.sh <tenant-name> <environment-name> <owner-or-admin-email>" >&2
  exit 2
fi

tenant_name="$1"
environment_name="$2"
operator_email="$3"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
admin_url="${X402_GUARD_ADMIN_DATABASE_URL:-postgres://x402guard:local-development-only@127.0.0.1:54329/x402guard}"
command_output="$(DATABASE_URL="$admin_url" cargo run --manifest-path "$repo_root/rust/Cargo.toml" -p x402-guard-control-plane --bin credential_admin -- rotate "$tenant_name" "$environment_name" "$operator_email")"
gateway_token="$(printf '%s\n' "$command_output" | sed -n 's/^GATEWAY_TOKEN=//p')"
if [[ ! "$gateway_token" =~ ^xg_dev_[0-9a-f]{64}$ ]]; then
  echo "Credential rotation did not return a valid token; .env was not changed." >&2
  exit 1
fi
GATEWAY_TOKEN="$gateway_token" GATEWAY_ENV_FILE="$repo_root/.env" node --input-type=module -e 'import fs from "node:fs"; const token=process.env.GATEWAY_TOKEN; const p=process.env.GATEWAY_ENV_FILE; const text=fs.existsSync(p)?fs.readFileSync(p,"utf8"):""; const lines=text.split(/\r?\n/).filter(line=>!/^\s*GATEWAY_TOKEN\s*=/.test(line)); while(lines.length&&lines.at(-1)==="") lines.pop(); lines.push(`GATEWAY_TOKEN=${token}`); fs.writeFileSync(p,lines.join("\n")+"\n",{mode:0o600}); fs.chmodSync(p,0o600);'
unset gateway_token command_output
echo "Rotated gateway credential and saved it to .env. Previous credentials for this environment were revoked."
