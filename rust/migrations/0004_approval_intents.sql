-- Bind an approval to one exact tenant/environment payment intent and make
-- retries idempotent. The gateway's caller cannot change the terms after a
-- human approves them.
ALTER TABLE payment_attempts
    ADD COLUMN IF NOT EXISTS idempotency_key text,
    ADD COLUMN IF NOT EXISTS intent_hash bytea;
ALTER TABLE budget_reservations
    ADD COLUMN IF NOT EXISTS intent_hash bytea;

CREATE UNIQUE INDEX IF NOT EXISTS payment_attempts_idempotency_idx
    ON payment_attempts (tenant_id, environment_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS approval_requests_one_per_attempt_idx
    ON approval_requests (tenant_id, payment_attempt_id);
