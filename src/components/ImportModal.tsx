import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  FolderOpen,
  GitBranch,
  Loader2,
  X,
} from "lucide-react";
import {
  api,
  formatError,
  type ImportChoice,
  type ImportPlan,
  type ImportResult,
} from "../api/client";

interface ImportModalProps {
  groups: string[];
  onClose: () => void;
  onImported: () => Promise<void>;
}

type ImportMode = "local" | "git";

type PlannedExecution =
  | {
      kind: "local";
      sources: string[];
      targetGroup: string | null;
      skillFilter: string | null;
    }
  | {
      kind: "git";
      rawInput: string;
      targetGroup: string | null;
    };

const NEW_GROUP_SENTINEL = "__new__";

export function ImportModal({
  groups,
  onClose,
  onImported,
}: ImportModalProps) {
  const [mode, setMode] = useState<ImportMode>("local");

  // Local mode state
  const [localSources, setLocalSources] = useState<string[]>([]);

  // Git / npx mode state
  const [rawInput, setRawInput] = useState("");

  // Target group state
  const [groupSelect, setGroupSelect] = useState<string>("");
  const [newGroupName, setNewGroupName] = useState("");

  // Plan / execution state
  const [previewing, setPreviewing] = useState(false);
  const [executing, setExecuting] = useState(false);
  const [plan, setPlan] = useState<ImportPlan | null>(null);
  const [plannedExec, setPlannedExec] = useState<PlannedExecution | null>(null);
  const [choice, setChoice] = useState<ImportChoice>("skip");
  const [result, setResult] = useState<ImportResult | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const busy = previewing || executing;

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, onClose]);

  const clearPreview = () => {
    setPlan(null);
    setPlannedExec(null);
    setErrorMsg(null);
  };

  const resolveTargetGroup = (): { ok: true; value: string | null } | { ok: false; error: string } => {
    if (groupSelect === "") {
      return { ok: true, value: null };
    }
    if (groupSelect === NEW_GROUP_SENTINEL) {
      const trimmed = newGroupName.trim();
      if (!trimmed) {
        return { ok: false, error: "Enter a name for the new group." };
      }
      return { ok: true, value: trimmed };
    }
    return { ok: true, value: groupSelect };
  };

  const handlePickFolders = async () => {
    setErrorMsg(null);
    try {
      const selected = await open({
        directory: true,
        multiple: true,
        title: "Select skill folder(s) to import",
      });
      const picked =
        typeof selected === "string"
          ? [selected]
          : Array.isArray(selected)
            ? selected
            : [];
      if (picked.length > 0) {
        setLocalSources(picked);
        clearPreview();
      }
    } catch (err) {
      setErrorMsg(formatError(err));
    }
  };

  const handleRemoveSource = (path: string) => {
    setLocalSources((prev) => prev.filter((p) => p !== path));
    clearPreview();
  };

  const handlePreview = async () => {
    const target = resolveTargetGroup();
    if (!target.ok) {
      setErrorMsg(target.error);
      return;
    }

    setPreviewing(true);
    setErrorMsg(null);
    setPlan(null);
    setPlannedExec(null);
    setResult(null);

    try {
      if (mode === "local") {
        if (localSources.length === 0) {
          setErrorMsg("Select at least one local folder to import.");
          return;
        }
        const nextPlan = await api.importLocalPlan(
          localSources,
          target.value,
          null,
        );
        setPlan(nextPlan);
        setPlannedExec({
          kind: "local",
          sources: [...localSources],
          targetGroup: target.value,
          skillFilter: null,
        });
      } else {
        const trimmed = rawInput.trim();
        if (!trimmed) {
          setErrorMsg(
            "Enter owner/repo, a Git URL, or an `npx skills add` command.",
          );
          return;
        }
        const parsed = await api.importParseInput(trimmed);
        if (parsed.source.kind === "localPath") {
          const nextPlan = await api.importLocalPlan(
            [parsed.source.path],
            target.value,
            parsed.source.skillFilter,
          );
          setPlan(nextPlan);
          setPlannedExec({
            kind: "local",
            sources: [parsed.source.path],
            targetGroup: target.value,
            skillFilter: parsed.source.skillFilter,
          });
        } else {
          const nextPlan = await api.importGitPlan(trimmed, target.value);
          setPlan(nextPlan);
          setPlannedExec({
            kind: "git",
            rawInput: trimmed,
            targetGroup: target.value,
          });
        }
      }
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setPreviewing(false);
    }
  };

  const handleExecute = async () => {
    if (!plan || !plannedExec || executing) return;
    setExecuting(true);
    setErrorMsg(null);
    try {
      const execResult =
        plannedExec.kind === "local"
          ? await api.importLocalExecute(
              plannedExec.sources,
              plannedExec.targetGroup,
              plannedExec.skillFilter,
              choice,
            )
          : await api.importGitExecute(
              plannedExec.rawInput,
              plannedExec.targetGroup,
              choice,
            );
      setResult(execResult);
      await onImported();
    } catch (err) {
      setErrorMsg(formatError(err));
    } finally {
      setExecuting(false);
    }
  };

  const canPreview =
    !busy &&
    (mode === "local" ? localSources.length > 0 : rawInput.trim().length > 0);
  const canExecute = Boolean(plan && plannedExec && plan.items.length > 0 && !busy);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
      onClick={() => {
        if (!busy) onClose();
      }}
    >
      <div
        className="flex max-h-[85vh] w-full max-w-2xl flex-col overflow-hidden rounded-xl border border-neutral-200 bg-white shadow-xl dark:border-neutral-800 dark:bg-neutral-900"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <header className="flex items-start justify-between gap-3 border-b border-neutral-200 px-5 py-4 dark:border-neutral-800">
          <div>
            <h2 className="flex items-center gap-2 text-base font-semibold">
              <Download className="h-4 w-4 text-accent-600 dark:text-accent-400" />
              Import Skills
            </h2>
            <p className="mt-0.5 text-xs text-neutral-500">
              Import skills from local folders, Git repositories, or{" "}
              <code>npx skills add</code> commands.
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

          {result ? (
            /* Result summary */
            <div className="space-y-4">
              <div className="flex items-center gap-2 rounded-lg border border-emerald-300 bg-emerald-50 px-3.5 py-3 text-xs font-medium text-emerald-900 dark:border-emerald-800 dark:bg-emerald-950/50 dark:text-emerald-200">
                <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-600 dark:text-emerald-400" />
                <span>
                  Import complete: {result.imported.length} imported,{" "}
                  {result.skipped.length} skipped
                  {result.leftOut.length > 0
                    ? `, ${result.leftOut.length} left out`
                    : ""}
                  .
                </span>
              </div>

              {result.imported.length > 0 && (
                <section className="overflow-hidden rounded-lg border border-emerald-200 dark:border-emerald-900/70">
                  <div className="bg-emerald-50 px-3 py-1.5 text-xs font-semibold text-emerald-800 dark:bg-emerald-950/50 dark:text-emerald-300">
                    Imported ({result.imported.length})
                  </div>
                  <ul className="divide-y divide-emerald-100 bg-white text-xs dark:divide-emerald-950 dark:bg-neutral-900">
                    {result.imported.map((item, idx) => (
                      <li
                        key={`${item}-${idx}`}
                        className="px-3 py-1.5 font-mono text-emerald-700 dark:text-emerald-300"
                      >
                        {item}
                      </li>
                    ))}
                  </ul>
                </section>
              )}

              {result.skipped.length > 0 && (
                <section className="overflow-hidden rounded-lg border border-amber-200 dark:border-amber-900/70">
                  <div className="bg-amber-50 px-3 py-1.5 text-xs font-semibold text-amber-800 dark:bg-amber-950/50 dark:text-amber-300">
                    Skipped ({result.skipped.length})
                  </div>
                  <ul className="divide-y divide-amber-100 bg-white text-xs dark:divide-amber-950 dark:bg-neutral-900">
                    {result.skipped.map((item, idx) => (
                      <li
                        key={`${item}-${idx}`}
                        className="px-3 py-1.5 font-mono text-amber-700 dark:text-amber-300"
                      >
                        {item}
                      </li>
                    ))}
                  </ul>
                </section>
              )}

              {result.leftOut.length > 0 && (
                <section className="overflow-hidden rounded-lg border border-neutral-200 dark:border-neutral-800">
                  <div className="bg-neutral-50 px-3 py-1.5 text-xs font-semibold text-neutral-600 dark:bg-neutral-950/50 dark:text-neutral-400">
                    Left Out ({result.leftOut.length})
                  </div>
                  <ul className="divide-y divide-neutral-100 bg-white text-xs dark:divide-neutral-800 dark:bg-neutral-900">
                    {result.leftOut.map((item, idx) => (
                      <li
                        key={`${item}-${idx}`}
                        className="px-3 py-1.5 font-mono text-neutral-500"
                      >
                        {item}
                      </li>
                    ))}
                  </ul>
                </section>
              )}
            </div>
          ) : (
            <>
              {/* Source Mode Tabs */}
              <div className="flex rounded-lg border border-neutral-200 bg-neutral-100/80 p-1 dark:border-neutral-800 dark:bg-neutral-950/60">
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    setMode("local");
                    clearPreview();
                  }}
                  className={`flex flex-1 items-center justify-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium transition-colors ${
                    mode === "local"
                      ? "bg-white text-neutral-900 shadow-xs dark:bg-neutral-800 dark:text-neutral-100"
                      : "text-neutral-500 hover:text-neutral-800 dark:hover:text-neutral-200"
                  }`}
                >
                  <FolderOpen className="h-3.5 w-3.5" />
                  Local Folder
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    setMode("git");
                    clearPreview();
                  }}
                  className={`flex flex-1 items-center justify-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium transition-colors ${
                    mode === "git"
                      ? "bg-white text-neutral-900 shadow-xs dark:bg-neutral-800 dark:text-neutral-100"
                      : "text-neutral-500 hover:text-neutral-800 dark:hover:text-neutral-200"
                  }`}
                >
                  <GitBranch className="h-3.5 w-3.5" />
                  Git / npx skills add
                </button>
              </div>

              {/* Source Input */}
              {mode === "local" ? (
                <div className="space-y-2">
                  <div className="flex items-center justify-between">
                    <label className="text-xs font-medium text-neutral-700 dark:text-neutral-300">
                      Source Folder(s)
                    </label>
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handlePickFolders()}
                      className="inline-flex items-center gap-1.5 rounded-md border border-neutral-300 bg-white px-2.5 py-1 text-xs font-medium text-neutral-700 hover:bg-neutral-100 disabled:opacity-40 dark:border-neutral-700 dark:bg-neutral-900 dark:text-neutral-200 dark:hover:bg-neutral-800"
                    >
                      <FolderOpen className="h-3.5 w-3.5" />
                      {localSources.length > 0
                        ? "Choose Different Folders..."
                        : "Choose Folders..."}
                    </button>
                  </div>
                  {localSources.length === 0 ? (
                    <div className="rounded-lg border border-dashed border-neutral-300 p-4 text-center text-xs text-neutral-500 dark:border-neutral-700">
                      Pick one or more folders containing skill directories
                      (with <code>SKILL.md</code>).
                    </div>
                  ) : (
                    <ul className="divide-y divide-neutral-200 overflow-hidden rounded-lg border border-neutral-200 dark:divide-neutral-800 dark:border-neutral-800">
                      {localSources.map((src) => (
                        <li
                          key={src}
                          className="flex items-center justify-between gap-2 bg-neutral-50 px-3 py-1.5 text-xs dark:bg-neutral-950/50"
                        >
                          <span
                            className="truncate font-mono text-neutral-700 dark:text-neutral-300"
                            title={src}
                          >
                            {src}
                          </span>
                          <button
                            type="button"
                            disabled={busy}
                            onClick={() => handleRemoveSource(src)}
                            aria-label="Remove folder"
                            className="rounded p-0.5 text-neutral-400 hover:bg-neutral-200 hover:text-neutral-700 dark:hover:bg-neutral-800 dark:hover:text-neutral-200"
                          >
                            <X className="h-3.5 w-3.5" />
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              ) : (
                <div className="space-y-1.5">
                  <label className="block text-xs font-medium text-neutral-700 dark:text-neutral-300">
                    Repository or Command
                  </label>
                  <input
                    type="text"
                    value={rawInput}
                    disabled={busy}
                    onChange={(e) => {
                      setRawInput(e.target.value);
                      clearPreview();
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && canPreview) {
                        e.preventDefault();
                        void handlePreview();
                      }
                    }}
                    placeholder="owner/repo, git URL, or npx skills add owner/repo --skill foo"
                    className="w-full rounded-md border border-neutral-300 bg-white px-3 py-2 font-mono text-xs focus:border-accent-500 focus:outline-none dark:border-neutral-700 dark:bg-neutral-950"
                  />
                  <p className="text-[11px] text-neutral-500">
                    Supports <code>owner/repo</code>, HTTPS/SSH clone URLs, or
                    pasted <code>npx skills add ... --skill &lt;name&gt;</code>.
                  </p>
                </div>
              )}

              {/* Target Group Selector */}
              <div className="space-y-1.5">
                <label className="block text-xs font-medium text-neutral-700 dark:text-neutral-300">
                  Target Group
                </label>
                <div className="flex flex-wrap gap-2">
                  <select
                    value={groupSelect}
                    disabled={busy}
                    onChange={(e) => {
                      setGroupSelect(e.target.value);
                      clearPreview();
                    }}
                    className="rounded-md border border-neutral-300 bg-white px-2.5 py-1.5 text-xs focus:border-accent-500 focus:outline-none dark:border-neutral-700 dark:bg-neutral-950"
                  >
                    <option value="">None (root)</option>
                    {groups.map((g) => (
                      <option key={g} value={g}>
                        {g}
                      </option>
                    ))}
                    <option value={NEW_GROUP_SENTINEL}>New group...</option>
                  </select>

                  {groupSelect === NEW_GROUP_SENTINEL && (
                    <input
                      type="text"
                      value={newGroupName}
                      disabled={busy}
                      onChange={(e) => {
                        setNewGroupName(e.target.value);
                        clearPreview();
                      }}
                      placeholder="New group name"
                      className="min-w-[180px] flex-1 rounded-md border border-neutral-300 bg-white px-2.5 py-1.5 text-xs focus:border-accent-500 focus:outline-none dark:border-neutral-700 dark:bg-neutral-950"
                    />
                  )}
                </div>
              </div>

              {/* Preview Action Bar */}
              <div className="flex items-center justify-end">
                <button
                  type="button"
                  disabled={!canPreview}
                  onClick={() => void handlePreview()}
                  className="inline-flex items-center gap-1.5 rounded-md border border-accent-300 bg-accent-50 px-3 py-1.5 text-xs font-medium text-accent-700 hover:bg-accent-100 disabled:opacity-40 dark:border-accent-800 dark:bg-accent-950/50 dark:text-accent-300 dark:hover:bg-accent-900/60"
                >
                  {previewing && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  {previewing ? "Scanning..." : "Preview Import"}
                </button>
              </div>

              {/* Preview Plan Display */}
              {plan && (
                <div className="space-y-3 border-t border-neutral-200 pt-4 dark:border-neutral-800">
                  {plan.items.length === 0 ? (
                    <div className="rounded-lg border border-amber-200 bg-amber-50/70 px-3.5 py-2.5 text-xs text-amber-900 dark:border-amber-900 dark:bg-amber-950/40 dark:text-amber-200">
                      No importable skills found in the selected source.
                    </div>
                  ) : (
                    <section className="overflow-hidden rounded-lg border border-neutral-200 dark:border-neutral-800">
                      <div className="flex items-center justify-between bg-neutral-50 px-3 py-1.5 text-xs font-semibold text-neutral-700 dark:bg-neutral-950/60 dark:text-neutral-300">
                        <span>Skills to Import ({plan.items.length})</span>
                        {plan.conflicts.length > 0 && (
                          <span className="rounded bg-amber-100 px-1.5 py-0.5 text-[10px] font-semibold text-amber-800 dark:bg-amber-950/70 dark:text-amber-300">
                            {plan.conflicts.length}{" "}
                            {plan.conflicts.length === 1
                              ? "conflict"
                              : "conflicts"}
                          </span>
                        )}
                      </div>
                      <ul className="max-h-48 divide-y divide-neutral-100 overflow-y-auto bg-white text-xs dark:divide-neutral-800/80 dark:bg-neutral-900">
                        {plan.items.map((item) => (
                          <li
                            key={item.destinationStorePath}
                            className="flex items-center justify-between gap-3 px-3 py-2"
                          >
                            <div className="min-w-0 flex-1">
                              <div className="flex items-center gap-2">
                                <span className="truncate font-medium">
                                  {item.displayName}
                                </span>
                                {item.isConflict && (
                                  <span className="rounded bg-amber-100 px-1.5 py-0.5 text-[10px] font-semibold text-amber-800 dark:bg-amber-950/70 dark:text-amber-300">
                                    Exists
                                  </span>
                                )}
                              </div>
                              <div className="truncate font-mono text-[11px] text-neutral-500">
                                {item.destinationStorePath}
                              </div>
                            </div>
                          </li>
                        ))}
                      </ul>
                    </section>
                  )}

                  {/* Conflict Resolution */}
                  {plan.conflicts.length > 0 && (
                    <div className="space-y-2 rounded-lg border border-amber-300 bg-amber-50/60 p-3 text-xs dark:border-amber-800 dark:bg-amber-950/30">
                      <div className="font-semibold text-amber-900 dark:text-amber-200">
                        {plan.conflicts.length} destination{" "}
                        {plan.conflicts.length === 1
                          ? "folder already exists"
                          : "folders already exist"}
                      </div>
                      <div className="flex items-center gap-4">
                        <label className="inline-flex cursor-pointer items-center gap-1.5 text-neutral-800 dark:text-neutral-200">
                          <input
                            type="radio"
                            name="import-conflict-choice"
                            value="skip"
                            checked={choice === "skip"}
                            onChange={() => setChoice("skip")}
                            disabled={busy}
                          />
                          <span>Skip existing</span>
                        </label>
                        <label className="inline-flex cursor-pointer items-center gap-1.5 text-neutral-800 dark:text-neutral-200">
                          <input
                            type="radio"
                            name="import-conflict-choice"
                            value="replace"
                            checked={choice === "replace"}
                            onChange={() => setChoice("replace")}
                            disabled={busy}
                          />
                          <span>Replace existing</span>
                        </label>
                      </div>
                    </div>
                  )}

                  {/* Left out */}
                  {plan.leftOut.length > 0 && (
                    <section className="overflow-hidden rounded-lg border border-neutral-200 dark:border-neutral-800">
                      <div className="bg-neutral-50 px-3 py-1.5 text-xs font-medium text-neutral-600 dark:bg-neutral-950/50 dark:text-neutral-400">
                        Left Out ({plan.leftOut.length})
                      </div>
                      <ul className="max-h-28 divide-y divide-neutral-100 overflow-y-auto bg-white text-xs dark:divide-neutral-800/80 dark:bg-neutral-900">
                        {plan.leftOut.map((item, idx) => (
                          <li
                            key={`${item}-${idx}`}
                            className="truncate px-3 py-1.5 font-mono text-[11px] text-neutral-500"
                          >
                            {item}
                          </li>
                        ))}
                      </ul>
                    </section>
                  )}
                </div>
              )}
            </>
          )}
        </div>

        {/* Footer */}
        <footer className="flex items-center justify-end gap-2 border-t border-neutral-200 px-5 py-3 dark:border-neutral-800">
          {result ? (
            <button
              type="button"
              onClick={onClose}
              className="rounded-md bg-accent-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-accent-700"
            >
              Done
            </button>
          ) : (
            <>
              <button
                type="button"
                disabled={busy}
                onClick={onClose}
                className="rounded-md border border-neutral-300 px-3 py-1.5 text-xs font-medium text-neutral-700 hover:bg-neutral-100 disabled:opacity-40 dark:border-neutral-700 dark:text-neutral-300 dark:hover:bg-neutral-800"
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={!canExecute}
                onClick={() => void handleExecute()}
                className="inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-40"
              >
                {executing && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                {executing
                  ? "Importing..."
                  : plan
                    ? `Import ${plan.items.length} ${plan.items.length === 1 ? "skill" : "skills"}`
                    : "Import"}
              </button>
            </>
          )}
        </footer>
      </div>
    </div>
  );
}
