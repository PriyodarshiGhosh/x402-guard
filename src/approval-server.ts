import { Hono } from "hono";
import type { ApprovalStore } from "./approval-store.js";

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (character) => ({
    "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;",
  })[character]!);
}

export function createApprovalApp(store: ApprovalStore): Hono {
  const app = new Hono();
  app.get("/approvals/:id", (c) => {
    const token = c.req.query("token") ?? "";
    const pending = store.view(c.req.param("id"), token);
    if (!pending) return c.text("Approval link is invalid, expired, or already used.", 404);
    c.header("cache-control", "no-store, max-age=0");
    c.header("referrer-policy", "no-referrer");
    c.header("x-content-type-options", "nosniff");
    const details = escapeHtml(pending.details);
    const id = escapeHtml(c.req.param("id"));
    const safeToken = escapeHtml(token);
    return c.html(`<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>x402 payment approval</title>
<style>body{font:16px system-ui,sans-serif;max-width:38rem;margin:3rem auto;padding:0 1rem;color:#17202a}pre{white-space:pre-wrap;background:#f2f4f7;padding:1rem;border-radius:.6rem}.buttons{display:flex;gap:.75rem}button{padding:.8rem 1.2rem;border:0;border-radius:.5rem;font:inherit;cursor:pointer}.yes{background:#176b45;color:white}.no{background:#a32e35;color:white}#result{min-height:1.5rem}</style>
<h1>Review x402 payment</h1><p>Choose one action. This link can be used once and expires at ${new Date(pending.expiresAt).toISOString()}.</p>
<pre>${details}</pre><div class="buttons"><button class="yes" onclick="decide(true)">Approve payment</button><button class="no" onclick="decide(false)">Deny payment</button></div><p id="result" role="status"></p>
<script>async function decide(approved){const out=document.getElementById('result');document.querySelectorAll('button').forEach(b=>b.disabled=true);try{const r=await fetch(location.pathname,{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({token:'${safeToken}',approved})});const data=await r.json();out.textContent=data.message||'Decision submitted';}catch(e){out.textContent='Could not submit. The payment remains blocked unless an approval is received.';}}</script>
</html>`);
  });
  app.post("/approvals/:id", async (c) => {
    let body: unknown;
    try { body = await c.req.json(); } catch { return c.json({ message: "Invalid decision request" }, 400); }
    if (!body || typeof body !== "object") return c.json({ message: "Invalid decision request" }, 400);
    const data = body as Record<string, unknown>;
    if (typeof data.token !== "string" || typeof data.approved !== "boolean") {
      return c.json({ message: "Decision must include token and approved" }, 400);
    }
    const accepted = store.decide(c.req.param("id"), data.token, data.approved);
    if (!accepted) return c.json({ message: "Approval link is invalid, expired, or already used" }, 404);
    return c.json({ message: data.approved ? "Approved. The payer will continue." : "Denied. No payment will be signed." });
  });
  return app;
}
