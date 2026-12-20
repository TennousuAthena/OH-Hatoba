import { isTauri, isHarmonyOS } from "@/ipc/api";
import { hostService } from "./hostServices";

/** A long CJK title can exceed the native grant's 255-byte limit after adding the timestamp. */
function documentName(name: string): string {
  const suffix = name.match(/(?:-\d{4}-\d{2}-\d{2}-\d{4})?\.[a-z0-9]{1,16}$/i)?.[0] ?? "";
  const bytes = new TextEncoder().encode(name.slice(0, name.length - suffix.length));
  let end = Math.min(bytes.length, 255 - suffix.length);
  // A truncated title must end on a UTF-8 character boundary.
  while (end < bytes.length && (bytes[end] & 0xc0) === 0x80) end--;
  return new TextDecoder().decode(bytes.subarray(0, end)) + suffix;
}

/**
 * In a plain browser there is no dialog, so the suggested name is returned (the mock backend
 * turns it into a download).
 */
export async function pickSavePath(
  defaultName: string,
  filter: { name: string; extensions: string[] },
): Promise<string | null> {
  if (isHarmonyOS())
    return hostService("pick_save_path", { defaultName: documentName(defaultName), extensions: filter.extensions });
  if (!isTauri()) return defaultName;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return save({ defaultPath: defaultName, filters: [filter] });
}

/**
 * In a plain browser there is no dialog, so a made-up path is returned (the mock backend does
 * not read it).
 */
export async function pickOpenPath(options: {
  title?: string;
  directory?: boolean;
  filter?: { name: string; extensions: string[] };
}): Promise<string | null> {
  if (isHarmonyOS()) return hostService("pick_open_path", { ...options, extensions: options.filter?.extensions });
  if (!isTauri()) return options.directory ? "/demo/folder" : `/demo/export.${options.filter?.extensions[0] ?? "txt"}`;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const path = await open({
    title: options.title,
    multiple: false,
    directory: !!options.directory,
    filters: options.filter ? [options.filter] : undefined,
  });
  return typeof path === "string" ? path : null;
}

/**
 * Mica takes its tint from it. Tauri also sets the page's prefers-color-scheme to the window's
 * theme, so `null` keeps it following the system.
 */
export async function setWindowTheme(theme: "light" | "dark" | null): Promise<void> {
  if (!isTauri()) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow()
    .setTheme(theme)
    .catch(() => {});
}

/**
 * Hidden to the tray or minimized, the window does not have the focus. A plain browser asks
 * the page.
 */
export async function windowFocused(): Promise<boolean> {
  if (isHarmonyOS()) return hostService("window_focused");
  if (!isTauri()) return document.hasFocus();
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  return getCurrentWindow()
    .isFocused()
    .catch(() => true);
}
