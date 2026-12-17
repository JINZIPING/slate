import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type RefObject,
} from "react";
import { Check } from "lucide-react";

export type JumpMenuEntry =
  | {
      kind: "item";
      key: string;
      label: ReactNode;
      /** Plain text used for type-to-select; defaults to `label` when it is a string. */
      text?: string;
      detail?: ReactNode;
      icon?: ReactNode;
      checked?: boolean;
      disabled?: boolean;
      destructive?: boolean;
      onSelect: () => void;
    }
  | { kind: "header"; key: string; label: ReactNode }
  | { kind: "separator"; key: string };

type ItemEntry = Extract<JumpMenuEntry, { kind: "item" }>;

const TYPEAHEAD_RESET_MS = 600;

interface MenuPanelProps {
  entries: JumpMenuEntry[];
  ariaLabel: string;
  id?: string;
  /** Called with `true` when focus should go back to whatever opened the menu. */
  onClose: (refocus: boolean) => void;
  /** Pointer-downs inside this element do not count as "outside". */
  ignoreRef?: RefObject<HTMLElement | null>;
  className?: string;
  style?: CSSProperties;
  /** Runs after mount with the panel element, e.g. to keep it on screen. */
  onMount?: (panel: HTMLDivElement) => void;
  /** Highlight the first item on open (menus opened from the keyboard). */
  highlightFirst?: boolean;
  /** Start on the checked item (pickers); context menus start on nothing. */
  highlightChecked?: boolean;
}

/**
 * The menu list itself: arrow keys, Home/End, type-to-select, Enter/Space,
 * Escape, outside click and window blur. Shared by the pop-up and context menus.
 */
function MenuPanel({
  entries,
  ariaLabel,
  id,
  onClose,
  ignoreRef,
  className = "",
  style,
  onMount,
  highlightFirst = false,
  highlightChecked = true,
}: MenuPanelProps) {
  const enabledIndexes = entries
    .map((entry, i) => (entry.kind === "item" && !entry.disabled ? i : -1))
    .filter((i) => i >= 0);
  const checkedIndex = highlightChecked
    ? entries.findIndex((e) => e.kind === "item" && e.checked && !e.disabled)
    : -1;

  const [active, setActive] = useState<number>(
    checkedIndex >= 0 ? checkedIndex : highlightFirst ? (enabledIndexes[0] ?? -1) : -1,
  );
  const panelRef = useRef<HTMLDivElement>(null);
  const typeahead = useRef({ text: "", at: 0 });

  useLayoutEffect(() => {
    const panel = panelRef.current;
    if (!panel) return;
    onMount?.(panel);
    panel.focus({ preventScroll: true });
    // Mount-only: position and focus once.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (panelRef.current?.contains(target)) return;
      if (ignoreRef?.current?.contains(target)) return;
      onClose(false);
    };
    const onBlur = () => onClose(false);
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("blur", onBlur);
    window.addEventListener("resize", onBlur);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("resize", onBlur);
    };
  }, [ignoreRef, onClose]);

  useEffect(() => {
    if (active < 0) return;
    panelRef.current
      ?.querySelector<HTMLElement>(`[data-index="${active}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const choose = (entry: ItemEntry) => {
    if (entry.disabled) return;
    onClose(true);
    entry.onSelect();
  };

  const move = (delta: 1 | -1) => {
    if (enabledIndexes.length === 0) return;
    const pos = enabledIndexes.indexOf(active);
    const next =
      pos < 0
        ? delta > 0
          ? 0
          : enabledIndexes.length - 1
        : (pos + delta + enabledIndexes.length) % enabledIndexes.length;
    setActive(enabledIndexes[next]);
  };

  const typeToSelect = (char: string) => {
    const now = Date.now();
    const state = typeahead.current;
    state.text = now - state.at > TYPEAHEAD_RESET_MS ? char : state.text + char;
    state.at = now;
    const needle = state.text.toLowerCase();
    const pos = Math.max(0, enabledIndexes.indexOf(active));
    const skip = state.text.length === 1 ? 1 : 0;
    const order = [
      ...enabledIndexes.slice(pos + skip),
      ...enabledIndexes.slice(0, pos + skip),
    ];
    const hit = order.find((i) => {
      const entry = entries[i] as ItemEntry;
      const text =
        entry.text ?? (typeof entry.label === "string" ? entry.label : "");
      return text.toLowerCase().startsWith(needle);
    });
    if (hit !== undefined) setActive(hit);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    switch (e.key) {
      case "ArrowDown":
        e.preventDefault();
        move(1);
        break;
      case "ArrowUp":
        e.preventDefault();
        move(-1);
        break;
      case "Home":
        e.preventDefault();
        setActive(enabledIndexes[0] ?? -1);
        break;
      case "End":
        e.preventDefault();
        setActive(enabledIndexes[enabledIndexes.length - 1] ?? -1);
        break;
      case "Enter":
      case " ": {
        e.preventDefault();
        const entry = entries[active];
        if (entry?.kind === "item") choose(entry);
        break;
      }
      case "Escape":
        e.preventDefault();
        e.stopPropagation();
        onClose(true);
        break;
      case "Tab":
        e.preventDefault();
        onClose(true);
        break;
      default:
        if (e.key.length === 1 && !e.metaKey && !e.ctrlKey && !e.altKey) {
          e.preventDefault();
          typeToSelect(e.key);
        }
    }
  };

  return (
    <div
      ref={panelRef}
      id={id}
      role="menu"
      aria-label={ariaLabel}
      tabIndex={-1}
      onKeyDown={onKeyDown}
      onContextMenu={(e) => e.preventDefault()}
      style={style}
      className={`z-50 max-h-[60vh] min-w-[200px] max-w-[min(420px,80vw)] overflow-y-auto rounded-lg border border-neutral-200 bg-white/95 p-1 text-[13px] text-neutral-900 shadow-xl shadow-neutral-900/15 outline-none backdrop-blur-md dark:border-neutral-700 dark:bg-neutral-800/95 dark:text-neutral-100 dark:shadow-black/40 ${className}`}
    >
      {entries.map((entry, index) => {
        if (entry.kind === "separator") {
          return (
            <div
              key={entry.key}
              role="separator"
              className="mx-2 my-1 border-t border-neutral-200 dark:border-neutral-700"
            />
          );
        }
        if (entry.kind === "header") {
          return (
            <div
              key={entry.key}
              className="px-2 pt-1.5 pb-0.5 text-[11px] font-semibold text-neutral-500 dark:text-neutral-400"
            >
              {entry.label}
            </div>
          );
        }
        const highlighted = index === active && !entry.disabled;
        const isRadio = entry.checked !== undefined;
        return (
          <div
            key={entry.key}
            data-index={index}
            role={isRadio ? "menuitemradio" : "menuitem"}
            aria-checked={isRadio ? Boolean(entry.checked) : undefined}
            aria-disabled={entry.disabled || undefined}
            onPointerMove={() => {
              if (!entry.disabled && active !== index) setActive(index);
            }}
            onClick={() => choose(entry)}
            className={`flex cursor-default items-center gap-2 rounded-md py-1 pr-3 pl-1.5 select-none ${
              entry.disabled
                ? "text-neutral-400 dark:text-neutral-500"
                : highlighted
                  ? entry.destructive
                    ? "bg-red-600 text-white"
                    : "bg-accent-600 text-white"
                  : entry.destructive
                    ? "text-red-600 dark:text-red-400"
                    : ""
            }`}
          >
            <span className="flex w-4 shrink-0 justify-center">
              {entry.checked && <Check className="h-3.5 w-3.5" />}
            </span>
            {entry.icon && (
              <span
                className={`flex shrink-0 ${
                  highlighted ? "" : "text-neutral-500 dark:text-neutral-400"
                }`}
              >
                {entry.icon}
              </span>
            )}
            <span className="min-w-0 flex-1 truncate">{entry.label}</span>
            {entry.detail !== undefined && (
              <span
                className={`ml-4 shrink-0 text-xs ${
                  highlighted
                    ? "text-white/75"
                    : "text-neutral-500 dark:text-neutral-400"
                }`}
              >
                {entry.detail}
              </span>
            )}
          </div>
        );
      })}
    </div>
  );
}

interface JumpMenuProps {
  /** Content of the trigger button. */
  label: ReactNode;
  /** Accessible name for the trigger. */
  ariaLabel: string;
  title?: string;
  entries: JumpMenuEntry[];
  buttonClassName?: string;
  disabled?: boolean;
  /** Render the menu with fixed positioning (safe inside overflow-hidden containers). */
  fixed?: boolean;
}

/** A macOS-style pop-up menu that opens under its trigger button. */
export function JumpMenu({
  label,
  ariaLabel,
  title,
  entries,
  buttonClassName = "",
  disabled = false,
  fixed = false,
}: JumpMenuProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuId = useId();

  const close = useCallback((refocus: boolean) => {
    setOpen(false);
    if (refocus) triggerRef.current?.focus();
  }, []);

  useEffect(() => {
    if (disabled && open) setOpen(false);
  }, [disabled, open]);

  return (
    <div ref={rootRef} className="relative min-w-0">
      <button
        ref={triggerRef}
        type="button"
        disabled={disabled}
        aria-label={ariaLabel}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        title={title}
        onClick={() => {
          if (!disabled) setOpen((v) => !v);
        }}
        onKeyDown={(e) => {
          if (!disabled && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
            e.preventDefault();
            setOpen(true);
          }
        }}
        className={`flex min-w-0 max-w-full items-center gap-1 rounded-md px-1.5 py-0.5 outline-none transition-colors focus-visible:ring-2 focus-visible:ring-accent-500/50 disabled:opacity-40 ${
          open
            ? "bg-neutral-200/80 dark:bg-neutral-800"
            : "hover:bg-neutral-100 dark:hover:bg-neutral-800/70"
        } ${buttonClassName}`}
      >
        {label}
      </button>

      {open && (
        <MenuPanel
          id={menuId}
          entries={entries}
          ariaLabel={ariaLabel}
          onClose={close}
          ignoreRef={rootRef}
          className={fixed ? "fixed" : "absolute top-full left-0 mt-1"}
          onMount={(panel) => {
            if (fixed && triggerRef.current) {
              const triggerRect = triggerRef.current.getBoundingClientRect();
              const panelRect = panel.getBoundingClientRect();
              const margin = 8;
              let left = triggerRect.right - panelRect.width;
              if (left < margin) left = margin;
              if (left + panelRect.width > window.innerWidth - margin) {
                left = Math.max(
                  margin,
                  window.innerWidth - margin - panelRect.width,
                );
              }
              let top = triggerRect.bottom + 4;
              if (top + panelRect.height > window.innerHeight - margin) {
                const above = triggerRect.top - panelRect.height - 4;
                if (above >= margin) top = above;
              }
              panel.style.left = `${left}px`;
              panel.style.top = `${top}px`;
            } else if (
              panel.getBoundingClientRect().right >
              window.innerWidth - 8
            ) {
              panel.style.left = "auto";
              panel.style.right = "0";
            }
          }}
        />
      )}
    </div>
  );
}

/**
 * Right-click menus. Spread `onContextMenu={contextMenu.open(entries)}` onto an
 * element and render `contextMenu.element` once. Keyboard users get the same
 * menu with the Menu key or Shift+F10 on a focused element.
 */
export function useContextMenu() {
  const [state, setState] = useState<{
    x: number;
    y: number;
    entries: JumpMenuEntry[];
    returnFocus: HTMLElement | null;
    fromKeyboard: boolean;
    key: number;
  } | null>(null);

  const close = useCallback((refocus: boolean) => {
    setState((current) => {
      if (refocus) current?.returnFocus?.focus({ preventScroll: true });
      return null;
    });
  }, []);

  const open = useCallback(
    (entries: JumpMenuEntry[]) => (e: React.MouseEvent<HTMLElement>) => {
      if (entries.length === 0) return;
      e.preventDefault();
      e.stopPropagation();
      // Keyboard-triggered events report (0,0): anchor to the element instead.
      let { clientX: x, clientY: y } = e;
      const fromKeyboard = x === 0 && y === 0;
      if (fromKeyboard) {
        const rect = e.currentTarget.getBoundingClientRect();
        x = rect.left + 12;
        y = rect.bottom;
      }
      const focusable = (e.target as HTMLElement).closest<HTMLElement>(
        "button, [tabindex], a, input, select, textarea",
      );
      setState({
        x,
        y,
        entries,
        returnFocus: focusable ?? e.currentTarget,
        fromKeyboard,
        key: Date.now(),
      });
    },
    [],
  );

  const element = state ? (
    <MenuPanel
      key={state.key}
      entries={state.entries}
      ariaLabel="Context menu"
      onClose={close}
      highlightFirst={state.fromKeyboard}
      highlightChecked={false}
      className="fixed"
      style={{ left: state.x, top: state.y }}
      onMount={(panel) => {
        // Flip/clamp so the whole menu stays inside the window.
        const rect = panel.getBoundingClientRect();
        const margin = 8;
        if (rect.right > window.innerWidth - margin) {
          panel.style.left = `${Math.max(margin, state.x - rect.width)}px`;
        }
        if (rect.bottom > window.innerHeight - margin) {
          panel.style.top = `${Math.max(margin, state.y - rect.height)}px`;
        }
      }}
    />
  ) : null;

  return { open, close, element, isOpen: state !== null };
}
