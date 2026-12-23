#!/bin/sh
set -eu

: "${APP_DB_PASSWORD:?APP_DB_PASSWORD is required}"

psql -v ON_ERROR_STOP=1 \
  --username "$POSTGRES_USER" \
  --dbname "$POSTGRES_DB" \
  --set=app_db_password="$APP_DB_PASSWORD" <<'SQL'
SELECT 'CREATE ROLE x402guard_runtime LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOBYPASSRLS'
WHERE NOT EXISTS (SELECT 1 FROM pg_catalog.pg_roles WHERE rolname = 'x402guard_runtime')
\gexec

SELECT format('ALTER ROLE x402guard_runtime PASSWORD %L', :'app_db_password')
\gexec
SELECT format('GRANT CONNECT ON DATABASE %I TO x402guard_runtime', current_database())
\gexec
GRANT USAGE ON SCHEMA public TO x402guard_runtime;
GRANT EXECUTE ON FUNCTION public.resolve_gateway_credential(bytea) TO x402guard_runtime;
GRANT SELECT ON TABLE public.app_users, public.memberships, public.environments,
    public.policies, public.budget_reservations, public.payment_attempts,
    public.approval_requests, public.tenant_integrations,
    public.audit_events, public.notification_outbox TO x402guard_runtime;
REVOKE INSERT, UPDATE, DELETE ON TABLE public.memberships, public.environments,
    public.gateway_credentials, public.policies, public.tenant_integrations,
    public.notification_outbox FROM x402guard_runtime;
REVOKE DELETE ON TABLE public.budget_reservations, public.payment_attempts,
    public.approval_requests FROM x402guard_runtime;
GRANT INSERT, UPDATE ON TABLE public.budget_reservations, public.payment_attempts,
    public.approval_requests TO x402guard_runtime;
GRANT INSERT ON TABLE public.audit_events TO x402guard_runtime;
SQL
