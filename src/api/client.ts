import { invoke } from "@tauri-apps/api/core";

export type CliReadiness = "ready" | "missingSkills" | "missingNode";

export interface EnvStatus {
  readiness: CliReadiness;
  skillsVersion: string | null;
  nodeVersion: string | null;
  npmVersion: string | null;
  gitVersion: string | null;
}

export interface CommandOutput {
  status: number;
  stdout: string;
  stderr: string;
}

export interface Skill {
  path: string;
  storePath: string;
  directoryName: string;
  declaredName: string | null;
  description: string | null;
  displayName: string;
  isUnreadable: boolean;
  hasDuplicateName: boolean;
}

export interface GroupedSkill {
  skill: Skill;
  remainder: string | null;
}

export interface StoreGroup {
  name: string | null;
  skills: GroupedSkill[];
}

export interface StoreSnapshot {
  storeDir: string;
  exists: boolean;
  skills: Skill[];
  groups: StoreGroup[];
}

export interface FileNode {
  relPath: string;
  name: string;
  isDir: boolean;
  children: FileNode[] | null;
}

export interface Slate {
  name: string;
  skills: string[];
}

export interface GlobalSlate {
  skills: string[];
}

export type ConfigState =
  | { status: "missing" }
  | { status: "loaded"; data: Slate[] }
  | { status: "invalid"; data: string };

export interface CoreError {
  kind:
    | "io"
    | "invalidPath"
    | "validation"
    | "conflict"
    | "notFound"
    | "config"
    | "command";
  message: string;
}

export function formatError(err: unknown): string {
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  if (err && typeof err === "object") {
    const maybe = err as { kind?: unknown; message?: unknown };
    if (typeof maybe.message === "string" && maybe.message.trim().length > 0) {
      return maybe.message;
    }
    try {
      return JSON.stringify(err);
    } catch {
      return String(err);
    }
  }
  return String(err);
}

export type SyncMode = "managed" | "mirror";

export interface SyncedSkillRecord {
  storePath: string;
  declaredName: string;
  contentHash: string;
  agents: string[];
}

export interface ProjectBinding {
  id: string;
  slateKey: string;
  projectPath: string;
  agents: string[];
  syncMode: SyncMode;
  lastSyncedAt: string | null;
  syncedSkills: Record<string, SyncedSkillRecord>;
}

export type ProjectSyncStatus =
  | "upToDate"
  | "outdated"
  | "neverSynced"
  | "missingDir"
  | "invalid";

export interface ProjectSummary {
  id: string;
  slateKey: string;
  projectPath: string;
  agents: string[];
  syncMode: SyncMode;
  lastSyncedAt: string | null;
  syncedSkills: Record<string, SyncedSkillRecord>;
  status: ProjectSyncStatus;
  pendingAdded: number;
  pendingUpdated: number;
  pendingRemoved: number;
  error: string | null;
}

export interface SyncActionItem {
  declaredName: string;
  storePath: string | null;
  absStorePath: string | null;
  contentHash: string | null;
  willReplace?: boolean;
}

export interface SyncPlan {
  projectId: string;
  projectPath: string;
  agents: string[];
  mode: SyncMode;
  added: SyncActionItem[];
  updated: SyncActionItem[];
  removed: string[];
  unchanged: string[];
  external: string[];
}

export interface SyncStepOutcome {
  action: string;
  skillName: string;
  success: boolean;
  stdout: string;
  stderr: string;
  error: string | null;
}

export interface SyncResult {
  projectId: string;
  outcomes: SyncStepOutcome[];
  succeeded: number;
  failed: number;
}

export interface GlobalBinding {
  agents: string[];
  lastSyncedAt: string | null;
  syncedSkills: Record<string, SyncedSkillRecord>;
}

export interface GlobalSummary {
  agents: string[];
  lastSyncedAt: string | null;
  syncedSkills: Record<string, SyncedSkillRecord>;
  status: ProjectSyncStatus;
  pendingAdded: number;
  pendingUpdated: number;
  pendingRemoved: number;
  error: string | null;
}

export interface GlobalSyncPlan {
  agents: string[];
  added: SyncActionItem[];
  updated: SyncActionItem[];
  removed: string[];
  unchanged: string[];
  external: string[];
}

export interface GlobalSyncResult {
  outcomes: SyncStepOutcome[];
  succeeded: number;
  failed: number;
}

export interface GlobalSkillLocation {
  agent: string;
  path: string;
  isSymlink: boolean;
}

export interface UnmanagedGlobalSkill {
  name: string;
  directoryName: string;
  declaredName: string | null;
  description: string | null;
  realPath: string;
  locations: GlobalSkillLocation[];
  isExternalSymlink: boolean;
  existingStorePath: string | null;
  differsFromStore: boolean;
  isUnreadable: boolean;
}

export interface MigrateGlobalSkillItem {
  sourcePath: string;
  existingStorePath: string | null;
}

export interface MigratedSkillItem {
  name: string;
  storePath: string;
  copied: boolean;
  addedToGlobal: boolean;
}

export interface MigrateGlobalSkillsResult {
  migrated: MigratedSkillItem[];
  syncOutcomes: SyncStepOutcome[];
  syncSucceeded: number;
  syncFailed: number;
}

export type ImportSourceKind =
  | { kind: "localPath"; path: string; skillFilter: string | null }
  | { kind: "gitRepo"; url: string; name: string; skillFilter: string | null };

export interface ParsedImportInput {
  source: ImportSourceKind;
  original: string;
}

export type ImportChoice = "replace" | "skip";

export interface ImportItem {
  displayName: string;
  declaredName: string | null;
  sourcePath: string;
  destinationStorePath: string;
  folderName: string;
  isConflict: boolean;
}

export interface ImportPlan {
  items: ImportItem[];
  leftOut: string[];
  conflicts: string[];
  tempDir: string | null;
}

export interface ImportResult {
  imported: string[];
  skipped: string[];
  leftOut: string[];
}

export type BackupChangeKind = "added" | "modified" | "deleted";

export interface BackupChange {
  kind: BackupChangeKind;
  path: string;
}

export interface DiffLine {
  kind: "hunk" | "context" | "added" | "deleted" | "note";
  oldLine: number | null;
  newLine: number | null;
  text: string;
}

export interface BackupFileDiff {
  kind: BackupChangeKind;
  path: string;
  added: number;
  deleted: number;
  lines: DiffLine[];
  omitted: "binary" | "tooLarge" | null;
}

export interface BackupStatus {
  connected: boolean;
  remoteUrl: string | null;
}

export const api = {
  envCheck: () => invoke<EnvStatus>("env_check"),
  envInstallSkills: (latest = false) =>
    invoke<CommandOutput>("env_install_skills", { latest }),

  storeScan: () => invoke<StoreSnapshot>("store_scan"),
  storeCreateGroup: (name: string) =>
    invoke<string>("store_create_group", { name }),
  storeRenameGroup: (oldName: string, newName: string) =>
    invoke<string>("store_rename_group", { oldName, newName }),
  storeMoveSkill: (skillStorePath: string, targetGroup: string | null) =>
    invoke<string>("store_move_skill", { skillStorePath, targetGroup }),
  storeTrashItem: (entryStorePath: string) =>
    invoke<void>("store_trash_item", { entryStorePath }),

  skillFileTree: (skillStorePath: string) =>
    invoke<FileNode[]>("skill_file_tree", { skillStorePath }),
  skillReadFile: (skillStorePath: string, relPath: string) =>
    invoke<string>("skill_read_file", { skillStorePath, relPath }),
  skillWriteFile: (skillStorePath: string, relPath: string, content: string) =>
    invoke<string>("skill_write_file", { skillStorePath, relPath, content }),

  slatesList: () => invoke<ConfigState>("slates_list"),
  slatesCreate: (name?: string) => invoke<Slate>("slates_create", { name }),
  slatesRename: (oldName: string, newName: string) =>
    invoke<Slate>("slates_rename", { oldName, newName }),
  slatesDelete: (name: string) => invoke<void>("slates_delete", { name }),
  slatesAddSkills: (name: string, skills: string[]) =>
    invoke<Slate>("slates_add_skills", { name, skills }),
  slatesRemoveSkill: (name: string, skill: string) =>
    invoke<Slate>("slates_remove_skill", { name, skill }),

  globalGet: () => invoke<GlobalSlate>("global_get"),
  globalAddSkills: (skills: string[]) =>
    invoke<GlobalSlate>("global_add_skills", { skills }),
  globalRemoveSkill: (skill: string) =>
    invoke<GlobalSlate>("global_remove_skill", { skill }),

  projectList: (slateName: string) =>
    invoke<ProjectSummary[]>("project_list", { slateName }),
  projectBind: (
    slateName: string,
    projectPath: string,
    agents: string[],
    syncMode?: SyncMode,
  ) =>
    invoke<ProjectBinding>("project_bind", {
      slateName,
      projectPath,
      agents,
      syncMode: syncMode ?? null,
    }),
  projectUnbind: (projectId: string) =>
    invoke<void>("project_unbind", { projectId }),
  projectRelocate: (projectId: string, projectPath: string) =>
    invoke<ProjectBinding>("project_relocate", { projectId, projectPath }),
  projectUpdateConfig: (
    projectId: string,
    agents?: string[] | null,
    syncMode?: SyncMode | null,
  ) =>
    invoke<ProjectBinding>("project_update_config", {
      projectId,
      agents: agents ?? null,
      syncMode: syncMode ?? null,
    }),
  projectPlanSync: (projectId: string, modeOverride?: SyncMode | null) =>
    invoke<SyncPlan>("project_plan_sync", {
      projectId,
      modeOverride: modeOverride ?? null,
    }),
  projectExecuteSync: (projectId: string, plan: SyncPlan) =>
    invoke<SyncResult>("project_execute_sync", { projectId, plan }),

  globalSummary: () => invoke<GlobalSummary>("global_summary"),
  globalUpdateConfig: (agents: string[]) =>
    invoke<GlobalBinding>("global_update_config", { agents }),
  globalPlanSync: () => invoke<GlobalSyncPlan>("global_plan_sync"),
  globalExecuteSync: (plan: GlobalSyncPlan) =>
    invoke<GlobalSyncResult>("global_execute_sync", { plan }),
  globalUnmanagedList: () =>
    invoke<UnmanagedGlobalSkill[]>("global_unmanaged_list"),
  globalMigrateSkills: (
    items: MigrateGlobalSkillItem[],
    targetGroup: string | null,
    conflictChoice: ImportChoice,
    addToGlobal: boolean,
    agents?: string[] | null,
  ) =>
    invoke<MigrateGlobalSkillsResult>("global_migrate_skills", {
      items,
      targetGroup,
      conflictChoice,
      addToGlobal,
      agents: agents ?? null,
    }),
  globalRemoveUnmanaged: (realPath: string) =>
    invoke<void>("global_remove_unmanaged", { realPath }),

  importParseInput: (raw: string) =>
    invoke<ParsedImportInput>("import_parse_input", { raw }),
  importLocalPlan: (
    sources: string[],
    group?: string | null,
    skillFilter?: string | null,
  ) =>
    invoke<ImportPlan>("import_local_plan", {
      sources,
      group: group ?? null,
      skillFilter: skillFilter ?? null,
    }),
  importLocalExecute: (
    sources: string[],
    group: string | null,
    skillFilter: string | null,
    choice: ImportChoice,
  ) =>
    invoke<ImportResult>("import_local_execute", {
      sources,
      group,
      skillFilter,
      choice,
    }),
  importGitPlan: (rawInput: string, group?: string | null) =>
    invoke<ImportPlan>("import_git_plan", {
      rawInput,
      group: group ?? null,
    }),
  importGitExecute: (
    rawInput: string,
    group: string | null,
    choice: ImportChoice,
  ) =>
    invoke<ImportResult>("import_git_execute", {
      rawInput,
      group,
      choice,
    }),

  backupStatus: () => invoke<BackupStatus>("backup_status"),
  backupConnect: (remote: string) =>
    invoke<string>("backup_connect", { remote }),
  backupChanges: () => invoke<BackupChange[]>("backup_changes"),
  backupDiff: (path: string) =>
    invoke<BackupFileDiff[]>("backup_diff", { path }),
  backupRun: () => invoke<boolean>("backup_run"),
};
