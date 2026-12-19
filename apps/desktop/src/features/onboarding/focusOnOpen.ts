import { isHarmonyOS } from "@/ipc/api";

// A floating keyboard can cover the wizard actions before the first tap.
export function focusOnOpen() {
  return !isHarmonyOS() || !(navigator.maxTouchPoints > 0 || window.matchMedia?.("(pointer: coarse)").matches);
}
