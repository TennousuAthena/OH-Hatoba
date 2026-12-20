import { afterEach, describe, expect, it, vi } from "vitest";
import { createHarmonyApi } from "./api";
import { HostBridge } from "./bridge";
import { commandContract } from "./commands.generated";

class Port {
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onmessageerror: (() => void) | null = null;
  messages: Record<string, unknown>[] = [];
  start() {}
  close() {}
  postMessage(value: string) { this.messages.push(JSON.parse(value) as Record<string, unknown>); }
  receive(value: unknown) { this.onmessage?.({ data: typeof value === "object" && !(value instanceof ArrayBuffer) ? JSON.stringify(value) : value }); }
  reply(result: unknown, id = this.messages.at(-1)?.id) { this.receive({ v: 1, type: "reply", id, ok: true, result }); }
}

afterEach(() => vi.useRealTimers());

describe("HarmonyOS transport", () => {
  it("exports long terminal logs in order without splitting emoji or exceeding the JSON limit", async () => {
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort);
    const api = await createHarmonyApi(bridge);
    const text = "x".repeat(128 * 1024 - 1) + "🌊中文\n" + "\u0001".repeat(190_000) + "末尾";
    const path = "grant://test/session.log";
    const save = api.save_text_file(path, text);
    let received = "";
    for (let i = 0; i < 4; i++) {
      expect(port.messages).toHaveLength(i + 1);
      const message = port.messages[i];
      expect(JSON.stringify(message).length).toBeLessThan(1024 * 1024);
      expect(message).toMatchObject({ command: "save_text_file", args: { path, offset: new TextEncoder().encode(received).length } });
      const part = message.args as { contents: string; last: boolean };
      expect(new TextDecoder().decode(new TextEncoder().encode(part.contents))).toBe(part.contents);
      received += part.contents;
      port.reply(null);
      await Promise.resolve();
      if (part.last) break;
    }
    await expect(save).resolves.toBeNull();
    expect(received).toBe(text);
    bridge.close();
  });

  it("stops sending text as soon as the native export fails", async () => {
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort);
    const pending = bridge.invoke("save_text_file", { path: "grant://test/a.log", contents: "x".repeat(2_000_000) });
    port.receive({ v: 1, type: "reply", id: 1, ok: false, error: { code: "internal", detail: "Disk full" } });
    await expect(pending).rejects.toMatchObject({ detail: "Disk full" });
    expect(port.messages).toHaveLength(1);
    bridge.close();
  });

  it("uses upstream's parameter mapping and passes real results and failures", async () => {
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort);
    const api = await createHarmonyApi(bridge);
    const result = api.hosts_set_favorite(["h1"], true);
    expect(port.messages[0]).toMatchObject({ command: "hosts_set_favorite", args: { ids: ["h1"], favorite: true } });
    port.reply(null);
    await expect(result).resolves.toBeNull();
    const missing = api.host_get("gone");
    port.receive({ v: 1, type: "reply", id: port.messages.at(-1)?.id, ok: false, error: { code: "not_found", detail: "host" } });
    await expect(missing).rejects.toMatchObject({ code: "not_found" });
    bridge.close();
  });

  it("uses the same document grant for known-host preview and import", async () => {
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort);
    const api = await createHarmonyApi(bridge);
    const grant = "generated-document-handle";
    const preview = api.known_hosts_import_preview(grant);
    expect(port.messages[0]).toMatchObject({ command: "known_hosts_import_preview", args: { path: grant } });
    port.reply({ location: "known_hosts", candidates: [], hashed: 0, skipped: 0 });
    await preview;
    const imported = api.known_hosts_import(grant, ["k1"]);
    expect(port.messages[1]).toMatchObject({ command: "known_hosts_import", args: { path: grant, ids: ["k1"] } });
    port.reply(1);
    await expect(imported).resolves.toBe(1);
    bridge.close();
  });

  it.each(["deploy_sign_in", "deploy_sign_in_again", "ai_chatgpt_sign_in"] as const)(
    "%s delivers the browser link on its channel and allows the native sign-in deadline",
    async (command) => {
      vi.useFakeTimers();
      const port = new Port();
      const bridge = new HostBridge(port as unknown as MessagePort);
      const api = await createHarmonyApi(bridge);
      const text = { title: "Generated page", text: "" };
      const page = { lang: "en", dark: false, finishing: text, cancelled: text, out_of_date: text, failed: text };
      const onLink = vi.fn();
      const signIn = command === "deploy_sign_in"
        ? api.deploy_sign_in(page, onLink)
        : command === "deploy_sign_in_again"
          ? api.deploy_sign_in_again("handle", page, onLink)
          : api.ai_chatgpt_sign_in(null, page, onLink);
      const call = port.messages[0];
      expect(call).toMatchObject({ command, args: { page, link: { channel: 1 } } });
      if (command === "deploy_sign_in_again") expect(call.args).toHaveProperty("handle", "handle");
      if (command === "ai_chatgpt_sign_in") expect(call.args).toHaveProperty("providerId", null);
      const link = { url: "https://example.invalid/", browser_opened: false };
      port.receive({ v: 1, type: "channel", channel: 1, payload: link });
      expect(onLink).toHaveBeenCalledWith(link);
      const rejected = expect(signIn).rejects.toMatchObject({ code: "cancelled" });
      await vi.advanceTimersByTimeAsync(15 * 60_000);
      expect(port.messages).toHaveLength(1);
      port.receive({ v: 1, type: "reply", id: call.id, ok: false, error: { code: "cancelled", detail: "cancelled" } });
      await rejected;
      port.receive({ v: 1, type: "channel", channel: 1, payload: link });
      expect(onLink).toHaveBeenCalledTimes(1);
      bridge.close();
    },
  );

  it("exposes all generated commands through the shared enumerable adapter", async () => {
    const bridge = new HostBridge(new Port() as unknown as MessagePort);
    const api = await createHarmonyApi(bridge);
    expect(Object.keys(api).sort()).toEqual([...Object.values(commandContract).map((c) => c.command), "listen"].sort());
    bridge.close();
  });

  it.each(["saved", "quick"])("preserves %s Telnet frame consumption credits", async (kind) => {
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort);
    const api = await createHarmonyApi(bridge);
    const frames: Uint8Array[] = [];
    let consumed: (() => void) | undefined;
    const onFrame = (frame: Uint8Array) => {
      frames.push(frame);
      return new Promise<void>((resolve) => { consumed = resolve; });
    };
    const size = { cols: 80, rows: 24 };
    const result = kind === "saved"
      ? api.telnet_open("generated-host", size, onFrame)
      : api.telnet_open_target("127.0.0.1", 2323, size, onFrame);
    const call = port.messages[0];
    expect(call.command).toBe(kind === "saved" ? "telnet_open" : "telnet_open_target");
    const id = ((call.args as Record<string, unknown>).channel as { channel: number }).channel;
    const frame = new Uint8Array(7);
    new DataView(frame.buffer).setUint32(0, id, true);
    frame.set([0, 128, 255], 4);
    port.receive(frame.buffer);
    expect(frames).toEqual([new Uint8Array([0, 128, 255])]);
    await Promise.resolve();
    expect(port.messages.some((message) => message.type === "ack")).toBe(false);
    consumed!();
    await vi.waitFor(() => expect(port.messages.at(-1)).toMatchObject({ type: "ack", channel: id, bytes: 3 }));
    port.reply("generated-session", call.id);
    await expect(result).resolves.toBe("generated-session");
    bridge.close();
  });

  it("delivers early session frames before connect resolves and releases failed channels", async () => {
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort);
    const api = await createHarmonyApi(bridge);
    const frames: Uint8Array[] = [];
    const result = api.ssh_connect("h1", { cols: 80, rows: 24 } as never, (frame) => frames.push(frame));
    const call = port.messages[0];
    const id = ((call.args as Record<string, unknown>).channel as { channel: number }).channel;
    const frame = new Uint8Array(7);
    new DataView(frame.buffer).setUint32(0, id, true);
    frame.set([3, 0, 255], 4);
    port.receive(frame.buffer);
    expect(frames).toEqual([new Uint8Array([3, 0, 255])]);
    await vi.waitFor(() => expect(port.messages.at(-1)?.type).toBe("ack"));
    expect(port.messages.at(-1)).toMatchObject({ type: "ack", channel: id, bytes: 3 });
    port.receive({ v: 1, type: "reply", id: call.id, ok: false, error: { code: "ssh", detail: "rejected" } });
    await expect(result).rejects.toMatchObject({ code: "ssh" });
    port.receive(frame.buffer);
    expect(frames).toHaveLength(1);
    bridge.close();
  });

  it("withholds terminal credits until parsing ends and preserves ACK order", async () => {
    const port = new Port(); const bridge = new HostBridge(port as unknown as MessagePort);
    const consumed: (() => void)[] = [];
    const id = bridge.channel(() => new Promise<void>((resolve) => consumed.push(resolve)));
    for (const length of [2, 3]) {
      const frame = new Uint8Array(length + 4); new DataView(frame.buffer).setUint32(0, id, true); port.receive(frame.buffer);
    }
    consumed[1](); await Promise.resolve(); await Promise.resolve();
    expect(port.messages).toEqual([]);
    consumed[0]();
    await vi.waitFor(() => expect(port.messages).toHaveLength(2));
    expect(port.messages.map((m) => m.bytes)).toEqual([2, 3]); bridge.close();
  });

  it("waits for the batch picker without extending other host calls", async () => {
    vi.useFakeTimers();
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort);
    const selection = bridge.invoke("host_service", { method: "pick_save_files", names: ["a", "b"] });
    const normal = bridge.invoke("host_service", { method: "capabilities" });
    const expired = expect(normal).rejects.toMatchObject({ detail: "HarmonyOS request timed out" });
    await vi.advanceTimersByTimeAsync(5 * 60_000);
    await expired;
    expect(port.messages.filter((m) => m.type === "cancel").map((m) => m.id)).toEqual([2]);
    port.reply([], 1);
    await expect(selection).resolves.toEqual([]);
    bridge.close();
  });

  it("does not confuse timed-out replies with later calls", async () => {
    vi.useFakeTimers();
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort, 10);
    const first = bridge.invoke("app_info");
    const rejected = expect(first).rejects.toMatchObject({ detail: "HarmonyOS request timed out" });
    await vi.advanceTimersByTimeAsync(11);
    await rejected;
    const second = bridge.invoke("app_info");
    port.reply("stale", 1);
    port.reply("current", 2);
    await expect(second).resolves.toBe("current");
    bridge.close();
  });

  it("unsubscribes events and rejects all requests when the host disconnects", async () => {
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort);
    const api = await createHarmonyApi(bridge);
    const receive = vi.fn();
    const unlisten = await api.listen("vault://locked", receive);
    port.receive({ v: 1, type: "event", event: "vault://locked", payload: { reason: "manual" } });
    unlisten();
    port.receive({ v: 1, type: "event", event: "vault://locked", payload: {} });
    expect(receive).toHaveBeenCalledTimes(1);
    const pending = api.app_info();
    bridge.close();
    await expect(pending).rejects.toMatchObject({ code: "internal" });
    await expect(api.app_info()).rejects.toMatchObject({ detail: "HarmonyOS host disconnected" });
  });

  it("fails pending calls on protocol mismatch instead of accepting stale host messages", async () => {
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort);
    const pending = bridge.invoke("app_info");
    port.receive({ v: 2, type: "reply", id: 1, ok: true, result: {} });
    await expect(pending).rejects.toMatchObject({ detail: "HarmonyOS protocol mismatch" });
  });

  it("keeps the request queue bounded and rejects work after malformed binary input", async () => {
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort);
    const pending = Array.from({ length: 64 }, () => bridge.invoke("app_info").catch((error: unknown) => error));
    await expect(bridge.invoke("app_info")).rejects.toMatchObject({ detail: "HarmonyOS request queue is full" });
    port.receive(new Uint8Array([0, 1]).buffer);
    expect(await Promise.all(pending)).toHaveLength(64);
    await expect(bridge.invoke("app_info")).rejects.toMatchObject({ detail: "HarmonyOS host disconnected" });
  });

  it("settles a timeout even when posting cancellation fails", async () => {
    vi.useFakeTimers();
    const port = new Port();
    const bridge = new HostBridge(port as unknown as MessagePort, 10);
    const pending = bridge.invoke("app_info");
    vi.spyOn(port, "postMessage").mockImplementation(() => { throw new Error("port closed"); });
    const rejected = expect(pending).rejects.toMatchObject({ detail: "HarmonyOS request timed out" });
    await vi.advanceTimersByTimeAsync(11);
    await rejected;
  });
});
