import { useEffect, useMemo, useRef, useState } from "react";
import { ChevronRight, Loader2, Search } from "lucide-react";
import type { StoreSnapshot } from "../api/client";

interface EditSkillsSheetProps {
  slateName: string;
  store: StoreSnapshot | null;
  /** Store paths currently in the slate. */
  current: string[];
  onCancel: () => void;
  /** Apply the change; reject to keep the sheet open with an error. */
  onSave: (added: string[], removed: string[]) => Promise<void>;
}

/**
 * Pick a slate's skills with checkboxes: checked means "in this slate".
 * Nothing changes until Save, so adding and removing are one calm step.
 */
export function EditSkillsSheet({
  slateName,
  store,
  current,
  onCancel,
  onSave,
}: EditSkillsSheetProps) {
  const [selected, setSelected] = useState<Set<string>>(
    () => new Set(current.map((p) => p.toLowerCase())),
  );
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  const needle = query.trim().toLowerCase();
  const searching = needle.length > 0;

  const groups = useMemo(() => {
    if (!store) return [];
    return store.groups
      .map((group) => ({
        key: group.name ?? "__root",
        name: group.name ?? "Ungrouped",
        all: group.skills.map(({ skill }) => skill),
        skills: group.skills
          .map(({ skill }) => skill)
          .filter(
            (skill) =>
              !searching ||
              [skill.displayName, skill.directoryName, skill.description ?? ""]
                .join("\n")
                .toLowerCase()
                .includes(needle),
          ),
      }))
      .filter((group) => group.skills.length > 0);
  }, [store, needle, searching]);

  const currentKeys = useMemo(
    () => new Set(current.map((p) => p.toLowerCase())),
    [current],
  );
  const storeByKey = useMemo(() => {
    const map = new Map<string, string>();
    for (const s of store?.skills ?? []) {
      map.set(s.storePath.toLowerCase(), s.storePath);
    }
    return map;
  }, [store]);
  const added = [...selected]
    .filter((k) => !currentKeys.has(k))
    .map((k) => storeByKey.get(k))
    .filter((p): p is string => p !== undefined);
  // Entries missing from the Store can't be shown here, so they are never removed.
  const removed = current.filter((p) => {
    const key = p.toLowerCase();
    return storeByKey.has(key) && !selected.has(key);
  });
  const dirty = added.length + removed.length > 0;

  const toggle = (paths: string[], on: boolean) => {
    setSelected((prev) => {
      const next = new Set(prev);
      for (const p of paths) {
        const key = p.toLowerCase();
        if (on) next.add(key);
        else next.delete(key);
      }
      return next;
    });
  };

  const save = async () => {
    if (!dirty || saving) return;
    setSaving(true);
    setError(null);
    try {
      await onSave(added, removed);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setSaving(false);
    }
  };

  useEffect(() => {
    searchRef.current?.focus();
  }, []);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !saving) {
        e.preventDefault();
        onCancel();
      } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        void save();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/30 px-4 pt-12 pb-6"
      onClick={() => {
        if (!saving) onCancel();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="edit-skills-title"
        onClick={(e) => e.stopPropagation()}
        className="flex max-h-full w-full max-w-lg flex-col overflow-hidden rounded-xl border border-neutral-200 bg-white text-[13px] shadow-2xl dark:border-neutral-700 dark:bg-neutral-900"
      >
        <header className="space-y-2.5 border-b border-neutral-200 px-4 pt-3.5 pb-3 dark:border-neutral-800">
          <h2 id="edit-skills-title" className="font-semibold">
            Skills in “{slateName}”
          </h2>
          <label className="flex h-8 items-center gap-1.5 rounded-md bg-neutral-100 px-2.5 text-neutral-500 focus-within:ring-2 focus-within:ring-accent-500/40 dark:bg-neutral-800 dark:text-neutral-400">
            <Search className="h-3.5 w-3.5 shrink-0" />
            <input
              ref={searchRef}
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={`Search ${store?.skills.length ?? 0} skills`}
              aria-label="Search skills"
              className="min-w-0 flex-1 bg-transparent text-neutral-900 placeholder:text-neutral-500 focus:outline-none dark:text-neutral-100 dark:placeholder:text-neutral-400"
            />
          </label>
        </header>

        <div className="min-h-0 flex-1 overflow-y-auto p-1.5">
          {groups.length === 0 ? (
            <p className="px-3 py-6 text-center text-xs text-neutral-500 dark:text-neutral-400">
              {searching ? `No skills match “${query.trim()}”.` : "Your Store is empty."}
            </p>
          ) : (
            groups.map((group) => {
              const open = searching || Boolean(expanded[group.key]);
              const paths = group.all.map((s) => s.storePath);
              const picked = paths.filter((p) =>
                selected.has(p.toLowerCase()),
              ).length;
              const allPicked = picked === paths.length;
              return (
                <div key={group.key}>
                  <div className="flex items-center gap-1.5 rounded-md px-1.5 py-1 hover:bg-neutral-50 dark:hover:bg-neutral-800/60">
                    <button
                      type="button"
                      aria-expanded={open}
                      aria-label={`${open ? "Collapse" : "Expand"} ${group.name}`}
                      onClick={() =>
                        setExpanded((prev) => ({
                          ...prev,
                          [group.key]: !prev[group.key],
                        }))
                      }
                      className="rounded p-0.5 text-neutral-500 hover:text-neutral-900 dark:text-neutral-400 dark:hover:text-neutral-100"
                    >
                      <ChevronRight
                        className={`h-3.5 w-3.5 transition-transform duration-150 ${
                          open ? "rotate-90" : ""
                        }`}
                      />
                    </button>
                    <input
                      type="checkbox"
                      aria-label={`All skills in ${group.name}`}
                      checked={allPicked}
                      ref={(el) => {
                        if (el) el.indeterminate = picked > 0 && !allPicked;
                      }}
                      onChange={() => toggle(paths, !allPicked)}
                      className="h-3.5 w-3.5 shrink-0 accent-accent-600"
                    />
                    <button
                      type="button"
                      onClick={() =>
                        setExpanded((prev) => ({
                          ...prev,
                          [group.key]: !prev[group.key],
                        }))
                      }
                      className="flex min-w-0 flex-1 items-center gap-2 text-left font-medium"
                    >
                      <span className="truncate">{group.name}</span>
                      <span className="ml-auto shrink-0 text-xs font-normal text-neutral-500 dark:text-neutral-400">
                        {picked > 0 ? `${picked}/${paths.length}` : paths.length}
                      </span>
                    </button>
                  </div>

                  {open &&
                    group.skills.map((skill) => (
                      <label
                        key={skill.storePath}
                        title={skill.description ?? undefined}
                        className="flex cursor-default items-center gap-2 rounded-md py-1 pr-2 pl-[3.1rem] hover:bg-neutral-50 dark:hover:bg-neutral-800/60"
                      >
                        <input
                          type="checkbox"
                          checked={selected.has(skill.storePath.toLowerCase())}
                          onChange={(e) =>
                            toggle([skill.storePath], e.target.checked)
                          }
                          className="h-3.5 w-3.5 shrink-0 accent-accent-600"
                        />
                        <span className="truncate">{skill.displayName}</span>
                      </label>
                    ))}
                </div>
              );
            })
          )}
        </div>

        <footer className="flex items-center gap-3 border-t border-neutral-200 px-4 py-3 dark:border-neutral-800">
          <div className="min-w-0 flex-1 truncate text-xs text-neutral-500 dark:text-neutral-400">
            {error ? (
              <span className="text-red-600 dark:text-red-400">{error}</span>
            ) : (
              <>
                {selected.size} selected
                {added.length > 0 && (
                  <span className="text-emerald-700 dark:text-emerald-400">
                    {" "}
                    · +{added.length}
                  </span>
                )}
                {removed.length > 0 && (
                  <span className="text-red-600 dark:text-red-400">
                    {" "}
                    · −{removed.length}
                  </span>
                )}
              </>
            )}
          </div>
          <button
            type="button"
            disabled={saving}
            onClick={onCancel}
            className="rounded-md border border-neutral-300 bg-white px-3 py-1 text-xs font-medium hover:bg-neutral-50 disabled:opacity-40 dark:border-neutral-700 dark:bg-neutral-800 dark:hover:bg-neutral-700"
          >
            Cancel
          </button>
          <button
            type="button"
            disabled={!dirty || saving}
            onClick={() => void save()}
            title="Save (⌘↩)"
            className="inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-3 py-1 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-40"
          >
            {saving && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            Save
          </button>
        </footer>
      </div>
    </div>
  );
}
