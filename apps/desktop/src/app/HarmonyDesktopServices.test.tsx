import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AiConversationView, AvailableUpdate } from "@/ipc/types";

const calls = vi.hoisted(() => ({
  listen: vi.fn(async (_event: string) => () => {}),
  tray_set_menu: vi.fn(async () => {}),
  app_quit_confirmed: vi.fn(async () => {}),
  update_check: vi.fn(async () => ({ update: null })),
  update_install: vi.fn(async () => {}),
  update_download: vi.fn(async () => {}),
  update_take_upgrade: vi.fn(async () => null),
  update_take_failed: vi.fn(async () => null),
  star_prompt_get: vi.fn(async () => ({ first_seen_at: 0, done: false })),
}));

vi.mock("@/ipc/api", async (importActual) => ({
  ...(await importActual<typeof import("@/ipc/api")>()),
  api: calls,
  isHarmonyOS: () => true,
}));
vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener() {}, removeEventListener() {} }));

const { AboutPane } = await import("@/features/settings/AboutPane");
const { useAi } = await import("@/features/ai/store");
const { t } = await import("@/i18n");
const { quitHeld } = await import("@/session/quit");
const { ClosePrompt, useTrayMenu } = await import("./ClosePrompt");
const { CornerCards } = await import("./CornerCards");
const { useApp } = await import("./store");
const { useTabs } = await import("./tabs");
const { useAutoUpdateCheck, useUpdate, offerInstall } = await import("./update");
const { UpdateButton } = await import("./UpdateButton");

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
let unmount: () => void;

async function render(ui: React.ReactNode) {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  unmount = () => root.unmount();
  await act(async () => root.render(ui));
  return host;
}

afterEach(() => {
  act(unmount);
  document.body.innerHTML = "";
});

describe("HarmonyOS desktop service boundaries", () => {
  it("loads the star prompt without contacting the desktop updater or offering an installation", async () => {
    function Home() {
      useAutoUpdateCheck(true);
      return (
        <>
          <CornerCards />
          <UpdateButton />
          <AboutPane />
        </>
      );
    }
    useTabs.setState({ connectedOnce: true, active: "home" });
    useApp.setState((s) => ({ phase: "unlocked", info: { ...s.info, installs_on_quit: true } }));
    useUpdate.setState({ result: { current_version: "1.0.0", update: { version: "1.1.0" } as AvailableUpdate } });
    const home = await render(<Home />);
    expect(home.textContent).toContain(t("sidebar.star.title"));
    expect(home.textContent).not.toContain(t("settings.about.check"));
    expect(home.textContent).not.toContain("1.1.0");
    await useUpdate.getState().check();
    await useUpdate.getState().installUpdate("1.1.0");
    await offerInstall();
    expect(calls.update_check).not.toHaveBeenCalled();
    expect(calls.update_download).not.toHaveBeenCalled();
    expect(calls.update_install).not.toHaveBeenCalled();
    expect(calls.update_take_upgrade).not.toHaveBeenCalled();
    expect(calls.update_take_failed).not.toHaveBeenCalled();
  });

  it("keeps the assistant quit question independent of the tray", async () => {
    function Quit() {
      useTrayMenu();
      return <ClosePrompt />;
    }
    useApp.setState({ phase: "unlocked" });
    useAi.setState({ history: [{ id: "c1", title: "Active task" } as AiConversationView] });
    await render(<Quit />);
    expect(calls.tray_set_menu).not.toHaveBeenCalled();
    expect(calls.listen.mock.calls.flat()).not.toContain("tray://update");
    expect(calls.listen.mock.calls.flat()).not.toContain("window://close-prompt");
    await act(async () => quitHeld(["c1"]));
    expect(document.querySelector("[role=alertdialog]")?.textContent).toContain("Active task");
    expect(document.body.textContent).not.toContain(t("close.tray"));
    expect(calls.app_quit_confirmed).not.toHaveBeenCalled();
    const confirm = [...document.querySelectorAll("button")].find((b) => b.textContent === t("quit.confirm"));
    await act(async () => confirm!.click());
    expect(calls.app_quit_confirmed).toHaveBeenCalledOnce();
  });
});
