import "dotenv/config";
import { writeFileSync } from "node:fs";
import { Ledger, ledgerCsv } from "./ledger.js";

const outputPath = process.argv[2] ?? "./receipts.csv";
const ledger = new Ledger();
try {
  writeFileSync(outputPath, ledgerCsv(ledger.rows()), { encoding: "utf8", mode: 0o600 });
  console.log(`Exported ${ledger.rows().length} ledger rows to ${outputPath}`);
} finally {
  ledger.close();
}
