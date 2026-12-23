-- Upgrade volumes created before reservation metadata and pre-sign claims were
-- added. Safe to apply more than once.
ALTER TABLE budget_reservations
    ADD COLUMN IF NOT EXISTS agent_id text NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS task_id text,
    ADD COLUMN IF NOT EXISTS customer_id text,
    ADD COLUMN IF NOT EXISTS resource_origin text NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS scheme text NOT NULL DEFAULT 'exact';

ALTER TABLE budget_reservations
    DROP CONSTRAINT IF EXISTS budget_reservations_status_check;
ALTER TABLE budget_reservations
    ADD CONSTRAINT budget_reservations_status_check
    CHECK (status IN ('reserved', 'signing', 'settled', 'released', 'expired'));

CREATE UNIQUE INDEX IF NOT EXISTS payment_attempts_one_reservation_idx
    ON payment_attempts (tenant_id, reservation_id)
    WHERE reservation_id IS NOT NULL;
DROP INDEX IF EXISTS budget_reservations_active_window_idx;
CREATE INDEX budget_reservations_active_window_idx
    ON budget_reservations (tenant_id, environment_id, created_at)
    WHERE status IN ('reserved', 'signing', 'settled');
