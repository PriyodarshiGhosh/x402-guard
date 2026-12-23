import { randomUUID } from "node:crypto";

type PaymentIntent = {
  agent_id: string;
  task_id?: string;
  customer_id?: string;
  resource_url: string;
  scheme: string;
  network: string;
  asset: string;
  pay_to: string;
  amount_atomic: string;
};

type ReserveResponse = {
  decision?: string;
  reason?: string;
  reservation_id?: string;
  approval_id?: string;
};

export type ControlPlaneReservation = { id: string };

export type ControlPlanePayment = {
  id: string;
  created_at: number;
  finalized_at: number | null;
  agent_id: string;
  task_id: string | null;
  customer_id: string | null;
  resource_url: string;
  pay_to: string;
  network: string;
  asset: string;
  amount_atomic: string;
  amount_usd: number;
  status: string;
  reason: string | null;
  tx_hash: string | null;
};

export type ControlPlaneApproval = {
  id: string;
  reason: string;
  expires_at: number;
  agent_id: string;
  task_id: string | null;
  customer_id: string | null;
  resource_origin: string;
  network: string;
  asset: string;
  pay_to: string;
  amount_atomic: string;
};

export class ControlPlaneClient {
  private readonly baseUrl: string;
  private readonly token: string;
  private readonly approvalTimeoutMs: number;

  constructor() {
    const rawUrl = process.env.CONTROL_PLANE_URL?.trim();
    const token = process.env.GATEWAY_TOKEN?.trim();
    if (!rawUrl || !token) throw new Error("CONTROL_PLANE_URL and GATEWAY_TOKEN are required");
    const url = new URL(rawUrl);
    if (url.username || url.password || url.search || url.hash) throw new Error("CONTROL_PLANE_URL must not include credentials, query, or fragment");
    if (url.protocol !== "https:" && !["localhost", "127.0.0.1", "::1", "control-plane"].includes(url.hostname)) {
      throw new Error("CONTROL_PLANE_URL must use HTTPS outside localhost");
    }
    this.baseUrl = url.toString().replace(/\/$/, "");
    this.token = token;
    this.approvalTimeoutMs = this.readApprovalTimeout();
  }

  async reserve(intent: PaymentIntent): Promise<ControlPlaneReservation> {
    const idempotencyKey = randomUUID();
    const deadline = Date.now() + this.approvalTimeoutMs;
    let notifiedApproval: string | undefined;
    while (true) {
      const response = await this.request("/api/v1/gateway/reservations", {
        method: "POST",
        body: JSON.stringify({ ...intent, idempotency_key: idempotencyKey }),
      });
      const payload = await this.readJson<ReserveResponse>(response);
      if (response.status === 201 && payload.decision === "allow" && payload.reservation_id) {
        return { id: payload.reservation_id };
      }
      if (response.status === 202 && payload.decision === "approval_required") {
        if (payload.approval_id && payload.approval_id !== notifiedApproval) {
          notifiedApproval = payload.approval_id;
          console.info(`Payment is waiting for human approval (${payload.approval_id}); no signature has been created.`);
          try {
            await this.notifyApproval(payload.approval_id, payload.reason ?? "approval required", intent);
          } catch (error) {
            console.error("Could not send approval webhook:", error instanceof Error ? error.message : String(error));
          }
        }
        if (Date.now() >= deadline) throw new Error(`human approval timed out (${payload.reason ?? "approval required"}; request ${payload.approval_id ?? "unknown"})`);
        await new Promise((resolve) => setTimeout(resolve, 2_000));
        continue;
      }
      const reason = payload.reason ?? payload.decision ?? `HTTP ${response.status}`;
      throw new Error(`control plane denied or could not reserve payment: ${reason}`);
    }
  }

  async claimSigning(reservation: ControlPlaneReservation): Promise<void> {
    const response = await this.request(`/api/v1/gateway/reservations/${encodeURIComponent(reservation.id)}/signing`, {
      method: "POST",
      body: "{}",
    });
    if (!response.ok) throw new Error(`control plane refused signing claim (HTTP ${response.status})`);
  }

  async outcome(reservation: ControlPlaneReservation, status: "pending" | "settled" | "failed", transactionHash?: string): Promise<void> {
    const response = await this.request(`/api/v1/gateway/reservations/${encodeURIComponent(reservation.id)}/outcome`, {
      method: "POST",
      body: JSON.stringify({ status, ...(transactionHash ? { transaction_hash: transactionHash } : {}) }),
    });
    if (!response.ok) throw new Error(`control plane could not record payment outcome (HTTP ${response.status})`);
  }

  async summary(): Promise<{ total_entries: number; settled_spend_24h: number; pending_amount: number; blocked_24h: number }> {
    const response = await this.request("/api/v1/gateway/summary", { method: "GET" });
    if (!response.ok) throw new Error(`control plane summary unavailable (HTTP ${response.status})`);
    return this.readJson(response);
  }

  async payments(input: { status?: string; search?: string; limit?: number }): Promise<ControlPlanePayment[]> {
    const params = new URLSearchParams();
    if (input.status && input.status !== "all") params.set("status", input.status);
    if (input.search) params.set("search", input.search.slice(0, 100));
    params.set("limit", String(input.limit ?? 200));
    const response = await this.request(`/api/v1/gateway/payments?${params}`, { method: "GET" });
    if (!response.ok) throw new Error(`control plane ledger unavailable (HTTP ${response.status})`);
    const result = await this.readJson<{ rows: ControlPlanePayment[] }>(response);
    return result.rows;
  }

  async approvals(): Promise<{ approvals: ControlPlaneApproval[]; canDecide: boolean }> {
    const response = await this.request("/api/v1/gateway/approvals", { method: "GET" });
    if (!response.ok) throw new Error(`control plane approval inbox unavailable (HTTP ${response.status})`);
    const result = await this.readJson<{ approvals: ControlPlaneApproval[]; can_decide: boolean }>(response);
    return { approvals: result.approvals, canDecide: result.can_decide };
  }

  async decideApproval(input: { id: string; operatorEmail: string; reviewToken: string; approved: boolean }): Promise<void> {
    const response = await this.request(`/api/v1/gateway/approvals/${encodeURIComponent(input.id)}/decision`, {
      method: "POST",
      headers: { "x-approval-review-token": input.reviewToken },
      body: JSON.stringify({
        operator_email: input.operatorEmail,
        decision: input.approved ? "approve" : "deny",
      }),
    });
    if (!response.ok) {
      let reason = `HTTP ${response.status}`;
      try { reason = (await response.json() as { error?: string }).error ?? reason; } catch { /* preserve HTTP status */ }
      throw new Error(`approval decision rejected: ${reason}`);
    }
  }

  private async request(path: string, init: RequestInit): Promise<Response> {
    return fetch(`${this.baseUrl}${path}`, {
      ...init,
      headers: {
        authorization: `Bearer ${this.token}`,
        "content-type": "application/json",
        ...(init.headers ?? {}),
      },
      signal: AbortSignal.timeout(5_000),
    });
  }

  private async readJson<T>(response: Response): Promise<T> {
    try {
      return await response.json() as T;
    } catch {
      throw new Error(`control plane returned an invalid response (HTTP ${response.status})`);
    }
  }

  private async notifyApproval(approvalId: string, reason: string, intent: PaymentIntent): Promise<void> {
    const webhook = process.env.APPROVAL_WEBHOOK_URL?.trim();
    if (!webhook) return;
    const url = new URL(webhook);
    if (url.protocol !== "https:") throw new Error("APPROVAL_WEBHOOK_URL must use HTTPS");
    const dashboardBase = process.env.DASHBOARD_PUBLIC_BASE_URL?.trim();
    let approvalUrl: string | undefined;
    if (dashboardBase) {
      const dashboard = new URL(dashboardBase);
      if (dashboard.protocol !== "https:" || dashboard.username || dashboard.password || dashboard.search || dashboard.hash) {
        throw new Error("DASHBOARD_PUBLIC_BASE_URL must be an HTTPS base URL without credentials, query, or fragment");
      }
      approvalUrl = `${dashboard.origin}${dashboard.pathname.replace(/\/$/, "")}/dashboard#approval-${encodeURIComponent(approvalId)}`;
    }
    const event = {
      event: "payment approval required",
      approval_id: approvalId,
      reason,
      agent_id: intent.agent_id,
      task_id: intent.task_id,
      customer_id: intent.customer_id,
      network: intent.network,
      asset: intent.asset,
      amount_atomic: intent.amount_atomic,
      pay_to: intent.pay_to,
      resource_origin: new URL(intent.resource_url).origin,
      ...(approvalUrl ? { review_dashboard: approvalUrl } : {}),
    };
    const message = `x402-guard: approval required\n${JSON.stringify(event, null, 2)}${approvalUrl ? `\nReview: ${approvalUrl}` : ""}`;
    const response = await fetch(webhook, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        text: message,
        content: message,
      }),
      signal: AbortSignal.timeout(5_000),
    });
    if (!response.ok) throw new Error(`approval webhook returned HTTP ${response.status}`);
  }

  private readApprovalTimeout(): number {
    const value = Number(process.env.CONTROL_PLANE_APPROVAL_TIMEOUT_MS ?? "120000");
    if (!Number.isSafeInteger(value) || value < 1_000 || value > 15 * 60_000) {
      throw new Error("CONTROL_PLANE_APPROVAL_TIMEOUT_MS must be between 1000 and 900000");
    }
    return value;
  }
}
