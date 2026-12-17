import type { HatobaApi } from "@/ipc/api";

/**
 * Bytes acknowledged back to Rust in one IPC batch (1/8th of Rust's 2 MiB window, so idle
 * sessions leave >= 1.75 MiB of credit without sending an ACK per keystroke echo).
 */
export const OUTPUT_ACK_BATCH_BYTES = 256 * 1024;

export class OutputCreditTracker {
  private sessionId: string | null = null;
  private pending = 0;

  constructor(
    private readonly backend: Pick<HatobaApi, "terminal_ack">,
    private readonly batchBytes = OUTPUT_ACK_BATCH_BYTES,
  ) {}

  setSession(sid: string) {
    this.sessionId = sid;
    this.flush();
  }

  release(bytes: number) {
    if (bytes <= 0) return;
    this.pending += bytes;
    this.flush();
  }

  private flush() {
    if (this.sessionId === null || this.pending < this.batchBytes) return;
    const amount = this.pending;
    this.pending = 0;
    void this.backend.terminal_ack(this.sessionId, amount).catch(() => {});
  }
}
