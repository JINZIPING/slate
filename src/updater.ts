import { useSyncExternalStore } from "react";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

/**
 * In-app updates from GitHub Releases. One shared state, so the sidebar prompt and
 * Settings agree: Slate checks once at launch, quietly, and the user installs with a click.
 */
export type UpdaterState =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "upToDate" }
  | { kind: "available"; version: string; notes?: string }
  | { kind: "downloading"; version: string; percent: number | null }
  | { kind: "error"; message: string };

let state: UpdaterState = { kind: "idle" };
let pending: Update | null = null;
const listeners = new Set<() => void>();

function set(next: UpdaterState) {
  state = next;
  for (const listener of listeners) listener();
}

const inTauri = () =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function describe(err: unknown): string {
  const text = err instanceof Error ? err.message : String(err);
  return text || "Unknown error";
}

/** Looks for a newer release; `quiet` keeps failures out of sight (launch-time check). */
export async function checkForUpdate(quiet = false): Promise<void> {
  if (!inTauri() || state.kind === "checking" || state.kind === "downloading") {
    return;
  }
  set({ kind: "checking" });
  try {
    const update = await check();
    pending = update;
    if (update) {
      set({ kind: "available", version: update.version, notes: update.body });
    } else {
      set({ kind: "upToDate" });
    }
  } catch (err) {
    pending = null;
    set(quiet ? { kind: "idle" } : { kind: "error", message: describe(err) });
  }
}

/** Downloads and installs the update found by the last check, then relaunches Slate. */
export async function installUpdate(): Promise<void> {
  const update = pending;
  if (!update || state.kind === "downloading") return;
  let total = 0;
  let received = 0;
  set({ kind: "downloading", version: update.version, percent: null });
  try {
    await update.downloadAndInstall((event) => {
      if (event.event === "Started") {
        total = event.data.contentLength ?? 0;
      } else if (event.event === "Progress") {
        received += event.data.chunkLength;
        set({
          kind: "downloading",
          version: update.version,
          percent: total > 0 ? Math.min(100, Math.round((received / total) * 100)) : null,
        });
      }
    });
    await relaunch();
  } catch (err) {
    set({ kind: "error", message: `Update failed: ${describe(err)}` });
  }
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useUpdater(): UpdaterState {
  return useSyncExternalStore(subscribe, () => state);
}
