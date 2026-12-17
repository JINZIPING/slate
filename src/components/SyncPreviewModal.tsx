import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Loader2,
  Minus,
  Plus,
  RefreshCw,
  RotateCcw,
  X,
  XCircle,
} from "lucide-react";
import {
  api,
  formatError,
  type GlobalSummary,
  type GlobalSyncPlan,
  type GlobalSyncResult,
  type ProjectSummary,
  type SyncPlan,
  type SyncResult,
  type SyncStepOutcome,
} from "../api/client";

export type SyncPreviewTarget =
  | { kind: "project"; binding: ProjectSummary }
  | { kind: "global"; summary: GlobalSummary };

interface SyncPreviewModalProps {
  target: SyncPreviewTarget;
  onClose: () => void;
  onSynced: () => void;
}

export function SyncPreviewModal({
  target,
  onClose,
  onSynced,
}: SyncPreviewModalProps) {
  const isGlobal = target.kind === "global";
  const targetStatus = isGlobal ? target.summary.status : target.binding.status;
  const targetAgents = isGlobal ? target.summary.agents : target.binding.agents;
  const projectId = isGlobal ? null : target.binding.id;

  const [mirrorMode, setMirrorMode] = useState(
    target.kind === "project" && target.binding.syncMode === "mirror",
  );
  const [plan, setPlan] = useState<SyncPlan | GlobalSyncPlan | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [loadingPlan, setLoadingPlan] = useState(true);

  const [executing, setExecuting] = useState(false);
  const [executeError, setExecuteError] = useState<string | null>(null);
  const [result, setResult] = useState<SyncResult | GlobalSyncResult | null>(
    null,
  );

  const [showUnchanged, setShowUnchanged] = useState(false);
  const [expandedOutcomes, setExpandedOutcomes] = useState<
    Record<number, boolean>
  >({});

  const loadPlan = useCallback(
    async (mirror: boolean) => {
      setLoadingPlan(true);
      setPlanError(null);
      try {
        const nextPlan = isGlobal
          ? await api.globalPlanSync()
          : await api.projectPlanSync(
              projectId!,
              mirror ? "mirror" : "managed",
            );
        setPlan(nextPlan);
      } catch (err) {
        setPlan(null);
        setPlanError(formatError(err));
      } finally {
        setLoadingPlan(false);
      }
    },
    [isGlobal, projectId],
  );

  useEffect(() => {
    void loadPlan(isGlobal ? false : mirrorMode);
  }, [isGlobal, loadPlan, mirrorMode]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !executing) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [executing, onClose]);

  const totalChanges = plan
    ? plan.added.length + plan.updated.length + plan.removed.length
    : 0;
  const hasReplacingItems =
    isGlobal &&
    Boolean(
      plan &&
        (plan.added.some((item) => item.willReplace) ||
          plan.updated.some((item) => item.willReplace)),
    );
  const canExecute =
    Boolean(plan) && (totalChanges > 0 || targetStatus === "neverSynced");

  const handleExecute = async () => {
    if (!plan || !canExecute || executing) return;
    setExecuting(true);
    setExecuteError(null);
    setResult(null);
    setExpandedOutcomes({});
    try {
      const res = isGlobal
        ? await api.globalExecuteSync(plan as GlobalSyncPlan)
        : await api.projectExecuteSync(projectId!, plan as SyncPlan);
      setResult(res);
      const autoExpand: Record<number, boolean> = {};
      res.outcomes.forEach((o, idx) => {
        if (!o.success) autoExpand[idx] = true;
      });
      setExpandedOutcomes(autoExpand);
      onSynced();
    } catch (err) {
      setExecuteError(formatError(err));
    } finally {
      setExecuting(false);
    }
  };

  const handleRetryFailed = async () => {
    if (executing) return;
    setExecuting(true);
    setExecuteError(null);
    setExpandedOutcomes({});
    try {
      if (isGlobal) {
        const freshPlan = await api.globalPlanSync();
        setPlan(freshPlan);
        const nextChanges =
          freshPlan.added.length +
          freshPlan.updated.length +
          freshPlan.removed.length;
        if (nextChanges === 0) {
          setResult({
            outcomes: [],
            succeeded: 0,
            failed: 0,
          });
          onSynced();
          return;
        }
        const res = await api.globalExecuteSync(freshPlan);
        setResult(res);
        const autoExpand: Record<number, boolean> = {};
        res.outcomes.forEach((o, idx) => {
          if (!o.success) autoExpand[idx] = true;
        });
        setExpandedOutcomes(autoExpand);
        onSynced();
      } else {
        const freshPlan = await api.projectPlanSync(
          projectId!,
          mirrorMode ? "mirror" : "managed",
        );
        setPlan(freshPlan);
        const nextChanges =
          freshPlan.added.length +
          freshPlan.updated.length +
          freshPlan.removed.length;
        if (nextChanges === 0) {
          setResult({
            projectId: projectId!,
            outcomes: [],
            succeeded: 0,
            failed: 0,
          });
          onSynced();
          return;
        }
        const res = await api.projectExecuteSync(projectId!, freshPlan);
        setResult(res);
        const autoExpand: Record<number, boolean> = {};
        res.outcomes.forEach((o, idx) => {
          if (!o.success) autoExpand[idx] = true;
        });
        setExpandedOutcomes(autoExpand);
        onSynced();
      }
    } catch (err) {
      setExecuteError(formatError(err));
    } finally {
      setExecuting(false);
    }
  };

  const toggleOutcomeDetails = (idx: number) => {
    setExpandedOutcomes((prev) => ({ ...prev, [idx]: !prev[idx] }));
  };

  const formatActionBadge = (action: string) => {
    switch (action) {
      case "add":
        return "bg-emerald-100 text-emerald-800 dark:bg-emerald-950 dark:text-emerald-300";
      case "update":
        return "bg-amber-100 text-amber-800 dark:bg-amber-950 dark:text-amber-300";
      case "remove":
        return "bg-red-100 text-red-800 dark:bg-red-950 dark:text-red-300";
      default:
        return "bg-neutral-100 text-neutral-700 dark:bg-neutral-800 dark:text-neutral-300";
    }
  };

  const hasOutcomeDetails = (outcome: SyncStepOutcome) =>
    Boolean(outcome.error || outcome.stderr.trim() || outcome.stdout.trim());

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
      onClick={() => {
        if (!executing) onClose();
      }}
    >
      <div
        className="flex max-h-[85vh] w-full max-w-2xl flex-col overflow-hidden rounded-xl border border-neutral-200 bg-white shadow-xl dark:border-neutral-800 dark:bg-neutral-900"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <header className="flex items-start justify-between gap-3 border-b border-neutral-200 px-5 py-4 dark:border-neutral-800">
          <div className="min-w-0">
            <h2 className="truncate text-[15px] font-semibold">
              {isGlobal
                ? "Sync Global"
                : `Sync ${target.binding.projectPath.split(/[\\/]/).filter(Boolean).pop() ?? "project"}`}
            </h2>
            <p
              className="mt-0.5 truncate text-xs text-neutral-500 dark:text-neutral-400"
              title={
                isGlobal
                  ? "User global (~/.agents/skills)"
                  : target.binding.projectPath
              }
            >
              {isGlobal
                ? `User global (~/.agents/skills) · ${targetAgents.join(", ")}`
                : `${target.binding.projectPath} · ${targetAgents.join(", ")}`}
            </p>
          </div>
          <button
            type="button"
            disabled={executing}
            onClick={onClose}
            aria-label="Close"
            className="rounded-md p-1 text-neutral-500 hover:bg-neutral-100 disabled:opacity-40 dark:hover:bg-neutral-800"
          >
            <X className="h-4 w-4" />
          </button>
        </header>

        {/* Body */}
        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4">
          {/* Mirror mode toggle (project sync only) */}
          {!isGlobal && !result && (
            <label className="flex cursor-default items-center justify-between gap-4 rounded-lg border border-neutral-200 bg-neutral-50 px-3 py-2.5 dark:border-neutral-800 dark:bg-neutral-950/50">
              <div className="min-w-0">
                <div className="text-xs font-medium">
                  Replace all skills in this project
                </div>
                <p className="mt-0.5 text-xs text-neutral-500 dark:text-neutral-400">
                  {mirrorMode ? (
                    <span className="text-amber-700 dark:text-amber-400">
                      Skills not in this Slate will be removed.
                    </span>
                  ) : (
                    "Skills you added yourself are kept."
                  )}
                </p>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={mirrorMode}
                aria-label="Replace all skills in this project"
                disabled={executing || loadingPlan}
                onClick={() => setMirrorMode((v) => !v)}
                className={`relative inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full transition-colors disabled:opacity-50 ${
                  mirrorMode
                    ? "bg-amber-600"
                    : "bg-neutral-300 dark:bg-neutral-700"
                }`}
              >
                <span
                  className={`inline-block h-4 w-4 transform rounded-full bg-white shadow transition-transform ${
                    mirrorMode ? "translate-x-4" : "translate-x-0.5"
                  }`}
                />
              </button>
            </label>
          )}

          {/* Plan error banner */}
          {planError && (
            <div className="flex items-start gap-2.5 rounded-lg border border-red-300 bg-red-50 p-3 text-xs text-red-900 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-red-600 dark:text-red-400" />
              <div className="min-w-0 flex-1">
                <div className="font-semibold">Sync plan refused</div>
                <p className="mt-0.5 whitespace-pre-wrap break-words">
                  {planError}
                </p>
              </div>
            </div>
          )}

          {/* Execute error banner */}
          {executeError && (
            <div className="flex items-start gap-2.5 rounded-lg border border-red-300 bg-red-50 p-3 text-xs text-red-900 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
              <XCircle className="mt-0.5 h-4 w-4 shrink-0 text-red-600 dark:text-red-400" />
              <div className="min-w-0 flex-1">
                <div className="font-semibold">Sync execution failed</div>
                <p className="mt-0.5 whitespace-pre-wrap break-words">
                  {executeError}
                </p>
              </div>
            </div>
          )}

          {/* Loading state */}
          {loadingPlan && !result && (
            <div className="flex items-center justify-center gap-2 py-8 text-sm text-neutral-500">
              <Loader2 className="h-4 w-4 animate-spin" />
              <span>Computing sync plan...</span>
            </div>
          )}

          {/* Execution Result View */}
          {result && (
            <div className="space-y-3">
              <div
                className={`flex items-center justify-between rounded-lg border px-3.5 py-2.5 text-xs ${
                  result.failed === 0
                    ? "border-emerald-300 bg-emerald-50 text-emerald-900 dark:border-emerald-800 dark:bg-emerald-950/50 dark:text-emerald-200"
                    : "border-amber-300 bg-amber-50 text-amber-900 dark:border-amber-800 dark:bg-amber-950/50 dark:text-amber-200"
                }`}
              >
                <div className="flex items-center gap-2 font-medium">
                  {result.failed === 0 ? (
                    <CheckCircle2 className="h-4 w-4 text-emerald-600 dark:text-emerald-400" />
                  ) : (
                    <AlertTriangle className="h-4 w-4 text-amber-600 dark:text-amber-400" />
                  )}
                  <span>
                    {result.failed === 0
                      ? `Sync completed (${result.succeeded} succeeded)`
                      : `Sync finished with errors (${result.succeeded} succeeded, ${result.failed} failed)`}
                  </span>
                </div>
              </div>

              {result.outcomes.length > 0 && (
                <div className="divide-y divide-neutral-200 overflow-hidden rounded-lg border border-neutral-200 dark:divide-neutral-800 dark:border-neutral-800">
                  {result.outcomes.map((outcome, idx) => {
                    const expandable = hasOutcomeDetails(outcome);
                    const expanded = Boolean(expandedOutcomes[idx]);
                    return (
                      <div
                        key={`${outcome.action}-${outcome.skillName}-${idx}`}
                        className="bg-white dark:bg-neutral-900"
                      >
                        <div className="flex items-center gap-2.5 px-3 py-2 text-xs">
                          {expandable ? (
                            <button
                              type="button"
                              onClick={() => toggleOutcomeDetails(idx)}
                              className="rounded p-0.5 text-neutral-400 hover:bg-neutral-100 hover:text-neutral-700 dark:hover:bg-neutral-800 dark:hover:text-neutral-200"
                            >
                              {expanded ? (
                                <ChevronDown className="h-3.5 w-3.5" />
                              ) : (
                                <ChevronRight className="h-3.5 w-3.5" />
                              )}
                            </button>
                          ) : (
                            <span className="w-4" />
                          )}

                          <span
                            className={`rounded px-1.5 py-0.5 text-[10px] font-semibold uppercase ${formatActionBadge(outcome.action)}`}
                          >
                            {outcome.action}
                          </span>
                          <span className="min-w-0 flex-1 truncate font-mono font-medium">
                            {outcome.skillName}
                          </span>
                          {outcome.success ? (
                            <span className="inline-flex items-center gap-1 text-emerald-600 dark:text-emerald-400">
                              <CheckCircle2 className="h-3.5 w-3.5" />
                              OK
                            </span>
                          ) : (
                            <span className="inline-flex items-center gap-1 text-red-600 dark:text-red-400">
                              <XCircle className="h-3.5 w-3.5" />
                              Failed
                            </span>
                          )}
                        </div>

                        {expandable && expanded && (
                          <div className="space-y-1.5 border-t border-neutral-100 bg-neutral-50 px-3.5 py-2 font-mono text-[11px] dark:border-neutral-800/80 dark:bg-neutral-950/60">
                            {outcome.error && (
                              <div className="text-red-700 dark:text-red-300">
                                {outcome.error}
                              </div>
                            )}
                            {outcome.stderr.trim() && (
                              <pre className="max-h-36 overflow-auto whitespace-pre-wrap break-words text-red-600/90 dark:text-red-300/90">
                                {outcome.stderr.trim()}
                              </pre>
                            )}
                            {outcome.stdout.trim() && (
                              <pre className="max-h-36 overflow-auto whitespace-pre-wrap break-words text-neutral-600 dark:text-neutral-400">
                                {outcome.stdout.trim()}
                              </pre>
                            )}
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          )}

          {/* Plan Diff View */}
          {!loadingPlan && plan && !result && (
            <div className="space-y-3">
              {totalChanges === 0 && (
                <div className="flex items-center gap-2 rounded-lg border border-emerald-200 bg-emerald-50/70 px-3.5 py-2.5 text-xs text-emerald-800 dark:border-emerald-900 dark:bg-emerald-950/40 dark:text-emerald-300">
                  <CheckCircle2 className="h-4 w-4 shrink-0" />
                  <span>
                    {targetStatus === "neverSynced"
                      ? isGlobal
                        ? "No skills to install or remove. Click Mark synced to record Global as synced."
                        : "No skills to install or remove. Click Mark synced to record this project as synced."
                      : isGlobal
                        ? "Global skills are already up to date. No changes needed."
                        : "Project is already up to date with this Slate. No changes needed."}
                  </span>
                </div>
              )}

              {hasReplacingItems && (
                <div className="flex items-start gap-2 rounded-lg border border-amber-300 bg-amber-50 px-3 py-2 text-xs text-amber-900 dark:border-amber-800 dark:bg-amber-950/50 dark:text-amber-200">
                  <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
                  <span>
                    Existing local copies of skills marked Replace will be moved
                    to Trash before syncing.
                  </span>
                </div>
              )}

              {totalChanges > 0 && (
                <ul className="divide-y divide-neutral-100 overflow-hidden rounded-lg border border-neutral-200 bg-white text-[13px] dark:divide-neutral-800 dark:border-neutral-800 dark:bg-neutral-900">
                  {plan.added.map((item) => (
                    <ChangeRow
                      key={`add:${item.declaredName}`}
                      kind={item.willReplace ? "replace" : "add"}
                      name={item.declaredName}
                    />
                  ))}
                  {plan.updated.map((item) => (
                    <ChangeRow
                      key={`update:${item.declaredName}`}
                      kind={item.willReplace ? "replace" : "update"}
                      name={item.declaredName}
                    />
                  ))}
                  {plan.removed.map((name) => (
                    <ChangeRow key={`remove:${name}`} kind="remove" name={name} />
                  ))}
                </ul>
              )}

              {(plan.unchanged.length > 0 || plan.external.length > 0) && (
                <div className="space-y-1.5 px-1 text-xs text-neutral-500 dark:text-neutral-400">
                  {plan.unchanged.length > 0 && (
                    <div>
                      <button
                        type="button"
                        onClick={() => setShowUnchanged((v) => !v)}
                        aria-expanded={showUnchanged}
                        className="inline-flex items-center gap-1 hover:text-neutral-800 dark:hover:text-neutral-200"
                      >
                        <ChevronRight
                          className={`h-3 w-3 transition-transform duration-150 ${showUnchanged ? "rotate-90" : ""}`}
                        />
                        {plan.unchanged.length} already up to date
                      </button>
                      {showUnchanged && (
                        <p className="mt-1 pl-4 leading-relaxed">
                          {plan.unchanged.join(", ")}
                        </p>
                      )}
                    </div>
                  )}
                  {plan.external.length > 0 && (
                    <p className="pl-4 leading-relaxed">
                      {isGlobal
                        ? `Left as is, not managed by Slate: ${plan.external.join(", ")}`
                        : `Left as is, not from this Slate: ${plan.external.join(", ")}`}
                    </p>
                  )}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Footer */}
        <footer className="flex items-center justify-end gap-2 border-t border-neutral-200 px-5 py-3 dark:border-neutral-800">
          {result ? (
            <>
              {result.failed > 0 && (
                <button
                  type="button"
                  disabled={executing}
                  onClick={() => void handleRetryFailed()}
                  className="inline-flex items-center gap-1.5 rounded-md bg-amber-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-amber-700 disabled:opacity-50"
                >
                  {executing ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <RotateCcw className="h-3.5 w-3.5" />
                  )}
                  {executing ? "Retrying..." : "Retry Failed"}
                </button>
              )}
              <button
                type="button"
                disabled={executing}
                onClick={onClose}
                className="rounded-md bg-accent-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-50"
              >
                Done
              </button>
            </>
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
                disabled={loadingPlan || executing || !canExecute}
                onClick={() => void handleExecute()}
                className="inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-40"
              >
                {executing && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                {executing
                  ? "Syncing..."
                  : totalChanges === 0
                    ? "Mark synced"
                    : totalChanges === 1
                      ? "Sync 1 change"
                      : `Sync ${totalChanges} changes`}
              </button>
            </>
          )}
        </footer>
      </div>
    </div>
  );
}

const CHANGE_STYLE = {
  add: {
    label: "Add",
    icon: Plus,
    tone: "bg-emerald-100 text-emerald-700 dark:bg-emerald-500/15 dark:text-emerald-400",
  },
  update: {
    label: "Update",
    icon: RefreshCw,
    tone: "bg-amber-100 text-amber-700 dark:bg-amber-500/15 dark:text-amber-400",
  },
  replace: {
    label: "Replace",
    icon: AlertTriangle,
    tone: "bg-amber-100 text-amber-700 dark:bg-amber-500/15 dark:text-amber-400",
  },
  remove: {
    label: "Remove",
    icon: Minus,
    tone: "bg-red-100 text-red-700 dark:bg-red-500/15 dark:text-red-400",
  },
} as const;

/** One planned change: a small tinted icon, the skill, and what will happen to it. */
function ChangeRow({ kind, name }: { kind: keyof typeof CHANGE_STYLE; name: string }) {
  const { label, icon: Icon, tone } = CHANGE_STYLE[kind];
  return (
    <li className="flex items-center gap-2.5 px-3 py-2">
      <span className={`flex h-5 w-5 shrink-0 items-center justify-center rounded-full ${tone}`}>
        <Icon className="h-3 w-3" strokeWidth={2.5} />
      </span>
      <span className={`min-w-0 flex-1 truncate ${kind === "remove" ? "text-neutral-500 line-through decoration-neutral-400/60 dark:text-neutral-400" : ""}`}>
        {name}
      </span>
      <span className="shrink-0 text-xs text-neutral-500 dark:text-neutral-400">{label}</span>
    </li>
  );
}
