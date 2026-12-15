import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  Download,
  Folder,
  Loader2,
  Monitor,
  Moon,
  RefreshCw,
  Sun,
  X,
} from "lucide-react";
import {
  api,
  formatError,
  type BackupStatus,
  type CommandOutput,
  type EnvStatus,
} from "../api/client";
import { useThemePreference, type ThemePreference } from "../theme";
import { getVersion } from "@tauri-apps/api/app";
import { checkForUpdate, installUpdate, useUpdater } from "../updater";

const THEME_OPTIONS: Array<{
  value: ThemePreference;
  label: string;
  icon: typeof Sun;
}> = [
  { value: "system", label: "System", icon: Monitor },
  { value: "light", label: "Light", icon: Sun },
  { value: "dark", label: "Dark", icon: Moon },
];

/** "git version 2.47.1 (Apple Git-157)" -> "2.47.1" */
function shortVersion(raw: string | null): string | null {
  if (!raw) return null;
  return raw.match(/\d+(?:\.\d+)+/)?.[0] ?? raw;
}

const sectionLabel =
  "px-1 pb-1.5 text-[11px] font-semibold text-neutral-500 dark:text-neutral-400";
const card =
  "overflow-hidden rounded-xl border border-neutral-200 bg-white dark:border-neutral-800 dark:bg-neutral-900";
const row = "flex items-center justify-between gap-3 px-3.5 py-2.5";

interface SettingsModalProps {
  env: EnvStatus | null;
  storeDir: string | null;
  onClose: () => void;
  onEnvUpdated: () => Promise<unknown>;
}

export function SettingsModal({
  env,
  storeDir,
  onClose,
  onEnvUpdated,
}: SettingsModalProps) {
  const [rechecking, setRechecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [installOutput, setInstallOutput] = useState<CommandOutput | null>(
    null,
  );
  const [envError, setEnvError] = useState<string | null>(null);

  const [backupStatus, setBackupStatus] = useState<BackupStatus | null>(null);
  const [loadingBackup, setLoadingBackup] = useState(true);
  const [remoteInput, setRemoteInput] = useState("");
  const [savingRemote, setSavingRemote] = useState(false);
  const [remoteMessage, setRemoteMessage] = useState<string | null>(null);
  const [remoteError, setRemoteError] = useState<string | null>(null);

  const [copiedStoreDir, setCopiedStoreDir] = useState(false);

  const [theme, setTheme] = useThemePreference();
  const updater = useUpdater();
  const [appVersion, setAppVersion] = useState<string | null>(null);
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    getVersion()
      .then(setAppVersion)
      .catch(() => setAppVersion(null));
  }, []);

  const busy = installing || savingRemote;

  const loadBackupStatus = useCallback(async () => {
    setLoadingBackup(true);
    setRemoteError(null);
    try {
      const st = await api.backupStatus();
      setBackupStatus(st);
      setRemoteInput(st.remoteUrl ?? "");
    } catch (err) {
      setRemoteError(formatError(err));
    } finally {
      setLoadingBackup(false);
    }
  }, []);

  useEffect(() => {
    void loadBackupStatus();
  }, [loadBackupStatus]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, onClose]);

  const handleRecheck = async () => {
    setRechecking(true);
    setEnvError(null);
    try {
      await onEnvUpdated();
    } catch (err) {
      setEnvError(formatError(err));
    } finally {
      setRechecking(false);
    }
  };

  const handleInstallUpgradeSkills = async () => {
    setInstalling(true);
    setEnvError(null);
    setInstallOutput(null);
    try {
      const output = await api.envInstallSkills(true);
      setInstallOutput(output);
      await onEnvUpdated();
    } catch (err) {
      setEnvError(formatError(err));
    } finally {
      setInstalling(false);
    }
  };

  const handleSaveRemote = async () => {
    const trimmed = remoteInput.trim();
    if (!trimmed) {
      setRemoteError(
        "Enter an SSH remote (e.g. owner/repo or git@github.com:owner/repo.git).",
      );
      return;
    }
    setSavingRemote(true);
    setRemoteError(null);
    setRemoteMessage(null);
    try {
      const url = await api.backupConnect(trimmed);
      setBackupStatus({ connected: true, remoteUrl: url });
      setRemoteInput(url);
      setRemoteMessage("Git backup remote saved.");
    } catch (err) {
      setRemoteError(formatError(err));
    } finally {
      setSavingRemote(false);
    }
  };

  const handleCopyStoreDir = async () => {
    if (!storeDir) return;
    try {
      await navigator.clipboard.writeText(storeDir);
      setCopiedStoreDir(true);
      window.setTimeout(() => setCopiedStoreDir(false), 1500);
    } catch {
      // Ignore clipboard failures
    }
  };

  const skillsVersion = shortVersion(env?.skillsVersion ?? null);
  const gitVersion = shortVersion(env?.gitVersion ?? null);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onClick={() => {
        if (!busy) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-title"
        className="flex max-h-[85vh] w-full max-w-lg flex-col overflow-hidden rounded-2xl border border-neutral-200 bg-neutral-50 shadow-2xl dark:border-neutral-800 dark:bg-neutral-950"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <header className="relative flex h-12 shrink-0 items-center justify-center border-b border-neutral-200 dark:border-neutral-800">
          <h2 id="settings-title" className="text-[13px] font-semibold">
            Settings
          </h2>
          <button
            type="button"
            disabled={busy}
            onClick={onClose}
            aria-label="Close"
            className="absolute right-3 rounded-md p-1 text-neutral-500 hover:bg-neutral-200 hover:text-neutral-800 disabled:opacity-40 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
          >
            <X className="h-4 w-4" />
          </button>
        </header>

        {/* Body */}
        <div className="min-h-0 flex-1 space-y-5 overflow-y-auto px-5 py-5 text-[13px]">
          {/* Appearance */}
          <section>
            <div className={sectionLabel}>Appearance</div>
            <div className={`${card} ${row}`}>
              <span>Theme</span>
              <div
                role="radiogroup"
                aria-label="Theme"
                className="inline-flex rounded-lg bg-neutral-100 p-0.5 dark:bg-neutral-800"
              >
                {THEME_OPTIONS.map(({ value, label, icon: Icon }) => {
                  const active = theme === value;
                  return (
                    <button
                      key={value}
                      type="button"
                      role="radio"
                      aria-checked={active}
                      onClick={() => setTheme(value)}
                      className={`inline-flex items-center gap-1.5 rounded-md px-3 py-1 text-xs font-medium transition-colors ${
                        active
                          ? "bg-white text-neutral-900 shadow-sm shadow-neutral-900/10 dark:bg-neutral-600 dark:text-white"
                          : "text-neutral-600 hover:text-neutral-900 dark:text-neutral-400 dark:hover:text-neutral-100"
                      }`}
                    >
                      <Icon className="h-3.5 w-3.5" />
                      {label}
                    </button>
                  );
                })}
              </div>
            </div>
          </section>

          {/* Updates */}
          <section>
            <div className={sectionLabel}>Updates</div>
            <div className={`${card} ${row}`}>
              <div className="min-w-0">
                <div>Slate {appVersion ?? ""}</div>
                <div
                  className={`truncate text-xs ${
                    updater.kind === "error"
                      ? "text-red-600 dark:text-red-400"
                      : "text-neutral-500 dark:text-neutral-400"
                  }`}
                  title={updater.kind === "error" ? updater.message : undefined}
                >
                  {updater.kind === "checking"
                    ? "Checking…"
                    : updater.kind === "upToDate"
                      ? "You're up to date."
                      : updater.kind === "available"
                        ? `Version ${updater.version} is available.`
                        : updater.kind === "downloading"
                          ? `Downloading ${updater.version}${updater.percent !== null ? ` · ${updater.percent}%` : "…"}`
                          : updater.kind === "error"
                            ? updater.message
                            : "Slate checks for updates when it starts."}
                </div>
              </div>
              {updater.kind === "available" || updater.kind === "downloading" ? (
                <button
                  type="button"
                  disabled={updater.kind === "downloading"}
                  onClick={() => void installUpdate()}
                  className="inline-flex shrink-0 items-center gap-1.5 rounded-md bg-accent-600 px-3 py-1 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-60"
                >
                  {updater.kind === "downloading" && (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  )}
                  Install and Restart
                </button>
              ) : (
                <button
                  type="button"
                  disabled={updater.kind === "checking"}
                  onClick={() => void checkForUpdate()}
                  className="inline-flex shrink-0 items-center gap-1.5 rounded-md border border-neutral-300 bg-white px-3 py-1 text-xs font-medium hover:bg-neutral-50 disabled:opacity-50 dark:border-neutral-700 dark:bg-neutral-800 dark:hover:bg-neutral-700"
                >
                  {updater.kind === "checking" && (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  )}
                  Check for Updates
                </button>
              )}
            </div>
          </section>

          {/* Command-line tools */}
          <section>
            <div className="flex items-center justify-between px-1 pb-1.5">
              <span className="text-[11px] font-semibold text-neutral-500 dark:text-neutral-400">
                Command-line tools
              </span>
              <button
                type="button"
                disabled={rechecking || installing}
                onClick={() => void handleRecheck()}
                className="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] font-medium text-neutral-600 hover:bg-neutral-200 hover:text-neutral-900 disabled:opacity-40 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
              >
                <RefreshCw
                  className={`h-3 w-3 ${rechecking ? "animate-spin" : ""}`}
                />
                Recheck
              </button>
            </div>
            <div
              className={`${card} divide-y divide-neutral-100 dark:divide-neutral-800`}
            >
              <div className={row}>
                <div className="min-w-0">
                  <div>skills CLI</div>
                  <div className="text-xs text-neutral-500 dark:text-neutral-400">
                    {env?.readiness === "missingNode"
                      ? "Needs Node.js to install"
                      : "Syncs skills into your projects"}
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-2.5">
                  {skillsVersion ? (
                    <span className="inline-flex items-center gap-1 font-mono text-xs text-emerald-700 dark:text-emerald-400">
                      <CheckCircle2 className="h-3.5 w-3.5" />
                      {skillsVersion}
                    </span>
                  ) : (
                    <span className="text-xs text-amber-700 dark:text-amber-400">
                      Not installed
                    </span>
                  )}
                  <button
                    type="button"
                    disabled={installing || env?.readiness === "missingNode"}
                    onClick={() => void handleInstallUpgradeSkills()}
                    className={`inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs font-medium disabled:opacity-40 ${
                      env?.skillsVersion ? "border border-neutral-300 bg-white text-neutral-800 hover:bg-neutral-50 dark:border-neutral-700 dark:bg-neutral-800 dark:text-neutral-100 dark:hover:bg-neutral-700" : "bg-accent-600 text-white hover:bg-accent-700"
                    }`}
                  >
                    {installing ? (
                      <Loader2 className="h-3 w-3 animate-spin" />
                    ) : (
                      <Download className="h-3 w-3" />
                    )}
                    {installing
                      ? "Installing..."
                      : skillsVersion
                        ? "Update"
                        : "Install"}
                  </button>
                </div>
              </div>
              <div className={row}>
                <div className="min-w-0">
                  <div>git</div>
                  <div className="text-xs text-neutral-500 dark:text-neutral-400">
                    Used for Git imports and backups
                  </div>
                </div>
                {gitVersion ? (
                  <span
                    className="inline-flex shrink-0 items-center gap-1 font-mono text-xs text-emerald-700 dark:text-emerald-400"
                    title={env?.gitVersion ?? undefined}
                  >
                    <CheckCircle2 className="h-3.5 w-3.5" />
                    {gitVersion}
                  </span>
                ) : (
                  <span className="shrink-0 text-xs text-amber-700 dark:text-amber-400">
                    Not found
                  </span>
                )}
              </div>
            </div>

            {envError && (
              <div className="mt-2 flex items-start gap-2 rounded-lg border border-red-300 bg-red-50 p-2.5 text-xs text-red-900 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
                <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                <span className="whitespace-pre-wrap break-words">
                  {envError}
                </span>
              </div>
            )}

            {installOutput && (
              <div className="mt-2 rounded-lg border border-emerald-200 bg-emerald-50/60 p-2.5 text-xs dark:border-emerald-900 dark:bg-emerald-950/40">
                <div className="flex items-center gap-1.5 font-medium text-emerald-800 dark:text-emerald-300">
                  <CheckCircle2 className="h-3.5 w-3.5" />
                  <span>
                    Installed skills@latest (exit {installOutput.status})
                  </span>
                </div>
                {(installOutput.stdout.trim() ||
                  installOutput.stderr.trim()) && (
                  <pre className="mt-1.5 max-h-28 overflow-auto whitespace-pre-wrap break-words rounded bg-white/80 p-2 font-mono text-[11px] text-neutral-700 dark:bg-neutral-950/70 dark:text-neutral-300">
                    {[installOutput.stdout.trim(), installOutput.stderr.trim()]
                      .filter(Boolean)
                      .join("\n")}
                  </pre>
                )}
              </div>
            )}
          </section>

          {/* Backup remote */}
          <section>
            <div className="flex items-center justify-between px-1 pb-1.5">
              <span className="text-[11px] font-semibold text-neutral-500 dark:text-neutral-400">
                Backup remote (SSH)
              </span>
              {!loadingBackup && (
                <span
                  className={`inline-flex items-center gap-1 text-[11px] ${
                    backupStatus?.connected
                      ? "text-emerald-700 dark:text-emerald-400"
                      : "text-neutral-500 dark:text-neutral-400"
                  }`}
                >
                  <span
                    className={`h-1.5 w-1.5 rounded-full ${
                      backupStatus?.connected
                        ? "bg-emerald-500"
                        : "bg-neutral-400"
                    }`}
                  />
                  {backupStatus?.connected ? "Connected" : "Not connected"}
                </span>
              )}
            </div>
            <div className={`${card} p-2`}>
              {loadingBackup ? (
                <div className="flex items-center gap-2 px-1.5 py-1 text-xs text-neutral-500 dark:text-neutral-400">
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  <span>Loading remote configuration...</span>
                </div>
              ) : (
                <div className="flex gap-2">
                  <input
                    type="text"
                    value={remoteInput}
                    disabled={savingRemote}
                    onChange={(e) => setRemoteInput(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        void handleSaveRemote();
                      }
                    }}
                    aria-label="Backup remote"
                    placeholder="owner/repo or git@github.com:owner/repo.git"
                    className="min-w-0 flex-1 rounded-md bg-neutral-100 px-2.5 py-1.5 font-mono text-xs placeholder:text-neutral-500 focus:outline-none focus:ring-2 focus:ring-accent-500/40 dark:bg-neutral-800 dark:placeholder:text-neutral-400"
                  />
                  <button
                    type="button"
                    disabled={savingRemote || !remoteInput.trim()}
                    onClick={() => void handleSaveRemote()}
                    className={`inline-flex items-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium disabled:opacity-40 ${
                      backupStatus?.connected ? "border border-neutral-300 bg-white text-neutral-800 hover:bg-neutral-50 dark:border-neutral-700 dark:bg-neutral-800 dark:text-neutral-100 dark:hover:bg-neutral-700" : "bg-accent-600 text-white hover:bg-accent-700"
                    }`}
                  >
                    {savingRemote && (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    )}
                    {backupStatus?.connected ? "Update" : "Connect"}
                  </button>
                </div>
              )}
            </div>

            {remoteError && (
              <div className="mt-2 flex items-start gap-1.5 px-1 text-xs text-red-600 dark:text-red-400">
                <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                <span className="whitespace-pre-wrap break-words">
                  {remoteError}
                </span>
              </div>
            )}

            {remoteMessage && (
              <div className="mt-2 flex items-center gap-1.5 px-1 text-xs text-emerald-700 dark:text-emerald-400">
                <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
                <span>{remoteMessage}</span>
              </div>
            )}
          </section>

          {/* Store directory */}
          <section>
            <div className={sectionLabel}>Store location</div>
            <div className={`${card} ${row}`}>
              <div className="flex min-w-0 items-center gap-2">
                <Folder className="h-4 w-4 shrink-0 text-accent-600 dark:text-accent-400" />
                <span
                  className="truncate font-mono text-xs text-neutral-700 dark:text-neutral-300"
                  title={storeDir ?? undefined}
                >
                  {storeDir ?? "Unavailable"}
                </span>
              </div>
              {storeDir && (
                <button
                  type="button"
                  onClick={() => void handleCopyStoreDir()}
                  title="Copy path"
                  className="inline-flex shrink-0 items-center gap-1 rounded-md px-2 py-1 text-xs text-neutral-600 hover:bg-neutral-100 hover:text-neutral-900 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
                >
                  {copiedStoreDir ? (
                    <>
                      <Check className="h-3 w-3 text-emerald-600" />
                      Copied
                    </>
                  ) : (
                    <>
                      <Copy className="h-3 w-3" />
                      Copy
                    </>
                  )}
                </button>
              )}
            </div>
          </section>
        </div>

        {/* Footer */}
        <footer className="flex items-center justify-end border-t border-neutral-200 px-5 py-3 dark:border-neutral-800">
          <button
            type="button"
            disabled={busy}
            onClick={onClose}
            className="rounded-md bg-accent-600 px-4 py-1.5 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-40"
          >
            Done
          </button>
        </footer>
      </div>
    </div>
  );
}
