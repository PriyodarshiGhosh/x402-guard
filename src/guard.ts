import { createInterface } from "node:readline/promises";
import { stdin, stdout } from "node:process";
import { Ledger } from "./ledger.js";
import { approvalStore } from "./approval-store.js";

const BASE_SEPOLIA = "eip155:84532";
const BASE_SEPOLIA_USDC = "0x036cbd53842c5426634e7929541ec2318f3dcf7e";

function numberSetting(name: string, fallback: number): number {
  const raw = process.env[name];
  if (!raw) return fallback;
  const value = Number(raw);
  if (!Number.isFinite(value) || value < 0) throw new Error(`${name} must be a non-negative number`);
  return value;
}

export type GuardPayment = {
  resourceUrl: string;
  network: string;
  asset: string;
  amountAtomic: string;
  payTo: string;
};

export type PaymentIdentity = { agentId?: string; taskId?: string; customerId?: string };

export class PaymentGuard {
  private readonly ledger = new Ledger();
  private readonly agentId = process.env.AGENT_ID ?? "demo-agent";
  private readonly taskId = process.env.TASK_ID ?? "demo-task";
  private readonly customerId = process.env.CUSTOMER_ID ?? "demo-customer";
  private readonly budgetGroupId = process.env.BUDGET_GROUP_ID ?? this.agentId;
  private readonly maxPerPaymentUsd = numberSetting("MAX_PER_PAYMENT_USD", 0.05);
  private readonly maxHourlyUsd = numberSetting("MAX_HOURLY_SPEND_USD", 5);
  private readonly maxDailyUsd = numberSetting("MAX_DAILY_SPEND_USD", 20);
  private readonly maxEndpointCalls = numberSetting("MAX_ENDPOINT_CALLS", 3);
  private readonly endpointWindowMs = numberSetting("ENDPOINT_WINDOW_MS", 10_000);
  private readonly webhookUrl = process.env.APPROVAL_WEBHOOK_URL;
  private readonly approvalUiEnabled = process.env.APPROVAL_UI_ENABLED === "1";
  private readonly approvalPublicBaseUrl = this.readApprovalBaseUrl();

  async beforePayment(payment: GuardPayment, labels: PaymentIdentity = {}): Promise<{ reservationId?: number; blocked?: string }> {
    const identity = {
      agentId: this.safeLabel(labels.agentId, this.agentId),
      taskId: this.safeLabel(labels.taskId, this.taskId),
      customerId: this.safeLabel(labels.customerId, this.customerId),
    };
    try {
      if (payment.network !== BASE_SEPOLIA || payment.asset.toLowerCase() !== BASE_SEPOLIA_USDC) {
        return { blocked: "policy allows Base Sepolia USDC only" };
      }
      if (!/^\d+$/.test(payment.amountAtomic) || BigInt(payment.amountAtomic) <= 0n) {
        return { blocked: "payment amount is invalid" };
      }
      if (!/^0x[\da-fA-F]{40}$/.test(payment.payTo)) {
        return { blocked: "recipient address is invalid" };
      }
      const amountUsd = Number(payment.amountAtomic) / 1_000_000;
      if (!Number.isFinite(amountUsd)) return { blocked: "payment amount cannot be evaluated safely" };
      const resourceUrl = this.normalizeResource(payment.resourceUrl);
      if (!resourceUrl) return { blocked: "resource URL is invalid" };

      const needsVendorApproval = !this.ledger.isVendorApproved(payment.payTo);
      const previousAmounts = this.ledger.recentSettledAmounts(payment.payTo, resourceUrl);
      const median = this.median(previousAmounts);
      const isPriceSpike = median > 0 && amountUsd > median * 3 && amountUsd > median + 0.01;
      if (needsVendorApproval || isPriceSpike) {
        const reason = needsVendorApproval ? "first payment to this recipient" : `price spike: $${amountUsd.toFixed(4)} vs usual $${median.toFixed(4)}`;
        const approved = await this.requestApproval({ ...payment, resourceUrl, amountUsd, reason }, identity);
        if (!approved) {
          this.ledger.recordDenied({ ...this.ledgerInput(payment, resourceUrl, amountUsd, identity), reason: `human denied: ${reason}` });
          return { blocked: `human denied payment (${reason})` };
        }
        if (needsVendorApproval) this.ledger.approveVendor(payment.payTo);
      }

      const reservation = this.ledger.reserve({
        ...this.ledgerInput(payment, resourceUrl, amountUsd, identity),
        maxPerPaymentUsd: this.maxPerPaymentUsd,
        maxHourlyUsd: this.maxHourlyUsd,
        maxDailyUsd: this.maxDailyUsd,
        maxEndpointCalls: this.maxEndpointCalls,
        endpointWindowMs: this.endpointWindowMs,
      });
      if (reservation.blocked) {
        await this.notify({ status: "blocked", ...payment, resourceUrl, amountUsd, reason: reservation.blocked });
        return { blocked: reservation.blocked };
      }
      if (reservation.id === undefined) return { blocked: "could not reserve budget" };
      return { reservationId: reservation.id };
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      return { blocked: `guard failed closed: ${message}` };
    }
  }

  finalize(reservationId: number, settled: boolean, txHash?: string, reason?: string): void {
    this.ledger.finalize(reservationId, settled ? "settled" : "failed", reason, txHash);
  }

  private ledgerInput(payment: GuardPayment, resourceUrl: string, amountUsd: number, identity: PaymentIdentity) {
    return {
      agentId: identity.agentId ?? this.agentId,
      budgetGroupId: this.budgetGroupId,
      taskId: identity.taskId ?? this.taskId,
      customerId: identity.customerId ?? this.customerId,
      resourceUrl,
      payTo: payment.payTo,
      network: payment.network,
      asset: payment.asset,
      amountAtomic: payment.amountAtomic,
      amountUsd,
    };
  }

  private safeLabel(value: string | undefined, fallback: string): string {
    if (value === undefined) return fallback;
    const normalized = value.replace(/[\r\n\u0000-\u001f]/g, "").trim().slice(0, 120);
    return normalized || fallback;
  }

  private normalizeResource(raw: string): string | undefined {
    try {
      const url = new URL(raw);
      url.search = "";
      url.hash = "";
      return url.toString();
    } catch {
      return undefined;
    }
  }

  private median(values: number[]): number {
    if (values.length === 0) return 0;
    const sorted = [...values].sort((a, b) => a - b);
    const middle = Math.floor(sorted.length / 2);
    return sorted.length % 2 ? sorted[middle]! : (sorted[middle - 1]! + sorted[middle]!) / 2;
  }

  private readApprovalBaseUrl(): string | undefined {
    const raw = process.env.APPROVAL_PUBLIC_BASE_URL?.trim();
    if (!raw) return undefined;
    const url = new URL(raw);
    if (url.username || url.password || url.search || url.hash) throw new Error("APPROVAL_PUBLIC_BASE_URL must not include credentials, query, or fragment");
    const isLocal = ["localhost", "127.0.0.1"].includes(url.hostname);
    if (url.protocol !== "https:" && !isLocal) throw new Error("APPROVAL_PUBLIC_BASE_URL must use HTTPS");
    return `${url.origin}${url.pathname.replace(/\/$/, "")}`;
  }

  private async requestApproval(payment: GuardPayment & { resourceUrl: string; amountUsd: number; reason: string }, identity: PaymentIdentity): Promise<boolean> {
    const details = `${payment.reason}\nAmount: $${payment.amountUsd.toFixed(4)} USDC\nRecipient: ${payment.payTo}\nResource: ${payment.resourceUrl}\nAgent/task/customer: ${identity.agentId} / ${identity.taskId} / ${identity.customerId}`;
    if (this.approvalPublicBaseUrl) {
      const pending = approvalStore.open(details, 120_000);
      const approvalUrl = `${this.approvalPublicBaseUrl}/approvals/${pending.id}?token=${encodeURIComponent(pending.token)}`;
      console.log(`Remote approval link: ${approvalUrl}`);
      try {
        await this.notify({ status: "pending approval", approvalUrl, ...payment });
      } catch (error) {
        approvalStore.decide(pending.id, pending.token, false);
        throw error;
      }
      const decision = await pending.result;
      await this.notify({ status: decision.approved ? "approved remotely" : "denied or timed out remotely", ...payment });
      return decision.approved;
    }

    if (this.approvalUiEnabled) {
      const pending = approvalStore.open(details, 120_000);
      try {
        await this.notify({ status: "pending approval", ...payment });
      } catch (error) {
        approvalStore.decide(pending.id, pending.token, false);
        throw error;
      }
      const decision = await pending.result;
      await this.notify({ status: decision.approved ? "approved in local dashboard" : "denied or timed out in local dashboard", ...payment });
      return decision.approved;
    }

    await this.notify({ status: "pending approval", ...payment });
    if (!stdin.isTTY || !stdout.isTTY) return false;
    const prompt = createInterface({ input: stdin, output: stdout });
    try {
      const answer = await prompt.question(`\nHUMAN APPROVAL REQUIRED\n${details}\nType APPROVE to sign and pay, or anything else to deny: `);
      const approved = answer.trim().toUpperCase() === "APPROVE";
      await this.notify({ status: approved ? "approved in local terminal" : "denied in local terminal", ...payment });
      return approved;
    } finally {
      prompt.close();
    }
  }

  private async notify(event: Record<string, unknown>): Promise<void> {
    if (!this.webhookUrl) return;
    const status = String(event.status ?? "x402 payment event");
    const approvalUrl = typeof event.approvalUrl === "string" ? event.approvalUrl : undefined;
    const details = JSON.stringify(event, null, 2);
    const slackText = `x402-guard: ${status}\n${details}${approvalUrl ? `\n<${approvalUrl}|Review and approve or deny>` : ""}`;
    const discordContent = `x402-guard: ${status}\n${details}${approvalUrl ? `\n[Review and approve or deny](${approvalUrl})` : ""}`;
    const response = await fetch(this.webhookUrl, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ text: slackText, content: discordContent }),
      signal: AbortSignal.timeout(5_000),
    });
    if (!response.ok) throw new Error(`approval webhook returned HTTP ${response.status}`);
  }
}

export { BASE_SEPOLIA, BASE_SEPOLIA_USDC };
