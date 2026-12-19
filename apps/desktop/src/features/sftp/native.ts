import { api, appError, isHarmonyOS, isTauri } from "@/ipc/api";
import type { FileEntry } from "@/ipc/types";
import { hostService } from "@/lib/hostServices";
import type { Platform } from "@/lib/platform";

export async function pickUploadFiles(): Promise<string[]> {
  if (isHarmonyOS()) return hostService("pick_open_files");
  if (isTauri()) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ multiple: true, directory: false });
    return picked == null ? [] : Array.isArray(picked) ? picked : [picked];
  }
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    input.onchange = () => resolve(Array.from(input.files ?? [], (f) => f.name));
    input.oncancel = () => resolve([]);
    input.click();
  });
}

export async function pickSavePath(fileName: string): Promise<string | null> {
  if (isHarmonyOS()) return hostService("pick_save_path", { defaultName: fileName });
  if (isTauri()) {
    const { save } = await import("@tauri-apps/plugin-dialog");
    return save({ defaultPath: fileName });
  }
  return fileName;
}

async function pickDownloadFolder(): Promise<string | null> {
  if (isTauri()) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ directory: true, multiple: false });
    return typeof picked === "string" ? picked : null;
  }
  return "Downloads";
}

const saveBatchSize = 500;
const saveGrant =
  /^grant:\/\/([a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12})\/([^/\\\x00-\x1f\x7f]{1,255})$/;

async function releaseUnstarted(handles: string[]) {
  // Keep the original failure if the page or native session has already closed.
  for (let i = 0; i < handles.length; i += saveBatchSize) {
    await hostService("release_save_files", { handles: handles.slice(i, i + saveBatchSize) }).catch(() => {});
  }
}

export async function startDownloads(
  sessionId: string,
  files: readonly Pick<FileEntry, "name" | "path">[],
): Promise<void> {
  if (!files.length) return;
  if (!isHarmonyOS()) {
    const dir = await pickDownloadFolder();
    if (!dir) return;
    const results = await Promise.allSettled(files.map((f) => api.sftp_download_into(sessionId, f.path, dir)));
    const failed = results.find((r) => r.status === "rejected");
    if (failed) throw failed.reason;
    return;
  }

  const seen = new Set<string>();
  for (let i = 0; i < files.length; i += saveBatchSize) {
    const batch = files.slice(i, i + saveBatchSize);
    const handles = await hostService<string[]>("pick_save_files", { names: batch.map((f) => f.name) });
    if (!Array.isArray(handles)) throw appError("internal", "Invalid document picker response");
    if (!handles.length) return;

    // The native host keeps the original basename in each grant even when the picker
    // renames the destination. Refuse a mismatched batch before starting any writes.
    const valid = handles.filter((handle) => {
      if (typeof handle !== "string") return false;
      const [, id, name] = saveGrant.exec(handle) ?? [];
      if (!name?.trim() || name === "." || name === ".." || seen.has(id)) return false;
      seen.add(id);
      return true;
    });
    if (
      valid.length !== handles.length ||
      handles.length !== batch.length ||
      handles.some((handle, index) => !handle.endsWith("/" + batch[index].name))
    ) {
      await releaseUnstarted(valid);
      throw appError("internal", "Invalid document picker grants");
    }

    // Each call resolves once queued. Avoid filling the bridge with hundreds of simultaneous requests.
    let queued = 0;
    try {
      for (; queued < batch.length; queued++) {
        await api.sftp_download(sessionId, batch[queued].path, handles[queued]);
      }
    } catch (error) {
      await releaseUnstarted(handles.slice(queued));
      throw error;
    }
  }
}

export async function pickProgram(platform: Platform): Promise<string | null> {
  if (isHarmonyOS()) throw appError("internal", "External editors are unavailable on this device");
  if (!isTauri())
    return platform === "macos"
      ? "/Applications/Visual Studio Code.app"
      : "C:\\Program Files\\Microsoft VS Code\\Code.exe";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({
    multiple: false,
    directory: false,
    defaultPath: platform === "macos" ? "/Applications" : undefined,
    filters: platform === "windows" ? [{ name: "Programs", extensions: ["exe", "cmd", "bat"] }] : undefined,
  });
  return typeof picked === "string" ? picked : null;
}

export function programName(path: string): string {
  const name = path.split(/[\\/]/).filter(Boolean).pop() ?? path;
  return name.replace(/\.(exe|cmd|bat|app)$/i, "");
}
