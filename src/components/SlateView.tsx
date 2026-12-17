import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  AlertTriangle,
  Check,
  ChevronRight,
  Copy,
  Folder,
  FolderOpen,
  ListChecks,
  Loader2,
  Pencil,
  Plus,
  RefreshCw,
  Settings2,
  Trash2,
  Unlink,
  X,
} from "lucide-react";
import {
  api,
  formatError,
  type EnvStatus,
  type ProjectSummary,
  type Skill,
  type Slate,
  type StoreSnapshot,
} from "../api/client";
import { AgentSelector } from "./AgentSelector";
import { EditSkillsSheet } from "./EditSkillsSheet";
import { useContextMenu, type JumpMenuEntry } from "./JumpMenu";
import { SkillPreviewModal } from "./SkillPreviewModal";
import { SyncPreviewModal } from "./SyncPreviewModal";

interface SlateViewProps {
  slate: Slate;
  store: StoreSnapshot | null;
  env: EnvStatus | null;
  /** Rename or delete requested from elsewhere (e.g. the sidebar's right-click menu). */
  pendingAction?: "rename" | "delete" | null;
  onPendingActionHandled?: () => void;
  onRenamed: (newName: string) => Promise<void>;
  onDeleted: () => Promise<void>;
  onSlateUpdated: () => Promise<void>;
  onOpenInStore: (storePath: string) => void;
}

const DEFAULT_AGENTS = ["claude-code"];

const REVEAL_LABEL = navigator.userAgent.includes("Windows")
  ? "Show in Explorer"
  : "Reveal in Finder";

export function SlateView({
  slate,
  store,
  env,
  pendingAction = null,
  onPendingActionHandled,
  onRenamed,
  onDeleted,
  onSlateUpdated,
  onOpenInStore,
}: SlateViewProps) {
  // Header rename / delete state
  const [renaming, setRenaming] = useState(false);
  const [renameDraft, setRenameDraft] = useState(slate.name);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [headerBusy, setHeaderBusy] = useState(false);

  // Banner error
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  // Edit Skills sheet
  const [showEditSkills, setShowEditSkills] = useState(false);
  const [previewSkill, setPreviewSkill] = useState<Skill | null>(null);
  const closePreview = useCallback(() => setPreviewSkill(null), []);
  const [skillBusy, setSkillBusy] = useState<string | null>(null);

  // Projects state
  const [projects, setProjects] = useState<ProjectSummary[]>([]);
  const [loadingProjects, setLoadingProjects] = useState(true);
  const requestIdRef = useRef(0);

  // Add project flow state
  const [pendingProjectPath, setPendingProjectPath] = useState<string | null>(
    null,
  );
  const [pendingAgents, setPendingAgents] = useState<string[]>(DEFAULT_AGENTS);
  const [bindingProject, setBindingProject] = useState(false);

  // Inline edit agents & unbind confirm state
  const [editingProjectId, setEditingProjectId] = useState<string | null>(null);
  const [editingAgents, setEditingAgents] = useState<string[]>([]);
  const [savingAgents, setSavingAgents] = useState(false);
  const [confirmUnbindId, setConfirmUnbindId] = useState<string | null>(null);
  const [unbindingId, setUnbindingId] = useState<string | null>(null);

  // Sync modal state
  const [syncingProject, setSyncingProject] = useState<ProjectSummary | null>(
    null,
  );

  // Reset transient UI when switching slates
  useEffect(() => {
    setRenaming(false);
    setRenameDraft(slate.name);
    setConfirmDelete(false);
    setErrorMsg(null);
    setShowEditSkills(false);
    setPendingProjectPath(null);
    setPendingAgents(DEFAULT_AGENTS);
    setEditingProjectId(null);
    setConfirmUnbindId(null);
    setSyncingProject(null);
  }, [slate.name]);

  // Runs after the reset above, so a request from the sidebar wins.
  useEffect(() => {
    if (!pendingAction) return;
    if (pendingAction === "rename") {
      setConfirmDelete(false);
      setRenameDraft(slate.name);
      setRenaming(true);
    } else {
      setRenaming(false);
      setConfirmDelete(true);
    }
    onPendingActionHandled?.();
  }, [pendingAction, onPendingActionHandled, slate.name]);

  // Select the whole name when renaming starts, so typing replaces it.
  const renameInputRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (renaming) renameInputRef.current?.select();
  }, [renaming]);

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
    };
  }, []);

  const loadProjects = useCallback(async () => {
    const reqId = ++requestIdRef.current;
    setLoadingProjects(true);
    try {
      const list = await api.projectList(slate.name);
      if (reqId !== requestIdRef.current) return;
      setProjects(list);
    } catch (err) {
      if (reqId !== requestIdRef.current) return;
      setErrorMsg(formatError(err));
    } finally {
      if (reqId === requestIdRef.current) {
        setLoadingProjects(false);
      }
    }
  }, [slate.name]);

  // Reload projects when switching slates, when slate skills change, or when store updates (e.g. SKILL.md edited)
  useEffect(() => {
    void loadProjects();
  }, [loadProjects, slate.skills, store]);

  const skillByStorePath = useMemo(() => {
    const map = new Map<string, Skill>();
    if (store) {
      for (const s of store.skills) {
        map.set(s.storePath, s);
      }
    }
    return map;
  }, [store]);

  // The slate's skills grouped by Store group, in first-seen order.
  const slateGroups = useMemo(() => {
    const groups = new Map<string, { name: string; entries: string[] }>();
    for (const entry of slate.skills) {
      const slash = entry.lastIndexOf("/");
      const key = slash > 0 ? entry.slice(0, slash) : "__root";
      const name = slash > 0 ? key : "Ungrouped";
      const group = groups.get(key) ?? { name, entries: [] };
      group.entries.push(entry);
      groups.set(key, group);
    }
    return [...groups.entries()].map(([key, group]) => ({ key, ...group }));
  }, [slate.skills]);

  // Groups start collapsed.
  const [expandedGroups, setExpandedGroups] = useState<Record<string, boolean>>(
    {},
  );


  const handleRenameSubmit = async () => {
    const trimmed = renameDraft.trim();
    if (!trimmed) {
      setErrorMsg("Slate name cannot be empty.");
      return;
    }
    if (trimmed === slate.name) {
      setRenaming(false);
      return;
    }
    setHeaderBusy(true);
    setErrorMsg(null);
    try {
      const updated = await api.slatesRename(slate.name, trimmed);
      setRenaming(false);
      await onRenamed(updated.name);
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setHeaderBusy(false);
    }
  };

  const handleDeleteSlate = async () => {
    setHeaderBusy(true);
    setErrorMsg(null);
    try {
      await api.slatesDelete(slate.name);
      await onDeleted();
    } catch (err) {
      setErrorMsg(formatError(err));
      setConfirmDelete(false);
    } finally {
      setHeaderBusy(false);
    }
  };

  const handleRemoveSkill = async (entry: string) => {
    setSkillBusy(entry);
    setErrorMsg(null);
    try {
      await api.slatesRemoveSkill(slate.name, entry);
      await onSlateUpdated();
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setSkillBusy(null);
    }
  };

  // Apply the sheet's changes; throws so the sheet can show the error.
  const handleSaveSkills = async (added: string[], removed: string[]) => {
    try {
      if (added.length > 0) await api.slatesAddSkills(slate.name, added);
      for (const entry of removed) {
        await api.slatesRemoveSkill(slate.name, entry);
      }
    } catch (err) {
      await onSlateUpdated();
      throw new Error(formatError(err));
    }
    await onSlateUpdated();
    setShowEditSkills(false);
  };

  // Point a project at a different folder, e.g. after it was moved or renamed.
  const [relocatingId, setRelocatingId] = useState<string | null>(null);
  const handleRelocateProject = async (project: ProjectSummary) => {
    setErrorMsg(null);
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: `Locate ${projectName(project.projectPath)}`,
      });
      const picked =
        typeof selected === "string"
          ? selected
          : Array.isArray(selected)
            ? selected[0] ?? null
            : null;
      if (!picked) return;
      setRelocatingId(project.id);
      await api.projectRelocate(project.id, picked);
      await loadProjects();
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setRelocatingId(null);
    }
  };

  const handlePickProjectFolder = async () => {
    setErrorMsg(null);
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "Select project directory",
      });
      const picked =
        typeof selected === "string"
          ? selected
          : Array.isArray(selected)
            ? selected[0] ?? null
            : null;
      if (picked) {
        setPendingProjectPath(picked);
        setPendingAgents(DEFAULT_AGENTS);
      }
    } catch (err) {
      setErrorMsg(formatError(err));
    }
  };

  const handleBindProject = async () => {
    if (!pendingProjectPath) return;
    if (pendingAgents.length === 0) {
      setErrorMsg("Select at least one target agent.");
      return;
    }
    setBindingProject(true);
    setErrorMsg(null);
    try {
      await api.projectBind(slate.name, pendingProjectPath, pendingAgents);
      setPendingProjectPath(null);
      setPendingAgents(DEFAULT_AGENTS);
      await loadProjects();
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setBindingProject(false);
    }
  };

  const startEditAgents = (project: ProjectSummary) => {
    setEditingProjectId(project.id);
    setEditingAgents([...project.agents]);
    setConfirmUnbindId(null);
    setErrorMsg(null);
  };

  const handleSaveAgents = async (projectId: string) => {
    if (editingAgents.length === 0) {
      setErrorMsg("Select at least one target agent.");
      return;
    }
    setSavingAgents(true);
    setErrorMsg(null);
    try {
      await api.projectUpdateConfig(projectId, editingAgents);
      setEditingProjectId(null);
      await loadProjects();
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setSavingAgents(false);
    }
  };

  const handleUnbindProject = async (projectId: string) => {
    setUnbindingId(projectId);
    setErrorMsg(null);
    try {
      await api.projectUnbind(projectId);
      setConfirmUnbindId(null);
      await loadProjects();
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setUnbindingId(null);
    }
  };

  const renderStatusBadge = (project: ProjectSummary) => {
    const pill =
      "inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium";
    const lastSynced = project.lastSyncedAt
      ? `Last synced ${new Date(project.lastSyncedAt).toLocaleString()}`
      : "Never synced";
    switch (project.status) {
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
          project.pendingAdded + project.pendingUpdated + project.pendingRemoved;
        return (
          <span
            title={`+${project.pendingAdded} added, ~${project.pendingUpdated} updated, -${project.pendingRemoved} removed\n${lastSynced}`}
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
        return (
          <span
            className={`${pill} bg-red-100 text-red-800 dark:bg-red-950/70 dark:text-red-300`}
          >
            <AlertTriangle className="h-3 w-3" />
            Missing folder
          </span>
        );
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

  const cliReady = env?.readiness === "ready";

  const sectionLabel =
    "text-[11px] font-semibold text-neutral-500 dark:text-neutral-400";
  const card =
    "overflow-hidden rounded-xl border border-neutral-200 bg-white dark:border-neutral-800 dark:bg-neutral-900";
  const iconButton =
    "rounded-md p-1.5 text-neutral-500 hover:bg-neutral-100 hover:text-neutral-900 disabled:opacity-40 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100";
  const secondaryButton =
    "inline-flex items-center gap-1.5 rounded-md border border-neutral-300 bg-white px-3 py-1 text-xs font-medium text-neutral-800 hover:bg-neutral-50 disabled:opacity-40 dark:border-neutral-700 dark:bg-neutral-800 dark:text-neutral-100 dark:hover:bg-neutral-700";
  const primaryButton =
    "inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-3 py-1 text-xs font-medium text-white hover:bg-accent-700 disabled:cursor-not-allowed disabled:opacity-40";

  const projectName = (path: string) =>
    path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;

  return (
    <main className="@container flex min-h-0 min-w-0 flex-1 flex-col overflow-y-auto">
      {/* Header */}
      <header
        data-tauri-drag-region
        className="sticky top-0 z-10 flex min-h-[52px] shrink-0 flex-wrap items-center justify-between gap-3 border-b border-neutral-200/80 bg-neutral-50/80 px-6 py-2 backdrop-blur-md dark:border-neutral-800 dark:bg-neutral-950/80"
      >
        {renaming ? (
          <div className="flex min-w-0 flex-1 items-center gap-1.5">
            <input
              type="text"
              autoFocus
              value={renameDraft}
              disabled={headerBusy}
              aria-label="Slate name"
              ref={renameInputRef}
              onChange={(e) => setRenameDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  void handleRenameSubmit();
                } else if (e.key === "Escape") {
                  setRenaming(false);
                  setRenameDraft(slate.name);
                }
              }}
              className="w-64 max-w-full rounded-md border border-accent-500 bg-white px-2.5 py-1 text-[13px] font-semibold focus:outline-none dark:bg-neutral-900"
            />
            <button
              type="button"
              disabled={headerBusy}
              onClick={() => void handleRenameSubmit()}
              className={primaryButton}
            >
              <Check className="h-3.5 w-3.5" />
              Save
            </button>
            <button
              type="button"
              disabled={headerBusy}
              onClick={() => {
                setRenaming(false);
                setRenameDraft(slate.name);
              }}
              className={secondaryButton}
            >
              Cancel
            </button>
          </div>
        ) : (
          <div className="group/title flex min-w-0 items-baseline gap-2.5">
            <h1 className="truncate text-[15px] font-semibold">{slate.name}</h1>
            <span className="shrink-0 text-[13px] text-neutral-500 dark:text-neutral-400">
              {slate.skills.length}{" "}
              {slate.skills.length === 1 ? "skill" : "skills"} ·{" "}
              {projects.length}{" "}
              {projects.length === 1 ? "project" : "projects"}
            </span>
            <button
              type="button"
              title="Rename Slate"
              aria-label="Rename Slate"
              onClick={() => {
                setRenameDraft(slate.name);
                setRenaming(true);
                setConfirmDelete(false);
              }}
              className="self-center rounded p-1 text-neutral-500 opacity-0 transition-opacity group-hover/title:opacity-100 hover:bg-neutral-200/70 hover:text-neutral-800 focus-visible:opacity-100 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
            >
              <Pencil className="h-3.5 w-3.5" />
            </button>
          </div>
        )}

        <div className="flex items-center gap-1.5">
          {confirmDelete ? (
            <div className="flex items-center gap-1.5 rounded-md border border-red-300 bg-red-50 px-2.5 py-1 text-xs dark:border-red-800 dark:bg-red-950/60">
              <span className="font-medium text-red-800 dark:text-red-200">
                Delete this slate?
              </span>
              <button
                type="button"
                disabled={headerBusy}
                onClick={() => void handleDeleteSlate()}
                className="rounded bg-red-600 px-2 py-0.5 font-medium text-white hover:bg-red-700 disabled:opacity-50"
              >
                Delete
              </button>
              <button
                type="button"
                autoFocus
                disabled={headerBusy}
                onClick={() => setConfirmDelete(false)}
                className="rounded px-1.5 py-0.5 text-red-800 hover:bg-red-100 dark:text-red-200 dark:hover:bg-red-900/50"
              >
                Cancel
              </button>
            </div>
          ) : (
            <>
              <button
                type="button"
                onClick={() => setShowEditSkills(true)}
                className={secondaryButton}
              >
                <ListChecks className="h-3.5 w-3.5" />
                Edit Skills…
              </button>
              <button
                type="button"
                disabled={headerBusy}
                onClick={() => setConfirmDelete(true)}
                title="Delete Slate"
                aria-label="Delete Slate"
                className="rounded-md p-1.5 text-neutral-500 hover:bg-red-50 hover:text-red-600 disabled:opacity-50 dark:text-neutral-400 dark:hover:bg-red-950/40 dark:hover:text-red-400"
              >
                <Trash2 className="h-4 w-4" />
              </button>
            </>
          )}
        </div>
      </header>

      <div className="mx-auto grid w-full max-w-5xl gap-6 px-6 py-5 @3xl:grid-cols-[minmax(0,1fr)_320px]">
        {/* Error banner */}
        {errorMsg && (
          <div className="flex items-start justify-between gap-2 rounded-xl border border-red-300 bg-red-50 px-3.5 py-2.5 text-xs text-red-800 @3xl:col-span-2 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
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

        {/* Left column: Skills */}
        <section className="min-w-0 space-y-2">
          <div className={`px-3 ${sectionLabel}`}>Skills</div>

          {/* Skills in this slate */}
          {slate.skills.length === 0 ? (
            <div className="rounded-xl border border-dashed border-neutral-300 p-6 text-center text-xs text-neutral-500 dark:border-neutral-700 dark:text-neutral-400">
              No skills in this slate yet.{" "}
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
              {slateGroups.map((group) => {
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
                          const resolved = skillByStorePath.get(entry);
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
                                          icon: <FolderOpen className="h-3.5 w-3.5" />,
                                          onSelect: () => void revealPath(resolved.path),
                                        },
                                        {
                                          kind: "item" as const,
                                          key: "copy",
                                          label: "Copy Path",
                                          icon: <Copy className="h-3.5 w-3.5" />,
                                          onSelect: () => void copyPath(resolved.path),
                                        },
                                        { kind: "separator" as const, key: "s1" },
                                      ]
                                    : []),
                                  {
                                    kind: "item",
                                    key: "remove",
                                    label: "Remove from Slate",
                                    icon: <X className="h-3.5 w-3.5" />,
                                    destructive: true,
                                    disabled: skillBusy !== null,
                                    onSelect: () => void handleRemoveSkill(entry),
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
                                title="Remove from Slate"
                                aria-label={`Remove ${entry} from Slate`}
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

          {slate.skills.length > 0 && (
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

        {/* Right column: Linked projects */}
        <section className="min-w-0 space-y-2">
          <div className="flex items-center justify-between px-3">
            <span className={sectionLabel}>Linked projects</span>
            <button
              type="button"
              onClick={() => void loadProjects()}
              disabled={loadingProjects}
              title="Refresh project statuses"
              aria-label="Refresh project statuses"
              className="-my-1 rounded p-1 text-neutral-500 hover:bg-neutral-200/70 hover:text-neutral-900 disabled:opacity-40 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
            >
              <RefreshCw
                className={`h-3 w-3 ${loadingProjects ? "animate-spin" : ""}`}
              />
            </button>
          </div>

          {/* Pending project bind */}
          {pendingProjectPath && (
            <div className={`${card} space-y-3.5 p-3.5`}>
              <div className="flex items-center gap-2.5">
                <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-accent-100 text-accent-700 dark:bg-accent-600/25 dark:text-accent-200">
                  <Folder className="h-4 w-4" />
                </div>
                <div className="min-w-0 flex-1">
                  <div className="truncate text-[13px] font-semibold">
                    {projectName(pendingProjectPath)}
                  </div>
                  <div
                    className="truncate text-[11px] text-neutral-500 dark:text-neutral-400"
                    title={pendingProjectPath}
                  >
                    {pendingProjectPath}
                  </div>
                </div>
                <button
                  type="button"
                  disabled={bindingProject}
                  onClick={() => void handlePickProjectFolder()}
                  className="shrink-0 whitespace-nowrap rounded-md px-2 py-1 text-xs font-medium text-accent-700 hover:bg-accent-100 disabled:opacity-40 dark:text-accent-300 dark:hover:bg-neutral-800"
                >
                  Change
                </button>
              </div>
              <div>
                <div className="mb-2 text-[11px] font-medium text-neutral-500 dark:text-neutral-400">
                  Sync to these agents
                </div>
                <AgentSelector
                  value={pendingAgents}
                  onChange={setPendingAgents}
                  disabled={bindingProject}
                />
              </div>
              <div className="flex items-center justify-end gap-2">
                <button
                  type="button"
                  disabled={bindingProject}
                  onClick={() => setPendingProjectPath(null)}
                  className={secondaryButton}
                >
                  Cancel
                </button>
                <button
                  type="button"
                  disabled={bindingProject || pendingAgents.length === 0}
                  onClick={() => void handleBindProject()}
                  className={primaryButton}
                >
                  {bindingProject && (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  )}
                  Link Project
                </button>
              </div>
            </div>
          )}

          {/* Project list */}
          {loadingProjects && projects.length === 0 ? (
            <div className="flex items-center justify-center gap-2 py-6 text-xs text-neutral-500 dark:text-neutral-400">
              <Loader2 className="h-4 w-4 animate-spin" />
              <span>Loading linked projects...</span>
            </div>
          ) : projects.length === 0 ? (
            !pendingProjectPath && (
              <div className="rounded-xl border border-dashed border-neutral-300 p-5 text-center text-xs text-neutral-500 dark:border-neutral-700 dark:text-neutral-400">
                Link a project folder to sync this slate into it.
              </div>
            )
          ) : (
            <div
              className={`${card} divide-y divide-neutral-100 dark:divide-neutral-800`}
            >
              {projects.map((project) => {
                const isEditing = editingProjectId === project.id;
                const isConfirmingUnbind = confirmUnbindId === project.id;
                const syncDisabled =
                  !cliReady || project.status === "missingDir";
                const syncTooltip = !cliReady
                  ? "Install the global skills CLI first to enable sync."
                  : project.status === "missingDir"
                    ? "Project directory is missing on disk."
                    : "Preview and sync skills to this project";

                return (
                  <div
                    key={project.id}
                    onContextMenu={(e) => {
                      setContextTarget(`project:${project.id}`);
                      contextMenu.open([
                        {
                          kind: "item",
                          key: "sync",
                          label: "Sync",
                          icon: <RefreshCw className="h-3.5 w-3.5" />,
                          disabled: syncDisabled,
                          onSelect: () => setSyncingProject(project),
                        },
                        {
                          kind: "item",
                          key: "agents",
                          label: "Edit Target Agents",
                          icon: <Settings2 className="h-3.5 w-3.5" />,
                          onSelect: () => startEditAgents(project),
                        },
                        { kind: "separator", key: "s1" },
                        {
                          kind: "item",
                          key: "reveal",
                          label: REVEAL_LABEL,
                          icon: <FolderOpen className="h-3.5 w-3.5" />,
                          disabled: project.status === "missingDir",
                          onSelect: () => void revealPath(project.projectPath),
                        },
                        {
                          kind: "item",
                          key: "copy",
                          label: "Copy Path",
                          icon: <Copy className="h-3.5 w-3.5" />,
                          onSelect: () => void copyPath(project.projectPath),
                        },
                        {
                          kind: "item",
                          key: "relocate",
                          label: "Change Folder…",
                          icon: <Folder className="h-3.5 w-3.5" />,
                          onSelect: () => void handleRelocateProject(project),
                        },
                        { kind: "separator", key: "s2" },
                        {
                          kind: "item",
                          key: "unlink",
                          label: "Unlink Project…",
                          icon: <Unlink className="h-3.5 w-3.5" />,
                          destructive: true,
                          onSelect: () => {
                            setEditingProjectId(null);
                            setConfirmUnbindId(project.id);
                          },
                        },
                      ])(e);
                    }}
                    className={`space-y-2 px-3.5 py-3 ${
                      contextTarget === `project:${project.id}`
                        ? "bg-accent-100/70 dark:bg-neutral-800"
                        : ""
                    }`}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span
                        className="truncate text-[13px] font-medium"
                        title={project.projectPath}
                      >
                        {projectName(project.projectPath)}
                      </span>
                      {renderStatusBadge(project)}
                    </div>
                    <div
                      className="-mt-1.5 truncate text-xs text-neutral-500 dark:text-neutral-400"
                      title={project.projectPath}
                    >
                      {project.projectPath}
                    </div>

                    {project.status === "missingDir" ? (
                      <p className="text-xs text-red-600 dark:text-red-400">
                        This folder was moved or deleted. Locate it to keep syncing.
                      </p>
                    ) : (
                      project.error && (
                        <p className="text-xs text-red-600 dark:text-red-400">
                          {project.error}
                        </p>
                      )
                    )}

                    <div className="flex items-center justify-between gap-2">
                      <span className="min-w-0 truncate text-xs text-neutral-600 dark:text-neutral-300">
                        {project.agents.join(" · ")}
                      </span>
                      {isConfirmingUnbind ? (
                        <div key="confirm-unlink" className="flex shrink-0 items-center gap-1 text-xs">
                          <button
                            type="button"
                            disabled={unbindingId === project.id}
                            onClick={() => void handleUnbindProject(project.id)}
                            className="rounded bg-red-600 px-2 py-0.5 font-medium text-white hover:bg-red-700 disabled:opacity-50"
                          >
                            Unlink
                          </button>
                          <button
                            type="button"
                            autoFocus
                            disabled={unbindingId === project.id}
                            onClick={() => setConfirmUnbindId(null)}
                            className="rounded px-1.5 py-0.5 text-neutral-600 hover:bg-neutral-100 dark:text-neutral-300 dark:hover:bg-neutral-800"
                          >
                            Cancel
                          </button>
                        </div>
                      ) : (
                        <div key="actions" className="flex shrink-0 items-center gap-0.5">
                          <button
                            type="button"
                            onClick={() =>
                              isEditing
                                ? setEditingProjectId(null)
                                : startEditAgents(project)
                            }
                            title="Edit target agents"
                            aria-label="Edit target agents"
                            className={iconButton}
                          >
                            <Settings2 className="h-3.5 w-3.5" />
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              setConfirmUnbindId(project.id);
                              setEditingProjectId(null);
                            }}
                            title="Unlink project"
                            aria-label="Unlink project"
                            className={iconButton}
                          >
                            <Unlink className="h-3.5 w-3.5" />
                          </button>
                          {project.status === "missingDir" ? (
                          <button
                            type="button"
                            disabled={relocatingId === project.id}
                            onClick={() => void handleRelocateProject(project)}
                            className={`ml-1 ${primaryButton}`}
                          >
                            {relocatingId === project.id && (
                              <Loader2 className="h-3.5 w-3.5 animate-spin" />
                            )}
                            Locate Folder…
                          </button>
                          ) : (
                          <button
                            type="button"
                            disabled={syncDisabled}
                            title={syncTooltip}
                            onClick={() => setSyncingProject(project)}
                            className={`ml-1 ${
                              project.status === "upToDate" ? secondaryButton : primaryButton
                            }`}
                          >
                            Sync
                          </button>
                          )}
                        </div>
                      )}
                    </div>

                    {/* Inline agent editor */}
                    {isEditing && (
                      <div className="space-y-2.5 border-t border-neutral-100 pt-2.5 dark:border-neutral-800">
                        <AgentSelector
                          value={editingAgents}
                          onChange={setEditingAgents}
                          disabled={savingAgents}
                        />
                        <div className="flex items-center justify-end gap-2">
                          <button
                            type="button"
                            disabled={savingAgents}
                            onClick={() => setEditingProjectId(null)}
                            className={secondaryButton}
                          >
                            Cancel
                          </button>
                          <button
                            type="button"
                            disabled={savingAgents || editingAgents.length === 0}
                            onClick={() => void handleSaveAgents(project.id)}
                            className={primaryButton}
                          >
                            {savingAgents && (
                              <Loader2 className="h-3 w-3 animate-spin" />
                            )}
                            Save Agents
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}

          <button
            type="button"
            onClick={() => void handlePickProjectFolder()}
            className="inline-flex items-center gap-1 rounded-md px-3 py-1 text-xs font-medium text-accent-700 hover:bg-neutral-200/60 dark:text-accent-300 dark:hover:bg-neutral-800"
          >
            <Plus className="h-3.5 w-3.5" />
            Link Project…
          </button>
          {!cliReady && (
            <p className="px-3 text-xs text-amber-700 dark:text-amber-400">
              Install the skills CLI in Settings to enable sync.
            </p>
          )}
        </section>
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
          slateName={slate.name}
          store={store}
          current={slate.skills}
          onCancel={() => setShowEditSkills(false)}
          onSave={handleSaveSkills}
        />
      )}

      {/* Sync Preview Modal */}
      {syncingProject && (
        <SyncPreviewModal
          target={{ kind: "project", binding: syncingProject }}
          onClose={() => setSyncingProject(null)}
          onSynced={() => {
            void loadProjects();
          }}
        />
      )}
    </main>
  );
}
