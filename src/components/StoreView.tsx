import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  Code2,
  Download,
  Eye,
  FileText,
  FolderOpen,
  FolderInput,
  FolderPlus,
  Globe,
  Loader2,
  Pencil,
  Save,
  Search,
  Trash2,
  X,
} from "lucide-react";
import {
  api,
  formatError,
  type FileNode,
  type GlobalSlate,
  type Skill,
  type Slate,
  type StoreSnapshot,
} from "../api/client";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { JumpMenu, useContextMenu, type JumpMenuEntry } from "./JumpMenu";
import { MarkdownPreview } from "./MarkdownPreview";

interface StoreViewProps {
  store: StoreSnapshot | null;
  /** All slates, for the "Add to Slate" menu. */
  slates: Slate[];
  /** Built-in Global slate, always shown at the top of "Add to Slate". */
  globalSlate: GlobalSlate;
  onRefreshStore: () => Promise<void>;
  onOpenImport: () => void;
  onDirtyChange?: (dirty: boolean) => void;
  /** Skill to select when the view opens. */
  initialSkillPath?: string | null;
}

const LIST_WIDTH_KEY = "slate.storeListWidth";
const LIST_WIDTH_DEFAULT = 260;
const LIST_WIDTH_MIN = 200;
const LIST_WIDTH_MAX = 480;

function clampListWidth(width: number): number {
  return Math.min(LIST_WIDTH_MAX, Math.max(LIST_WIDTH_MIN, Math.round(width)));
}

function readListWidth(): number {
  const stored = Number(window.localStorage.getItem(LIST_WIDTH_KEY));
  return Number.isFinite(stored) && stored > 0
    ? clampListWidth(stored)
    : LIST_WIDTH_DEFAULT;
}

type PendingNavigation =
  | { kind: "skill"; storePath: string }
  | { kind: "file"; relPath: string };

function isMarkdownPath(relPath: string): boolean {
  const lower = relPath.toLowerCase();
  return lower.endsWith(".md") || lower.endsWith(".markdown");
}

function findFirstFile(nodes: FileNode[]): string | null {
  for (const node of nodes) {
    if (!node.isDir) return node.relPath;
    if (node.children) {
      const nested = findFirstFile(node.children);
      if (nested) return nested;
    }
  }
  return null;
}

function hasFileInTree(nodes: FileNode[], target: string): boolean {
  for (const node of nodes) {
    if (!node.isDir && node.relPath === target) return true;
    if (node.children && hasFileInTree(node.children, target)) return true;
  }
  return false;
}

/** Every file in the tree, depth-first, as relative paths. */
function flattenFiles(nodes: FileNode[]): string[] {
  const out: string[] = [];
  for (const node of nodes) {
    if (!node.isDir) out.push(node.relPath);
    if (node.children) out.push(...flattenFiles(node.children));
  }
  return out;
}

const REVEAL_LABEL = navigator.userAgent.includes("Windows")
  ? "Show in Explorer"
  : "Reveal in Finder";

export function StoreView({
  store,
  slates,
  globalSlate,
  onRefreshStore,
  onOpenImport,
  onDirtyChange,
  initialSkillPath = null,
}: StoreViewProps) {
  // Left column UI state
  const [listError, setListError] = useState<string | null>(null);
  // Groups start collapsed; only the ones opened here (or holding the selection) show their skills.
  const [expandedGroups, setExpandedGroups] = useState<
    Record<string, boolean>
  >({});

  // New group inline form
  const [creatingGroup, setCreatingGroup] = useState(false);
  const [newGroupName, setNewGroupName] = useState("");
  const [groupBusy, setGroupBusy] = useState(false);

  // Rename group inline state
  const [renamingGroup, setRenamingGroup] = useState<string | null>(null);
  const [renameGroupDraft, setRenameGroupDraft] = useState("");

  // Confirm trash state (group name or skill storePath)
  const [confirmTrashPath, setConfirmTrashPath] = useState<string | null>(null);
  const [trashingPath, setTrashingPath] = useState<string | null>(null);

  // Move skill inline selector
  const [movingSkillPath, setMovingSkillPath] = useState<string | null>(null);
  const [movingBusy, setMovingBusy] = useState(false);

  // Selected skill & file state
  const [selectedSkillPath, setSelectedSkillPath] = useState<string | null>(
    initialSkillPath,
  );
  const pendingRemapPathRef = useRef<string | null>(null);
  const [fileTree, setFileTree] = useState<FileNode[]>([]);
  const [loadingTree, setLoadingTree] = useState(false);
  const [treeError, setTreeError] = useState<string | null>(null);
  const treeRequestIdRef = useRef(0);

  const [selectedRelPath, setSelectedRelPath] = useState<string | null>(null);
  const [fileContent, setFileContent] = useState("");
  const [draftContent, setDraftContent] = useState("");
  const [loadingFile, setLoadingFile] = useState(false);
  const [fileError, setFileError] = useState<string | null>(null);
  const [viewMode, setViewMode] = useState<"preview" | "edit">("preview");
  const fileRequestIdRef = useRef(0);

  const [saving, setSaving] = useState(false);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const statusTimerRef = useRef<number | null>(null);
  // Store path of the row or group whose right-click menu is open
  const [contextTarget, setContextTarget] = useState<string | null>(null);
  const contextMenu = useContextMenu();
  useEffect(() => {
    if (!contextMenu.isOpen) setContextTarget(null);
  }, [contextMenu.isOpen]);

  // Dirty-state navigation guard
  const [pendingNav, setPendingNav] = useState<PendingNavigation | null>(null);

  // Resizable skill list column
  const [listWidth, setListWidth] = useState(readListWidth);
  const listDragRef = useRef<{ startX: number; startWidth: number } | null>(
    null,
  );

  useEffect(() => {
    window.localStorage.setItem(LIST_WIDTH_KEY, String(listWidth));
  }, [listWidth]);

  // Skill list search
  const [query, setQuery] = useState("");
  const trimmedQuery = query.trim().toLowerCase();

  const namedGroups = useMemo(() => {
    if (!store) return [];
    return store.groups
      .map((g) => g.name)
      .filter((name): name is string => name !== null);
  }, [store]);

  // Groups narrowed by the search query; empty groups are hidden while searching.
  const visibleGroups = useMemo(() => {
    if (!store) return [];
    if (!trimmedQuery) return store.groups;
    return store.groups
      .map((group) => ({
        ...group,
        skills: group.skills.filter(({ skill }) =>
          [skill.displayName, skill.directoryName, skill.description ?? ""]
            .join("\n")
            .toLowerCase()
            .includes(trimmedQuery),
        ),
      }))
      .filter((group) => group.skills.length > 0);
  }, [store, trimmedQuery]);

  const selectedSkill: Skill | null = useMemo(() => {
    if (!store || !selectedSkillPath) return null;
    return store.skills.find((s) => s.storePath === selectedSkillPath) ?? null;
  }, [store, selectedSkillPath]);

  const isDirty =
    selectedSkill !== null &&
    selectedRelPath !== null &&
    !loadingFile &&
    draftContent !== fileContent;

  const files = useMemo(() => flattenFiles(fileTree), [fileTree]);

  // Top-level files first, then one group per folder, for the pop-up menu.
  const fileMenuGroups = useMemo(() => {
    const groups = new Map<string, string[]>();
    for (const relPath of files) {
      const slash = relPath.lastIndexOf("/");
      const dir = slash > 0 ? relPath.slice(0, slash) : "";
      groups.set(dir, [...(groups.get(dir) ?? []), relPath]);
    }
    return [...groups.entries()];
  }, [files]);

  const canPreview =
    selectedRelPath !== null && isMarkdownPath(selectedRelPath);

  // Report dirty state up to parent and reset on unmount
  useEffect(() => {
    onDirtyChange?.(isDirty);
  }, [isDirty, onDirtyChange]);

  useEffect(() => {
    return () => {
      onDirtyChange?.(false);
    };
  }, [onDirtyChange]);

  // Clear pending navigation guard once edits are no longer dirty
  useEffect(() => {
    if (!isDirty) {
      setPendingNav(null);
    }
  }, [isDirty]);

  // Clear selection if skill disappeared from store (unless remapping across rename/move)
  useEffect(() => {
    if (selectedSkill && pendingRemapPathRef.current === selectedSkillPath) {
      pendingRemapPathRef.current = null;
      return;
    }
    if (
      store &&
      selectedSkillPath &&
      !selectedSkill &&
      pendingRemapPathRef.current !== selectedSkillPath
    ) {
      setSelectedSkillPath(null);
      setFileTree([]);
      setSelectedRelPath(null);
      setFileContent("");
      setDraftContent("");
      setPendingNav(null);
    }
  }, [store, selectedSkillPath, selectedSkill]);

  // Load file tree when selectedSkillPath changes
  useEffect(() => {
    const reqId = ++treeRequestIdRef.current;

    if (!selectedSkillPath) {
      setFileTree([]);
      setSelectedRelPath(null);
      setTreeError(null);
      setLoadingTree(false);
      return;
    }

    setLoadingTree(true);
    setTreeError(null);

    api
      .skillFileTree(selectedSkillPath)
      .then((nodes) => {
        if (reqId !== treeRequestIdRef.current) return;
        setFileTree(nodes);
        const defaultFile = hasFileInTree(nodes, "SKILL.md")
          ? "SKILL.md"
          : findFirstFile(nodes);
        setSelectedRelPath(defaultFile);
        if (defaultFile) {
          setViewMode(
            defaultFile === "SKILL.md" || isMarkdownPath(defaultFile)
              ? "preview"
              : "edit",
          );
        }
      })
      .catch((err) => {
        if (reqId !== treeRequestIdRef.current) return;
        setFileTree([]);
        setSelectedRelPath(null);
        setTreeError(formatError(err));
      })
      .finally(() => {
        if (reqId === treeRequestIdRef.current) {
          setLoadingTree(false);
        }
      });
  }, [selectedSkillPath]);

  // Load file contents when selectedSkillPath or selectedRelPath changes
  useEffect(() => {
    const reqId = ++fileRequestIdRef.current;

    if (!selectedSkillPath || !selectedRelPath) {
      setFileContent("");
      setDraftContent("");
      setFileError(null);
      setLoadingFile(false);
      return;
    }

    setLoadingFile(true);
    setFileError(null);
    setStatusMessage(null);

    api
      .skillReadFile(selectedSkillPath, selectedRelPath)
      .then((text) => {
        if (reqId !== fileRequestIdRef.current) return;
        setFileContent(text);
        setDraftContent(text);
      })
      .catch((err) => {
        if (reqId !== fileRequestIdRef.current) return;
        setFileContent("");
        setDraftContent("");
        setFileError(formatError(err));
      })
      .finally(() => {
        if (reqId === fileRequestIdRef.current) {
          setLoadingFile(false);
        }
      });
  }, [selectedSkillPath, selectedRelPath]);

  // The Store was rescanned: quietly re-read the open skill, which may have changed on disk.
  // Anything the user does meanwhile (switching files, typing, saving) wins over the result.
  const openFileRef = useRef({ selectedSkill, selectedRelPath, isDirty, saving });
  openFileRef.current = { selectedSkill, selectedRelPath, isDirty, saving };
  useEffect(() => {
    const { selectedSkill: skill, selectedRelPath: relPath } = openFileRef.current;
    if (!skill || !relPath) return;
    const treeReqId = treeRequestIdRef.current;
    const fileReqId = fileRequestIdRef.current;
    let stale = false;
    const superseded = () =>
      stale ||
      treeReqId !== treeRequestIdRef.current ||
      fileReqId !== fileRequestIdRef.current ||
      openFileRef.current.isDirty ||
      openFileRef.current.saving;

    void (async () => {
      try {
        const nodes = await api.skillFileTree(skill.storePath);
        if (superseded()) return;
        setFileTree(nodes);
        if (!hasFileInTree(nodes, relPath)) {
          setSelectedRelPath(
            hasFileInTree(nodes, "SKILL.md") ? "SKILL.md" : findFirstFile(nodes),
          );
          return;
        }
        const text = await api.skillReadFile(skill.storePath, relPath);
        if (superseded()) return;
        setFileContent(text);
        setDraftContent(text);
        setFileError(null);
      } catch {
        // Keep what is shown; opening the file again reports the error.
      }
    })();
    return () => {
      stale = true;
    };
  }, [store]);

  // Cleanup request IDs on unmount
  useEffect(() => {
    return () => {
      treeRequestIdRef.current += 1;
      fileRequestIdRef.current += 1;
    };
  }, []);

  const applyNavigation = useCallback((nav: PendingNavigation) => {
    setPendingNav(null);
    setStatusMessage(null);
    if (nav.kind === "skill") {
      setSelectedSkillPath(nav.storePath);
      setSelectedRelPath(null);
      setFileContent("");
      setDraftContent("");
    } else {
      setSelectedRelPath(nav.relPath);
      setViewMode(isMarkdownPath(nav.relPath) ? "preview" : "edit");
    }
  }, []);

  const requestSelectSkill = (storePath: string) => {
    if (storePath === selectedSkillPath) return;
    if (isDirty) {
      setPendingNav({ kind: "skill", storePath });
      return;
    }
    applyNavigation({ kind: "skill", storePath });
  };

  const requestSelectFile = (relPath: string) => {
    if (relPath === selectedRelPath) return;
    if (isDirty) {
      setPendingNav({ kind: "file", relPath });
      return;
    }
    applyNavigation({ kind: "file", relPath });
  };

  const handleSave = useCallback(async (): Promise<boolean> => {
    if (!selectedSkillPath || !selectedRelPath || !isDirty || saving) {
      return false;
    }
    setSaving(true);
    setStatusMessage(null);
    try {
      await api.skillWriteFile(selectedSkillPath, selectedRelPath, draftContent);
      setFileContent(draftContent);
      setStatusMessage(`Saved ${selectedRelPath}`);
      await onRefreshStore();
      return true;
    } catch (err) {
      setStatusMessage(`Save failed: ${formatError(err)}`);
      return false;
    } finally {
      setSaving(false);
    }
  }, [draftContent, isDirty, onRefreshStore, saving, selectedRelPath, selectedSkillPath]);

  // Cmd/Ctrl+S shortcut
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
        if (selectedSkillPath && selectedRelPath && isDirty) {
          e.preventDefault();
          void handleSave();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [handleSave, isDirty, selectedRelPath, selectedSkillPath]);

  const handleSaveAndContinue = async () => {
    if (!pendingNav) return;
    const navTarget = pendingNav;
    if (!isDirty) {
      applyNavigation(navTarget);
      return;
    }
    const ok = await handleSave();
    if (ok) {
      applyNavigation(navTarget);
    }
  };

  const handleDiscardAndContinue = () => {
    if (!pendingNav) return;
    const navTarget = pendingNav;
    setDraftContent(fileContent);
    applyNavigation(navTarget);
  };

  // Group actions
  const handleCreateGroup = async () => {
    const trimmed = newGroupName.trim();
    if (!trimmed) {
      setListError("Group name cannot be empty.");
      return;
    }
    setGroupBusy(true);
    setListError(null);
    try {
      await api.storeCreateGroup(trimmed);
      setNewGroupName("");
      setCreatingGroup(false);
      await onRefreshStore();
    } catch (err) {
      setListError(formatError(err));
    } finally {
      setGroupBusy(false);
    }
  };

  const handleRenameGroup = async (oldName: string) => {
    const trimmed = renameGroupDraft.trim();
    if (!trimmed) {
      setListError("Group name cannot be empty.");
      return;
    }
    if (trimmed === oldName) {
      setRenamingGroup(null);
      return;
    }
    if (
      isDirty &&
      selectedSkillPath &&
      selectedSkillPath.startsWith(`${oldName}/`)
    ) {
      setListError(
        "Save or discard unsaved changes before moving or renaming this skill.",
      );
      return;
    }
    setGroupBusy(true);
    setListError(null);
    try {
      const renamed = await api.storeRenameGroup(oldName, trimmed);
      setRenamingGroup(null);
      if (selectedSkillPath && selectedSkillPath.startsWith(`${oldName}/`)) {
        const suffix = selectedSkillPath.slice(oldName.length + 1);
        const nextPath = `${renamed}/${suffix}`;
        pendingRemapPathRef.current = nextPath;
        setSelectedSkillPath(nextPath);
      }
      await onRefreshStore();
    } catch (err) {
      setListError(formatError(err));
    } finally {
      pendingRemapPathRef.current = null;
      setGroupBusy(false);
    }
  };

  const handleTrashItem = async (entryStorePath: string, isGroup: boolean) => {
    setTrashingPath(entryStorePath);
    setListError(null);
    try {
      await api.storeTrashItem(entryStorePath);
      setConfirmTrashPath(null);
      if (
        selectedSkillPath &&
        (selectedSkillPath === entryStorePath ||
          (isGroup && selectedSkillPath.startsWith(`${entryStorePath}/`)))
      ) {
        setSelectedSkillPath(null);
        setSelectedRelPath(null);
        setFileContent("");
        setDraftContent("");
        setPendingNav(null);
      }
      await onRefreshStore();
    } catch (err) {
      setListError(formatError(err));
    } finally {
      setTrashingPath(null);
    }
  };

  const handleMoveSkill = async (
    skillStorePath: string,
    targetGroupValue: string,
  ) => {
    if (isDirty && selectedSkillPath === skillStorePath) {
      setListError(
        "Save or discard unsaved changes before moving or renaming this skill.",
      );
      return;
    }
    const targetGroup = targetGroupValue === "" ? null : targetGroupValue;
    setMovingBusy(true);
    setListError(null);
    try {
      const newPath = await api.storeMoveSkill(skillStorePath, targetGroup);
      setMovingSkillPath(null);
      if (selectedSkillPath === skillStorePath) {
        pendingRemapPathRef.current = newPath;
        setSelectedSkillPath(newPath);
      }
      await onRefreshStore();
    } catch (err) {
      setListError(formatError(err));
    } finally {
      pendingRemapPathRef.current = null;
      setMovingBusy(false);
    }
  };

  /** Show a short-lived message in the detail header. */
  const showStatus = useCallback((message: string) => {
    if (statusTimerRef.current !== null) {
      window.clearTimeout(statusTimerRef.current);
    }
    setStatusMessage(message);
    statusTimerRef.current = window.setTimeout(() => {
      setStatusMessage(null);
      statusTimerRef.current = null;
    }, 2500);
  }, []);

  useEffect(() => {
    return () => {
      if (statusTimerRef.current !== null) {
        window.clearTimeout(statusTimerRef.current);
      }
    };
  }, []);

  // Keep the selected skill visible in the list, wherever it was picked from.
  useEffect(() => {
    if (!selectedSkillPath) return;
    const slash = selectedSkillPath.lastIndexOf("/");
    const groupKey = slash > 0 ? selectedSkillPath.slice(0, slash) : "__root";
    setExpandedGroups((prev) =>
      prev[groupKey] ? prev : { ...prev, [groupKey]: true },
    );
    window.requestAnimationFrame(() => {
      document
        .querySelector(`[data-skill-path="${CSS.escape(selectedSkillPath)}"]`)
        ?.scrollIntoView({ block: "nearest" });
    });
  }, [selectedSkillPath]);

  const absolutePath = (skill: Skill, relPath?: string | null) => {
    if (!relPath) return skill.path;
    const sep = skill.path.includes("\\") ? "\\" : "/";
    return `${skill.path}${sep}${relPath.split("/").join(sep)}`;
  };

  const copyPath = async (path: string) => {
    try {
      await navigator.clipboard.writeText(path);
      showStatus("Path copied");
    } catch {
      showStatus("Couldn't copy the path");
    }
  };

  const revealPath = async (path: string) => {
    try {
      await revealItemInDir(path);
    } catch (err) {
      showStatus(`Couldn't reveal: ${formatError(err)}`);
    }
  };

  const toggleGroup = (key: string) => {
    setExpandedGroups((prev) => ({ ...prev, [key]: !prev[key] }));
  };


  // ---- Path bar menus: each segment lists its siblings ----
  const selectedGroupName =
    selectedSkill && selectedSkill.storePath.includes("/")
      ? selectedSkill.storePath.slice(
          0,
          selectedSkill.storePath.lastIndexOf("/"),
        )
      : null;

  const groupSkills =
    store?.groups.find((g) => g.name === selectedGroupName)?.skills ?? [];

  const groupMenu: JumpMenuEntry[] = (store?.groups ?? []).map(
    (group): JumpMenuEntry => {
      const name = group.name ?? "Ungrouped";
      const first = group.skills[0]?.skill.storePath;
      return {
        kind: "item",
        key: group.name ?? "__root",
        label: name,
        detail: group.skills.length,
        checked: group.name === selectedGroupName,
        disabled: !first,
        onSelect: () => {
          if (first && group.name !== selectedGroupName) {
            requestSelectSkill(first);
          }
        },
      };
    },
  );

  const skillMenu: JumpMenuEntry[] = groupSkills.map(
    ({ skill }): JumpMenuEntry => ({
      kind: "item",
      key: skill.storePath,
      label: skill.displayName,
      checked: skill.storePath === selectedSkillPath,
      onSelect: () => requestSelectSkill(skill.storePath),
    }),
  );

  const fileMenu: JumpMenuEntry[] = loadingTree
    ? [
        {
          kind: "item",
          key: "loading",
          label: "Loading files…",
          disabled: true,
          onSelect: () => {},
        },
      ]
    : files.length === 0
      ? [
          {
            kind: "item",
            key: "none",
            label: "No files",
            disabled: true,
            onSelect: () => {},
          },
        ]
      : fileMenuGroups.flatMap(([dir, paths]): JumpMenuEntry[] => [
          ...(dir
            ? [{ kind: "header" as const, key: `dir:${dir}`, label: `${dir}/` }]
            : []),
          ...paths.map(
            (relPath): JumpMenuEntry => ({
              kind: "item",
              key: relPath,
              label: dir ? relPath.slice(dir.length + 1) : relPath,
              checked: relPath === selectedRelPath,
              onSelect: () => requestSelectFile(relPath),
            }),
          ),
        ]);

  // ---- Right-click menus in the list ----
  const storeItemPath = (relPath: string) => {
    const dir = store?.storeDir ?? "";
    const sep = dir.includes("\\") ? "\\" : "/";
    return `${dir}${sep}${relPath.split("/").join(sep)}`;
  };

  // Checked slates already hold the skill; choosing one toggles it.
  const toggleInGlobal = async (skill: Skill) => {
    const inGlobal = globalSlate.skills.some(
      (s) => s.toLowerCase() === skill.storePath.toLowerCase(),
    );
    setListError(null);
    try {
      if (inGlobal) {
        await api.globalRemoveSkill(skill.storePath);
      } else {
        await api.globalAddSkills([skill.storePath]);
      }
      await onRefreshStore();
      showStatus(
        inGlobal
          ? "Removed from Global"
          : "Added to Global. Sync to install it.",
      );
    } catch (err) {
      setListError(formatError(err));
    }
  };

  const toggleInSlate = async (skill: Skill, slate: Slate) => {
    const inSlate = slate.skills.some(
      (s) => s.toLowerCase() === skill.storePath.toLowerCase(),
    );
    setListError(null);
    try {
      if (inSlate) {
        await api.slatesRemoveSkill(slate.name, skill.storePath);
      } else {
        await api.slatesAddSkills(slate.name, [skill.storePath]);
      }
      await onRefreshStore();
      showStatus(
        inSlate
          ? `Removed from ${slate.name}`
          : `Added to ${slate.name}`,
      );
    } catch (err) {
      setListError(formatError(err));
    }
  };

  const skillContextMenu = (skill: Skill): JumpMenuEntry[] => [
    { kind: "header" as const, key: "slates", label: "Add to Slate" },
    {
      kind: "item" as const,
      key: "builtin:global",
      label: "Global",
      icon: <Globe className="h-3.5 w-3.5" />,
      checked: globalSlate.skills.some(
        (s) => s.toLowerCase() === skill.storePath.toLowerCase(),
      ),
      onSelect: () => void toggleInGlobal(skill),
    },
    ...slates.map((slate) => ({
      kind: "item" as const,
      key: `slate:${slate.name}`,
      label: slate.name,
      checked: slate.skills.some(
        (s) => s.toLowerCase() === skill.storePath.toLowerCase(),
      ),
      onSelect: () => void toggleInSlate(skill, slate),
    })),
    { kind: "separator" as const, key: "s0" },
    {
      kind: "item",
      key: "reveal",
      label: REVEAL_LABEL,
      icon: <FolderOpen className="h-3.5 w-3.5" />,
      onSelect: () => void revealPath(absolutePath(skill)),
    },
    {
      kind: "item",
      key: "copy",
      label: "Copy Path",
      icon: <Copy className="h-3.5 w-3.5" />,
      onSelect: () => void copyPath(absolutePath(skill)),
    },
    { kind: "separator", key: "s1" },
    {
      kind: "item",
      key: "move",
      label: "Move to Group…",
      icon: <FolderInput className="h-3.5 w-3.5" />,
      onSelect: () => {
        setConfirmTrashPath(null);
        setMovingSkillPath(skill.storePath);
      },
    },
    { kind: "separator", key: "s2" },
    {
      kind: "item",
      key: "trash",
      label: "Move to Trash…",
      icon: <Trash2 className="h-3.5 w-3.5" />,
      destructive: true,
      onSelect: () => {
        setMovingSkillPath(null);
        setConfirmTrashPath(skill.storePath);
      },
    },
  ];

  const startNewGroup = () => {
    setCreatingGroup(true);
    setNewGroupName("");
    setListError(null);
  };

  const groupContextMenu = (groupName: string | null): JumpMenuEntry[] => [
    {
      kind: "item",
      key: "new",
      label: "New Group…",
      icon: <FolderPlus className="h-3.5 w-3.5" />,
      onSelect: startNewGroup,
    },
    ...(groupName !== null
      ? [
          {
            kind: "item" as const,
            key: "rename",
            label: "Rename Group…",
            icon: <Pencil className="h-3.5 w-3.5" />,
            onSelect: () => {
              setConfirmTrashPath(null);
              setRenameGroupDraft(groupName);
              setRenamingGroup(groupName);
            },
          },
        ]
      : []),
    {
      kind: "item",
      key: "reveal",
      label: REVEAL_LABEL,
      icon: <FolderOpen className="h-3.5 w-3.5" />,
      onSelect: () =>
        void revealPath(
          groupName !== null ? storeItemPath(groupName) : (store?.storeDir ?? ""),
        ),
    },
    ...(groupName !== null
      ? [
          { kind: "separator" as const, key: "s1" },
          {
            kind: "item" as const,
            key: "trash",
            label: "Move to Trash…",
            icon: <Trash2 className="h-3.5 w-3.5" />,
            destructive: true,
            onSelect: () => {
              setRenamingGroup(null);
              setConfirmTrashPath(groupName);
            },
          },
        ]
      : []),
  ];

  const listContextMenu: JumpMenuEntry[] = [
    {
      kind: "item",
      key: "import",
      label: "Import Skills…",
      icon: <Download className="h-3.5 w-3.5" />,
      onSelect: onOpenImport,
    },
    {
      kind: "item",
      key: "new",
      label: "New Group…",
      icon: <FolderPlus className="h-3.5 w-3.5" />,
      onSelect: startNewGroup,
    },
  ];

  return (
    <div className="flex min-h-0 min-w-0 flex-1 bg-white dark:bg-neutral-950">
      {/* Left column: Store Groups & Skills */}
      <div
        style={{ width: listWidth }}
        className="relative flex shrink-0 flex-col border-r border-neutral-200 dark:border-neutral-800"
      >
        {/* Drag handle to resize the list column; double-click resets it */}
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize skill list"
          aria-valuemin={LIST_WIDTH_MIN}
          aria-valuemax={LIST_WIDTH_MAX}
          aria-valuenow={listWidth}
          tabIndex={0}
          onPointerDown={(e) => {
            e.preventDefault();
            e.currentTarget.setPointerCapture(e.pointerId);
            listDragRef.current = { startX: e.clientX, startWidth: listWidth };
          }}
          onPointerMove={(e) => {
            const drag = listDragRef.current;
            if (!drag) return;
            setListWidth(clampListWidth(drag.startWidth + e.clientX - drag.startX));
          }}
          onPointerUp={() => {
            listDragRef.current = null;
          }}
          onPointerCancel={() => {
            listDragRef.current = null;
          }}
          onDoubleClick={() => setListWidth(LIST_WIDTH_DEFAULT)}
          onKeyDown={(e) => {
            if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
              e.preventDefault();
              const step = e.key === "ArrowLeft" ? -16 : 16;
              setListWidth((w) => clampListWidth(w + step));
            }
          }}
          className="absolute inset-y-0 left-full -ml-px z-10 w-1.5 cursor-col-resize outline-none transition-colors hover:bg-accent-500/30 focus-visible:bg-accent-500/40 active:bg-accent-500/40"
        />
        {/* Toolbar */}
        <div
          data-tauri-drag-region
          className="flex h-[52px] shrink-0 items-center justify-between gap-2 border-b border-neutral-100 px-4 dark:border-neutral-900"
        >
          <div className="pointer-events-none flex items-baseline gap-2">
            <span className="text-[15px] font-semibold">Store</span>
            <span className="text-xs text-neutral-500 dark:text-neutral-400">
              {store?.skills.length ?? 0} skills
            </span>
          </div>
          <div className="flex items-center gap-0.5">
            <button
              type="button"
              onClick={onOpenImport}
              title="Import skills"
              aria-label="Import skills"
              className="rounded-md p-1.5 text-neutral-600 hover:bg-neutral-100 hover:text-neutral-900 dark:text-neutral-300 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
            >
              <Download className="h-4 w-4" />
            </button>
            <button
              type="button"
              onClick={() => {
                setCreatingGroup((v) => !v);
                setNewGroupName("");
                setListError(null);
              }}
              title="New group"
              aria-label="New group"
              className={`rounded-md p-1.5 hover:bg-neutral-100 hover:text-neutral-900 dark:hover:bg-neutral-800 dark:hover:text-neutral-100 ${
                creatingGroup
                  ? "bg-neutral-100 text-neutral-900 dark:bg-neutral-800 dark:text-neutral-100"
                  : "text-neutral-600 dark:text-neutral-300"
              }`}
            >
              <FolderPlus className="h-4 w-4" />
            </button>
          </div>
        </div>

        {/* Search */}
        <div className="px-3 pt-2.5 pb-1.5">
          <label className="flex h-7 items-center gap-1.5 rounded-md bg-neutral-100 px-2 text-neutral-500 focus-within:ring-2 focus-within:ring-accent-500/40 dark:bg-neutral-900 dark:text-neutral-400">
            <Search className="h-3.5 w-3.5 shrink-0" />
            <input
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") setQuery("");
              }}
              placeholder={`Search ${store?.skills.length ?? 0} skills`}
              aria-label="Search skills"
              className="min-w-0 flex-1 bg-transparent text-[13px] text-neutral-900 placeholder:text-neutral-500 focus:outline-none dark:text-neutral-100 dark:placeholder:text-neutral-400"
            />
          </label>
        </div>

        {/* Inline New Group Input */}
        {creatingGroup && (
          <div className="border-b border-neutral-200 bg-neutral-50 p-2.5 dark:border-neutral-800 dark:bg-neutral-900/60">
            <div className="flex items-center gap-1.5">
              <input
                type="text"
                autoFocus
                value={newGroupName}
                disabled={groupBusy}
                onChange={(e) => setNewGroupName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void handleCreateGroup();
                  } else if (e.key === "Escape") {
                    setCreatingGroup(false);
                    setNewGroupName("");
                  }
                }}
                placeholder="Group name"
                className="min-w-0 flex-1 rounded border border-accent-500 bg-white px-2 py-1 text-xs focus:outline-none dark:bg-neutral-950"
              />
              <button
                type="button"
                disabled={groupBusy}
                onClick={() => void handleCreateGroup()}
                aria-label="Create group"
                className="rounded bg-accent-600 p-1 text-white hover:bg-accent-700 disabled:opacity-40"
              >
                {groupBusy ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Check className="h-3.5 w-3.5" />
                )}
              </button>
              <button
                type="button"
                disabled={groupBusy}
                onClick={() => {
                  setCreatingGroup(false);
                  setNewGroupName("");
                }}
                aria-label="Cancel"
                className="rounded border border-neutral-300 p-1 text-neutral-500 hover:bg-neutral-100 dark:border-neutral-700 dark:hover:bg-neutral-800"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        )}

        {/* List error banner */}
        {listError && (
          <div className="flex items-start justify-between gap-2 border-b border-red-200 bg-red-50 px-3 py-2 text-[11px] text-red-800 dark:border-red-900 dark:bg-red-950/60 dark:text-red-200">
            <span className="break-words">{listError}</span>
            <button
              type="button"
              onClick={() => setListError(null)}
              className="rounded p-0.5 hover:bg-red-100 dark:hover:bg-red-900/50"
            >
              <X className="h-3 w-3" />
            </button>
          </div>
        )}

        {/* Status message when no skill detail header is visible */}
        {!selectedSkill && statusMessage && (
          <div className="border-b border-emerald-200 bg-emerald-50 px-3 py-2 text-[11px] text-emerald-800 dark:border-emerald-900 dark:bg-emerald-950/60 dark:text-emerald-200">
            {statusMessage}
          </div>
        )}

        {/* Groups & Skills List */}
        <div
          className="min-h-0 flex-1 overflow-y-auto px-2 pt-1 pb-2.5"
          onContextMenu={contextMenu.open(listContextMenu)}
        >
          {visibleGroups.map((group) => {
            const groupKey = group.name ?? "__root";
            const collapsed =
              !trimmedQuery && !expandedGroups[groupKey];
            const isNamed = group.name !== null;
            const isRenaming = isNamed && renamingGroup === group.name;
            const isConfirmingTrash = isNamed && confirmTrashPath === group.name;

            return (
              <div key={groupKey} className="mb-0.5">
                {/* Group Header */}
                {isRenaming && group.name !== null ? (
                  <div className="mb-1 flex items-center gap-1 px-1">
                    <input
                      type="text"
                      autoFocus
                      value={renameGroupDraft}
                      disabled={groupBusy}
                      onChange={(e) => setRenameGroupDraft(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" && group.name) {
                          e.preventDefault();
                          void handleRenameGroup(group.name);
                        } else if (e.key === "Escape") {
                          setRenamingGroup(null);
                        }
                      }}
                      className="min-w-0 flex-1 rounded border border-accent-500 bg-white px-2 py-0.5 text-xs focus:outline-none dark:bg-neutral-950"
                    />
                    <button
                      type="button"
                      disabled={groupBusy}
                      onClick={() => {
                        if (group.name) void handleRenameGroup(group.name);
                      }}
                      className="rounded bg-accent-600 p-1 text-white hover:bg-accent-700 disabled:opacity-40"
                    >
                      <Check className="h-3 w-3" />
                    </button>
                    <button
                      type="button"
                      disabled={groupBusy}
                      onClick={() => setRenamingGroup(null)}
                      className="rounded border border-neutral-300 p-1 text-neutral-500 hover:bg-neutral-100 dark:border-neutral-700 dark:hover:bg-neutral-800"
                    >
                      <X className="h-3 w-3" />
                    </button>
                  </div>
                ) : (
                  <div
                    onContextMenu={(e) => {
                      setContextTarget(`group:${groupKey}`);
                      contextMenu.open(groupContextMenu(group.name))(e);
                    }}
                    className={`group/hdr mb-0.5 flex items-center gap-1 rounded-md px-1.5 py-0.5 ${
                      contextTarget === `group:${groupKey}`
                        ? "ring-2 ring-accent-500/60"
                        : ""
                    }`}
                  >
                    <button
                      type="button"
                      onClick={() => toggleGroup(groupKey)}
                      aria-expanded={!collapsed}
                      className="flex min-w-0 flex-1 items-center gap-1.5 py-0.5 text-left text-[13px] font-medium text-neutral-700 dark:text-neutral-200"
                    >
                      <ChevronRight
                        aria-hidden="true"
                        className={`h-3.5 w-3.5 shrink-0 text-neutral-500 transition-transform duration-150 dark:text-neutral-400 ${
                          collapsed ? "" : "rotate-90"
                        }`}
                      />
                      <span className="truncate">
                        {group.name ?? "Ungrouped"}
                      </span>
                      <span
                        className={`ml-auto pl-2 text-xs font-normal text-neutral-500 dark:text-neutral-400 ${
                          isNamed
                            ? "group-focus-within/hdr:hidden group-hover/hdr:hidden"
                            : ""
                        }`}
                      >
                        {group.skills.length}
                      </span>
                    </button>

                    {isNamed && group.name !== null && (
                      <div className="hidden shrink-0 items-center gap-0.5 group-focus-within/hdr:flex group-hover/hdr:flex">
                        <button
                          type="button"
                          title="Rename group"
                          onClick={() => {
                            setRenamingGroup(group.name);
                            setRenameGroupDraft(group.name ?? "");
                            setConfirmTrashPath(null);
                          }}
                          className="rounded p-1 text-neutral-400 hover:bg-neutral-200 hover:text-neutral-700 dark:hover:bg-neutral-800 dark:hover:text-neutral-200"
                        >
                          <Pencil className="h-3 w-3" />
                        </button>
                        <button
                          type="button"
                          title="Move group to Trash"
                          onClick={() => {
                            setConfirmTrashPath(group.name);
                            setRenamingGroup(null);
                          }}
                          className="rounded p-1 text-neutral-400 hover:bg-red-100 hover:text-red-600 dark:hover:bg-red-950/60 dark:hover:text-red-400"
                        >
                          <Trash2 className="h-3 w-3" />
                        </button>
                      </div>
                    )}
                  </div>
                )}

                {/* Group Trash Confirmation */}
                {isConfirmingTrash && group.name !== null && (
                  <div className="mb-1.5 flex items-center justify-between gap-2 rounded-md border border-red-300 bg-red-50 px-2 py-1 text-[11px] dark:border-red-800 dark:bg-red-950/60">
                    <span className="font-medium text-red-800 dark:text-red-200">
                      Trash group?
                    </span>
                    <div className="flex items-center gap-1">
                      <button
                        type="button"
                        disabled={trashingPath === group.name}
                        onClick={() => {
                          if (group.name) void handleTrashItem(group.name, true);
                        }}
                        className="rounded bg-red-600 px-1.5 py-0.5 font-medium text-white hover:bg-red-700 disabled:opacity-40"
                      >
                        {trashingPath === group.name ? "..." : "Trash"}
                      </button>
                      <button
                        type="button"
                        autoFocus
                        onClick={() => setConfirmTrashPath(null)}
                        className="rounded border border-red-300 px-1.5 py-0.5 text-red-800 hover:bg-red-100 dark:border-red-700 dark:text-red-200 dark:hover:bg-red-900/50"
                      >
                        Cancel
                      </button>
                    </div>
                  </div>
                )}

                {/* Skills inside group */}
                {!collapsed && (
                  <div className="space-y-px pb-1 pl-3">
                    {group.skills.length === 0 ? (
                      <div className="px-2 py-1 text-xs text-neutral-500 dark:text-neutral-400">
                        Empty group
                      </div>
                    ) : (
                      group.skills.map(({ skill, remainder }) => {
                        const active = selectedSkillPath === skill.storePath;
                        const isMoving = movingSkillPath === skill.storePath;
                        const isConfirmingSkillTrash =
                          confirmTrashPath === skill.storePath;

                        return (
                          <div key={skill.storePath} className="space-y-1">
                            <div
                              data-skill-path={skill.storePath}
                              onContextMenu={(e) => {
                                setContextTarget(skill.storePath);
                                contextMenu.open(skillContextMenu(skill))(e);
                              }}
                              className={`group/row flex scroll-my-2 items-center gap-1 rounded-md pr-1 transition-shadow duration-300 ${
                                contextTarget === skill.storePath
                                  ? "ring-2 ring-accent-500/60"
                                  : ""
                              } ${
                                active
                                  ? "bg-accent-600 text-white"
                                  : "hover:bg-neutral-100 dark:hover:bg-neutral-900"
                              }`}
                            >
                              <button
                                type="button"
                                onClick={() =>
                                  requestSelectSkill(skill.storePath)
                                }
                                className="flex min-w-0 flex-1 items-center gap-2 px-2 py-1.5 text-left"
                              >
                                <div className="min-w-0 flex-1">
                                  <div className="flex items-center gap-1.5">
                                    <span className="truncate text-[13px] font-medium">
                                      {skill.displayName}
                                    </span>
                                    {skill.hasDuplicateName && (
                                      <span
                                        title="Duplicate declared name"
                                        className="shrink-0 rounded bg-amber-100 px-1 text-[10px] font-medium text-amber-800 dark:bg-amber-950/70 dark:text-amber-300"
                                      >
                                        Duplicate
                                      </span>
                                    )}
                                    {skill.isUnreadable && (
                                      <span
                                        title="SKILL.md is unreadable or missing frontmatter"
                                        className="shrink-0 rounded bg-red-100 px-1 text-[10px] font-medium text-red-700 dark:bg-red-950/70 dark:text-red-300"
                                      >
                                        Unreadable
                                      </span>
                                    )}
                                  </div>
                                  {(skill.description || remainder) && (
                                    <div
                                      className={`truncate text-xs ${
                                        active
                                          ? "text-white/75"
                                          : "text-neutral-500 dark:text-neutral-400"
                                      }`}
                                    >
                                      {skill.description ?? remainder}
                                    </div>
                                  )}
                                </div>
                              </button>

                              {/* Skill row actions */}
                              <div className="flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity group-hover/row:opacity-100 focus-within:opacity-100">
                                <button
                                  type="button"
                                  title="Move to group"
                                  aria-label="Move to group"
                                  onClick={() => {
                                    setMovingSkillPath(
                                      isMoving ? null : skill.storePath,
                                    );
                                    setConfirmTrashPath(null);
                                  }}
                                  className={`rounded p-1 ${
                                    active
                                      ? "text-white/80 hover:bg-white/15 hover:text-white"
                                      : "text-neutral-500 hover:bg-neutral-200 hover:text-neutral-800 dark:text-neutral-400 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
                                  }`}
                                >
                                  <FolderInput className="h-3 w-3" />
                                </button>
                                <button
                                  type="button"
                                  title="Move skill to Trash"
                                  aria-label="Move skill to Trash"
                                  onClick={() => {
                                    setConfirmTrashPath(skill.storePath);
                                    setMovingSkillPath(null);
                                  }}
                                  className={`rounded p-1 ${
                                    active
                                      ? "text-white/80 hover:bg-white/15 hover:text-white"
                                      : "text-neutral-500 hover:bg-red-100 hover:text-red-600 dark:text-neutral-400 dark:hover:bg-red-950/60 dark:hover:text-red-400"
                                  }`}
                                >
                                  <Trash2 className="h-3 w-3" />
                                </button>
                              </div>
                            </div>

                            {/* Inline Move to Group selector */}
                            {isMoving && (
                              <div className="flex items-center gap-1.5 rounded-md border border-neutral-200 bg-neutral-50 px-2 py-1.5 text-[11px] dark:border-neutral-800 dark:bg-neutral-900">
                                <span className="shrink-0 text-neutral-500">
                                  Move to:
                                </span>
                                <select
                                  autoFocus
                                  aria-label="Move to group"
                                  disabled={movingBusy}
                                  value={group.name ?? ""}
                                  onChange={(e) => {
                                    const nextVal = e.target.value;
                                    if (nextVal !== (group.name ?? "")) {
                                      void handleMoveSkill(
                                        skill.storePath,
                                        nextVal,
                                      );
                                    }
                                  }}
                                  className="min-w-0 flex-1 rounded border border-neutral-300 bg-white px-1.5 py-0.5 text-[11px] focus:border-accent-500 focus:outline-none dark:border-neutral-700 dark:bg-neutral-950"
                                >
                                  <option value="">Ungrouped</option>
                                  {namedGroups.map((gName) => (
                                    <option key={gName} value={gName}>
                                      {gName}
                                    </option>
                                  ))}
                                </select>
                                <button
                                  type="button"
                                  disabled={movingBusy}
                                  onClick={() => setMovingSkillPath(null)}
                                  className="rounded p-0.5 text-neutral-400 hover:text-neutral-700 dark:hover:text-neutral-200"
                                >
                                  <X className="h-3 w-3" />
                                </button>
                              </div>
                            )}

                            {/* Inline Skill Trash Confirmation */}
                            {isConfirmingSkillTrash && (
                              <div className="flex items-center justify-between gap-2 rounded-md border border-red-300 bg-red-50 px-2 py-1 text-[11px] dark:border-red-800 dark:bg-red-950/60">
                                <span className="font-medium text-red-800 dark:text-red-200">
                                  Move to Trash?
                                </span>
                                <div className="flex items-center gap-1">
                                  <button
                                    type="button"
                                    disabled={trashingPath === skill.storePath}
                                    onClick={() =>
                                      void handleTrashItem(
                                        skill.storePath,
                                        false,
                                      )
                                    }
                                    className="rounded bg-red-600 px-1.5 py-0.5 font-medium text-white hover:bg-red-700 disabled:opacity-40"
                                  >
                                    {trashingPath === skill.storePath
                                      ? "..."
                                      : "Trash"}
                                  </button>
                                  <button
                                    type="button"
                                    autoFocus
                                    onClick={() => setConfirmTrashPath(null)}
                                    className="rounded border border-red-300 px-1.5 py-0.5 text-red-800 hover:bg-red-100 dark:border-red-700 dark:text-red-200 dark:hover:bg-red-900/50"
                                  >
                                    Cancel
                                  </button>
                                </div>
                              </div>
                            )}
                          </div>
                        );
                      })
                    )}
                  </div>
                )}
              </div>
            );
          })}

          {store && store.skills.length > 0 && visibleGroups.length === 0 && (
            <div className="p-3 text-center text-xs text-neutral-500 dark:text-neutral-400">
              No skills match “{query.trim()}”.
            </div>
          )}

          {store && store.skills.length === 0 && (
            <div className="p-3 text-center text-xs text-neutral-500">
              <p>
                No skills found in <code>{store.storeDir}</code>.
              </p>
              <button
                type="button"
                onClick={onOpenImport}
                className="mt-2 inline-flex items-center gap-1 text-accent-600 hover:underline dark:text-accent-400"
              >
                <Download className="h-3 w-3" />
                Import skills
              </button>
            </div>
          )}
        </div>
      </div>

      {/* Right pane: Skill Detail (File Tree + Preview / Edit) */}
      <main className="@container flex min-h-0 min-w-0 flex-1 flex-col">
        {selectedSkill ? (
          <>
            {/* Detail Header */}
            <header
              data-tauri-drag-region
              className="flex h-[52px] shrink-0 items-center justify-between gap-3 border-b border-neutral-100 px-3 dark:border-neutral-900"
            >
              <nav
                aria-label="Path"
                data-tauri-drag-region
                className="flex min-w-0 flex-1 items-center gap-0.5 text-[13px]"
              >
                <div className="hidden min-w-0 shrink-[3] @lg:block">
                  <JumpMenu
                    ariaLabel={`Group: ${selectedGroupName ?? "Ungrouped"}`}
                    title="Skills in this group"
                    entries={groupMenu}
                    buttonClassName="text-neutral-500 hover:text-neutral-900 dark:text-neutral-400 dark:hover:text-neutral-100"
                    label={
                      <span className="truncate">
                        {selectedGroupName ?? "Ungrouped"}
                      </span>
                    }
                  />
                </div>
                <ChevronRight
                  aria-hidden="true"
                  className="hidden h-3.5 w-3.5 shrink-0 text-neutral-400 @lg:block"
                />
                <div className="min-w-[3.5rem] shrink-[2]">
                  <JumpMenu
                    ariaLabel={`Skill: ${selectedSkill.displayName}`}
                    title="Skill actions"
                    entries={skillMenu}
                    label={
                      <h1 className="truncate text-[13px] font-semibold">
                        {selectedSkill.displayName}
                      </h1>
                    }
                  />
                </div>
                <ChevronRight
                  aria-hidden="true"
                  className="h-3.5 w-3.5 shrink-0 text-neutral-400"
                />
                <div className="min-w-[5.5rem] shrink">
                  <JumpMenu
                    ariaLabel={`File: ${selectedRelPath ?? "none"}`}
                    title={
                      files.length > 1
                        ? `Switch file (${files.length} files)`
                        : "File actions"
                    }
                    entries={fileMenu}
                    label={
                      <>
                        <FileText className="h-3.5 w-3.5 shrink-0 text-neutral-500 dark:text-neutral-400" />
                        <span className="truncate">
                          {loadingTree
                            ? "Loading…"
                            : (selectedRelPath ?? "No file")}
                        </span>
                        <ChevronDown className="h-3 w-3 shrink-0 text-neutral-500 dark:text-neutral-400" />
                      </>
                    }
                  />
                </div>
                {isDirty && (
                  <span
                    role="status"
                    title="Unsaved changes"
                    aria-label="Unsaved changes"
                    className="ml-1 h-2 w-2 shrink-0 rounded-full bg-amber-500"
                  />
                )}
              </nav>

              <div className="flex shrink-0 items-center gap-2">
                {statusMessage && (
                  <span
                    role="status"
                    className="max-w-[14rem] truncate text-xs text-neutral-500 dark:text-neutral-400"
                    title={statusMessage}
                  >
                    {statusMessage}
                  </span>
                )}

                {/* Preview / Edit Toggle */}
                {selectedRelPath && (
                  <div className="inline-flex rounded-lg bg-neutral-100 p-0.5 dark:bg-neutral-900">
                    <button
                      type="button"
                      disabled={!canPreview}
                      title={
                        canPreview
                          ? "Preview Markdown"
                          : "Preview is available for Markdown files"
                      }
                      aria-label="Preview"
                      onClick={() => setViewMode("preview")}
                      className={`inline-flex items-center gap-1 rounded-md px-2.5 py-1 text-xs font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-40 ${
                        viewMode === "preview" && canPreview
                          ? "bg-white text-neutral-900 shadow-sm shadow-neutral-900/10 dark:bg-neutral-700 dark:text-neutral-100"
                          : "text-neutral-600 hover:text-neutral-900 dark:text-neutral-400 dark:hover:text-neutral-100"
                      }`}
                    >
                      <Eye className="h-3.5 w-3.5" />
                      <span className="hidden @xl:inline">Preview</span>
                    </button>
                    <button
                      type="button"
                      aria-label="Edit"
                      onClick={() => setViewMode("edit")}
                      className={`inline-flex items-center gap-1 rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                        viewMode === "edit" || !canPreview
                          ? "bg-white text-neutral-900 shadow-sm shadow-neutral-900/10 dark:bg-neutral-700 dark:text-neutral-100"
                          : "text-neutral-600 hover:text-neutral-900 dark:text-neutral-400 dark:hover:text-neutral-100"
                      }`}
                    >
                      <Code2 className="h-3.5 w-3.5" />
                      <span className="hidden @xl:inline">Edit</span>
                    </button>
                  </div>
                )}

                {(isDirty || saving) && (
                <button
                  type="button"
                  onClick={() => void handleSave()}
                  disabled={saving}
                  title="Save (Cmd/Ctrl+S)"
                  className="inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-40"
                >
                  {saving ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Save className="h-3.5 w-3.5" />
                  )}
                  {saving ? "Saving..." : "Save"}
                </button>
                )}
              </div>
            </header>

            {/* Dirty-state Guard Banner */}
            {pendingNav && (
              <div className="flex flex-wrap items-center justify-between gap-2 border-b border-amber-300 bg-amber-50 px-4 py-2 text-xs text-amber-950 dark:border-amber-800 dark:bg-amber-950/60 dark:text-amber-100">
                <div className="flex items-center gap-2 font-medium">
                  <AlertTriangle className="h-4 w-4 shrink-0 text-amber-600 dark:text-amber-400" />
                  <span>
                    You have unsaved changes in{" "}
                    <code>{selectedRelPath}</code>.
                  </span>
                </div>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    disabled={saving}
                    onClick={() => void handleSaveAndContinue()}
                    className="rounded-md bg-accent-600 px-2.5 py-1 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-40"
                  >
                    {saving ? "Saving..." : "Save & Continue"}
                  </button>
                  <button
                    type="button"
                    disabled={saving}
                    onClick={handleDiscardAndContinue}
                    className="rounded-md border border-red-300 bg-white px-2.5 py-1 text-xs font-medium text-red-700 hover:bg-red-50 disabled:opacity-40 dark:border-red-800 dark:bg-neutral-900 dark:text-red-300 dark:hover:bg-red-950/60"
                  >
                    Discard
                  </button>
                  <button
                    type="button"
                    disabled={saving}
                    onClick={() => setPendingNav(null)}
                    className="rounded-md border border-neutral-300 bg-white px-2.5 py-1 text-xs font-medium text-neutral-700 hover:bg-neutral-100 disabled:opacity-40 dark:border-neutral-700 dark:bg-neutral-900 dark:text-neutral-300 dark:hover:bg-neutral-800"
                  >
                    Cancel
                  </button>
                </div>
              </div>
            )}

            {/* Editor / Preview Area */}
            <div className="flex min-h-0 min-w-0 flex-1 flex-col">
              {loadingTree ? (
                <div className="flex flex-1 items-center justify-center gap-2 text-xs text-neutral-500 dark:text-neutral-400">
                  <Loader2 className="h-4 w-4 animate-spin" />
                  <span>Loading files...</span>
                </div>
              ) : treeError ? (
                <div className="flex flex-1 items-center justify-center p-6">
                  <div className="flex max-w-md items-start gap-2 rounded-lg border border-red-300 bg-red-50 p-3.5 text-xs text-red-800 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
                    <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
                    <span className="break-words">{treeError}</span>
                  </div>
                </div>
              ) : files.length === 0 ? (
                <div className="flex flex-1 items-center justify-center text-xs text-neutral-500 dark:text-neutral-400">
                  This skill has no files.
                </div>
              ) : loadingFile ? (
                <div className="flex flex-1 items-center justify-center gap-2 text-xs text-neutral-500">
                  <Loader2 className="h-4 w-4 animate-spin" />
                  <span>Loading file...</span>
                </div>
              ) : fileError ? (
                <div className="flex flex-1 items-center justify-center p-6">
                  <div className="flex max-w-md items-start gap-2 rounded-lg border border-red-300 bg-red-50 p-3.5 text-xs text-red-800 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
                    <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
                    <span className="break-words">{fileError}</span>
                  </div>
                </div>
              ) : !selectedRelPath ? (
                <div className="flex flex-1 items-center justify-center text-xs text-neutral-500 dark:text-neutral-400">
                  Select a file to view or edit.
                </div>
              ) : viewMode === "preview" && canPreview ? (
                <div className="min-h-0 flex-1 overflow-y-auto">
                  <MarkdownPreview content={draftContent} />
                </div>
              ) : (
                <textarea
                  value={draftContent}
                  onChange={(e) => setDraftContent(e.target.value)}
                  spellCheck={false}
                  className="min-h-0 flex-1 resize-none bg-transparent p-4 font-mono text-sm leading-relaxed focus:outline-none"
                />
              )}
            </div>
          </>
        ) : (
          <>
            <div data-tauri-drag-region className="h-[52px] shrink-0" />
            <div className="flex flex-1 flex-col items-center justify-center gap-3 pb-[52px] text-center">
              <div className="flex h-12 w-12 items-center justify-center rounded-2xl bg-neutral-100 text-neutral-400 dark:bg-neutral-800/70 dark:text-neutral-500">
                <FileText className="h-6 w-6" strokeWidth={1.5} />
              </div>
              <div>
                <div className="text-sm font-medium text-neutral-700 dark:text-neutral-200">
                  No skill selected
                </div>
                <div className="mt-0.5 text-xs text-neutral-500 dark:text-neutral-400">
                  {store && store.skills.length > 0
                    ? "Pick one from the list to read or edit it."
                    : "Import skills to get started."}
                </div>
              </div>
            </div>
          </>
        )}
      </main>

      {contextMenu.element}
    </div>
  );
}
