import { useEffect, useRef, useState } from "react";
import { ChevronRight, Loader2 } from "lucide-react";
import {
  api,
  formatError,
  type BackupChange,
  type BackupChangeKind,
  type BackupFileDiff,
  type DiffLine,
} from "../api/client";

const BADGES: Record<BackupChangeKind, { label: string; className: string }> = {
  added: {
    label: "Added",
    className:
      "bg-emerald-100 text-emerald-800 dark:bg-emerald-950/70 dark:text-emerald-300",
  },
  modified: {
    label: "Modified",
    className:
      "bg-amber-100 text-amber-800 dark:bg-amber-950/70 dark:text-amber-300",
  },
  deleted: {
    label: "Deleted",
    className: "bg-red-100 text-red-800 dark:bg-red-950/70 dark:text-red-300",
  },
};

function KindBadge({ kind }: { kind: BackupChangeKind }) {
  const { label, className } = BADGES[kind];
  return (
    <span
      className={`inline-flex w-16 shrink-0 justify-center rounded px-1.5 py-0.5 text-[10px] font-semibold uppercase ${className}`}
    >
      {label}
    </span>
  );
}

const LINE_STYLES: Record<DiffLine["kind"], string> = {
  hunk: "bg-neutral-100 text-neutral-500 dark:bg-neutral-800/60 dark:text-neutral-400",
  context: "text-neutral-700 dark:text-neutral-300",
  added:
    "bg-emerald-50 text-emerald-950 dark:bg-emerald-950/50 dark:text-emerald-100",
  deleted: "bg-red-50 text-red-950 dark:bg-red-950/50 dark:text-red-100",
  note: "italic text-neutral-500 dark:text-neutral-400",
};

const SIGNS: Partial<Record<DiffLine["kind"], string>> = {
  added: "+",
  deleted: "-",
};

function emptyDiffMessage(diff: BackupFileDiff): string {
  if (diff.omitted === "binary") return "Binary or very large file, not shown.";
  if (diff.omitted === "tooLarge") return "Too large to show here.";
  return diff.kind === "modified" ? "No text changes." : "No text to show.";
}

function FileDiff({ diff, name }: { diff: BackupFileDiff; name: string }) {
  const lineNumber =
    "w-10 shrink-0 select-none pr-2 text-right text-neutral-400 dark:text-neutral-500";
  return (
    <section className="overflow-hidden rounded-md border border-neutral-200 dark:border-neutral-800">
      <h3 className="flex items-center gap-2 border-b border-neutral-200 bg-neutral-50 px-3 py-1.5 text-xs dark:border-neutral-800 dark:bg-neutral-950/60">
        <span className="min-w-0 flex-1 truncate font-mono" title={diff.path}>
          {name}
        </span>
        {diff.kind !== "modified" && (
          <span className="shrink-0 font-normal text-neutral-500 dark:text-neutral-400">
            {BADGES[diff.kind].label}
          </span>
        )}
        {diff.added + diff.deleted > 0 && (
          <span className="shrink-0 font-mono tabular-nums">
            <span className="text-emerald-700 dark:text-emerald-400">
              +{diff.added}
            </span>{" "}
            <span className="text-red-700 dark:text-red-400">
              -{diff.deleted}
            </span>
          </span>
        )}
      </h3>
      {diff.lines.length === 0 ? (
        <p className="px-3 py-2 text-xs text-neutral-500 dark:text-neutral-400">
          {emptyDiffMessage(diff)}
        </p>
      ) : (
        <div className="py-0.5 font-mono text-[11px] leading-[18px]">
          {diff.lines.map((line, idx) => (
            <div key={idx} className={`flex ${LINE_STYLES[line.kind]}`}>
              <span className={lineNumber}>{line.oldLine}</span>
              <span className={lineNumber}>{line.newLine}</span>
              <span className="w-4 shrink-0 select-none">
                {SIGNS[line.kind]}
              </span>
              <span className="min-w-0 flex-1 whitespace-pre-wrap break-words pr-3">
                {line.text}
              </span>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}

/** One pending change in the Backup dialog; opens to show what changed in its files. */
export function BackupChangeRow({ change }: { change: BackupChange }) {
  const [open, setOpen] = useState(false);
  const [diffs, setDiffs] = useState<BackupFileDiff[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const requestIdRef = useRef(0);

  useEffect(
    () => () => {
      requestIdRef.current += 1;
    },
    [],
  );

  const toggle = async () => {
    const reqId = ++requestIdRef.current;
    if (open) {
      setOpen(false);
      return;
    }
    setOpen(true);
    // Read again on every open: the files may have changed since.
    setDiffs(null);
    setError(null);
    try {
      const next = await api.backupDiff(change.path);
      if (reqId === requestIdRef.current) setDiffs(next);
    } catch (err) {
      if (reqId === requestIdRef.current) setError(formatError(err));
    }
  };

  return (
    <div className="bg-white dark:bg-neutral-900">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => void toggle()}
        className="flex w-full items-center gap-2.5 px-3 py-2 text-left text-xs hover:bg-neutral-50 dark:hover:bg-neutral-800/60"
      >
        <ChevronRight
          className={`h-3.5 w-3.5 shrink-0 text-neutral-400 ${open ? "rotate-90" : ""}`}
        />
        <KindBadge kind={change.kind} />
        <span
          className="min-w-0 flex-1 truncate font-mono text-neutral-800 dark:text-neutral-200"
          title={change.path}
        >
          {change.path}
        </span>
      </button>
      {open && (
        <div className="space-y-2 px-3 pb-3">
          {error ? (
            <p
              role="alert"
              className="break-words text-xs text-red-700 dark:text-red-300"
            >
              {error}
            </p>
          ) : diffs === null ? (
            <p
              role="status"
              className="flex items-center gap-2 text-xs text-neutral-500 dark:text-neutral-400"
            >
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
              Loading changes…
            </p>
          ) : (
            diffs.map((diff) => (
              <FileDiff
                key={`${diff.kind}-${diff.path}`}
                diff={diff}
                name={
                  diff.path.startsWith(`${change.path}/`)
                    ? diff.path.slice(change.path.length + 1)
                    : diff.path
                }
              />
            ))
          )}
        </div>
      )}
    </div>
  );
}
