import { AsyncLocalStorage } from "node:async_hooks";
import { serve } from "@hono/node-server";
import { createApprovalApp } from "./approval-server.js";
import { approvalStore } from "./approval-store.js";
import { x402Client } from "@x402/core/client";
import { registerExactEvmScheme } from "@x402/evm/exact/client";
import { wrapFetchWithPayment } from "@x402/fetch";
import { privateKeyToAccount } from "viem/accounts";
import { PaymentGuard, type PaymentIdentity } from "./guard.js";

const requestScope = new AsyncLocalStorage<{ identity: PaymentIdentity; reservationIds: number[]; blockedReason?: string }>();
const rawKey = process.env.EVM_PRIVATE_KEY;
if (!rawKey || !/^0x[0-9a-fA-F]{64}$/.test(rawKey)) {
  throw new Error("Set EVM_PRIVATE_KEY to a test-only 32-byte EVM private key in .env");
}
const account = privateKeyToAccount(rawKey as `0x${string}`);
const guard = new PaymentGuard();
let approvalServerStarted = false;
export function startRemoteApprovalServer(): void {
  if (!process.env.APPROVAL_PUBLIC_BASE_URL || approvalServerStarted) return;
  const port = Number(process.env.APPROVAL_PORT ?? 4023);
  serve({ fetch: createApprovalApp(approvalStore).fetch, hostname: "127.0.0.1", port }, (info) => {
    console.log(`approval pages listening on http://127.0.0.1:${info.port}`);
  });
  approvalServerStarted = true;
}
const client = new x402Client();
registerExactEvmScheme(client, { signer: account, networks: ["eip155:84532"] });

client.onBeforePaymentCreation(async ({ paymentRequired, selectedRequirements }) => {
  const current = requestScope.getStore();
  if (!current) return { abort: true, reason: "guard context is missing; refusing to sign" };
  const result = await guard.beforePayment({
    resourceUrl: paymentRequired.resource.url,
    network: selectedRequirements.network,
    asset: selectedRequirements.asset,
    amountAtomic: selectedRequirements.amount,
    payTo: selectedRequirements.payTo,
  }, current.identity);
  if (result.blocked) {
    current.blockedReason = result.blocked;
    return { abort: true, reason: result.blocked };
  }
  current.reservationIds.push(result.reservationId!);
});

const fetchWithPayment = wrapFetchWithPayment(fetch, client);

function readSettlement(response: Response): { success: boolean; transaction?: string } | undefined {
  const value = response.headers.get("PAYMENT-RESPONSE");
  if (!value) return undefined;
  try {
    const decoded = JSON.parse(Buffer.from(value, "base64").toString("utf8")) as { success?: unknown; transaction?: unknown };
    return { success: decoded.success === true, transaction: typeof decoded.transaction === "string" ? decoded.transaction : undefined };
  } catch {
    return undefined;
  }
}

export async function guardedFetch(url: string, init: RequestInit = {}, identity: PaymentIdentity = {}): Promise<{
  response?: Response;
  blockedReason?: string;
}> {
  const current = { identity, reservationIds: [] as number[], blockedReason: undefined as string | undefined };
  try {
    const response = await requestScope.run(current, () => fetchWithPayment(url, init));
    const settlement = readSettlement(response);
    if (settlement?.success && current.reservationIds.length > 0) {
      const settledId = current.reservationIds[current.reservationIds.length - 1]!;
      for (const id of current.reservationIds) {
        guard.finalize(id, id === settledId, id === settledId ? settlement.transaction : undefined,
          id === settledId ? undefined : "superseded by x402 retry");
      }
    } else if (response.status === 402 || (response.status >= 400 && response.status < 500)) {
      for (const id of current.reservationIds) guard.finalize(id, false, undefined, `HTTP ${response.status}`);
    }
    return { response, blockedReason: current.blockedReason };
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    if (message.startsWith("Failed to create payment payload")) {
      for (const id of current.reservationIds) guard.finalize(id, false, undefined, "payment signing failed");
    }
    if (current.blockedReason) return { blockedReason: current.blockedReason };
    throw error;
  }
}

export function payerAddress(): string {
  return account.address;
}
