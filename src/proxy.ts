import "dotenv/config";
import { serve } from "@hono/node-server";
import { Hono } from "hono";
import { guardedFetch, payerAddress, startRemoteApprovalServer } from "./paid-client.js";

const app = new Hono();
const port = Number(process.env.PROXY_PORT ?? 4024);
startRemoteApprovalServer();

app.get("/health", (c) => c.json({ ok: true, payer: payerAddress() }));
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

serve({ fetch: app.fetch, hostname: "127.0.0.1", port }, (info) => {
  console.log(`x402-guard proxy listening on http://127.0.0.1:${info.port}`);
  console.log(`POST /fetch with { url, method?, headers?, body?, agent_id?, task_id?, customer_id? }`);
});
