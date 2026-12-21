import "dotenv/config";
import { guardedFetch, payerAddress, startRemoteApprovalServer } from "./paid-client.js";

startRemoteApprovalServer();

const url = process.env.X402_URL ?? "http://localhost:4021/paid";
const identity = {
  agentId: process.env.AGENT_ID,
  taskId: process.env.TASK_ID,
  customerId: process.env.CUSTOMER_ID,
};

async function payOnce(index?: number): Promise<void> {
  const label = index === undefined ? "" : `Call #${index}: `;
  try {
    const result = await guardedFetch(url, {}, identity);
    if (result.blockedReason) {
      console.log(`${label}BLOCKED before signing: ${result.blockedReason}`);
      return;
    }
    const response = result.response!;
    console.log(`${label}HTTP ${response.status}`);
    console.log(await response.text());
    const settlement = response.headers.get("PAYMENT-RESPONSE");
    if (settlement) {
      try {
        const receipt = JSON.parse(Buffer.from(settlement, "base64").toString("utf8")) as { success?: unknown; transaction?: unknown };
        const tx = typeof receipt.transaction === "string" ? receipt.transaction : "hash unavailable";
        console.log(`Settlement: ${receipt.success === true ? "success" : "not confirmed"}; transaction ${tx}`);
      } catch {
        console.log("Settlement: response header received");
      }
    }
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    console.error(`${label}Request failed: ${message}`);
  }
}

console.log(`Payer address: ${payerAddress()}`);
console.log(`Requesting ${url}`);
if (process.argv.includes("--loop-demo")) {
  const count = Number(process.env.LOOP_DEMO_CALLS ?? 15);
  for (let index = 1; index <= count; index += 1) await payOnce(index);
} else {
  await payOnce();
}
