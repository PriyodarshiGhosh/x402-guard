import "dotenv/config";
import { serve } from "@hono/node-server";
import { Hono } from "hono";
import { guardedFetch, payerAddress, startRemoteApprovalServer } from "./paid-client.js";
import { Ledger, ledgerCsv } from "./ledger.js";
import { dashboardHtml } from "./dashboard.js";
import { approvalStore } from "./approval-store.js";
import { ControlPlaneClient, type ControlPlanePayment } from "./control-plane-client.js";

const app = new Hono();
const port = Number(process.env.PROXY_PORT ?? 4024);
const hostname = process.env.PROXY_HOST ?? "127.0.0.1";
const defaultPaymentUrl = process.env.DEFAULT_DEMO_PAYMENT_URL ?? "http://localhost:4021/paid";
const dashboardMarkup = dashboardHtml.replace('value="http://localhost:4021/paid"', `value="${encodeURI(defaultPaymentUrl).replaceAll('"', "&quot;")}"`);
const ledger = new Ledger();
const hasControlPlaneUrl = Boolean(process.env.CONTROL_PLANE_URL?.trim());
const hasGatewayToken = Boolean(process.env.GATEWAY_TOKEN?.trim());
if (hasControlPlaneUrl !== hasGatewayToken) throw new Error("Set both CONTROL_PLANE_URL and GATEWAY_TOKEN, or leave both unset");
const controlPlane = hasControlPlaneUrl ? new ControlPlaneClient() : undefined;
startRemoteApprovalServer();

app.get("/health", (c) => c.json({ ok: true, payer: payerAddress() }));
app.get("/dashboard", (c) => c.html(dashboardMarkup, 200, { "cache-control": "no-store" }));
app.get("/dashboard/api/summary", async (c) => {
  if (!controlPlane) return c.json(ledger.dashboardSummary(), 200, { "cache-control": "no-store" });
  try {
    const summary = await controlPlane.summary();
    return c.json({ totalEntries: summary.total_entries, settledSpend24h: summary.settled_spend_24h, pendingAmount: summary.pending_amount, blocked24h: summary.blocked_24h }, 200, { "cache-control": "no-store" });
  } catch (error) {
    return c.json({ error: error instanceof Error ? error.message : "Control plane unavailable" }, 503);
  }
});
app.get("/dashboard/api/approvals", async (c) => {
  if (!controlPlane) return c.json({ approvals: approvalStore.listPending(), canDecide: true }, 200, { "cache-control": "no-store" });
  try {
    const result = await controlPlane.approvals();
    return c.json({ approvals: result.approvals.map((item) => ({
      id: item.id,
      expiresAt: item.expires_at,
      details: `${item.reason}\nAmount: ${(Number(item.amount_atomic) / 1_000_000).toFixed(4)} USDC\nRecipient: ${item.pay_to}\nResource: ${item.resource_origin}\nAgent/task/customer: ${item.agent_id} / ${item.task_id ?? "—"} / ${item.customer_id ?? "—"}`,
    })), canDecide: result.canDecide }, 200, { "cache-control": "no-store" });
  } catch (error) {
    return c.json({ error: error instanceof Error ? error.message : "Approval inbox unavailable" }, 503);
  }
});
app.post("/dashboard/api/approvals/:id", async (c) => {
  const origin = c.req.header("origin");
  if (origin && origin !== new URL(c.req.url).origin) return c.json({ error: "cross-origin approval denied" }, 403);
  let body: unknown;
  try { body = await c.req.json(); } catch { return c.json({ error: "request body must be JSON" }, 400); }
  if (!body || typeof body !== "object") return c.json({ error: "request body must be a JSON object" }, 400);
  const input = body as Record<string, unknown>;
  if (controlPlane) {
    if (typeof input.operatorEmail !== "string" || typeof input.reviewToken !== "string" || typeof input.approved !== "boolean") {
      return c.json({ error: "Enter your operator email and approval review token" }, 400);
    }
    if (input.reviewToken.length < 32 || input.reviewToken.length > 512) return c.json({ error: "Approval review token is invalid" }, 400);
    try {
      await controlPlane.decideApproval({ id: c.req.param("id"), operatorEmail: input.operatorEmail, reviewToken: input.reviewToken, approved: input.approved });
      return c.json({ message: input.approved ? "Payment approved" : "Payment denied" }, 200, { "cache-control": "no-store" });
    } catch (error) {
      return c.json({ error: error instanceof Error ? error.message : "Approval decision failed" }, 403);
    }
  }
  if (typeof input.token !== "string" || typeof input.approved !== "boolean") {
    return c.json({ error: "decision must include token and approved" }, 400);
  }
  const accepted = approvalStore.decide(c.req.param("id"), input.token, input.approved);
  if (!accepted) return c.json({ error: "approval is invalid, expired, or already used" }, 404);
  return c.json({ message: input.approved ? "Payment approved" : "Payment denied" }, 200, { "cache-control": "no-store" });
});
app.get("/dashboard/api/payments", (c) => {
  const status = c.req.query("status") ?? "all";
  const validStatuses = new Set(["all", "reserved", "pending", "settled", "failed", "blocked", "denied"]);
  if (!validStatuses.has(status)) return c.json({ error: "invalid status filter" }, 400);
  const search = (c.req.query("search") ?? "").slice(0, 100);
  if (controlPlane) {
    const remoteStatus = status === "reserved" ? "pending" : status === "denied" ? "blocked" : status;
    return controlPlane.payments({ status: remoteStatus, search, limit: 200 })
      .then((rows) => c.json({ rows: rows.map((row) => mapControlPlanePayment(row)) }, 200, { "cache-control": "no-store" }))
      .catch((error) => c.json({ error: error instanceof Error ? error.message : "Ledger unavailable" }, 503));
  }
  return c.json({ rows: ledger.dashboardRows({ status, search, limit: 200 }) }, 200, { "cache-control": "no-store" });
});
app.get("/dashboard/api/receipts.csv", async (c) => {
  let rows = ledger.rows();
  if (controlPlane) {
    try {
      rows = (await controlPlane.payments({ limit: 200 })).map((row) => mapControlPlanePayment(row));
    } catch (error) {
      return c.json({ error: error instanceof Error ? error.message : "Ledger unavailable" }, 503);
    }
  }
  return new Response(ledgerCsv(rows), {
  headers: {
    "cache-control": "no-store",
    "content-type": "text/csv; charset=utf-8",
    "content-disposition": 'attachment; filename="x402-guard-receipts.csv"',
  },
  });
});
app.post("/dashboard/api/pay", async (c) => {
  const origin = c.req.header("origin");
  if (origin && origin !== new URL(c.req.url).origin) return c.json({ error: "cross-origin payment request denied" }, 403);
  let body: unknown;
  try { body = await c.req.json(); } catch { return c.json({ error: "request body must be JSON" }, 400); }
  if (!body || typeof body !== "object") return c.json({ error: "request body must be a JSON object" }, 400);
  const input = body as Record<string, unknown>;
  const url = typeof input.url === "string" ? input.url : "";
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") throw new Error("unsupported URL protocol");
  } catch {
    return c.json({ error: "Enter a valid HTTP or HTTPS payment URL" }, 400);
  }
  const identity = {
    agentId: typeof input.agent_id === "string" ? input.agent_id : undefined,
    taskId: typeof input.task_id === "string" ? input.task_id : undefined,
    customerId: typeof input.customer_id === "string" ? input.customer_id : undefined,
  };
  try {
    const result = await guardedFetch(url, { method: "GET" }, identity);
    if (result.blockedReason) return c.json({ status: "blocked", reason: result.blockedReason }, 403);
    const upstream = result.response!;
    const bodyText = (await upstream.text()).slice(0, 6000);
    const header = upstream.headers.get("PAYMENT-RESPONSE");
    let receipt: { success?: boolean; transaction?: string } | undefined;
    if (header) {
      try { receipt = JSON.parse(Buffer.from(header, "base64").toString("utf8")) as { success?: boolean; transaction?: string }; } catch { /* receipt is optional */ }
    }
    return c.json({ status: "completed", httpStatus: upstream.status, body: bodyText, receipt }, 200, { "cache-control": "no-store" });
  } catch (error) {
    const message = error instanceof Error ? error.message : "payment request failed";
    return c.json({ status: "failed", error: message }, 502);
  }
});

function mapControlPlanePayment(row: ControlPlanePayment) {
  return {
    ...row,
    id: row.id as unknown as number,
    status: row.status === "pending" ? "reserved" : row.status,
    reason: row.reason ?? null,
    tx_hash: row.tx_hash ?? null,
  } as import("./ledger.js").LedgerRow;
}
app.post("/fetch", async (c) => {
  let body: unknown;
  try {
    body = await c.req.json();
  } catch {
    return c.json({ error: "request body must be JSON" }, 400);
  }
  if (!body || typeof body !== "object") return c.json({ error: "request body must be a JSON object" }, 400);
  const input = body as Record<string, unknown>;
  const url = typeof input.url === "string" ? input.url : "";
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") throw new Error("unsupported URL protocol");
  } catch {
    return c.json({ error: "url must be a valid HTTP or HTTPS URL" }, 400);
  }
  const method = typeof input.method === "string" ? input.method.toUpperCase() : "GET";
  if (!["GET", "POST", "PUT", "PATCH", "DELETE"].includes(method)) {
    return c.json({ error: "unsupported HTTP method" }, 400);
  }
  const headers = new Headers();
  if (input.headers && typeof input.headers === "object" && !Array.isArray(input.headers)) {
    for (const [name, value] of Object.entries(input.headers as Record<string, unknown>)) {
      if (typeof value === "string" && !["payment-signature", "x-payment"].includes(name.toLowerCase())) headers.set(name, value);
    }
  }
  const init: RequestInit = { method, headers };
  if (typeof input.body === "string" && method !== "GET") init.body = input.body;
  const identity = {
    agentId: typeof input.agent_id === "string" ? input.agent_id : undefined,
    taskId: typeof input.task_id === "string" ? input.task_id : undefined,
    customerId: typeof input.customer_id === "string" ? input.customer_id : undefined,
  };
  try {
    const result = await guardedFetch(url, init, identity);
    if (result.blockedReason) return c.json({ error: "payment blocked before signing", reason: result.blockedReason }, 403);
    const upstream = result.response!;
    const responseHeaders = new Headers();
    for (const name of ["content-type", "payment-response"]) {
      const value = upstream.headers.get(name);
      if (value) responseHeaders.set(name, value);
    }
    responseHeaders.set("cache-control", "no-store");
    return new Response(await upstream.arrayBuffer(), { status: upstream.status, headers: responseHeaders });
  } catch (error) {
    const message = error instanceof Error ? error.message : "upstream request failed";
    return c.json({ error: "payment request failed closed", detail: message }, 502);
  }
});

serve({ fetch: app.fetch, hostname, port }, (info) => {
  console.log(`x402-guard proxy listening on http://127.0.0.1:${info.port}`);
  console.log(`POST /fetch with { url, method?, headers?, body?, agent_id?, task_id?, customer_id? }`);
});
