import "dotenv/config";
import { serve } from "@hono/node-server";
import { ExactEvmScheme } from "@x402/evm/exact/server";
import { HTTPFacilitatorClient, x402ResourceServer } from "@x402/core/server";
import { paymentMiddleware } from "@x402/hono";
import { Hono } from "hono";

const payTo = process.env.PAY_TO;
if (!payTo || !/^0x[0-9a-fA-F]{40}$/.test(payTo)) {
  throw new Error("Set PAY_TO to a valid EVM address in .env");
}
const port = Number(process.env.PORT ?? 4021);
const priceUsd = process.env.PRICE_USD ?? "0.01";
if (!/^\d+(?:\.\d{1,6})?$/.test(priceUsd) || Number(priceUsd) <= 0) {
  throw new Error("Set PRICE_USD to a positive dollar amount with up to six decimal places");
}
const network = "eip155:84532";
const facilitator = new HTTPFacilitatorClient({ url: "https://x402.org/facilitator" });
const resourceServer = new x402ResourceServer(facilitator)
  .register(network, new ExactEvmScheme());

const app = new Hono();
app.use(
  paymentMiddleware(
    {
      "GET /paid": {
        accepts: [{ scheme: "exact", price: `$${priceUsd}`, network, payTo }],
        description: "A tiny Base Sepolia x402 demo",
        mimeType: "application/json",
      },
    },
    resourceServer,
  ),
);
app.get("/health", (c) => c.json({ ok: true, network }));
app.get("/paid", (c) => c.json({ message: "Payment accepted. Hello from x402-guard!" }));

serve({ fetch: app.fetch, port }, (info) => {
  console.log(`Seller listening at http://localhost:${info.port}`);
  console.log(`Paid endpoint: http://localhost:${info.port}/paid ($${priceUsd} USDC on Base Sepolia)`);
});
