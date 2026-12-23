import { AsyncLocalStorage } from "node:async_hooks";
import { serve } from "@hono/node-server";
import { createApprovalApp } from "./approval-server.js";
import { approvalStore } from "./approval-store.js";
import { x402Client } from "@x402/core/client";
import { registerExactEvmScheme } from "@x402/evm/exact/client";
import { wrapFetchWithPayment } from "@x402/fetch";
import { privateKeyToAccount } from "viem/accounts";
import { PaymentGuard, type PaymentIdentity } from "./guard.js";
import { ControlPlaneClient, type ControlPlaneReservation } from "./control-plane-client.js";

const requestScope = new AsyncLocalStorage<{
  identity: PaymentIdentity;
  reservationIds: number[];
  controlPlaneReservations: ControlPlaneReservation[];
  blockedReason?: string;
}>();
const rawKey = process.env.EVM_PRIVATE_KEY;
if (!rawKey || !/^0x[0-9a-fA-F]{64}$/.test(rawKey)) {
  throw new Error("Set EVM_PRIVATE_KEY to a test-only 32-byte EVM private key in .env");
}
const account = privateKeyToAccount(rawKey as `0x${string}`);
const guard = new PaymentGuard();
const hasControlPlaneUrl = Boolean(process.env.CONTROL_PLANE_URL?.trim());
const hasGatewayToken = Boolean(process.env.GATEWAY_TOKEN?.trim());
if (hasControlPlaneUrl !== hasGatewayToken) throw new Error("Set both CONTROL_PLANE_URL and GATEWAY_TOKEN, or leave both unset");
const controlPlane = hasControlPlaneUrl ? new ControlPlaneClient() : undefined;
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
  if (controlPlane) {
    try {
      const reservation = await controlPlane.reserve({
        agent_id: current.identity.agentId ?? process.env.AGENT_ID ?? "demo-agent",
        task_id: current.identity.taskId ?? process.env.TASK_ID ?? "demo-task",
        customer_id: current.identity.customerId ?? process.env.CUSTOMER_ID ?? "demo-customer",
        resource_url: paymentRequired.resource.url,
        scheme: selectedRequirements.scheme,
        network: selectedRequirements.network,
        asset: selectedRequirements.asset,
        amount_atomic: selectedRequirements.amount,
        pay_to: selectedRequirements.payTo,
      });
      // The durable reservation and signing claim must both succeed before the
      // x402 SDK invokes the wallet signer.
      await controlPlane.claimSigning(reservation);
      current.controlPlaneReservations.push(reservation);
      return;
    } catch (error) {
      const reason = error instanceof Error ? error.message : "control plane unavailable";
      current.blockedReason = reason;
      return { abort: true, reason: `payment blocked before signing: ${reason}` };
    }
  }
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
  const value = response.headers.get("PAYMENT-RESPONSE") ?? response.headers.get("X-PAYMENT-RESPONSE");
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
  const current = {
    identity,
    reservationIds: [] as number[],
    controlPlaneReservations: [] as ControlPlaneReservation[],
    blockedReason: undefined as string | undefined,
  };
  try {
    const response = await requestScope.run(current, () => fetchWithPayment(url, { ...init, redirect: "error" }));
    const settlement = readSettlement(response);
    if (controlPlane && current.controlPlaneReservations.length > 0) {
      const reservation = current.controlPlaneReservations[current.controlPlaneReservations.length - 1]!;
      try {
        if (settlement?.success && settlement.transaction && /^0x[\da-fA-F]{64}$/.test(settlement.transaction)) {
          await controlPlane.outcome(reservation, "settled", settlement.transaction);
        } else if (settlement && !settlement.success) {
          await controlPlane.outcome(reservation, "failed");
        } else if (response.status === 402) {
          await controlPlane.outcome(reservation, "failed");
        } else {
          // Without a definitive settlement receipt, keep the budget held.
          await controlPlane.outcome(reservation, "pending");
        }
      } catch (error) {
        console.error("Could not record Rust control-plane payment outcome; reservation remains held:", error instanceof Error ? error.message : String(error));
      }
    }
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
    if (controlPlane) {
      for (const reservation of current.controlPlaneReservations) {
        try {
          // The request may have reached a facilitator before the transport
          // failed. Preserve the reservation until reconciliation.
          await controlPlane.outcome(reservation, "pending");
        } catch (recordError) {
          console.error("Could not record pending Rust control-plane payment:", recordError instanceof Error ? recordError.message : String(recordError));
        }
      }
    }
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
