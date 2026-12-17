import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CloudUpload,
  Download,
  Folder,
  Globe,
  Layers,
  Loader2,
  Pencil,
  Plus,
  RefreshCw,
  Settings,
  Trash2,
  X,
} from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  api,
  formatError,
  type EnvStatus,
  type GlobalSlate,
  type Slate,
  type StoreSnapshot,
} from "./api/client";
import { BackupModal } from "./components/BackupModal";
import { GlobalView } from "./components/GlobalView";
import { ImportModal } from "./components/ImportModal";
import { InstallSkillsModal } from "./components/InstallSkillsModal";
import { useContextMenu } from "./components/JumpMenu";
import { checkForUpdate, installUpdate, useUpdater } from "./updater";
import { SettingsModal } from "./components/SettingsModal";
import { SlateView } from "./components/SlateView";
import { StoreView } from "./components/StoreView";

type NavSection =
  | { kind: "store"; skillPath?: string }
  | { kind: "global" }
  | { kind: "slate"; name: string };

type PendingAppNav =
  | { kind: "global" }
  | { kind: "slate"; name: string }
  | { kind: "createSlate" };

export default function App() {
  const [env, setEnv] = useState<EnvStatus | null>(null);
  const [appError, setAppError] = useState<string | null>(null);

  const [store, setStore] = useState<StoreSnapshot | null>(null);
  const [slates, setSlates] = useState<Slate[]>([]);
  const [globalSlate, setGlobalSlate] = useState<GlobalSlate>({ skills: [] });
  const [configInvalid, setConfigInvalid] = useState<string | null>(null);
  const refreshReqIdRef = useRef(0);
  const refreshesInFlightRef = useRef(0);
  const [nav, setNav] = useState<NavSection>({ kind: "store" });
  const [storeDirty, setStoreDirty] = useState(false);
  const [pendingAppNav, setPendingAppNav] = useState<PendingAppNav | null>(
    null,
  );

  const [showInstallSkills, setShowInstallSkills] = useState(false);
  const [showImport, setShowImport] = useState(false);
  const [showBackup, setShowBackup] = useState(false);
  const [showSettings, setShowSettings] = useState(false);

  // Check for a newer release once, quietly, shortly after launch.
  const updater = useUpdater();
  useEffect(() => {
    const timer = window.setTimeout(() => void checkForUpdate(true), 3000);
    return () => window.clearTimeout(timer);
  }, []);

  // Sidebar right-click menus; rename/delete is handed to the slate's view.
  const contextMenu = useContextMenu();
  const [slateAction, setSlateAction] = useState<{
    name: string;
    action: "rename" | "delete";
  } | null>(null);
  const clearSlateAction = useCallback(() => setSlateAction(null), []);

  const refreshAll = useCallback(async (nextNav?: NavSection) => {
    const reqId = ++refreshReqIdRef.current;
    refreshesInFlightRef.current += 1;
    try {
      const [envRes, storeRes, slatesRes] = await Promise.all([
        api.envCheck(),
        api.storeScan(),
        api.slatesList(),
      ]);
      if (reqId !== refreshReqIdRef.current) return;
      setEnv(envRes);
      setStore(storeRes);
      if (slatesRes.status === "invalid") {
        setSlates([]);
        setGlobalSlate({ skills: [] });
        setConfigInvalid(slatesRes.data);
        setAppError(`Invalid slates config: ${slatesRes.data}`);
      } else {
        const globalRes = await api.globalGet();
        if (reqId !== refreshReqIdRef.current) return;
        setSlates(slatesRes.status === "loaded" ? slatesRes.data : []);
        setGlobalSlate(globalRes);
        setConfigInvalid(null);
        setAppError(null);
      }
      if (nextNav) {
        setNav(nextNav);
      }
    } catch (err) {
      if (reqId !== refreshReqIdRef.current) return;
      setAppError(formatError(err));
    } finally {
      refreshesInFlightRef.current -= 1;
    }
  }, []);

  const refreshStoreAndSlates = useCallback(async () => {
    const reqId = ++refreshReqIdRef.current;
    refreshesInFlightRef.current += 1;
    try {
      const [storeRes, slatesRes] = await Promise.all([
        api.storeScan(),
        api.slatesList(),
      ]);
      if (reqId !== refreshReqIdRef.current) return;
      setStore(storeRes);
      if (slatesRes.status === "invalid") {
        setSlates([]);
        setGlobalSlate({ skills: [] });
        setConfigInvalid(slatesRes.data);
        setAppError(`Invalid slates config: ${slatesRes.data}`);
      } else {
        const globalRes = await api.globalGet();
        if (reqId !== refreshReqIdRef.current) return;
        setSlates(slatesRes.status === "loaded" ? slatesRes.data : []);
        setGlobalSlate(globalRes);
        setConfigInvalid(null);
        setAppError(null);
      }
    } catch (err) {
      if (reqId !== refreshReqIdRef.current) return;
      setAppError(formatError(err));
    } finally {
      refreshesInFlightRef.current -= 1;
    }
  }, []);

  const refreshEnv = useCallback(async () => {
    const nextEnv = await api.envCheck();
    setEnv(nextEnv);
    return nextEnv;
  }, []);

  useEffect(() => {
    void refreshAll();
  }, [refreshAll]);

  // Pick up skills changed by other programs when the user comes back to the window.
  // Skipped while a file has unsaved edits, and while a refresh is already running so
  // its result (env, navigation) is not discarded as outdated.
  const storeDirtyRef = useRef(storeDirty);
  storeDirtyRef.current = storeDirty;
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const unlisten = getCurrentWindow().onFocusChanged(({ payload: focused }) => {
      if (!focused || storeDirtyRef.current || refreshesInFlightRef.current > 0) {
        return;
      }
      void refreshStoreAndSlates();
    });
    return () => {
      void unlisten.then((stop) => stop());
    };
  }, [refreshStoreAndSlates]);

  useEffect(() => {
    if (!storeDirty) {
      setPendingAppNav(null);
    }
  }, [storeDirty]);

  const handleCreateSlate = async () => {
    try {
      const created = await api.slatesCreate();
      await refreshAll({ kind: "slate", name: created.name });
    } catch (err) {
      setAppError(formatError(err));
    }
  };

  const handleOpenInStore = useCallback((skillPath: string) => {
    setNav({ kind: "store", skillPath });
  }, []);

  const handleRequestSelectGlobal = () => {
    if (nav.kind === "store" && storeDirty) {
      setPendingAppNav({ kind: "global" });
      return;
    }
    setNav({ kind: "global" });
  };

  const handleRequestSelectSlate = (name: string) => {
    if (nav.kind === "store" && storeDirty) {
      setPendingAppNav({ kind: "slate", name });
      return;
    }
    setNav({ kind: "slate", name });
  };

  const handleRequestCreateSlate = () => {
    if (nav.kind === "store" && storeDirty) {
      setPendingAppNav({ kind: "createSlate" });
      return;
    }
    void handleCreateSlate();
  };

  const handleDiscardAndSwitch = () => {
    if (!pendingAppNav) return;
    const action = pendingAppNav;
    setPendingAppNav(null);
    setStoreDirty(false);
    if (action.kind === "global") {
      setNav({ kind: "global" });
    } else if (action.kind === "slate") {
      setNav({ kind: "slate", name: action.name });
    } else {
      void handleCreateSlate();
    }
  };

  const handleSlateRenamed = useCallback(
    async (newName: string) => {
      await refreshAll({ kind: "slate", name: newName });
    },
    [refreshAll],
  );

  const handleSlateDeleted = useCallback(async () => {
    await refreshAll({ kind: "store" });
  }, [refreshAll]);

  const namedGroups = useMemo(() => {
    if (!store) return [];
    return store.groups
      .map((g) => g.name)
      .filter((name): name is string => name !== null);
  }, [store]);

  const activeSlate =
    nav.kind === "slate"
      ? slates.find((s) => s.name === nav.name) ?? null
      : null;

  return (
    <div className="flex h-screen overflow-hidden bg-neutral-50 text-[13px] text-neutral-900 dark:bg-neutral-950 dark:text-neutral-100">
      {/* Sidebar: source list under the macOS traffic lights */}
      <aside className="flex w-[200px] shrink-0 flex-col border-r border-neutral-200 bg-neutral-100 dark:border-neutral-800 dark:bg-neutral-900">
        <div
          data-tauri-drag-region
          className="flex h-[52px] shrink-0 items-center justify-end px-3"
        >
          <button
            type="button"
            onClick={() => void refreshAll()}
            title="Refresh"
            aria-label="Refresh"
            className="rounded-md p-1.5 text-neutral-500 hover:bg-neutral-200 hover:text-neutral-800 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
          >
            <RefreshCw className="h-3.5 w-3.5" />
          </button>
        </div>

        <nav
          className="min-h-0 flex-1 overflow-y-auto px-2.5 pb-2"
          onContextMenu={contextMenu.open([
            {
              kind: "item",
              key: "new",
              label: "New Slate",
              icon: <Plus className="h-3.5 w-3.5" />,
              onSelect: handleRequestCreateSlate,
            },
          ])}
        >
          <div className="px-2 pb-1 text-[11px] font-semibold text-neutral-500 dark:text-neutral-400">
            Library
          </div>
          <button
            type="button"
            onClick={() => setNav({ kind: "store" })}
            onContextMenu={contextMenu.open([
              {
                kind: "item",
                key: "import",
                label: "Import Skills…",
                icon: <Download className="h-3.5 w-3.5" />,
                onSelect: () => setShowImport(true),
              },
            ])}
            className={`flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] ${
              nav.kind === "store"
                ? "bg-accent-200/80 font-medium dark:bg-white/10"
                : "hover:bg-neutral-200/70 dark:hover:bg-white/5"
            }`}
          >
            <Folder className="h-4 w-4 shrink-0 text-accent-600 dark:text-accent-400" />
            <span className="flex-1">Store</span>
            <span className="text-xs text-neutral-500 dark:text-neutral-400">
              {store?.skills.length ?? 0}
            </span>
          </button>

          <div className="mt-4 flex items-center justify-between px-2 pb-1">
            <span className="text-[11px] font-semibold text-neutral-500 dark:text-neutral-400">
              Slates
            </span>
            <button
              type="button"
              onClick={handleRequestCreateSlate}
              title="New Slate"
              aria-label="New Slate"
              className="rounded p-0.5 text-neutral-500 hover:bg-neutral-200 hover:text-neutral-800 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
            >
              <Plus className="h-3.5 w-3.5" />
            </button>
          </div>
          <div className="space-y-0.5">
            <button
              type="button"
              key="builtin:global"
              onClick={handleRequestSelectGlobal}
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
              }}
              className={`flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] ${
                nav.kind === "global"
                  ? "bg-accent-200/80 font-medium dark:bg-white/10"
                  : "hover:bg-neutral-200/70 dark:hover:bg-white/5"
              }`}
            >
              <Globe className="h-4 w-4 shrink-0 text-accent-600 dark:text-accent-400" />
              <span className="flex-1 truncate">Global</span>
              <span className="text-xs text-neutral-500 dark:text-neutral-400">
                {globalSlate.skills.length}
              </span>
            </button>
            {slates.map((slate) => {
              const active =
                nav.kind === "slate" && nav.name === slate.name;
              return (
                <button
                  type="button"
                  key={`slate:${slate.name}`}
                  onClick={() => handleRequestSelectSlate(slate.name)}
                  onContextMenu={contextMenu.open([
                    {
                      kind: "item",
                      key: "rename",
                      label: "Rename…",
                      icon: <Pencil className="h-3.5 w-3.5" />,
                      onSelect: () => {
                        setSlateAction({ name: slate.name, action: "rename" });
                        handleRequestSelectSlate(slate.name);
                      },
                    },
                    { kind: "separator", key: "s1" },
                    {
                      kind: "item",
                      key: "delete",
                      label: "Delete Slate…",
                      icon: <Trash2 className="h-3.5 w-3.5" />,
                      destructive: true,
                      onSelect: () => {
                        setSlateAction({ name: slate.name, action: "delete" });
                        handleRequestSelectSlate(slate.name);
                      },
                    },
                  ])}
                  className={`flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] ${
                    active
                      ? "bg-accent-200/80 font-medium dark:bg-white/10"
                      : "hover:bg-neutral-200/70 dark:hover:bg-white/5"
                  }`}
                >
                  <Layers className="h-4 w-4 shrink-0 text-accent-600 dark:text-accent-400" />
                  <span className="flex-1 truncate">{slate.name}</span>
                  <span className="text-xs text-neutral-500 dark:text-neutral-400">
                    {slate.skills.length}
                  </span>
                </button>
              );
            })}
            {slates.length === 0 && (
              <div className="px-2 py-1 text-xs text-neutral-500 dark:text-neutral-400">
                No slates yet
              </div>
            )}
          </div>
        </nav>

        {/* Update prompt: appears only when a newer release is ready to install */}
        {(updater.kind === "available" || updater.kind === "downloading") && (
          <div className="px-2.5 pb-2">
            <button
              type="button"
              disabled={updater.kind === "downloading"}
              onClick={() => void installUpdate()}
              title={
                updater.kind === "available"
                  ? "Download, install and restart Slate"
                  : undefined
              }
              className="flex w-full items-center gap-2 rounded-lg bg-accent-600 px-2.5 py-2 text-left text-xs font-medium text-white shadow-sm hover:bg-accent-700 disabled:cursor-default disabled:hover:bg-accent-600"
            >
              {updater.kind === "downloading" ? (
                <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin" />
              ) : (
                <Download className="h-3.5 w-3.5 shrink-0" />
              )}
              <span className="min-w-0 flex-1">
                <span className="block truncate">
                  {updater.kind === "available" ? "Update available" : "Updating…"}
                </span>
                <span className="block truncate text-[11px] font-normal text-white/75">
                  {updater.kind === "available"
                    ? updater.version
                    : updater.percent !== null
                      ? `${updater.percent}% downloaded`
                      : updater.version}
                </span>
              </span>
            </button>
          </div>
        )}

        {/* Sidebar footer: environment status, Backup & Settings */}
        <div className="flex items-center gap-1 border-t border-neutral-200 px-3 py-2 dark:border-neutral-800">
          <div
            className="flex min-w-0 flex-1 items-center gap-1.5 text-[11px] text-neutral-500 dark:text-neutral-400"
            title={
              env?.skillsVersion
                ? `skills CLI ${env.skillsVersion}`
                : "skills CLI not installed"
            }
          >
            <span
              className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                env?.readiness === "ready" ? "bg-emerald-500" : "bg-amber-500"
              }`}
            />
            <span className="truncate">
              {env?.skillsVersion
                ? `skills ${env.skillsVersion}`
                : "skills CLI missing"}
            </span>
          </div>
          <button
            type="button"
            onClick={() => setShowBackup(true)}
            title="Backup"
            aria-label="Backup"
            className="rounded-md p-1.5 text-neutral-500 hover:bg-neutral-200 hover:text-neutral-800 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
          >
            <CloudUpload className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={() => setShowSettings(true)}
            title="Settings"
            aria-label="Settings"
            className="rounded-md p-1.5 text-neutral-500 hover:bg-neutral-200 hover:text-neutral-800 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
          >
            <Settings className="h-4 w-4" />
          </button>
        </div>
      </aside>

      <div className="flex min-w-0 flex-1 flex-col">
        {env && env.readiness !== "ready" && (
          <div className="flex items-center justify-between gap-3 border-b border-amber-300/60 bg-amber-50 px-4 py-2 text-sm text-amber-950 dark:border-amber-700/50 dark:bg-amber-950/60 dark:text-amber-100">
            <div className="flex items-center gap-2">
              <AlertTriangle className="h-4 w-4 shrink-0" />
              {env.readiness === "missingSkills" ? (
                <span>
                  The <code>skills</code> tool isn't installed yet, so syncing to projects is off.
                </span>
              ) : (
                <span>
                  Slate needs Node.js to sync projects. Install Node.js, then click Recheck.
                </span>
              )}
            </div>
            <div className="flex items-center gap-2">
              {env.readiness === "missingSkills" && (
                <button
                  onClick={() => setShowInstallSkills(true)}
                  className="inline-flex items-center gap-1.5 rounded bg-amber-600 px-2.5 py-1 text-xs font-medium text-white hover:bg-amber-700"
                >
                  <Download className="h-3.5 w-3.5" />
                  Install
                </button>
              )}
              <button
                onClick={() => void refreshAll()}
                className="inline-flex items-center gap-1 rounded border border-amber-400/70 px-2 py-1 text-xs hover:bg-amber-100 dark:hover:bg-amber-900/50"
              >
                <RefreshCw className="h-3 w-3" />
                Recheck
              </button>
            </div>
          </div>
        )}

        {appError && (
          <div className="flex items-center justify-between gap-2 border-b border-red-300 bg-red-50 px-4 py-1.5 text-xs text-red-800 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
            <div className="flex items-center gap-2">
              <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
              <span>{appError}</span>
            </div>
            <button
              type="button"
              onClick={() => setAppError(null)}
              aria-label="Dismiss error"
              className="rounded p-0.5 hover:bg-red-100 dark:hover:bg-red-900/50"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        )}

        {pendingAppNav && nav.kind === "store" && storeDirty && (
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-amber-300 bg-amber-50 px-4 py-2 text-xs text-amber-950 dark:border-amber-800 dark:bg-amber-950/60 dark:text-amber-100">
            <div className="flex items-center gap-2 font-medium">
              <AlertTriangle className="h-4 w-4 shrink-0 text-amber-600 dark:text-amber-400" />
              <span>You have unsaved edits in Store.</span>
            </div>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={handleDiscardAndSwitch}
                className="rounded-md border border-red-300 bg-white px-2.5 py-1 text-xs font-medium text-red-700 hover:bg-red-50 dark:border-red-800 dark:bg-neutral-900 dark:text-red-300 dark:hover:bg-red-950/60"
              >
                Discard &amp; Switch
              </button>
              <button
                type="button"
                onClick={() => {
                  setPendingAppNav(null);
                  setSlateAction(null);
                }}
                className="rounded-md border border-neutral-300 bg-white px-2.5 py-1 text-xs font-medium text-neutral-700 hover:bg-neutral-100 dark:border-neutral-700 dark:bg-neutral-900 dark:text-neutral-300 dark:hover:bg-neutral-800"
              >
                Cancel
              </button>
            </div>
          </div>
        )}

        <div className="flex min-h-0 flex-1">
          {/* Main area */}
          {nav.kind === "store" ? (
            <StoreView
              store={store}
              slates={slates}
              globalSlate={globalSlate}
              onRefreshStore={refreshStoreAndSlates}
              onOpenImport={() => setShowImport(true)}
              onDirtyChange={setStoreDirty}
              initialSkillPath={nav.skillPath}
            />
          ) : nav.kind === "global" ? (
            configInvalid ? (
              <main className="flex min-w-0 flex-1 items-center justify-center p-6 text-center text-sm text-neutral-500 dark:text-neutral-400">
                <div className="max-w-md space-y-1.5">
                  <div className="font-medium text-neutral-800 dark:text-neutral-200">
                    Unable to load Global slate
                  </div>
                  <p className="text-xs">
                    Fix the invalid slates configuration and click Refresh.
                  </p>
                </div>
              </main>
            ) : (
              <GlobalView
                globalSlate={globalSlate}
                store={store}
                groups={namedGroups}
                env={env}
                onGlobalUpdated={refreshAll}
                onOpenInStore={handleOpenInStore}
              />
            )
          ) : activeSlate ? (
            <SlateView
              key={activeSlate.name}
              slate={activeSlate}
              store={store}
              env={env}
              pendingAction={
                slateAction?.name === activeSlate.name
                  ? slateAction.action
                  : null
              }
              onPendingActionHandled={clearSlateAction}
              onRenamed={handleSlateRenamed}
              onDeleted={handleSlateDeleted}
              onSlateUpdated={refreshAll}
              onOpenInStore={handleOpenInStore}
            />
          ) : (
            <main className="flex min-w-0 flex-1 items-center justify-center text-sm text-neutral-400">
              Slate not found. Select a Slate or return to Store.
            </main>
          )}
        </div>
      </div>

      {contextMenu.element}

      {showInstallSkills && (
        <InstallSkillsModal
          env={env}
          onClose={() => setShowInstallSkills(false)}
          onInstalled={refreshEnv}
        />
      )}

      {showImport && (
        <ImportModal
          groups={namedGroups}
          onClose={() => setShowImport(false)}
          onImported={refreshStoreAndSlates}
        />
      )}

      {showBackup && (
        <BackupModal
          onClose={() => setShowBackup(false)}
          onOpenSettings={() => {
            setShowBackup(false);
            setShowSettings(true);
          }}
        />
      )}

      {showSettings && (
        <SettingsModal
          env={env}
          storeDir={store?.storeDir ?? null}
          onClose={() => setShowSettings(false)}
          onEnvUpdated={refreshEnv}
        />
      )}
    </div>
  );
}
