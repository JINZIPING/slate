import { useEffect, useRef, useState } from "react";
import { AlertTriangle, FolderOpen, Loader2, X } from "lucide-react";
import { api, formatError, type Skill } from "../api/client";
import { MarkdownPreview } from "./MarkdownPreview";

interface SkillPreviewModalProps {
  skill: Skill;
  onClose: () => void;
  onOpenInStore: (storePath: string) => void;
}

/** Read-only look at a skill's SKILL.md; editing happens in the Store. */
export function SkillPreviewModal({
  skill,
  onClose,
  onOpenInStore,
}: SkillPreviewModalProps) {
  const [content, setContent] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const bodyRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let stale = false;
    setContent(null);
    setError(null);
    api
      .skillReadFile(skill.storePath, "SKILL.md")
      .then((text) => {
        if (!stale) setContent(text);
      })
      .catch((err) => {
        if (!stale) setError(formatError(err));
      });
    return () => {
      stale = true;
    };
  }, [skill.storePath]);

  // Focus the text so the arrow keys scroll it, and return focus to the row on close.
  useEffect(() => {
    const opener = document.activeElement;
    bodyRef.current?.focus();
    return () => {
      if (opener instanceof HTMLElement) opener.focus();
    };
  }, []);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-[1px]"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={skill.displayName}
        className="flex h-[80vh] w-full max-w-3xl flex-col overflow-hidden rounded-xl border border-neutral-200 bg-white shadow-2xl dark:border-neutral-800 dark:bg-neutral-900"
        onClick={(e) => e.stopPropagation()}
      >
        <header className="flex items-center justify-between gap-3 border-b border-neutral-200 px-5 py-3 dark:border-neutral-800">
          <div className="min-w-0">
            <h2 className="truncate text-sm font-semibold">
              {skill.displayName}
            </h2>
            <p className="truncate text-xs text-neutral-500 dark:text-neutral-400">
              {skill.storePath}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-1.5">
            <button
              type="button"
              onClick={() => onOpenInStore(skill.storePath)}
              className="inline-flex items-center gap-1.5 rounded-md border border-neutral-300 bg-white px-3 py-1 text-xs font-medium text-neutral-800 hover:bg-neutral-50 dark:border-neutral-700 dark:bg-neutral-800 dark:text-neutral-100 dark:hover:bg-neutral-700"
            >
              <FolderOpen className="h-3.5 w-3.5" />
              Open in Store
            </button>
            <button
              type="button"
              onClick={onClose}
              aria-label="Close"
              className="rounded-md p-1 text-neutral-400 hover:bg-neutral-100 hover:text-neutral-700 dark:hover:bg-neutral-800 dark:hover:text-neutral-200"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </header>

        <div
          ref={bodyRef}
          tabIndex={-1}
          className="min-h-0 flex-1 overflow-y-auto outline-none"
        >
          {error ? (
            <div className="m-5 flex items-start gap-2 rounded-lg border border-red-300 bg-red-50 p-3.5 text-xs text-red-800 dark:border-red-800 dark:bg-red-950/60 dark:text-red-200">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
              <span className="break-words">{error}</span>
            </div>
          ) : content === null ? (
            <div className="flex h-full items-center justify-center text-neutral-500">
              <Loader2 className="h-4 w-4 animate-spin" aria-label="Loading" />
            </div>
          ) : (
            <MarkdownPreview content={content} />
          )}
        </div>
      </div>
    </div>
  );
}
