import { useState, type KeyboardEvent } from "react";
import { Check, Plus, X } from "lucide-react";

export const PRESET_AGENTS = [
  "claude-code",
  "cursor",
  "codex",
  "windsurf",
  "antigravity",
  "github-copilot",
] as const;

interface AgentSelectorProps {
  value: string[];
  onChange: (agents: string[]) => void;
  disabled?: boolean;
}

const chipBase =
  "inline-flex h-7 items-center gap-1 rounded-full border px-2.5 text-xs font-medium transition-colors disabled:opacity-50";
const chipOn =
  "border-accent-600 bg-accent-600 text-white hover:bg-accent-700 dark:border-accent-500 dark:bg-accent-500 dark:text-neutral-950 dark:hover:bg-accent-400";
const chipOff =
  "border-neutral-200 bg-white text-neutral-600 hover:border-neutral-300 hover:text-neutral-900 dark:border-neutral-700 dark:bg-neutral-900 dark:text-neutral-300 dark:hover:border-neutral-600 dark:hover:text-neutral-100";

/** Toggle chips for the agents a project links to; "Other…" adds one by name. */
export function AgentSelector({
  value,
  onChange,
  disabled = false,
}: AgentSelectorProps) {
  const [adding, setAdding] = useState(false);
  const [customInput, setCustomInput] = useState("");
  const [inputError, setInputError] = useState<string | null>(null);

  const selectedKeys = new Set(value.map((a) => a.toLowerCase()));
  const presetKeySet = new Set<string>(PRESET_AGENTS);
  const customAgents = value.filter((a) => !presetKeySet.has(a.toLowerCase()));

  const toggle = (agent: string) => {
    if (disabled) return;
    const key = agent.toLowerCase();
    onChange(
      selectedKeys.has(key)
        ? value.filter((a) => a.toLowerCase() !== key)
        : [...value, agent],
    );
  };

  const closeInput = () => {
    setAdding(false);
    setCustomInput("");
    setInputError(null);
  };

  const commitCustom = () => {
    const trimmed = customInput.trim();
    if (!trimmed) {
      closeInput();
      return;
    }
    if (/\s/.test(trimmed)) {
      setInputError("Agent names can't contain spaces.");
      return;
    }
    const key = trimmed.toLowerCase();
    if (!selectedKeys.has(key)) {
      const preset = PRESET_AGENTS.find((p) => p === key);
      onChange([...value, preset ?? trimmed]);
    }
    closeInput();
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") {
      e.preventDefault();
      commitCustom();
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      closeInput();
    }
  };

  return (
    <div className="space-y-1.5">
      <div className="flex flex-wrap gap-1.5">
        {PRESET_AGENTS.map((agent) => {
          const active = selectedKeys.has(agent);
          return (
            <button
              key={agent}
              type="button"
              aria-pressed={active}
              disabled={disabled}
              onClick={() => toggle(agent)}
              className={`${chipBase} ${active ? chipOn : chipOff}`}
            >
              {active && <Check className="h-3 w-3" strokeWidth={2.5} />}
              {agent}
            </button>
          );
        })}

        {customAgents.map((agent) => (
          <span key={agent.toLowerCase()} className={`${chipBase} ${chipOn} pr-1`}>
            <Check className="h-3 w-3" strokeWidth={2.5} />
            {agent}
            <button
              type="button"
              disabled={disabled}
              onClick={() => toggle(agent)}
              aria-label={`Remove ${agent}`}
              className="ml-0.5 rounded-full p-0.5 hover:bg-white/20 disabled:opacity-50 dark:hover:bg-black/15"
            >
              <X className="h-3 w-3" />
            </button>
          </span>
        ))}

        {adding ? (
          <input
            autoFocus
            type="text"
            value={customInput}
            disabled={disabled}
            onChange={(e) => {
              setCustomInput(e.target.value);
              if (inputError) setInputError(null);
            }}
            onKeyDown={handleKeyDown}
            onBlur={commitCustom}
            placeholder="agent name"
            aria-label="Other agent name"
            className="h-7 w-32 rounded-full border border-accent-400 bg-white px-2.5 text-xs text-neutral-900 placeholder:text-neutral-400 focus:outline-none focus:ring-2 focus:ring-accent-500/30 dark:bg-neutral-900 dark:text-neutral-100"
          />
        ) : (
          <button
            type="button"
            disabled={disabled}
            onClick={() => setAdding(true)}
            className={`${chipBase} border-dashed border-neutral-300 text-neutral-500 hover:border-neutral-400 hover:text-neutral-800 dark:border-neutral-600 dark:text-neutral-400 dark:hover:text-neutral-100`}
          >
            <Plus className="h-3 w-3" />
            Other…
          </button>
        )}
      </div>

      {inputError && (
        <p className="text-xs text-red-600 dark:text-red-400">{inputError}</p>
      )}
    </div>
  );
}
