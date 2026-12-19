import { beforeEach, describe, expect, it, vi } from "vitest";
import { startDownloads } from "./native";

const calls = vi.hoisted(() => ({
  harmony: true,
  service: vi.fn(),
  download: vi.fn(),
  into: vi.fn(),
  open: vi.fn(),
}));

vi.mock("@/ipc/api", async (importActual) => ({
  ...(await importActual<typeof import("@/ipc/api")>()),
  isHarmonyOS: () => calls.harmony,
  isTauri: () => !calls.harmony,
  api: { sftp_download: calls.download, sftp_download_into: calls.into },
}));
vi.mock("@/lib/hostServices", () => ({ hostService: calls.service }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: calls.open }));

const entries = (n: number) => Array.from({ length: n }, (_, i) => ({ name: `${i}.log`, path: `/logs/${i}.log` }));
const grant = (name: string) => `grant://${crypto.randomUUID()}/${name}`;

beforeEach(() => {
  vi.resetAllMocks();
  calls.harmony = true;
  calls.download.mockResolvedValue("queued");
  calls.service.mockResolvedValue(null);
});

describe("SFTP batch download", () => {
  it("stops on cancellation without asking for the next batch", async () => {
    calls.service.mockResolvedValueOnce([]);
    await startDownloads("s", entries(501));
    expect(calls.service).toHaveBeenCalledTimes(1);
    expect(calls.download).not.toHaveBeenCalled();
    expect(calls.into).not.toHaveBeenCalled();
  });

  it("reports a picker rejection without falling back to a desktop path", async () => {
    const error = new Error("denied");
    calls.service.mockRejectedValueOnce(error);
    await expect(startDownloads("s", entries(2))).rejects.toBe(error);
    expect(calls.service).toHaveBeenCalledTimes(1);
    expect(calls.download).not.toHaveBeenCalled();
    expect(calls.into).not.toHaveBeenCalled();
  });

  it("keeps each picker request within 500 names and preserves the mapping across batches", async () => {
    const files = entries(501);
    const handles = files.map((f) => grant(f.name));
    calls.service.mockResolvedValueOnce(handles.slice(0, 500)).mockResolvedValueOnce(handles.slice(500));
    await startDownloads("s", files);
    expect(calls.service.mock.calls).toEqual([
      ["pick_save_files", { names: files.slice(0, 500).map((f) => f.name) }],
      ["pick_save_files", { names: ["500.log"] }],
    ]);
    expect(calls.download.mock.calls).toEqual(files.map((f, i) => ["s", f.path, handles[i]]));
  });

  it("awaits each queue admission and releases only the unstarted grants on failure", async () => {
    const handles = [grant("0.log"), grant("1.log"), grant("2.log")];
    const failure = new Error("queue full");
    calls.service.mockResolvedValueOnce(handles).mockRejectedValueOnce(new Error("page closed"));
    calls.download.mockResolvedValueOnce("queued").mockRejectedValueOnce(failure);
    await expect(startDownloads("s", entries(3))).rejects.toBe(failure);
    expect(calls.download.mock.calls).toEqual([
      ["s", "/logs/0.log", handles[0]],
      ["s", "/logs/1.log", handles[1]],
    ]);
    expect(calls.service).toHaveBeenLastCalledWith("release_save_files", { handles: handles.slice(1) });
  });

  const a = grant("0.log");
  const extra = [a, grant("1.log"), grant("2.log")];
  const reversed = [extra[1], a];
  it.each([
    ["missing grant", [a], [a]],
    ["extra grant", extra, extra],
    ["wrong order", reversed, reversed],
    ["duplicate grant", [a, a], [a]],
    ["duplicate token", [a, a.replace("0.log", "1.log")], [a]],
    ["raw path", [a, "/tmp/b.log"], [a]],
    ["invalid token", [a, "grant://invented/b.log"], [a]],
    ["nested path", [a, grant("../b.log")], [a]],
    ["control character", [a, grant("b\n.log")], [a]],
    ["wrong type", null, []],
  ] as const)("refuses a picker reply with %s before starting any write", async (_, reply, handles) => {
    calls.service.mockResolvedValueOnce(reply);
    await expect(startDownloads("s", entries(2))).rejects.toMatchObject({ code: "internal" });
    expect(calls.download).not.toHaveBeenCalled();
    if (handles.length) expect(calls.service).toHaveBeenLastCalledWith("release_save_files", { handles });
    else expect(calls.service).toHaveBeenCalledTimes(1);
  });

  it("keeps the desktop folder picker and starts all transfers even if the first one fails", async () => {
    calls.harmony = false;
    calls.open.mockResolvedValueOnce("/chosen");
    const error = new Error("denied");
    calls.into.mockRejectedValueOnce(error).mockResolvedValueOnce("queued");
    await expect(startDownloads("s", entries(2))).rejects.toBe(error);
    expect(calls.open.mock.calls).toEqual([[{ directory: true, multiple: false }]]);
    expect(calls.into.mock.calls).toEqual([
      ["s", "/logs/0.log", "/chosen"],
      ["s", "/logs/1.log", "/chosen"],
    ]);
    expect(calls.service).not.toHaveBeenCalled();
  });
});
