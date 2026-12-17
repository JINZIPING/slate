import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  AlertTriangle,
  ArrowDownToLine,
  ChevronRight,
  Copy,
  FolderOpen,
  Folder,
  Globe,
  ListChecks,
  Loader2,
  MoreHorizontal,
  Plus,
  RefreshCw,
  Search,
  Trash2,
  Unlink,
  X,
} from "lucide-react";
import {
  api,
  formatError,
  type EnvStatus,
  type GlobalSlate,
  type GlobalSummary,
  type Skill,
  type StoreSnapshot,
  type UnmanagedGlobalSkill,
} from "../api/client";
import { AgentSelector } from "./AgentSelector";
import { EditSkillsSheet } from "./EditSkillsSheet";
import { JumpMenu, useContextMenu, type JumpMenuEntry } from "./JumpMenu";
import { MigrateGlobalModal } from "./MigrateGlobalModal";
import { SkillPreviewModal } from "./SkillPreviewModal";
import { SyncPreviewModal } from "./SyncPreviewModal";

interface GlobalViewProps {
  globalSlate: GlobalSlate;
  store: StoreSnapshot | null;
  groups: string[];
  env: EnvStatus | null;
  onGlobalUpdated: () => Promise<void>;
  onOpenInStore: (storePath: string) => void;
}

const REVEAL_LABEL = navigator.userAgent.includes("Windows")
  ? "Show in Explorer"
  : "Reveal in Finder";

const AGENT_ORDER = [
  "shared",
  "claude-code",
  "cursor",
  "windsurf",
  "antigravity",
  "github-copilot",
];

function sortAgentLocations<T extends { agent: string }>(locations: T[]): T[] {
  return [...locations].sort((a, b) => {
    const ia = AGENT_ORDER.indexOf(a.agent);
    const ib = AGENT_ORDER.indexOf(b.agent);
    if (ia !== -1 && ib !== -1) return ia - ib;
    if (ia !== -1) return -1;
    if (ib !== -1) return 1;
    return a.agent.localeCompare(b.agent);
  });
}

const nameKey = (skill: UnmanagedGlobalSkill | undefined) =>
  skill?.name.toLowerCase();

/** Linked folders belong to another tool; an unreadable skill has no name to install under. */
const canAddToGlobal = (skill: UnmanagedGlobalSkill) =>
  !skill.isExternalSymlink && !skill.isUnreadable;

export function GlobalView({
  globalSlate,
  store,
  groups,
  env,
  onGlobalUpdated,
  onOpenInStore,
}: GlobalViewProps) {
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  // Edit Skills sheet & per-skill busy indicator
  const [showEditSkills, setShowEditSkills] = useState(false);
  const [previewSkill, setPreviewSkill] = useState<Skill | null>(null);
  const closePreview = useCallback(() => setPreviewSkill(null), []);
  const [skillBusy, setSkillBusy] = useState<string | null>(null);

  // Global sync summary state
  const [summary, setSummary] = useState<GlobalSummary | null>(null);
  const [loadingSummary, setLoadingSummary] = useState(true);
  const requestIdRef = useRef(0);

  // Unmanaged global skills state
  const [unmanaged, setUnmanaged] = useState<UnmanagedGlobalSkill[]>([]);
  const [unmanagedError, setUnmanagedError] = useState<string | null>(null);
  // Open by default only while Global is empty; a click overrides that.
  const [unmanagedToggled, setUnmanagedToggled] = useState<boolean | null>(
    null,
  );
  const unmanagedExpanded =
    unmanagedToggled ?? globalSlate.skills.length === 0;
  const [selectedUnmanaged, setSelectedUnmanaged] = useState<Set<string>>(
    () => new Set(),
  );
  const [confirmRemoveKey, setConfirmRemoveKey] = useState<string | null>(
    null,
  );
  const [removingUnmanaged, setRemovingUnmanaged] = useState<string | null>(
    null,
  );
  const [unmanagedQuery, setUnmanagedQuery] = useState("");
  const [migratingState, setMigratingState] = useState<{
    skills: UnmanagedGlobalSkill[];
    addToGlobal: boolean;
  } | null>(null);
  const unmanagedReqIdRef = useRef(0);

  // Inline edit agents state
  const [editingAgentsOpen, setEditingAgentsOpen] = useState(false);
  const [editingAgents, setEditingAgents] = useState<string[]>([]);
  const [savingAgents, setSavingAgents] = useState(false);

  // Sync modal state (snapshot of summary when opened)
  const [syncingSummary, setSyncingSummary] = useState<GlobalSummary | null>(
    null,
  );

  const contextMenu = useContextMenu();
  const [contextTarget, setContextTarget] = useState<string | null>(null);
  useEffect(() => {
    if (!contextMenu.isOpen) setContextTarget(null);
  }, [contextMenu.isOpen]);

  const revealPath = async (path: string) => {
    try {
      await revealItemInDir(path);
    } catch (err) {
      setErrorMsg(formatError(err));
    }
  };

  const copyPath = async (path: string) => {
    try {
      await navigator.clipboard.writeText(path);
    } catch (err) {
      setErrorMsg(formatError(err));
    }
  };

  useEffect(() => {
    return () => {
      requestIdRef.current += 1;
      unmanagedReqIdRef.current += 1;
    };
  }, []);

  const loadSummary = useCallback(async () => {
    const reqId = ++requestIdRef.current;
    setLoadingSummary(true);
    try {
      const next = await api.globalSummary();
      if (reqId !== requestIdRef.current) return;
      setSummary(next);
      setErrorMsg(null);
    } catch (err) {
      if (reqId !== requestIdRef.current) return;
      setSummary(null);
      setErrorMsg(formatError(err));
    } finally {
      if (reqId === requestIdRef.current) {
        setLoadingSummary(false);
      }
    }
  }, []);

  const loadUnmanaged = useCallback(async () => {
    const reqId = ++unmanagedReqIdRef.current;
    try {
      const next = await api.globalUnmanagedList();
      if (reqId !== unmanagedReqIdRef.current) return;
      setUnmanaged(next);
      setUnmanagedError(null);
      const validPaths = new Set(next.map((s) => s.realPath));
      setSelectedUnmanaged((prev) => {
        if (prev.size === 0) return prev;
        const filtered = new Set<string>();
        for (const p of prev) {
          if (validPaths.has(p)) filtered.add(p);
        }
        return filtered.size === prev.size ? prev : filtered;
      });
      setConfirmRemoveKey((prev) => (prev && validPaths.has(prev) ? prev : null));
    } catch (err) {
      if (reqId !== unmanagedReqIdRef.current) return;
      setUnmanaged([]);
      setSelectedUnmanaged(new Set());
      setConfirmRemoveKey(null);
      setUnmanagedError(formatError(err));
    }
  }, []);

  const [refreshing, setRefreshing] = useState(false);
  const handleRefresh = async () => {
    setRefreshing(true);
    await Promise.all([loadSummary(), loadUnmanaged()]);
    setRefreshing(false);
  };

  // Reload global summary and unmanaged list when global skills change or when store updates
  useEffect(() => {
    void loadSummary();
    void loadUnmanaged();
  }, [loadSummary, loadUnmanaged, globalSlate.skills, store]);

  const skillByStorePath = useMemo(() => {
    const map = new Map<string, Skill>();
    if (store) {
      for (const s of store.skills) {
        map.set(s.storePath.toLowerCase(), s);
      }
    }
    return map;
  }, [store]);

  // Global skills grouped by Store group (case-insensitive), in first-seen order.
  const skillGroups = useMemo(() => {
    const groups = new Map<string, { name: string; entries: string[] }>();
    for (const entry of globalSlate.skills) {
      const resolved = skillByStorePath.get(entry.toLowerCase());
      const effectivePath = resolved ? resolved.storePath : entry;
      const slash = effectivePath.lastIndexOf("/");
      const rawGroup = slash > 0 ? effectivePath.slice(0, slash) : null;
      const key = rawGroup ? rawGroup.toLowerCase() : "__root";
      const name = rawGroup ?? "Ungrouped";
      const group = groups.get(key) ?? { name, entries: [] };
      group.entries.push(entry);
      groups.set(key, group);
    }
    return [...groups.entries()].map(([key, group]) => ({ key, ...group }));
  }, [globalSlate.skills, skillByStorePath]);

  // Groups start collapsed.
  const [expandedGroups, setExpandedGroups] = useState<Record<string, boolean>>(
    {},
  );

  const handleRemoveSkill = async (entry: string) => {
    setSkillBusy(entry);
    setErrorMsg(null);
    try {
      await api.globalRemoveSkill(entry);
      await onGlobalUpdated();
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setSkillBusy(null);
    }
  };

  // Apply the sheet's changes; throws so the sheet can show the error.
  const handleSaveSkills = async (added: string[], removed: string[]) => {
    try {
      if (added.length > 0) await api.globalAddSkills(added);
      for (const entry of removed) {
        await api.globalRemoveSkill(entry);
      }
    } catch (err) {
      await onGlobalUpdated();
      throw new Error(formatError(err));
    }
    await onGlobalUpdated();
    setShowEditSkills(false);
  };

  const startEditAgents = () => {
    if (!summary) return;
    setEditingAgents([...summary.agents]);
    setEditingAgentsOpen(true);
    setErrorMsg(null);
  };

  const handleSaveAgents = async () => {
    if (editingAgents.length === 0) {
      setErrorMsg("Select at least one target agent.");
      return;
    }
    setSavingAgents(true);
    setErrorMsg(null);
    try {
      await api.globalUpdateConfig(editingAgents);
      setEditingAgentsOpen(false);
      await loadSummary();
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setSavingAgents(false);
    }
  };

  const handleRemoveUnmanaged = async (skill: UnmanagedGlobalSkill) => {
    setRemovingUnmanaged(skill.realPath);
    setUnmanagedError(null);
    try {
      await api.globalRemoveUnmanaged(skill.realPath);
      setConfirmRemoveKey(null);
      setSelectedUnmanaged((prev) => {
        if (!prev.has(skill.realPath)) return prev;
        const next = new Set(prev);
        next.delete(skill.realPath);
        return next;
      });
      await Promise.all([loadUnmanaged(), loadSummary()]);
    } catch (err) {
      // Part of the removal may have gone through; reload first, since that clears the error.
      await loadUnmanaged();
      setUnmanagedError(formatError(err));
    } finally {
      setRemovingUnmanaged(null);
    }
  };

  const toggleSelectUnmanaged = (realPath: string) => {
    if (removingUnmanaged !== null) return;
    setSelectedUnmanaged((prev) => {
      const next = new Set(prev);
      if (next.has(realPath)) {
        next.delete(realPath);
      } else {
        // Same-named copies can't be added together, so picking one replaces the other.
        const name = nameKey(unmanaged.find((s) => s.realPath === realPath));
        for (const s of unmanaged) {
          if (nameKey(s) === name) next.delete(s.realPath);
        }
        next.add(realPath);
      }
      return next;
    });
  };

  const trimmedUnmanagedQuery =
    unmanaged.length > 10 ? unmanagedQuery.trim().toLowerCase() : "";

  useEffect(() => {
    if (unmanaged.length <= 10 && unmanagedQuery !== "") {
      setUnmanagedQuery("");
    }
  }, [unmanaged.length, unmanagedQuery]);

  const filteredUnmanaged = useMemo(() => {
    if (!trimmedUnmanagedQuery) return unmanaged;
    return unmanaged.filter((skill) => {
      const haystack = [
        skill.name,
        skill.realPath,
        ...skill.locations.map((l) => l.agent),
        ...skill.locations.map((l) => l.path),
      ]
        .join("\n")
        .toLowerCase();
      return haystack.includes(trimmedUnmanagedQuery);
    });
  }, [unmanaged, trimmedUnmanagedQuery]);

  const selectableFilteredUnmanaged = useMemo(
    () => filteredUnmanaged.filter(canAddToGlobal),
    [filteredUnmanaged],
  );

  const visibleSelectedSkills = useMemo(
    () =>
      selectableFilteredUnmanaged.filter((s) =>
        selectedUnmanaged.has(s.realPath),
      ),
    [selectableFilteredUnmanaged, selectedUnmanaged],
  );

  // One copy per name.
  const selectAllPaths = useMemo(
    () =>
      new Map(
        [...selectableFilteredUnmanaged]
          .reverse()
          .map((s) => [nameKey(s), s.realPath]),
      ),
    [selectableFilteredUnmanaged],
  );
  const allVisibleSelected =
    selectAllPaths.size > 0 &&
    visibleSelectedSkills.length === selectAllPaths.size;

  const cliReady = env?.readiness === "ready";
  const addToGlobalDisabled =
    removingUnmanaged !== null || summary === null || !cliReady;

  const openMigrateModal = (
    skillsToMigrate: UnmanagedGlobalSkill[],
    addToGlobal: boolean,
  ) => {
    if (
      skillsToMigrate.length === 0 ||
      removingUnmanaged !== null ||
      summary === null
    ) {
      return;
    }
    setConfirmRemoveKey(null);
    setMigratingState({ skills: skillsToMigrate, addToGlobal });
  };

  const renderStatusBadge = (item: GlobalSummary) => {
    const pill =
      "inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium";
    const lastSynced = item.lastSyncedAt
      ? `Last synced ${new Date(item.lastSyncedAt).toLocaleString()}`
      : "Never synced";
    switch (item.status) {
      case "upToDate":
        return (
          <span
            title={lastSynced}
            className={`${pill} bg-emerald-100 text-emerald-800 dark:bg-emerald-950/70 dark:text-emerald-300`}
          >
            Up to date
          </span>
        );
      case "outdated": {
        const pending =
          item.pendingAdded + item.pendingUpdated + item.pendingRemoved;
        return (
          <span
            title={`+${item.pendingAdded} added, ~${item.pendingUpdated} updated, -${item.pendingRemoved} removed\n${lastSynced}`}
            className={`${pill} bg-amber-100 text-amber-800 dark:bg-amber-950/70 dark:text-amber-300`}
          >
            {pending} to sync
          </span>
        );
      }
      case "neverSynced":
        return (
          <span
            className={`${pill} bg-neutral-100 text-neutral-700 dark:bg-neutral-800 dark:text-neutral-300`}
          >
            Never synced
          </span>
        );
      case "missingDir":
      case "invalid":
        return (
          <span
            className={`${pill} bg-red-100 text-red-800 dark:bg-red-950/70 dark:text-red-300`}
          >
            <AlertTriangle className="h-3 w-3" />
            Invalid
          </span>
        );
    }
  };

  const nothingToSync =
    globalSlate.skills.length === 0 &&
    summary !== null &&
    summary.status !== "invalid" &&
    summary.pendingRemoved === 0;
  const syncDisabled =
    !cliReady || !summary || summary.status === "invalid";
  const syncTooltip = !cliReady
    ? "Install the global skills CLI first to enable sync."
    : summary?.status === "invalid"
      ? "Resolve the issue above before syncing."
      : "Preview and sync global skills";

  const buildUnmanagedMenu = (skill: UnmanagedGlobalSkill): JumpMenuEntry[] => {
    const path = sortAgentLocations(skill.locations)[0]?.path ?? skill.realPath;
    const busy = removingUnmanaged !== null;
    const open: JumpMenuEntry[] = skill.isExternalSymlink
      ? []
      : [
          {
            kind: "item",
            key: "add-global",
            label: "Add to Global",
            icon: <Globe className="h-3.5 w-3.5" />,
            disabled: addToGlobalDisabled || !canAddToGlobal(skill),
            onSelect: () => openMigrateModal([skill], true),
          },
          {
            kind: "item",
            key: "copy-store",
            label: "Copy to Store",
            icon: <ArrowDownToLine className="h-3.5 w-3.5" />,
            // Nothing to copy when the Store already has this version.
            disabled:
              busy ||
              (skill.existingStorePath !== null && !skill.differsFromStore),
            onSelect: () => openMigrateModal([skill], false),
          },
          { kind: "separator", key: "s1" },
        ];
    return [
      ...open,
      {
        kind: "item",
        key: "reveal",
        label: REVEAL_LABEL,
        icon: <FolderOpen className="h-3.5 w-3.5" />,
        onSelect: () => void revealPath(path),
      },
      {
        kind: "item",
        key: "copy",
        label: "Copy Path",
        icon: <Copy className="h-3.5 w-3.5" />,
        onSelect: () => void copyPath(path),
      },
      { kind: "separator", key: "s2" },
      {
        kind: "item",
        key: "uninstall",
        label: skill.isExternalSymlink ? "Remove Link" : "Uninstall",
        icon: skill.isExternalSymlink ? (
          <Unlink className="h-3.5 w-3.5" />
        ) : (
          <Trash2 className="h-3.5 w-3.5" />
        ),
        destructive: true,
        disabled: busy,
        onSelect: () => setConfirmRemoveKey(skill.realPath),
      },
    ];
  };

  const sectionLabel =
    "text-[11px] font-semibold text-neutral-500 dark:text-neutral-400";
  const card =
    "overflow-hidden rounded-xl border border-neutral-200 bg-white dark:border-neutral-800 dark:bg-neutral-900";
  const textButton =
    "font-medium text-accent-700 hover:underline disabled:opacity-40 disabled:no-underline dark:text-accent-300";
  const secondaryButton =
    "inline-flex items-center gap-1.5 rounded-md border border-neutral-300 bg-white px-3 py-1 text-xs font-medium text-neutral-800 hover:bg-neutral-50 disabled:opacity-40 dark:border-neutral-700 dark:bg-neutral-800 dark:text-neutral-100 dark:hover:bg-neutral-700";
  const primaryButton =
    "inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-3 py-1 text-xs font-medium text-white hover:bg-accent-700 disabled:cursor-not-allowed disabled:opacity-40";

  return (
    <main className="flex min-h-0 min-w-0 flex-1 flex-col overflow-y-auto">
      {/* Header */}
      <header
        data-tauri-drag-region
        className="sticky top-0 z-10 flex min-h-[52px] shrink-0 flex-wrap items-center justify-between gap-3 border-b border-neutral-200/80 bg-neutral-50/80 px-6 py-2 backdrop-blur-md dark:border-neutral-800 dark:bg-neutral-950/80"
      >
        <div className="min-w-0">
          <div className="flex min-w-0 items-center gap-2.5">
            <Globe className="h-4 w-4 shrink-0 text-accent-600 dark:text-accent-400" />
            <h1 className="truncate text-[15px] font-semibold">Global</h1>
            <span className="shrink-0 text-[13px] text-neutral-500 dark:text-neutral-400">
              {globalSlate.skills.length}{" "}
              {globalSlate.skills.length === 1 ? "skill" : "skills"}
            </span>
            {summary && !nothingToSync && renderStatusBadge(summary)}
          </div>
          <p className="mt-0.5 text-xs text-neutral-500 dark:text-neutral-400">
            {summary ? (
              <>
                In every project on this computer, for{" "}
                {summary.agents.join(", ")}{" "}
                <button
                  type="button"
                  aria-expanded={editingAgentsOpen}
                  aria-label="Change agents"
                  disabled={savingAgents}
                  onClick={() =>
                    editingAgentsOpen
                      ? setEditingAgentsOpen(false)
                      : startEditAgents()
                  }
                  className={textButton}
                >
                  Change
                </button>
              </>
            ) : loadingSummary ? (
              "Loading…"
            ) : (
              <>
                Sync status couldn't be loaded.{" "}
                <button
                  type="button"
                  onClick={() => void loadSummary()}
                  className={textButton}
                >
                  Try Again
                </button>
              </>
            )}
          </p>
        </div>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => void handleRefresh()}
            disabled={refreshing || removingUnmanaged !== null}
            title="Refresh sync status and installed skills"
            aria-label="Refresh sync status and installed skills"
            className="rounded-md p-1.5 text-neutral-500 hover:bg-neutral-200/70 hover:text-neutral-900 disabled:opacity-40 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${refreshing ? "animate-spin" : ""}`}
            />
          </button>
          <button
            type="button"
            onClick={() => setShowEditSkills(true)}
            className={secondaryButton}
          >
            <ListChecks className="h-3.5 w-3.5" />
            Edit Skills…
          </button>
          {!nothingToSync && (
            <button
              type="button"
              disabled={syncDisabled}
              title={syncTooltip}
              onClick={() => setSyncingSummary(summary)}
              className={
                summary?.status === "upToDate" ? secondaryButton : primaryButton
              }
            >
              Sync
            </button>
          )}
        </div>
      </header>

      <div className="mx-auto w-full max-w-3xl space-y-5 px-6 py-5">
        {/* Error banner */}
        {errorMsg && (
          <div className="flex items-start justify-between gap-2 rounded-xl border border-red-300 bg-red-50 px-3.5 py-2.5 text-xs text-red-800 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
            <div className="flex items-start gap-2">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
              <span className="whitespace-pre-wrap break-words">
                {errorMsg}
              </span>
            </div>
            <button
              type="button"
              onClick={() => setErrorMsg(null)}
              aria-label="Dismiss error"
              className="rounded p-0.5 hover:bg-red-100 dark:hover:bg-red-900/50"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        )}

        {summary?.error && (
          <p className="px-3 text-xs text-red-600 dark:text-red-400">
            {summary.error}
          </p>
        )}

        {env && !cliReady && (
          <p className="px-3 text-xs text-amber-700 dark:text-amber-400">
            Install the skills CLI in Settings to enable sync.
          </p>
        )}

        {editingAgentsOpen && (
          <div className={`${card} space-y-2.5 px-3.5 py-3`}>
            <div className="text-xs font-medium">Install Global skills for</div>
            <AgentSelector
              value={editingAgents}
              onChange={setEditingAgents}
              disabled={savingAgents}
            />
            <div className="flex items-center justify-end gap-2">
              <button
                type="button"
                disabled={savingAgents}
                onClick={() => setEditingAgentsOpen(false)}
                className={secondaryButton}
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={savingAgents || editingAgents.length === 0}
                onClick={() => void handleSaveAgents()}
                className={primaryButton}
              >
                {savingAgents && <Loader2 className="h-3 w-3 animate-spin" />}
                Save Agents
              </button>
            </div>
          </div>
        )}

        <section className="min-w-0 space-y-2">
          <div className={`px-3 ${sectionLabel}`}>Skills</div>

        {globalSlate.skills.length === 0 ? (
          <div className="rounded-xl border border-dashed border-neutral-300 p-6 text-center text-xs text-neutral-500 dark:border-neutral-700 dark:text-neutral-400">
            No skills in Global yet.{" "}
            <button
              type="button"
              onClick={() => setShowEditSkills(true)}
              className="font-medium text-accent-700 hover:underline dark:text-accent-300"
            >
              Choose skills from your Store…
            </button>
          </div>
        ) : (
          <div
            className={`${card} divide-y divide-neutral-100 dark:divide-neutral-800`}
          >
            {skillGroups.map((group) => {
              const expanded = Boolean(expandedGroups[group.key]);
              return (
                <div key={group.key}>
                  <button
                    type="button"
                    aria-expanded={expanded}
                    onClick={() =>
                      setExpandedGroups((prev) => ({
                        ...prev,
                        [group.key]: !prev[group.key],
                      }))
                    }
                    className="flex w-full items-center gap-1.5 px-3.5 py-2.5 text-left text-[13px] font-medium hover:bg-neutral-50 dark:hover:bg-neutral-800/60"
                  >
                    <ChevronRight
                      aria-hidden="true"
                      className={`h-3.5 w-3.5 shrink-0 text-neutral-500 transition-transform duration-150 dark:text-neutral-400 ${
                        expanded ? "rotate-90" : ""
                      }`}
                    />
                    <span className="truncate">{group.name}</span>
                    <span className="ml-auto pl-2 text-xs font-normal text-neutral-500 dark:text-neutral-400">
                      {group.entries.length}
                    </span>
                  </button>
                  {expanded && (
                    <div className="divide-y divide-neutral-100 border-t border-neutral-100 dark:divide-neutral-800 dark:border-neutral-800">
                      {group.entries.map((entry) => {
                        const resolved = skillByStorePath.get(
                          entry.toLowerCase(),
                        );
                        const missing = store !== null && !resolved;
                        const unreadable = Boolean(resolved?.isUnreadable);
                        const removing = skillBusy === entry;

                        return (
                          <div
                            key={entry}
                            title={entry}
                            onContextMenu={(e) => {
                              const items: JumpMenuEntry[] = [
                                ...(resolved
                                  ? [
                                      {
                                        kind: "item" as const,
                                        key: "open",
                                        label: "Open in Store",
                                        icon: <Folder className="h-3.5 w-3.5" />,
                                        onSelect: () => onOpenInStore(resolved.storePath),
                                      },
                                      {
                                        kind: "item" as const,
                                        key: "reveal",
                                        label: REVEAL_LABEL,
                                        icon: (
                                          <FolderOpen className="h-3.5 w-3.5" />
                                        ),
                                        onSelect: () =>
                                          void revealPath(resolved.path),
                                      },
                                      {
                                        kind: "item" as const,
                                        key: "copy",
                                        label: "Copy Path",
                                        icon: (
                                          <Copy className="h-3.5 w-3.5" />
                                        ),
                                        onSelect: () =>
                                          void copyPath(resolved.path),
                                      },
                                      {
                                        kind: "separator" as const,
                                        key: "s1",
                                      },
                                    ]
                                  : []),
                                {
                                  kind: "item",
                                  key: "remove",
                                  label: "Remove from Global",
                                  icon: <X className="h-3.5 w-3.5" />,
                                  destructive: true,
                                  disabled: skillBusy !== null,
                                  onSelect: () =>
                                    void handleRemoveSkill(entry),
                                },
                              ];
                              setContextTarget(`skill:${entry}`);
                              contextMenu.open(items)(e);
                            }}
                            className={`group/row flex items-center gap-3 pr-3.5 ${
                              contextTarget === `skill:${entry}`
                                ? "bg-accent-100/70 dark:bg-neutral-800"
                                : resolved
                                  ? "hover:bg-neutral-50 dark:hover:bg-neutral-800/60"
                                  : ""
                            }`}
                          >
                            <button
                              type="button"
                              disabled={!resolved}
                              onClick={() => resolved && setPreviewSkill(resolved)}
                              className="flex min-w-0 flex-1 items-center gap-2 py-2 pl-9 text-left"
                            >
                              <span className="truncate text-[13px]">
                                {resolved ? resolved.displayName : entry}
                              </span>
                              {missing && (
                                <span className="inline-flex shrink-0 items-center gap-1 rounded bg-red-100 px-1.5 py-0.5 text-[11px] font-medium text-red-700 dark:bg-red-950/70 dark:text-red-300">
                                  <AlertTriangle className="h-3 w-3" />
                                  Missing from Store
                                </span>
                              )}
                              {unreadable && (
                                <span className="inline-flex shrink-0 items-center gap-1 rounded bg-amber-100 px-1.5 py-0.5 text-[11px] font-medium text-amber-800 dark:bg-amber-950/70 dark:text-amber-300">
                                  <AlertTriangle className="h-3 w-3" />
                                  Unreadable SKILL.md
                                </span>
                              )}
                            </button>

                            <button
                              type="button"
                              disabled={skillBusy !== null}
                              onClick={() => void handleRemoveSkill(entry)}
                              title="Remove from Global"
                              aria-label={`Remove ${entry} from Global`}
                              className={`rounded p-1 text-neutral-500 hover:bg-neutral-100 hover:text-red-600 focus-visible:opacity-100 disabled:opacity-40 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-red-400 ${
                                removing
                                  ? "opacity-100"
                                  : "opacity-0 group-hover/row:opacity-100"
                              }`}
                            >
                              {removing ? (
                                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                              ) : (
                                <X className="h-3.5 w-3.5" />
                              )}
                            </button>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}

          {globalSlate.skills.length > 0 && (
            <button
              type="button"
              onClick={() => setShowEditSkills(true)}
              className="inline-flex items-center gap-1 rounded-md px-3 py-1 text-xs font-medium text-accent-700 hover:bg-neutral-200/60 dark:text-accent-300 dark:hover:bg-neutral-800"
            >
              <Plus className="h-3.5 w-3.5" />
              Add Skills…
            </button>
          )}
        </section>

        {/* Installed outside Slate: hidden when there is nothing to show */}
        {(unmanaged.length > 0 || unmanagedError) && (
          <section className="min-w-0 space-y-2">
            <div className="flex items-center justify-between gap-2 px-3">
              <button
                type="button"
                aria-expanded={unmanagedExpanded}
                onClick={() => setUnmanagedToggled(!unmanagedExpanded)}
                className={`inline-flex items-center gap-1 ${sectionLabel} hover:text-neutral-800 dark:hover:text-neutral-200`}
              >
                <ChevronRight
                  aria-hidden="true"
                  className={`h-3 w-3 shrink-0 transition-transform duration-150 ${
                    unmanagedExpanded ? "rotate-90" : ""
                  }`}
                />
                Installed outside Slate · {unmanaged.length}
              </button>
              {unmanagedExpanded && selectableFilteredUnmanaged.length > 1 && (
                <button
                  type="button"
                  disabled={removingUnmanaged !== null}
                  onClick={() =>
                    setSelectedUnmanaged(
                      allVisibleSelected
                        ? new Set()
                        : new Set(selectAllPaths.values()),
                    )
                  }
                  className={`text-[11px] ${textButton}`}
                >
                  {allVisibleSelected ? "Clear" : "Select All"}
                </button>
              )}
            </div>

            {unmanagedError && (
              <div className="flex items-start justify-between gap-2 rounded-xl border border-red-300 bg-red-50 px-3.5 py-2.5 text-xs text-red-800 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
                <div className="flex items-start gap-2">
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
                  <span className="whitespace-pre-wrap break-words">
                    {unmanagedError}
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() => setUnmanagedError(null)}
                  aria-label="Dismiss error"
                  className="rounded p-0.5 hover:bg-red-100 dark:hover:bg-red-900/50"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            )}

            {unmanagedExpanded && unmanaged.length > 10 && (
              <div className="relative flex items-center">
                <Search className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-neutral-400" />
                <input
                  type="text"
                  value={unmanagedQuery}
                  onChange={(e) => setUnmanagedQuery(e.target.value)}
                  placeholder="Filter by name, agent, or path…"
                  aria-label="Filter skills installed outside Slate"
                  className="w-full rounded-md border border-neutral-200 bg-white py-1 pr-7 pl-8 text-xs text-neutral-900 placeholder:text-neutral-400 focus:border-accent-500 focus:outline-none dark:border-neutral-700 dark:bg-neutral-950 dark:text-neutral-100"
                />
                {unmanagedQuery && (
                  <button
                    type="button"
                    onClick={() => setUnmanagedQuery("")}
                    aria-label="Clear filter"
                    className="absolute right-1.5 rounded p-0.5 text-neutral-400 hover:bg-neutral-100 hover:text-neutral-700 dark:hover:bg-neutral-800 dark:hover:text-neutral-200"
                  >
                    <X className="h-3 w-3" />
                  </button>
                )}
              </div>
            )}

            {unmanagedExpanded && unmanaged.length > 0 && (
              <div
                className={`${card} divide-y divide-neutral-100 dark:divide-neutral-800`}
              >
                {filteredUnmanaged.length === 0 && (
                  <div className="px-4 py-5 text-center text-xs text-neutral-500 dark:text-neutral-400">
                    No matching skills.
                  </div>
                )}
                {filteredUnmanaged.map((skill) => {
                  const contextKey = `unmanaged:${skill.realPath}`;
                  const locations = sortAgentLocations(skill.locations);
                  // The shared folder is worth naming only when no agent links to it.
                  const agents = locations
                    .map((l) => l.agent)
                    .filter((a) => a !== "shared");
                  const isRemoving = removingUnmanaged === skill.realPath;
                  return (
                    <div key={skill.realPath}>
                      <div
                        onContextMenu={(e) => {
                          setContextTarget(contextKey);
                          contextMenu.open(buildUnmanagedMenu(skill))(e);
                        }}
                        className={`flex items-center gap-2 pr-2.5 ${
                          contextTarget === contextKey
                            ? "bg-accent-100/70 dark:bg-neutral-800"
                            : "hover:bg-neutral-50 dark:hover:bg-neutral-800/60"
                        }`}
                      >
                        <label
                          title={locations.map((l) => l.path).join("\n")}
                          className="flex min-w-0 flex-1 items-center gap-2.5 py-2 pl-3.5"
                        >
                          <input
                            type="checkbox"
                            checked={selectedUnmanaged.has(skill.realPath)}
                            disabled={
                              !canAddToGlobal(skill) ||
                              removingUnmanaged !== null
                            }
                            onChange={() =>
                              toggleSelectUnmanaged(skill.realPath)
                            }
                            aria-label={`Select ${skill.name}`}
                            className={`h-3.5 w-3.5 shrink-0 rounded border-neutral-300 text-accent-600 focus:ring-accent-500 disabled:opacity-40 dark:border-neutral-600 ${
                              canAddToGlobal(skill) ? "" : "invisible"
                            }`}
                          />
                          <span className="truncate text-[13px]">
                            {skill.name}
                          </span>
                          {skill.isExternalSymlink && (
                            <span
                              title={`Linked to ${skill.realPath}, which another tool manages`}
                              className="shrink-0 text-[11px] text-neutral-500 dark:text-neutral-400"
                            >
                              linked folder
                            </span>
                          )}
                          {!skill.isExternalSymlink &&
                            skill.existingStorePath &&
                            skill.differsFromStore && (
                              <span
                                title={`Your Store has a different version: ${skill.existingStorePath}`}
                                className="shrink-0 rounded bg-amber-100 px-1.5 py-0.5 text-[10px] font-medium text-amber-800 dark:bg-amber-950/70 dark:text-amber-300"
                              >
                                Differs from Store
                              </span>
                            )}
                          {skill.isUnreadable && (
                            <span className="shrink-0 rounded bg-amber-100 px-1.5 py-0.5 text-[10px] font-medium text-amber-800 dark:bg-amber-950/70 dark:text-amber-300">
                              Unreadable SKILL.md
                            </span>
                          )}
                          <span className="ml-auto truncate pl-2 text-xs text-neutral-500 dark:text-neutral-400">
                            {agents.length > 0
                              ? agents.join(", ")
                              : "shared folder"}
                          </span>
                        </label>
                        <JumpMenu
                          label={<MoreHorizontal className="h-3.5 w-3.5" />}
                          ariaLabel={`More actions for ${skill.name}`}
                          title="More actions"
                          entries={buildUnmanagedMenu(skill)}
                          disabled={removingUnmanaged !== null}
                          fixed
                          buttonClassName="p-1 text-neutral-500 hover:text-neutral-900 dark:text-neutral-400 dark:hover:text-neutral-100"
                        />
                      </div>

                      {confirmRemoveKey === skill.realPath && (
                        <div className="flex flex-wrap items-start justify-between gap-2 border-t border-red-200 bg-red-50/70 px-3.5 py-2.5 text-xs text-red-900 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-200">
                          <div className="min-w-0 flex-1 space-y-1">
                            <p>
                              {skill.isExternalSymlink
                                ? `Remove ${locations.length === 1 ? "this link" : `these ${locations.length} links`}? The original folder stays where it is.`
                                : locations.length > 1
                                  ? "Move this skill to Trash and remove the links to it?"
                                  : "Move this skill to Trash?"}
                            </p>
                            <ul className="space-y-0.5 font-mono text-[11px] text-red-800/85 dark:text-red-300/85">
                              {locations.map((loc) => (
                                <li
                                  key={`${loc.agent}:${loc.path}`}
                                  title={loc.path}
                                  className="truncate"
                                >
                                  {loc.path}
                                </li>
                              ))}
                            </ul>
                          </div>
                          <div className="flex shrink-0 items-center gap-1.5">
                            <button
                              type="button"
                              autoFocus
                              disabled={isRemoving}
                              onClick={() => setConfirmRemoveKey(null)}
                              className={secondaryButton}
                            >
                              Cancel
                            </button>
                            <button
                              type="button"
                              disabled={isRemoving}
                              onClick={() => void handleRemoveUnmanaged(skill)}
                              className="inline-flex items-center gap-1 rounded-md bg-red-600 px-3 py-1 text-xs font-medium text-white hover:bg-red-700 disabled:opacity-40"
                            >
                              {isRemoving && (
                                <Loader2 className="h-3 w-3 animate-spin" />
                              )}
                              {skill.isExternalSymlink
                                ? "Remove Link"
                                : "Uninstall"}
                            </button>
                          </div>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}

            {unmanagedExpanded && visibleSelectedSkills.length > 0 && (
              <div
                className={`${card} sticky bottom-4 flex items-center justify-between gap-2 px-3.5 py-2 shadow-lg`}
              >
                <span className="text-xs text-neutral-600 dark:text-neutral-300">
                  {visibleSelectedSkills.length} selected
                </span>
                <button
                  type="button"
                  disabled={addToGlobalDisabled}
                  onClick={() => openMigrateModal(visibleSelectedSkills, true)}
                  className={primaryButton}
                >
                  Add {visibleSelectedSkills.length} to Global
                </button>
              </div>
            )}
          </section>
        )}
      </div>

      {contextMenu.element}

      {previewSkill && (
        <SkillPreviewModal
          skill={previewSkill}
          onClose={closePreview}
          onOpenInStore={onOpenInStore}
        />
      )}

      {showEditSkills && (
        <EditSkillsSheet
          slateName="Global"
          store={store}
          current={globalSlate.skills}
          onCancel={() => setShowEditSkills(false)}
          onSave={handleSaveSkills}
        />
      )}

      {syncingSummary && (
        <SyncPreviewModal
          target={{ kind: "global", summary: syncingSummary }}
          onClose={() => setSyncingSummary(null)}
          onSynced={() => {
            void loadSummary();
            void loadUnmanaged();
          }}
        />
      )}

      {migratingState && (
        <MigrateGlobalModal
          skills={migratingState.skills}
          groups={groups}
          addToGlobal={migratingState.addToGlobal}
          defaultAgents={summary?.agents ?? []}
          onClose={() => setMigratingState(null)}
          onCompleted={async () => {
            await onGlobalUpdated();
            await Promise.all([loadSummary(), loadUnmanaged()]);
          }}
        />
      )}
    </main>
  );
}
