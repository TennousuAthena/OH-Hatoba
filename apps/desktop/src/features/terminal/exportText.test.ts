import { Terminal } from "@xterm/xterm";
import { describe, expect, it, vi } from "vitest";

vi.hoisted(() => {
  Object.defineProperty(window, "matchMedia", {
    value: () => ({ matches: false, addEventListener() {} }),
    configurable: true,
  });
});

const calls = vi.hoisted(() => ({ invoke: vi.fn(), save: vi.fn() }));
vi.mock("@/ipc/api", async (importActual) => ({
  ...(await importActual<typeof import("@/ipc/api")>()),
  isHarmonyOS: () => true,
  api: { save_text_file: calls.save },
}));
vi.mock("@/ipc/harmonyos/bridge", () => ({ harmonyBridge: async () => ({ invoke: calls.invoke }) }));
vi.mock("@hatoba/ui", async (importActual) => ({
  ...(await importActual<typeof import("@hatoba/ui")>()),
  toast: vi.fn(),
}));

import { exportTerminalText, terminalText } from "./exportText";

async function terminal(output: string) {
  const term = new Terminal({ cols: 10, rows: 3, scrollback: 100, allowProposedApi: true });
  await new Promise<void>((done) => term.write(output, done));
  return term;
}

describe("terminalText", () => {
  it("has the scrollback and the screen without colors, with wrapped lines joined", async () => {
    const term = await terminal("one\r\n\x1b[31mtwo\x1b[0m\r\n\r\nabcdefghijklmno\r\nfive\r\n$ ");
    expect(term.buffer.normal.baseY).toBeGreaterThan(0);
    expect(terminalText(term)).toBe("one\ntwo\n\nabcdefghijklmno\nfive\n$\n");
  });

  it("adds no space where a wide character wraps, and keeps one that was written there", async () => {
    expect(terminalText(await terminal("123456789界"))).toBe("123456789界\n");
    expect(terminalText(await terminal("123456789 界"))).toBe("123456789 界\n");
  });

  it("puts a full-screen program's screen after the scrollback it covers", async () => {
    const term = await terminal("one\r\ntwo\r\nthree\r\n$ vim\x1b[?1049h\x1b[Hnotes");
    expect(terminalText(term)).toBe("one\ntwo\nthree\n$ vim\nnotes\n");
  });

  it("is empty for an empty terminal", async () => {
    expect(terminalText(await terminal(""))).toBe("");
  });

  it("offers both terminal extensions on HarmonyOS and saves only to the selected grant", async () => {
    const term = await terminal("one\r\ntwo");
    const grant = "grant://generated/output.log";
    calls.invoke.mockResolvedValueOnce(null).mockResolvedValueOnce(grant);
    await exportTerminalText(term, "console");
    expect(calls.invoke).toHaveBeenCalledWith("host_service", {
      method: "pick_save_path",
      defaultName: expect.stringMatching(/^console-.*\.txt$/),
      extensions: ["txt", "log"],
    });
    expect(calls.save).not.toHaveBeenCalled();
    await exportTerminalText(term, "console");
    expect(calls.save).toHaveBeenCalledWith(grant, "one\ntwo\n");
  });

  it("keeps the timestamp and suffix within the native byte limit on long CJK titles", async () => {
    calls.invoke.mockResolvedValueOnce(null);
    await exportTerminalText(await terminal(""), "界".repeat(80));
    const { defaultName } = calls.invoke.mock.lastCall![1] as { defaultName: string };
    expect(defaultName).toMatch(/^界{78}-\d{4}-\d{2}-\d{2}-\d{4}\.txt$/);
    expect(new TextEncoder().encode(defaultName).length).toBeLessThanOrEqual(255);
  });
});
