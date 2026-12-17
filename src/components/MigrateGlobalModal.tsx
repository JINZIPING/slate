import { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronRight,
  Loader2,
  X,
} from "lucide-react";
import {
  api,
  formatError,
  type ImportChoice,
  type MigrateGlobalSkillItem,
  type MigrateGlobalSkillsResult,
  type SyncStepOutcome,
  type UnmanagedGlobalSkill,
} from "../api/client";
import { AgentSelector } from "./AgentSelector";

interface MigrateGlobalModalProps {
  skills: UnmanagedGlobalSkill[];
  groups: string[];
  /** Add to Global and install, or only copy into the Store. */
  addToGlobal: boolean;
  defaultAgents: string[];
  onClose: () => void;
  /** Runs after success and after a failure, which may have copied some skills. */
  onCompleted: () => Promise<void>;
}

const NEW_GROUP_SENTINEL = "__new__";

const count = (n: number) => `${n} ${n === 1 ? "skill" : "skills"}`;

export function MigrateGlobalModal({
  skills,
  groups,
  addToGlobal,
  defaultAgents,
  onClose,
  onCompleted,
}: MigrateGlobalModalProps) {
  const [selectedAgents, setSelectedAgents] = useState<string[]>(defaultAgents);
  const [editingAgents, setEditingAgents] = useState(false);
  const [groupSelect, setGroupSelect] = useState<string>("");
  const [newGroupName, setNewGroupName] = useState("");
  const [conflictChoice, setConflictChoice] = useState<ImportChoice>(
    !addToGlobal && skills.some((s) => s.differsFromStore) ? "replace" : "skip",
  );

  const [executing, setExecuting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [result, setResult] = useState<MigrateGlobalSkillsResult | null>(null);
  const [expandedOutcomes, setExpandedOutcomes] = useState<
    Record<number, boolean>
  >({});

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !executing) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [executing, onClose]);

  const differing = skills.filter(
    (s) => s.existingStorePath !== null && s.differsFromStore,
  );
  const newCount = skills.filter((s) => s.existingStorePath === null).length;
  const newGroupInvalid =
    newCount > 0 &&
    groupSelect === NEW_GROUP_SENTINEL &&
    newGroupName.trim().length === 0;
  const canSubmit =
    skills.length > 0 &&
    !executing &&
    !newGroupInvalid &&
    !(addToGlobal && selectedAgents.length === 0);

  const resolveTargetGroup = (): string | null => {
    if (groupSelect === "") return null;
    if (groupSelect === NEW_GROUP_SENTINEL) {
      return newGroupName.trim() || null;
    }
    return groupSelect;
  };

  const handleSubmit = async () => {
    if (!canSubmit) return;
    setExecuting(true);
    setErrorMsg(null);
    setResult(null);
    setExpandedOutcomes({});

    const items: MigrateGlobalSkillItem[] = skills.map((s) => ({
      sourcePath: s.realPath,
      existingStorePath: s.existingStorePath,
    }));

    try {
      const res = await api.globalMigrateSkills(
        items,
        resolveTargetGroup(),
        conflictChoice,
        addToGlobal,
        addToGlobal ? selectedAgents : null,
      );
      setResult(res);
      try {
        await onCompleted();
      } catch (refreshErr) {
        setErrorMsg(formatError(refreshErr));
      }
    } catch (err) {
      setErrorMsg(formatError(err));
      await onCompleted().catch(() => {});
    } finally {
      setExecuting(false);
    }
  };

  const hasOutcomeDetails = (outcome: SyncStepOutcome) =>
    Boolean(outcome.error || outcome.stderr.trim() || outcome.stdout.trim());

  const toggleOutcomeDetails = (idx: number) => {
    setExpandedOutcomes((prev) => ({ ...prev, [idx]: !prev[idx] }));
  };

  const what = skills.length === 1 ? `"${skills[0].name}"` : count(skills.length);
  const title = addToGlobal ? `Add ${what} to Global` : `Copy ${what} to Store`;
  const agentsText = selectedAgents.join(", ");
  const copiedCount = result?.migrated.filter((m) => m.copied).length ?? 0;
  const failed = result?.syncOutcomes.filter((o) => !o.success) ?? [];

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-[1px]"
      onClick={() => {
        if (!executing) onClose();
      }}
    >
      <div
        className="flex max-h-[85vh] w-full max-w-lg flex-col overflow-hidden rounded-xl border border-neutral-200 bg-white shadow-2xl dark:border-neutral-800 dark:bg-neutral-900"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <header className="flex items-center justify-between gap-3 border-b border-neutral-200 px-5 py-3.5 dark:border-neutral-800">
          <h2 className="min-w-0 truncate text-sm font-semibold">
            {title}
          </h2>
          <button
            type="button"
            disabled={executing}
            onClick={onClose}
            aria-label="Close"
            className="rounded-md p-1 text-neutral-400 hover:bg-neutral-100 hover:text-neutral-700 disabled:opacity-40 dark:hover:bg-neutral-800 dark:hover:text-neutral-200"
          >
            <X className="h-4 w-4" />
          </button>
        </header>

        {/* Body */}
        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4">
          {errorMsg && (
            <div className="flex items-start gap-2 rounded-lg border border-red-300 bg-red-50 px-3 py-2.5 text-xs text-red-800 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
              <div className="min-w-0 flex-1 whitespace-pre-wrap break-words">
                {errorMsg}
              </div>
            </div>
          )}

          {result ? (
            <div className="space-y-3 text-xs">
              <div className="flex items-start gap-2 text-[13px]">
                {failed.length === 0 ? (
                  <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-emerald-600 dark:text-emerald-400" />
                ) : (
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-600 dark:text-amber-400" />
                )}
                <p>
                  {!addToGlobal
                    ? `Copied ${count(copiedCount)} to your Store.`
                    : failed.length === 0
                      ? `Added ${count(result.migrated.length)} to Global and installed for ${agentsText}.`
                      : `Added ${count(result.migrated.length)} to Global, but ${failed.length} couldn't be installed. Use Sync to try again.`}
                </p>
              </div>

              {failed.length > 0 && (
                <div className="divide-y divide-neutral-200 overflow-hidden rounded-lg border border-neutral-200 dark:divide-neutral-800 dark:border-neutral-800">
                  {failed.map((outcome, idx) => {
                    const expandable = hasOutcomeDetails(outcome);
                    const expanded = Boolean(expandedOutcomes[idx]);
                    return (
                      <div key={`${outcome.skillName}-${idx}`}>
                        <button
                          type="button"
                          disabled={!expandable}
                          aria-expanded={expanded}
                          onClick={() => toggleOutcomeDetails(idx)}
                          className="flex w-full items-center gap-2 px-3 py-2 text-left hover:bg-neutral-50 dark:hover:bg-neutral-800/60"
                        >
                          <ChevronRight
                            aria-hidden="true"
                            className={`h-3.5 w-3.5 shrink-0 text-neutral-500 transition-transform duration-150 ${
                              expanded ? "rotate-90" : ""
                            }`}
                          />
                          <span className="shrink-0 font-medium">
                            {outcome.skillName}
                          </span>
                          <span className="min-w-0 truncate text-red-700 dark:text-red-300">
                            {outcome.error}
                          </span>
                        </button>
                        {expanded && (
                          <pre className="max-h-40 overflow-auto border-t border-neutral-100 bg-neutral-50 px-3.5 py-2 font-mono text-[11px] whitespace-pre-wrap break-words text-neutral-600 dark:border-neutral-800 dark:bg-neutral-950/60 dark:text-neutral-400">
                            {[outcome.error, outcome.stderr, outcome.stdout]
                              .map((t) => t?.trim())
                              .filter(Boolean)
                              .join("\n")}
                          </pre>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          ) : (
            <div className="space-y-4 text-xs">
              {skills.length > 1 && (
                <p className="max-h-24 overflow-y-auto leading-relaxed text-neutral-600 dark:text-neutral-400">
                  {skills.map((s) => s.name).join(", ")}
                </p>
              )}

              {addToGlobal && (
                <div className="space-y-2">
                  <p className="text-[13px]">
                    {newCount > 0 && `Copies ${count(newCount)} to your Store. `}
                    Installs for{" "}
                    <span className="font-medium">{agentsText || "no agents"}</span>
                    .{" "}
                    {!editingAgents && (
                      <button
                        type="button"
                        aria-label="Change agents"
                        disabled={executing}
                        onClick={() => setEditingAgents(true)}
                        className="font-medium text-accent-700 hover:underline disabled:opacity-40 dark:text-accent-300"
                      >
                        Change
                      </button>
                    )}
                  </p>
                  {editingAgents && (
                    <>
                      <AgentSelector
                        value={selectedAgents}
                        onChange={setSelectedAgents}
                        disabled={executing}
                      />
                      <p className="text-neutral-500 dark:text-neutral-400">
                        {selectedAgents.length === 0
                          ? "Select at least one agent."
                          : "Applies to every skill in Global."}
                      </p>
                    </>
                  )}
                </div>
              )}

              {newCount > 0 && (
                <div className="flex flex-wrap items-center gap-2">
                  <label htmlFor="migrate-group" className="font-medium">
                    Store group
                  </label>
                  <select
                    id="migrate-group"
                    value={groupSelect}
                    disabled={executing}
                    onChange={(e) => setGroupSelect(e.target.value)}
                    className="rounded-md border border-neutral-300 bg-white px-2.5 py-1.5 text-xs focus:border-accent-500 focus:outline-none dark:border-neutral-700 dark:bg-neutral-950"
                  >
                    <option value="">Ungrouped</option>
                    {groups.map((g) => (
                      <option key={g} value={g}>
                        {g}
                      </option>
                    ))}
                    <option value={NEW_GROUP_SENTINEL}>New group…</option>
                  </select>
                  {groupSelect === NEW_GROUP_SENTINEL && (
                    <input
                      type="text"
                      autoFocus
                      value={newGroupName}
                      disabled={executing}
                      onChange={(e) => setNewGroupName(e.target.value)}
                      placeholder="New group name"
                      aria-label="New group name"
                      className="min-w-[160px] flex-1 rounded-md border border-neutral-300 bg-white px-2.5 py-1.5 text-xs focus:border-accent-500 focus:outline-none dark:border-neutral-700 dark:bg-neutral-950"
                    />
                  )}
                </div>
              )}

              {differing.length > 0 &&
                (addToGlobal ? (
                  <fieldset
                    disabled={executing}
                    className="space-y-2 rounded-lg border border-amber-300 bg-amber-50/80 p-3 text-amber-950 dark:border-amber-800 dark:bg-amber-950/40 dark:text-amber-100"
                  >
                    <p>
                      <span className="font-medium">
                        {differing.map((s) => s.name).join(", ")}
                      </span>{" "}
                      {differing.length === 1 ? "differs" : "differ"} from your
                      Store. Which version do you want to keep? The other goes
                      to Trash.
                    </p>
                    {(
                      [
                        ["skip", "Store version"],
                        ["replace", "Installed version"],
                      ] as const
                    ).map(([value, label]) => (
                      <label
                        key={value}
                        className="flex cursor-pointer items-center gap-1.5"
                      >
                        <input
                          type="radio"
                          name="migrate-conflict-choice"
                          value={value}
                          checked={conflictChoice === value}
                          onChange={() => setConflictChoice(value)}
                        />
                        {label}
                        {value === "replace" && (
                          <span className="opacity-75">
                            (slates using it will have changes to sync)
                          </span>
                        )}
                      </label>
                    ))}
                  </fieldset>
                ) : (
                  <p className="text-[13px]">
                    Replaces the different version in your Store, which goes to
                    Trash. Slates using it will have changes to sync.
                  </p>
                ))}
            </div>
          )}
        </div>

        {/* Footer */}
        <footer className="flex items-center justify-end gap-2 border-t border-neutral-200 px-5 py-3 dark:border-neutral-800">
          {result ? (
            <button
              type="button"
              disabled={executing}
              onClick={onClose}
              className="rounded-md bg-accent-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-50"
            >
              Done
            </button>
          ) : (
            <>
              <button
                type="button"
                disabled={executing}
                onClick={onClose}
                className="rounded-md border border-neutral-300 px-3 py-1.5 text-xs font-medium text-neutral-700 hover:bg-neutral-100 disabled:opacity-50 dark:border-neutral-700 dark:text-neutral-300 dark:hover:bg-neutral-800"
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={!canSubmit}
                onClick={() => void handleSubmit()}
                className="inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-accent-700 disabled:cursor-not-allowed disabled:opacity-40"
              >
                {executing && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                {executing
                  ? addToGlobal
                    ? "Adding…"
                    : "Copying…"
                  : addToGlobal
                    ? "Add to Global"
                    : "Copy to Store"}
              </button>
            </>
          )}
        </footer>
      </div>
    </div>
  );
}
