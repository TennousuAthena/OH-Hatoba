import { afterEach, expect, it, vi } from "vitest";
import { isHarmonyOS } from "@/ipc/api";
import { focusOnOpen } from "./focusOnOpen";

vi.mock("@/ipc/api", () => ({ isHarmonyOS: vi.fn() }));
afterEach(() => vi.unstubAllGlobals());

it.each([
  [true, 5, false, false],
  [true, 0, true, false],
  [true, 0, false, true],
  [false, 5, true, true],
] as const)(
  "decides initial field focus for HarmonyOS %s, touch points %i, coarse pointer %s",
  (ohos, touch, coarse, expected) => {
    vi.mocked(isHarmonyOS).mockReturnValue(ohos);
    vi.stubGlobal("navigator", { maxTouchPoints: touch });
    vi.stubGlobal("matchMedia", () => ({ matches: coarse }));
    expect(focusOnOpen()).toBe(expected);
  },
);
