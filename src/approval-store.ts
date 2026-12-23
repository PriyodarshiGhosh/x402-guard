import { randomBytes, randomUUID, timingSafeEqual } from "node:crypto";

type Decision = { approved: boolean; reason?: string };
type Pending = {
  token: string;
  details: string;
  expiresAt: number;
  resolve: (decision: Decision) => void;
  timer: ReturnType<typeof setTimeout>;
};

export class ApprovalStore {
  private readonly pending = new Map<string, Pending>();

  listPending(): Array<{ id: string; token: string; details: string; expiresAt: number }> {
    return [...this.pending.entries()]
      .filter(([, item]) => item.expiresAt > Date.now())
      .map(([id, item]) => ({ id, token: item.token, details: item.details, expiresAt: item.expiresAt }));
  }

  open(details: string, timeoutMs: number): {
    id: string;
    token: string;
    expiresAt: number;
    result: Promise<Decision>;
  } {
    const id = randomUUID();
    const token = randomBytes(32).toString("base64url");
    const expiresAt = Date.now() + timeoutMs;
    let resolve!: (decision: Decision) => void;
    const result = new Promise<Decision>((complete) => { resolve = complete; });
    const timer = setTimeout(() => this.finish(id, { approved: false, reason: "approval timed out" }), timeoutMs);
    this.pending.set(id, { token, details, expiresAt, resolve, timer });
    return { id, token, expiresAt, result };
  }

  view(id: string, token: string): { details: string; expiresAt: number } | undefined {
    const item = this.pending.get(id);
    if (!item || item.expiresAt <= Date.now() || !this.equalToken(item.token, token)) return undefined;
    return { details: item.details, expiresAt: item.expiresAt };
  }

  decide(id: string, token: string, approved: boolean): boolean {
    const item = this.pending.get(id);
    if (!item || item.expiresAt <= Date.now() || !this.equalToken(item.token, token)) return false;
    this.finish(id, { approved, reason: approved ? "approved remotely" : "denied remotely" });
    return true;
  }

  private finish(id: string, decision: Decision): void {
    const item = this.pending.get(id);
    if (!item) return;
    clearTimeout(item.timer);
    this.pending.delete(id);
    item.resolve(decision);
  }

  private equalToken(expected: string, actual: string): boolean {
    const left = Buffer.from(expected);
    const right = Buffer.from(actual);
    return left.length === right.length && timingSafeEqual(left, right);
  }
}

export const approvalStore = new ApprovalStore();
