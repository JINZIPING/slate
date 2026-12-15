import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  CloudUpload,
  Loader2,
  RefreshCw,
  Settings,
  X,
} from "lucide-react";
import {
  api,
  formatError,
  type BackupChange,
  type BackupStatus,
} from "../api/client";

interface BackupModalProps {
  onClose: () => void;
  onOpenSettings: () => void;
}

export function BackupModal({ onClose, onOpenSettings }: BackupModalProps) {
  const [status, setStatus] = useState<BackupStatus | null>(null);
  const [changes, setChanges] = useState<BackupChange[]>([]);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const [remoteInput, setRemoteInput] = useState("");
  const [connecting, setConnecting] = useState(false);

  const [backingUp, setBackingUp] = useState(false);
  const [backupMessage, setBackupMessage] = useState<string | null>(null);

  const busy = connecting || backingUp;

  const loadBackupState = useCallback(async () => {
    setLoading(true);
    setErrorMsg(null);
    try {
      const nextStatus = await api.backupStatus();
      setStatus(nextStatus);
      if (nextStatus.connected) {
        const nextChanges = await api.backupChanges();
        setChanges(nextChanges);
      } else {
        setChanges([]);
      }
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadBackupState();
  }, [loadBackupState]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, onClose]);

  const handleConnect = async () => {
    const trimmed = remoteInput.trim();
    if (!trimmed) {
      setErrorMsg("Enter an SSH remote (e.g. owner/repo or git@github.com:owner/repo.git).");
      return;
    }
    setConnecting(true);
    setErrorMsg(null);
    setBackupMessage(null);
    try {
      await api.backupConnect(trimmed);
      setRemoteInput("");
      await loadBackupState();
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setConnecting(false);
    }
  };

  const handleBackupRun = async () => {
    if (backingUp) return;
    setBackingUp(true);
    setErrorMsg(null);
    setBackupMessage(null);
    try {
      const pushed = await api.backupRun();
      setBackupMessage(
        pushed
          ? "Backup committed and pushed to remote."
          : "Everything is already backed up.",
      );
      await loadBackupState();
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setBackingUp(false);
    }
  };

  const renderBadge = (kind: BackupChange["kind"]) => {
    switch (kind) {
      case "added":
        return (
          <span className="inline-flex w-16 justify-center rounded bg-emerald-100 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-emerald-800 dark:bg-emerald-950/70 dark:text-emerald-300">
            Added
          </span>
        );
      case "modified":
        return (
          <span className="inline-flex w-16 justify-center rounded bg-amber-100 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-amber-800 dark:bg-amber-950/70 dark:text-amber-300">
            Modified
          </span>
        );
      case "deleted":
        return (
          <span className="inline-flex w-16 justify-center rounded bg-red-100 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-red-800 dark:bg-red-950/70 dark:text-red-300">
            Deleted
          </span>
        );
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
      onClick={() => {
        if (!busy) onClose();
      }}
    >
      <div
        className="flex max-h-[85vh] w-full max-w-xl flex-col overflow-hidden rounded-xl border border-neutral-200 bg-white shadow-xl dark:border-neutral-800 dark:bg-neutral-900"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <header className="flex items-start justify-between gap-3 border-b border-neutral-200 px-5 py-4 dark:border-neutral-800">
          <div className="min-w-0">
            <h2 className="flex items-center gap-2 text-base font-semibold">
              <CloudUpload className="h-4 w-4 text-accent-600 dark:text-accent-400" />
              Git Backup
            </h2>
            <p className="mt-0.5 text-xs text-neutral-500">
              Back up your skills store and slates to a Git SSH repository.
            </p>
          </div>
          <button
            type="button"
            disabled={busy}
            onClick={onClose}
            aria-label="Close"
            className="rounded-md p-1 text-neutral-500 hover:bg-neutral-100 disabled:opacity-40 dark:hover:bg-neutral-800"
          >
            <X className="h-4 w-4" />
          </button>
        </header>

        {/* Body */}
        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4">
          {errorMsg && (
            <div className="flex items-start gap-2 rounded-lg border border-red-300 bg-red-50 p-3 text-xs text-red-900 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-red-600 dark:text-red-400" />
              <span className="whitespace-pre-wrap break-words">{errorMsg}</span>
            </div>
          )}

          {backupMessage && (
            <div className="flex items-center gap-2 rounded-lg border border-emerald-300 bg-emerald-50 px-3 py-2.5 text-xs text-emerald-900 dark:border-emerald-800 dark:bg-emerald-950/50 dark:text-emerald-200">
              <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-600 dark:text-emerald-400" />
              <span>{backupMessage}</span>
            </div>
          )}

          {loading ? (
            <div className="flex items-center justify-center gap-2 py-8 text-xs text-neutral-500">
              <Loader2 className="h-4 w-4 animate-spin" />
              <span>Checking Git backup status...</span>
            </div>
          ) : status && !status.connected ? (
            <div className="space-y-3">
              <div className="rounded-lg border border-neutral-200 bg-neutral-50 p-3.5 text-xs text-neutral-600 dark:border-neutral-800 dark:bg-neutral-950/50 dark:text-neutral-300">
                Connect an SSH Git repository to version and push your skills
                store. Local machine sync state is never included in backups.
              </div>
              <div className="space-y-1.5">
                <label className="block text-xs font-medium text-neutral-700 dark:text-neutral-300">
                  SSH Remote
                </label>
                <div className="flex gap-2">
                  <input
                    type="text"
                    value={remoteInput}
                    disabled={connecting}
                    onChange={(e) => setRemoteInput(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        void handleConnect();
                      }
                    }}
                    placeholder="owner/repo or git@github.com:owner/repo.git"
                    className="min-w-0 flex-1 rounded-md border border-neutral-300 bg-white px-3 py-1.5 font-mono text-xs focus:border-accent-500 focus:outline-none dark:border-neutral-700 dark:bg-neutral-950"
                  />
                  <button
                    type="button"
                    disabled={connecting || !remoteInput.trim()}
                    onClick={() => void handleConnect()}
                    className="inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-40"
                  >
                    {connecting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                    Connect
                  </button>
                </div>
              </div>
            </div>
          ) : status && status.connected ? (
            <div className="space-y-4">
              {/* Remote bar */}
              <div className="flex items-center justify-between gap-3 rounded-lg border border-neutral-200 bg-neutral-50 px-3 py-2.5 dark:border-neutral-800 dark:bg-neutral-950/50">
                <div className="min-w-0">
                  <div className="text-[11px] font-medium text-neutral-500">
                    Connected SSH remote
                  </div>
                  <div
                    className="mt-0.5 truncate font-mono text-xs text-neutral-800 dark:text-neutral-200"
                    title={status.remoteUrl ?? undefined}
                  >
                    {status.remoteUrl}
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-1.5">
                  <button
                    type="button"
                    disabled={busy || loading}
                    onClick={() => void loadBackupState()}
                    title="Refresh changes"
                    className="rounded-md border border-neutral-300 p-1.5 text-neutral-600 hover:bg-neutral-100 disabled:opacity-40 dark:border-neutral-700 dark:text-neutral-300 dark:hover:bg-neutral-800"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={onOpenSettings}
                    className="inline-flex items-center gap-1 rounded-md border border-neutral-300 px-2 py-1 text-xs text-neutral-700 hover:bg-neutral-100 disabled:opacity-40 dark:border-neutral-700 dark:text-neutral-300 dark:hover:bg-neutral-800"
                  >
                    <Settings className="h-3 w-3" />
                    Settings
                  </button>
                </div>
              </div>

              {/* Changes list */}
              {changes.length === 0 ? (
                <div className="flex items-center justify-center gap-2 rounded-lg border border-emerald-200 bg-emerald-50/70 py-6 text-xs font-medium text-emerald-800 dark:border-emerald-900 dark:bg-emerald-950/40 dark:text-emerald-300">
                  <CheckCircle2 className="h-4 w-4" />
                  <span>Everything is backed up</span>
                </div>
              ) : (
                <div className="space-y-2">
                  <div className="text-xs font-semibold text-neutral-600 dark:text-neutral-300">
                    Pending Changes ({changes.length})
                  </div>
                  <div className="max-h-64 divide-y divide-neutral-200 overflow-y-auto rounded-lg border border-neutral-200 dark:divide-neutral-800 dark:border-neutral-800">
                    {changes.map((change, idx) => (
                      <div
                        key={`${change.kind}-${change.path}-${idx}`}
                        className="flex items-center gap-2.5 bg-white px-3 py-2 text-xs dark:bg-neutral-900"
                      >
                        {renderBadge(change.kind)}
                        <span className="min-w-0 flex-1 truncate font-mono text-neutral-800 dark:text-neutral-200">
                          {change.path}
                        </span>
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </div>
          ) : null}
        </div>

        {/* Footer */}
        <footer className="flex items-center justify-end gap-2 border-t border-neutral-200 px-5 py-3 dark:border-neutral-800">
          <button
            type="button"
            disabled={busy}
            onClick={onClose}
            className="rounded-md border border-neutral-300 px-3 py-1.5 text-xs font-medium text-neutral-700 hover:bg-neutral-100 disabled:opacity-40 dark:border-neutral-700 dark:text-neutral-300 dark:hover:bg-neutral-800"
          >
            Close
          </button>
          {status?.connected && (
            <button
              type="button"
              disabled={busy || loading}
              onClick={() => void handleBackupRun()}
              className="inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-40"
            >
              {backingUp ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <CloudUpload className="h-3.5 w-3.5" />
              )}
              {backingUp ? "Backing up..." : "Back Up Now"}
            </button>
          )}
        </footer>
      </div>
    </div>
  );
}
