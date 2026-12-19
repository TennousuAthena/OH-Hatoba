import type { RefObject } from "react";
import { isHarmonyOS } from "@/ipc/api";
import { useFileDropHandlers } from "@/lib/useFileDrop";

/**
 * In the app the webview hands us native file paths (`lib/nativeDrop.ts`); in a plain browser HTML5
 * events give file names, which is enough for the mock backend.
 */
export function useFileDrop(panel: RefObject<HTMLElement | null>, enabled: boolean, onDrop: (paths: string[]) => void) {
  // File names from browser drops are not document grants. Use the system picker on HarmonyOS.
  const { dragging, handlers: html5 } = useFileDropHandlers(panel, enabled && !isHarmonyOS(), {
    onPaths: onDrop,
    onFiles: (files) => onDrop(files.map((f) => f.name)),
  });
  return { dragging, html5 };
}
