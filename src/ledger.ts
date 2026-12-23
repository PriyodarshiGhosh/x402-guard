import { DatabaseSync } from "node:sqlite";
import { closeSync, fchmodSync, openSync } from "node:fs";

export type PaymentStatus = "reserved" | "settled" | "failed" | "blocked" | "denied";

export type LedgerRow = {
  id: number;
  created_at: number;
  finalized_at: number | null;
  agent_id: string;
  task_id: string;
  customer_id: string;
  resource_url: string;
  pay_to: string;
  network: string;
  asset: string;
  amount_atomic: string;
  amount_usd: number;
  status: PaymentStatus;
  reason: string | null;
  tx_hash: string | null;
};

export type DashboardSummary = {
  totalEntries: number;
  settledSpend24h: number;
  pendingAmount: number;
  blocked24h: number;
};

export class Ledger {
  private readonly db: DatabaseSync;

  constructor(path = process.env.LEDGER_PATH ?? "./spend.sqlite") {
    const descriptor = openSync(path, "a", 0o600);
    try { fchmodSync(descriptor, 0o600); } finally { closeSync(descriptor); }
    this.db = new DatabaseSync(path);
    this.db.exec("PRAGMA busy_timeout = 750;");
    this.db.exec("PRAGMA journal_mode = WAL;");
    const existingColumns = this.db.prepare("PRAGMA table_info(payments)").all() as Array<{ name: string }>;
    if (existingColumns.length > 0 && !existingColumns.some((column) => column.name === "budget_group_id")) {
      this.db.exec("ALTER TABLE payments ADD COLUMN budget_group_id TEXT NOT NULL DEFAULT 'demo-agent'");
    }
    this.db.exec(`
      CREATE TABLE IF NOT EXISTS payments (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        created_at INTEGER NOT NULL,
        finalized_at INTEGER,
        agent_id TEXT NOT NULL,
        budget_group_id TEXT NOT NULL,
        task_id TEXT NOT NULL,
        customer_id TEXT NOT NULL,
        resource_url TEXT NOT NULL,
        pay_to TEXT NOT NULL,
        network TEXT NOT NULL,
        asset TEXT NOT NULL,
        amount_atomic TEXT NOT NULL,
        amount_usd REAL NOT NULL,
        status TEXT NOT NULL,
        reason TEXT,
        tx_hash TEXT
      );
      CREATE INDEX IF NOT EXISTS payments_budget_idx ON payments(agent_id, created_at, status);
      CREATE INDEX IF NOT EXISTS payments_endpoint_idx ON payments(resource_url, created_at);
      CREATE INDEX IF NOT EXISTS payments_vendor_idx ON payments(pay_to, resource_url, status);
      CREATE TABLE IF NOT EXISTS approved_vendors (
        pay_to TEXT PRIMARY KEY,
        approved_at INTEGER NOT NULL
      );
    `);
  }

  isVendorApproved(payTo: string): boolean {
    return Boolean(this.db.prepare("SELECT 1 FROM approved_vendors WHERE pay_to = ?").get(payTo));
  }

  approveVendor(payTo: string): void {
    this.db.prepare("INSERT OR IGNORE INTO approved_vendors(pay_to, approved_at) VALUES(?, ?)").run(payTo, Date.now());
  }

  recentSettledAmounts(payTo: string, resourceUrl: string, limit = 10): number[] {
    const rows = this.db.prepare(
      "SELECT amount_usd FROM payments WHERE pay_to = ? AND resource_url = ? AND status = 'settled' ORDER BY finalized_at DESC LIMIT ?",
    ).all(payTo, resourceUrl, limit) as Array<{ amount_usd: number }>;
    return rows.map((row) => row.amount_usd);
  }

  reserve(input: {
    agentId: string;
    budgetGroupId: string;
    taskId: string;
    customerId: string;
    resourceUrl: string;
    payTo: string;
    network: string;
    asset: string;
    amountAtomic: string;
    amountUsd: number;
    maxPerPaymentUsd: number;
    maxHourlyUsd: number;
    maxDailyUsd: number;
    maxEndpointCalls: number;
    endpointWindowMs: number;
  }): { id?: number; blocked?: string } {
    const now = Date.now();
    this.db.exec("BEGIN IMMEDIATE");
    try {
      let blocked: string | undefined;
      if (input.amountUsd > input.maxPerPaymentUsd) {
        blocked = `per-payment limit exceeded ($${input.amountUsd.toFixed(4)} > $${input.maxPerPaymentUsd.toFixed(2)})`;
      }

      const repeated = this.db.prepare(
        "SELECT COUNT(*) AS n FROM payments WHERE resource_url = ? AND created_at >= ?",
      ).get(input.resourceUrl, now - input.endpointWindowMs) as { n: number };
      if (!blocked && Number(repeated.n) >= input.maxEndpointCalls) {
        blocked = `repeat circuit breaker: this endpoint was already attempted ${repeated.n} times in ${input.endpointWindowMs / 1000}s`;
      }

      const spent = this.db.prepare(`
        SELECT
          COALESCE(SUM(CASE WHEN created_at >= ? THEN amount_usd ELSE 0 END), 0) AS hour,
          COALESCE(SUM(CASE WHEN created_at >= ? THEN amount_usd ELSE 0 END), 0) AS day
        FROM payments
        WHERE budget_group_id = ? AND status IN ('reserved', 'settled')
      `).get(now - 60 * 60 * 1000, now - 24 * 60 * 60 * 1000, input.budgetGroupId) as { hour: number; day: number };
      if (!blocked && Number(spent.hour) + input.amountUsd > input.maxHourlyUsd + 1e-9) {
        blocked = `hourly budget exceeded ($${Number(spent.hour).toFixed(4)} spent; $${input.maxHourlyUsd.toFixed(2)} cap)`;
      }
      if (!blocked && Number(spent.day) + input.amountUsd > input.maxDailyUsd + 1e-9) {
        blocked = `daily budget exceeded ($${Number(spent.day).toFixed(4)} spent; $${input.maxDailyUsd.toFixed(2)} cap)`;
      }

      const result = this.db.prepare(`
        INSERT INTO payments(created_at, agent_id, budget_group_id, task_id, customer_id, resource_url, pay_to, network, asset, amount_atomic, amount_usd, status, reason)
        VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
      `).run(
        now,
        input.agentId,
        input.budgetGroupId,
        input.taskId,
        input.customerId,
        input.resourceUrl,
        input.payTo,
        input.network,
        input.asset,
        input.amountAtomic,
        input.amountUsd,
        blocked ? "blocked" : "reserved",
        blocked ?? null,
      );
      this.db.exec("COMMIT");
      return blocked ? { blocked } : { id: Number(result.lastInsertRowid) };
    } catch (error) {
      this.db.exec("ROLLBACK");
      throw error;
    }
  }

  recordDenied(input: {
    agentId: string;
    budgetGroupId: string;
    taskId: string;
    customerId: string;
    resourceUrl: string;
    payTo: string;
    network: string;
    asset: string;
    amountAtomic: string;
    amountUsd: number;
    reason: string;
  }): void {
    this.db.prepare(`
      INSERT INTO payments(created_at, agent_id, budget_group_id, task_id, customer_id, resource_url, pay_to, network, asset, amount_atomic, amount_usd, status, reason)
      VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'denied', ?)
    `).run(Date.now(), input.agentId, input.budgetGroupId, input.taskId, input.customerId, input.resourceUrl, input.payTo, input.network, input.asset, input.amountAtomic, input.amountUsd, input.reason);
  }

  finalize(id: number, status: "settled" | "failed", reason?: string, txHash?: string): void {
    this.db.prepare("UPDATE payments SET status = ?, finalized_at = ?, reason = ?, tx_hash = ? WHERE id = ? AND status = 'reserved'")
      .run(status, Date.now(), reason ?? null, txHash ?? null, id);
  }

  rows(): LedgerRow[] {
    return this.db.prepare("SELECT * FROM payments ORDER BY id").all() as unknown as LedgerRow[];
  }

  dashboardSummary(): DashboardSummary {
    const since = Date.now() - 24 * 60 * 60 * 1000;
    const result = this.db.prepare(`
      SELECT
        COUNT(*) AS total_entries,
        COALESCE(SUM(CASE WHEN status = 'settled' AND finalized_at >= ? THEN amount_usd ELSE 0 END), 0) AS settled_spend_24h,
        COALESCE(SUM(CASE WHEN status = 'reserved' THEN amount_usd ELSE 0 END), 0) AS pending_amount,
        SUM(CASE WHEN status IN ('blocked', 'denied') AND created_at >= ? THEN 1 ELSE 0 END) AS blocked_24h
      FROM payments
    `).get(since, since) as {
      total_entries: number;
      settled_spend_24h: number;
      pending_amount: number;
      blocked_24h: number | null;
    };
    return {
      totalEntries: Number(result.total_entries),
      settledSpend24h: Number(result.settled_spend_24h),
      pendingAmount: Number(result.pending_amount),
      blocked24h: Number(result.blocked_24h ?? 0),
    };
  }

  dashboardRows(options: { status?: string; search?: string; limit?: number } = {}): LedgerRow[] {
    const clauses: string[] = [];
    const params: Array<string | number> = [];
    if (options.status && options.status !== "all") {
      clauses.push("status = ?");
      params.push(options.status);
    }
    const search = options.search?.trim();
    if (search) {
      const pattern = `%${search.replace(/[\\%_]/g, "\\$&")}%`;
      clauses.push("(agent_id LIKE ? ESCAPE '\\' OR task_id LIKE ? ESCAPE '\\' OR customer_id LIKE ? ESCAPE '\\' OR resource_url LIKE ? ESCAPE '\\' OR reason LIKE ? ESCAPE '\\' OR tx_hash LIKE ? ESCAPE '\\')");
      params.push(pattern, pattern, pattern, pattern, pattern, pattern);
    }
    const limit = Math.min(200, Math.max(1, Math.floor(options.limit ?? 100)));
    const where = clauses.length ? `WHERE ${clauses.join(" AND ")}` : "";
    return this.db.prepare(`SELECT * FROM payments ${where} ORDER BY id DESC LIMIT ?`)
      .all(...params, limit) as unknown as LedgerRow[];
  }

  close(): void {
    this.db.close();
  }
}

function csvCell(value: string | number | null): string {
  if (value === null) return "";
  const text = String(value);
  return /[\",\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
}

export function ledgerCsv(rows: LedgerRow[]): string {
  const headers: Array<keyof LedgerRow> = [
    "id", "created_at", "finalized_at", "agent_id", "task_id", "customer_id", "resource_url", "pay_to",
    "network", "asset", "amount_atomic", "amount_usd", "status", "reason", "tx_hash",
  ];
  return [headers.join(","), ...rows.map((row) => headers.map((key) => csvCell(row[key])).join(","))].join("\n") + "\n";
}
