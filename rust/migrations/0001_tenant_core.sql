-- Initial shared-database model. The runtime role must not own these tables
-- and must not have BYPASSRLS. Set app.tenant_id with SET LOCAL inside each
-- request transaction after authenticating a user or gateway credential.

CREATE TABLE tenants (
    id uuid PRIMARY KEY,
    name text NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 120),
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE app_users (
    id uuid PRIMARY KEY,
    email text NOT NULL UNIQUE,
    display_name text NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE memberships (
    tenant_id uuid NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    user_id uuid NOT NULL REFERENCES app_users(id) ON DELETE CASCADE,
    role text NOT NULL CHECK (role IN ('owner', 'admin', 'operator', 'viewer')),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, user_id)
);

CREATE TABLE environments (
    id uuid NOT NULL,
    tenant_id uuid NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    name text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, id),
    UNIQUE (tenant_id, name)
);

CREATE TABLE gateway_credentials (
    id uuid NOT NULL,
    tenant_id uuid NOT NULL,
    environment_id uuid NOT NULL,
    token_hash bytea NOT NULL UNIQUE,
    label text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz,
    revoked_at timestamptz,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, environment_id)
        REFERENCES environments(tenant_id, id) ON DELETE CASCADE
);

CREATE TABLE policies (
    tenant_id uuid NOT NULL,
    environment_id uuid NOT NULL,
    version bigint NOT NULL CHECK (version > 0),
    document jsonb NOT NULL,
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, environment_id, version),
    FOREIGN KEY (tenant_id, environment_id)
        REFERENCES environments(tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, created_by)
        REFERENCES memberships(tenant_id, user_id)
);

CREATE TABLE budget_reservations (
    id uuid NOT NULL,
    tenant_id uuid NOT NULL,
    environment_id uuid NOT NULL,
    idempotency_key text NOT NULL,
    policy_version bigint NOT NULL,
    network text NOT NULL,
    asset text NOT NULL,
    pay_to text NOT NULL,
    amount_atomic numeric(78, 0) NOT NULL CHECK (amount_atomic > 0),
    endpoint_hash bytea NOT NULL,
    status text NOT NULL CHECK (status IN ('reserved', 'signing', 'settled', 'released', 'expired')),
    expires_at timestamptz NOT NULL,
    agent_id text NOT NULL,
    task_id text,
    customer_id text,
    resource_origin text NOT NULL,
    scheme text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, id),
    UNIQUE (tenant_id, environment_id, idempotency_key),
    FOREIGN KEY (tenant_id, environment_id, policy_version)
        REFERENCES policies(tenant_id, environment_id, version),
    FOREIGN KEY (tenant_id, environment_id)
        REFERENCES environments(tenant_id, id)
);

CREATE TABLE payment_attempts (
    id uuid NOT NULL,
    tenant_id uuid NOT NULL,
    environment_id uuid NOT NULL,
    reservation_id uuid,
    agent_id text NOT NULL,
    task_id text,
    customer_id text,
    resource_origin text NOT NULL,
    network text NOT NULL,
    asset text NOT NULL,
    pay_to text NOT NULL,
    amount_atomic numeric(78, 0) NOT NULL CHECK (amount_atomic > 0),
    decision text NOT NULL CHECK (decision IN ('allow', 'approval', 'deny')),
    status text NOT NULL CHECK (status IN ('pending', 'settled', 'failed', 'blocked')),
    transaction_hash text,
    policy_version bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, environment_id)
        REFERENCES environments(tenant_id, id),
    FOREIGN KEY (tenant_id, reservation_id)
        REFERENCES budget_reservations(tenant_id, id)
);

CREATE TABLE approval_requests (
    id uuid NOT NULL,
    tenant_id uuid NOT NULL,
    environment_id uuid NOT NULL,
    payment_attempt_id uuid NOT NULL,
    reason text NOT NULL,
    status text NOT NULL CHECK (status IN ('pending', 'approved', 'denied', 'expired')),
    decided_by uuid,
    decision_note text,
    expires_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    decided_at timestamptz,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, environment_id)
        REFERENCES environments(tenant_id, id),
    FOREIGN KEY (tenant_id, payment_attempt_id)
        REFERENCES payment_attempts(tenant_id, id),
    FOREIGN KEY (tenant_id, decided_by)
        REFERENCES memberships(tenant_id, user_id)
);

CREATE TABLE tenant_integrations (
    tenant_id uuid NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    id uuid NOT NULL,
    provider text NOT NULL CHECK (provider IN ('slack', 'discord')),
    label text NOT NULL,
    encrypted_secret bytea NOT NULL,
    kms_key_id text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    revoked_at timestamptz,
    PRIMARY KEY (tenant_id, id)
);

CREATE TABLE audit_events (
    tenant_id uuid NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    id uuid NOT NULL,
    actor_user_id uuid,
    actor_gateway_credential_id uuid,
    action text NOT NULL,
    object_type text NOT NULL,
    object_id text,
    metadata jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, actor_user_id)
        REFERENCES memberships(tenant_id, user_id),
    FOREIGN KEY (tenant_id, actor_gateway_credential_id)
        REFERENCES gateway_credentials(tenant_id, id)
);

CREATE TABLE notification_outbox (
    tenant_id uuid NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    id uuid NOT NULL,
    integration_id uuid NOT NULL,
    event_type text NOT NULL,
    payload jsonb NOT NULL,
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    available_at timestamptz NOT NULL DEFAULT now(),
    delivered_at timestamptz,
    last_error_code text,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, integration_id)
        REFERENCES tenant_integrations(tenant_id, id)
);

-- Gateway authentication starts before the request has a tenant context, so
-- normal RLS-scoped reads cannot find a credential. A dedicated NOLOGIN role
-- with access to this one table owns a tiny lookup function that returns only
-- tenant/environment/credential IDs. The API runtime role should receive
-- EXECUTE on the function, never direct cross-tenant SELECT on credentials.
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_catalog.pg_roles WHERE rolname = 'x402_credential_resolver') THEN
        CREATE ROLE x402_credential_resolver NOLOGIN NOINHERIT BYPASSRLS;
    END IF;
END
$$;
GRANT SELECT ON public.gateway_credentials TO x402_credential_resolver;

CREATE FUNCTION resolve_gateway_credential(p_token_hash bytea)
RETURNS TABLE (tenant_id uuid, environment_id uuid, credential_id uuid)
LANGUAGE sql
SECURITY DEFINER
SET search_path = pg_catalog, public
AS $$
    SELECT c.tenant_id, c.environment_id, c.id
    FROM public.gateway_credentials AS c
    WHERE c.token_hash = p_token_hash
      AND c.revoked_at IS NULL
$$;
ALTER FUNCTION resolve_gateway_credential(bytea) OWNER TO x402_credential_resolver;
REVOKE ALL ON FUNCTION resolve_gateway_credential(bytea) FROM PUBLIC;

CREATE INDEX budget_reservations_active_window_idx
    ON budget_reservations (tenant_id, environment_id, created_at)
    WHERE status IN ('reserved', 'signing', 'settled');
CREATE INDEX payment_attempts_tenant_recent_idx
    ON payment_attempts (tenant_id, environment_id, created_at DESC);
CREATE UNIQUE INDEX payment_attempts_one_reservation_idx
    ON payment_attempts (tenant_id, reservation_id)
    WHERE reservation_id IS NOT NULL;
CREATE INDEX approval_requests_tenant_pending_idx
    ON approval_requests (tenant_id, created_at DESC)
    WHERE status = 'pending';
CREATE INDEX notification_outbox_ready_idx
    ON notification_outbox (available_at, created_at)
    WHERE delivered_at IS NULL;

-- Enforce tenant scoping in PostgreSQL as a second layer beyond application
-- query predicates. Apply the tenant setting transaction-locally, never with a
-- session-level SET on a pooled connection.
ALTER TABLE memberships ENABLE ROW LEVEL SECURITY;
ALTER TABLE memberships FORCE ROW LEVEL SECURITY;
ALTER TABLE app_users ENABLE ROW LEVEL SECURITY;
ALTER TABLE app_users FORCE ROW LEVEL SECURITY;
ALTER TABLE environments ENABLE ROW LEVEL SECURITY;
ALTER TABLE environments FORCE ROW LEVEL SECURITY;
ALTER TABLE gateway_credentials ENABLE ROW LEVEL SECURITY;
ALTER TABLE gateway_credentials FORCE ROW LEVEL SECURITY;
ALTER TABLE policies ENABLE ROW LEVEL SECURITY;
ALTER TABLE policies FORCE ROW LEVEL SECURITY;
ALTER TABLE budget_reservations ENABLE ROW LEVEL SECURITY;
ALTER TABLE budget_reservations FORCE ROW LEVEL SECURITY;
ALTER TABLE payment_attempts ENABLE ROW LEVEL SECURITY;
ALTER TABLE payment_attempts FORCE ROW LEVEL SECURITY;
ALTER TABLE approval_requests ENABLE ROW LEVEL SECURITY;
ALTER TABLE approval_requests FORCE ROW LEVEL SECURITY;
ALTER TABLE tenant_integrations ENABLE ROW LEVEL SECURITY;
ALTER TABLE tenant_integrations FORCE ROW LEVEL SECURITY;
ALTER TABLE audit_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE audit_events FORCE ROW LEVEL SECURITY;
ALTER TABLE notification_outbox ENABLE ROW LEVEL SECURITY;
ALTER TABLE notification_outbox FORCE ROW LEVEL SECURITY;

CREATE POLICY tenant_memberships_isolation ON memberships
    USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_visible_users ON app_users
    USING (EXISTS (
        SELECT 1 FROM memberships m
        WHERE m.user_id = app_users.id
          AND m.tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid
    ));
CREATE POLICY tenant_environments_isolation ON environments
    USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_gateway_credentials_isolation ON gateway_credentials
    USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_policies_isolation ON policies
    USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_budget_reservations_isolation ON budget_reservations
    USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_payment_attempts_isolation ON payment_attempts
    USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_approval_requests_isolation ON approval_requests
    USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_integrations_isolation ON tenant_integrations
    USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_audit_events_isolation ON audit_events
    USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_notification_outbox_isolation ON notification_outbox
    USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);

-- app_users is a global identity table; RLS exposes only users who share the
-- active tenant through memberships.
