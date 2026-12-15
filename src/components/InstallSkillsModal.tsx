import { useState } from "react";
import {
  AlertCircle,
  Check,
  CheckCircle2,
  Copy,
  Loader2,
  Terminal,
  X,
} from "lucide-react";
import {
  api,
  formatError,
  type CommandOutput,
  type EnvStatus,
} from "../api/client";

interface InstallSkillsModalProps {
  env: EnvStatus | null;
  latest?: boolean;
  onClose: () => void;
  onInstalled: () => Promise<EnvStatus | void>;
}

type InstallStage = "idle" | "running" | "success" | "error";

export function InstallSkillsModal({
  latest = false,
  onClose,
  onInstalled,
}: InstallSkillsModalProps) {
  const [stage, setStage] = useState<InstallStage>("idle");
  const [output, setOutput] = useState<CommandOutput | null>(null);
  const [installedVersion, setInstalledVersion] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const commandText = latest
    ? "npm install -g skills@latest"
    : "npm install -g skills";

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(commandText);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard may be unavailable in some environments; ignore silently.
    }
  };

  const handleRun = async () => {
    setStage("running");
    setErrorMsg(null);
    setOutput(null);
    try {
      const res = await api.envInstallSkills(latest);
      setOutput(res);
      const nextEnv = await onInstalled();
      if (nextEnv && nextEnv.readiness === "ready") {
        setInstalledVersion(nextEnv.skillsVersion);
        setStage("success");
      } else {
        setErrorMsg(
          "Installed, but Slate still can't find `skills`. Make sure npm's global folder (see `npm prefix -g`) is on your PATH, then restart Slate.",
        );
        setStage("error");
      }
    } catch (err) {
      setErrorMsg(formatError(err));
      setStage("error");
    }
  };

  const isRunning = stage === "running";

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4 backdrop-blur-xs">
      <div className="flex w-full max-w-lg flex-col overflow-hidden rounded-xl border border-neutral-200 bg-white shadow-2xl dark:border-neutral-800 dark:bg-neutral-900">
        <header className="flex items-center justify-between border-b border-neutral-200 px-5 py-3.5 dark:border-neutral-800">
          <div className="flex items-center gap-2">
            <Terminal className="h-4 w-4 text-amber-600 dark:text-amber-400" />
            <h2 className="text-sm font-semibold">
              {latest ? "Upgrade skills CLI" : "Install skills CLI"}
            </h2>
          </div>
          <button
            onClick={onClose}
            disabled={isRunning}
            title="Close"
            className="rounded p-1 text-neutral-400 hover:bg-neutral-100 hover:text-neutral-700 disabled:opacity-40 dark:hover:bg-neutral-800 dark:hover:text-neutral-200"
          >
            <X className="h-4 w-4" />
          </button>
        </header>

        <div className="space-y-4 px-5 py-4 text-sm">
          <p className="text-neutral-600 dark:text-neutral-300">
            Slate uses the <code>skills</code> tool to add and remove skills
            in your projects. {latest ? "Updating" : "Installing"} it runs:
          </p>

          <div className="flex items-center justify-between gap-2 rounded-lg border border-neutral-200 bg-neutral-100 px-3 py-2.5 font-mono text-xs dark:border-neutral-800 dark:bg-neutral-950">
            <code className="truncate text-neutral-900 dark:text-neutral-100">
              {commandText}
            </code>
            <button
              onClick={() => void handleCopy()}
              disabled={isRunning}
              className="inline-flex shrink-0 items-center gap-1 rounded border border-neutral-300 bg-white px-2 py-1 text-[11px] font-sans text-neutral-700 hover:bg-neutral-50 disabled:opacity-40 dark:border-neutral-700 dark:bg-neutral-900 dark:text-neutral-200 dark:hover:bg-neutral-800"
            >
              {copied ? (
                <>
                  <Check className="h-3 w-3 text-emerald-600" />
                  Copied
                </>
              ) : (
                <>
                  <Copy className="h-3 w-3" />
                  Copy
                </>
              )}
            </button>
          </div>


          {stage === "running" && (
            <div className="flex items-center gap-3 rounded-lg border border-accent-200 bg-accent-50 px-3.5 py-3 text-xs text-accent-900 dark:border-accent-800/60 dark:bg-accent-950/50 dark:text-accent-100">
              <Loader2 className="h-4 w-4 shrink-0 animate-spin" />
              <div>
                <div className="font-medium">
                  Installing global <code>skills</code> CLI...
                </div>
                <div className="mt-0.5 opacity-80">
                  Please wait until npm finishes. This usually takes a few
                  seconds.
                </div>
              </div>
            </div>
          )}

          {stage === "success" && (
            <div className="space-y-2 rounded-lg border border-emerald-200 bg-emerald-50 px-3.5 py-3 text-xs text-emerald-900 dark:border-emerald-800/60 dark:bg-emerald-950/50 dark:text-emerald-100">
              <div className="flex items-center gap-2 font-medium">
                <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-600 dark:text-emerald-400" />
                <span>
                  Installation complete
                  {installedVersion ? ` (skills ${installedVersion})` : ""}.
                </span>
              </div>
              {output?.stdout.trim() && (
                <pre className="max-h-32 overflow-auto rounded bg-emerald-950/10 p-2 font-mono text-[11px] whitespace-pre-wrap dark:bg-black/30">
                  {output.stdout.trim()}
                </pre>
              )}
            </div>
          )}

          {stage === "error" && errorMsg && (
            <div className="space-y-2 rounded-lg border border-red-200 bg-red-50 px-3.5 py-3 text-xs text-red-900 dark:border-red-800/60 dark:bg-red-950/50 dark:text-red-100">
              <div className="flex items-center gap-2 font-medium">
                <AlertCircle className="h-4 w-4 shrink-0 text-red-600 dark:text-red-400" />
                <span>Installation failed</span>
              </div>
              <pre className="max-h-36 overflow-auto rounded bg-red-950/10 p-2 font-mono text-[11px] whitespace-pre-wrap dark:bg-black/30">
                {errorMsg}
              </pre>
            </div>
          )}
        </div>

        <footer className="flex items-center justify-end gap-2 border-t border-neutral-200 px-5 py-3 dark:border-neutral-800">
          {stage === "success" ? (
            <button
              onClick={onClose}
              className="rounded-md bg-accent-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-accent-700"
            >
              Done
            </button>
          ) : (
            <>
              <button
                onClick={onClose}
                disabled={isRunning}
                className="rounded-md border border-neutral-300 px-3 py-1.5 text-xs font-medium text-neutral-700 hover:bg-neutral-50 disabled:opacity-40 dark:border-neutral-700 dark:text-neutral-200 dark:hover:bg-neutral-800"
              >
                Cancel
              </button>
              <button
                onClick={() => void handleRun()}
                disabled={isRunning}
                className="inline-flex items-center gap-1.5 rounded-md bg-accent-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-accent-700 disabled:opacity-50"
              >
                {isRunning && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                {isRunning
                  ? latest
                    ? "Updating…"
                    : "Installing…"
                  : stage === "error"
                    ? "Try Again"
                    : latest
                      ? "Update"
                      : "Install"}
              </button>
            </>
          )}
        </footer>
      </div>
    </div>
  );
}
