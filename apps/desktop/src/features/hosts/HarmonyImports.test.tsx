import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const calls = vi.hoisted(() => ({
  choose: vi.fn(),
  hosts: vi.fn(async () => ({ encrypted: false, candidates: [] })),
  known: vi.fn(async () => ({
    candidates: [
      { id: "one", host: "example.test", port: 22, key_type: "ssh-ed25519", fingerprint: "test", status: "new" },
    ],
    skipped: 0,
    hashed: 0,
  })),
  accept: vi.fn(async () => 1),
}));

vi.mock("@/ipc/api", async (importActual) => ({
  ...(await importActual<typeof import("@/ipc/api")>()),
  isHarmonyOS: () => true,
  api: { hosts_import_preview: calls.hosts, known_hosts_import_preview: calls.known, known_hosts_import: calls.accept },
}));
vi.mock("@/lib/native", () => ({ pickOpenPath: calls.choose }));
vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener() {}, removeEventListener() {} }));

const { t } = await import("@/i18n");
const { ImportDialog } = await import("./ImportDialog");
const { KnownHostsImportDialog } = await import("../keys/KnownHostsImport");

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let unmount: () => void;
beforeEach(() => vi.clearAllMocks());
afterEach(() => {
  act(() => unmount());
  document.body.innerHTML = "";
});

async function render(children: ReactNode) {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  unmount = () => root.unmount();
  await act(async () => root.render(children));
}

async function click(label: string) {
  const button = [...document.querySelectorAll("button")].find((button) => button.textContent === label);
  expect(button).toBeDefined();
  await act(async () => button!.click());
}

describe("HarmonyOS document imports", () => {
  it("waits for an explicit SSH config grant and never falls back to a default path on cancel", async () => {
    await render(<ImportDialog source="ssh_config" onClose={vi.fn()} />);
    expect(calls.hosts).not.toHaveBeenCalled();
    calls.choose.mockResolvedValueOnce(null).mockResolvedValueOnce("grant://generated/config");
    await click(t("hosts.import.chooseFile"));
    expect(calls.hosts).not.toHaveBeenCalled();
    await click(t("hosts.import.chooseFile"));
    expect(calls.hosts).toHaveBeenCalledWith("ssh_config", "grant://generated/config");
    expect(document.body.textContent).not.toContain("grant://");
  });

  it("uses the same known_hosts grant to preview and import without displaying its token", async () => {
    const grant = "grant://generated/known_hosts";
    calls.choose.mockResolvedValueOnce(grant);
    await render(<KnownHostsImportDialog onClose={vi.fn()} onDone={vi.fn()} />);
    expect(calls.known).not.toHaveBeenCalled();
    expect(document.body.textContent).not.toContain("~/.ssh/");
    await click(t("keys.import.chooseFile"));
    expect(calls.known).toHaveBeenCalledWith(grant);
    expect(document.body.textContent).toContain("known_hosts");
    expect(document.body.textContent).not.toContain("grant://");
    await click(t("keys.known.import.submit", { n: 1 }));
    expect(calls.accept).toHaveBeenCalledWith(grant, ["one"]);
  });
});
