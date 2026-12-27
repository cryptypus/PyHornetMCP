import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Editor, { type OnMount } from "@monaco-editor/react";
import {
  AlertTriangle,
  CheckCircle2,
  Copy,
  Download,
  Eraser,
  FileCode2,
  FolderOpen,
  History,
  Link2,
  Play,
  Plus,
  RefreshCw,
  Save,
  Search,
  Sparkles,
  Trash2,
  Unplug,
  Upload,
  XCircle,
} from "lucide-react";
import { backend, formatBytes, isTauriRuntime } from "../lib/tauri";
import { ensureMonacoThemes, monacoThemeName } from "../lib/themes";
import { DEFAULT_PREFERENCES, useWorkspace } from "../lib/workspace";
import type {
  AttachableProcess,
  AttachedSessionInfo,
  AttachmentState,
  InjectionExecutionResult,
  PayloadCategory,
  PayloadDefinition,
} from "../types";
import {
  Badge,
  Button,
  Checkbox,
  EmptyState,
  ErrorBanner,
  Input,
  PanelHeader,
  Select,
} from "../components/ui/Primitives";
import { ResizeHandle } from "../components/ui/SplitPane";
import { showElementContextMenu, copyToClipboard } from "../components/ui/ContextMenu";

const CATEGORY_LABELS: Record<PayloadCategory | "all", string> = {
  all: "All Categories",
  runtime_inspection: "Runtime Inspection",
  diagnostics: "Diagnostics",
  profiling: "Profiling",
  developer_utilities: "Developer Utilities",
  custom: "Custom",
};

function stateTone(state: AttachmentState): "neutral" | "accent" | "warn" | "danger" | "info" {
  switch (state) {
    case "connected":
      return "accent";
    case "connecting":
    case "executing":
      return "info";
    case "connection_lost":
      return "warn";
    case "error":
      return "danger";
    default:
      return "neutral";
  }
}

function stateLabel(state: AttachmentState): string {
  switch (state) {
    case "connected":
      return "Connected";
    case "connecting":
      return "Connecting";
    case "executing":
      return "Executing";
    case "connection_lost":
      return "Connection Lost";
    case "error":
      return "Error";
    default:
      return "Disconnected";
  }
}

function formatPythonBasic(source: string): string {
  const lines = source
    .replace(/\r\n/g, "\n")
    .split("\n")
    .map((line) => line.replace(/\t/g, "    ").replace(/[ \t]+$/g, ""));
  while (lines.length > 1 && lines[lines.length - 1] === "") {
    lines.pop();
  }
  return lines.join("\n") + "\n";
}

function downloadTextFile(filename: string, content: string, mime = "text/plain") {
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}

function clientStateModifyingHeuristic(code: string): boolean {
  const lower = code.toLowerCase();
  const patterns = [
    "setattr(",
    "delattr(",
    "os.environ[",
    "os.remove(",
    "os.unlink(",
    "shutil.rmtree(",
    "os.kill(",
    "sys.exit(",
    "subprocess.",
    "__dict__[",
  ];
  return patterns.some((p) => lower.includes(p));
}

export const InjectionPage: React.FC<{
  initialPidRequest?: { pid: number; nonce: number } | null;
}> = ({ initialPidRequest }) => {
  const { prefs, activeThemeId, setPanelSize } = useWorkspace();

  // Process & attachment state
  const [processes, setProcesses] = useState<AttachableProcess[]>([]);
  const [sessions, setSessions] = useState<AttachedSessionInfo[]>([]);
  const [selectedPid, setSelectedPid] = useState<number | null>(null);
  const [attachedSession, setAttachedSession] = useState<AttachedSessionInfo | null>(null);
  const [attachmentState, setAttachmentState] = useState<AttachmentState>("disconnected");
  const [procSearch, setProcSearch] = useState("");
  const [attachableOnly, setAttachableOnly] = useState(false);
  const [loadingProcs, setLoadingProcs] = useState(false);

  // Payloads state
  const [payloads, setPayloads] = useState<PayloadDefinition[]>([]);
  const [selectedPayloadId, setSelectedPayloadId] = useState<string | null>(null);
  const [categoryFilter, setCategoryFilter] = useState<PayloadCategory | "all">("all");
  const [payloadSearch, setPayloadSearch] = useState("");
  const [editingPayload, setEditingPayload] = useState<PayloadDefinition | null>(null);

  // Code editor & execution state
  const [code, setCode] = useState<string>(
    "# Select an attachable Python process, then press Execute (Ctrl+Enter)\nimport os, platform, sys\nprint(f'PID={os.getpid()} Python={platform.python_version()} ({sys.executable})')\n"
  );
  const [activePayloadRef, setActivePayloadRef] = useState<string | null>(null);
  const [executing, setExecuting] = useState(false);
  const [lastResult, setLastResult] = useState<InjectionExecutionResult | null>(null);
  const [history, setHistory] = useState<InjectionExecutionResult[]>([]);
  const [bottomTab, setBottomTab] = useState<"output" | "history" | "metadata">("output");
  const [error, setError] = useState<string | null>(null);

  // Confirmation modal for state-modifying execution
  const [pendingConfirm, setPendingConfirm] = useState<{
    pid: number;
    code: string;
    payloadId: string | null;
    reason: string;
  } | null>(null);

  // Hidden file inputs for Load .py and Import Payloads JSON
  const pyFileInputRef = useRef<HTMLInputElement | null>(null);
  const importPayloadRef = useRef<HTMLInputElement | null>(null);
  const executeTriggerRef = useRef<() => void>(() => {});

  const refreshProcesses = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setLoadingProcs(true);
    try {
      const [procs, activeSessions] = await Promise.all([
        backend.injectListProcesses(),
        backend.injectStatus(),
      ]);
      setProcesses(procs);
      setSessions(activeSessions);

      setAttachedSession((prev) => {
        if (prev) {
          const updated = activeSessions.find((s) => s.pid === prev.pid);
          if (updated) {
            setAttachmentState(updated.state);
            return updated;
          }
          setAttachmentState("connection_lost");
          return null;
        }
        if (activeSessions.length > 0) {
          setAttachmentState(activeSessions[0].state);
          return activeSessions[0];
        }
        return null;
      });
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoadingProcs(false);
    }
  }, []);

  const refreshPayloadsAndHistory = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [plist, hist] = await Promise.all([
        backend.payloadsList(),
        backend.injectHistory(100),
      ]);
      setPayloads(plist);
      setHistory(hist);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    void refreshProcesses();
    void refreshPayloadsAndHistory();
  }, [refreshProcesses, refreshPayloadsAndHistory]);

  useEffect(() => {
    if (initialPidRequest?.pid) {
      setSelectedPid(initialPidRequest.pid);
      void handleAttach(initialPidRequest.pid);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialPidRequest?.nonce, initialPidRequest?.pid]);

  const selectedProcess = useMemo(
    () => processes.find((p) => p.pid === selectedPid) ?? null,
    [processes, selectedPid]
  );

  const selectedPayload = useMemo(
    () => payloads.find((p) => p.id === selectedPayloadId) ?? null,
    [payloads, selectedPayloadId]
  );

  const filteredProcesses = useMemo(() => {
    const q = procSearch.trim().toLowerCase();
    return processes.filter((p) => {
      if (attachableOnly && !p.attachable) return false;
      if (!q) return true;
      return (
        String(p.pid).includes(q) ||
        p.base_name.toLowerCase().includes(q) ||
        p.python_version.toLowerCase().includes(q) ||
        (p.script ?? "").toLowerCase().includes(q)
      );
    });
  }, [processes, procSearch, attachableOnly]);

  const filteredPayloads = useMemo(() => {
    const q = payloadSearch.trim().toLowerCase();
    return payloads.filter((p) => {
      if (categoryFilter !== "all" && p.category !== categoryFilter) return false;
      if (!q) return true;
      return (
        p.name.toLowerCase().includes(q) ||
        p.id.toLowerCase().includes(q) ||
        p.folder.toLowerCase().includes(q) ||
        p.description.toLowerCase().includes(q) ||
        p.tags.some((t) => t.toLowerCase().includes(q))
      );
    });
  }, [payloads, categoryFilter, payloadSearch]);

  const handleAttach = async (pid: number) => {
    setError(null);
    setAttachmentState("connecting");
    try {
      const session = await backend.injectAttach(pid);
      setAttachedSession(session);
      setSelectedPid(pid);
      setAttachmentState("connected");
      await refreshProcesses();
    } catch (e) {
      setAttachmentState("error");
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const handleDisconnect = async () => {
    if (!attachedSession) return;
    setError(null);
    try {
      await backend.injectDetach(attachedSession.pid);
      setAttachedSession(null);
      setAttachmentState("disconnected");
      await refreshProcesses();
    } catch (e) {
      setAttachmentState("error");
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const runExecution = useCallback(
    async (pid: number, source: string, payloadId: string | null) => {
      setError(null);
      setExecuting(true);
      setAttachmentState("executing");
      setBottomTab("output");
      try {
        const res = await backend.injectExecute(pid, source, payloadId);
        setLastResult(res);
        setAttachmentState("connected");
        const hist = await backend.injectHistory(100);
        setHistory(hist);
      } catch (e) {
        const msg = e instanceof Error ? e.message : String(e);
        if (
          msg.toLowerCase().includes("connection") ||
          msg.toLowerCase().includes("closed") ||
          msg.toLowerCase().includes("not attached")
        ) {
          setAttachmentState("connection_lost");
          setAttachedSession(null);
        } else {
          setAttachmentState("error");
        }
        setError(msg);
      } finally {
        setExecuting(false);
      }
    },
    []
  );

  const requestExecute = useCallback(
    async (overrideCode?: string, overridePayload?: PayloadDefinition | null) => {
      if (!attachedSession) {
        setError("Attach to an authorized Python process before executing code.");
        return;
      }
      const sourceToRun = overrideCode ?? code;
      if (!sourceToRun.trim()) {
        setError("Code editor is empty.");
        return;
      }
      const payloadId = overridePayload ? overridePayload.id : activePayloadRef;
      let modifiesState = Boolean(overridePayload?.modifies_state);
      if (!modifiesState) {
        try {
          modifiesState = isTauriRuntime()
            ? await backend.payloadsCheckModifiesState(sourceToRun)
            : clientStateModifyingHeuristic(sourceToRun);
        } catch {
          modifiesState = clientStateModifyingHeuristic(sourceToRun);
        }
      }

      if (modifiesState) {
        setPendingConfirm({
          pid: attachedSession.pid,
          code: sourceToRun,
          payloadId,
          reason:
            overridePayload?.modifies_state
              ? "Payload is marked as state-modifying."
              : "Static check detected attribute, environment, filesystem, or process-modifying calls.",
        });
        return;
      }
      await runExecution(attachedSession.pid, sourceToRun, payloadId);
    },
    [attachedSession, code, activePayloadRef, runExecution]
  );

  executeTriggerRef.current = () => {
    void requestExecute();
  };

  const handleEditorMount: OnMount = (editor, monaco) => {
    editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.Enter, () => {
      executeTriggerRef.current();
    });
  };

  const loadPayloadIntoEditor = (p: PayloadDefinition) => {
    setSelectedPayloadId(p.id);
    setCode(p.code);
    setActivePayloadRef(p.id);
    setEditingPayload(p.builtin ? null : { ...p });
  };

  const createNewCustomPayload = () => {
    const now = new Date().toISOString();
    const draft: PayloadDefinition = {
      id: `custom-${Date.now()}`,
      name: "Untitled Payload",
      description: "",
      category: "custom",
      folder: "custom",
      tags: [],
      code: "# Custom PyHornet payload\nimport sys\nprint(sys.version)\n",
      permissions: ["read_runtime"],
      expected_output: "Custom diagnostic output",
      compatibility: "CPython 3.8+",
      modifies_state: false,
      builtin: false,
      created_at: now,
      updated_at: now,
    };
    setEditingPayload(draft);
    setSelectedPayloadId(draft.id);
    setCode(draft.code);
    setActivePayloadRef(draft.id);
    setBottomTab("metadata");
  };

  const duplicatePayload = (source: PayloadDefinition) => {
    const now = new Date().toISOString();
    const copy: PayloadDefinition = {
      ...source,
      id: `custom-${Date.now()}`,
      name: `${source.name} (Copy)`,
      category: "custom",
      folder: source.builtin ? "custom" : source.folder,
      builtin: false,
      created_at: now,
      updated_at: now,
    };
    setEditingPayload(copy);
    setSelectedPayloadId(copy.id);
    setCode(copy.code);
    setActivePayloadRef(copy.id);
    setBottomTab("metadata");
  };

  const saveEditingPayload = async () => {
    if (!editingPayload) return;
    setError(null);
    const toSave: PayloadDefinition = {
      ...editingPayload,
      code,
      builtin: false,
      updated_at: new Date().toISOString(),
    };
    try {
      const saved = await backend.payloadsSaveCustom(toSave);
      setEditingPayload(saved);
      setSelectedPayloadId(saved.id);
      setActivePayloadRef(saved.id);
      await refreshPayloadsAndHistory();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const deleteCustomPayload = async (id: string) => {
    setError(null);
    try {
      await backend.payloadsDeleteCustom(id);
      if (selectedPayloadId === id) {
        setSelectedPayloadId(null);
        setEditingPayload(null);
        setActivePayloadRef(null);
      }
      await refreshPayloadsAndHistory();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const handleLoadPyFile = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") {
        setCode(reader.result);
        setActivePayloadRef(null);
      }
    };
    reader.readAsText(file);
    e.target.value = "";
  };

  const handleImportPayloads = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = async () => {
      try {
        const parsed = JSON.parse(String(reader.result));
        const items: PayloadDefinition[] = Array.isArray(parsed) ? parsed : [parsed];
        for (const item of items) {
          const now = new Date().toISOString();
          await backend.payloadsSaveCustom({
            id: item.id?.startsWith("custom-") ? item.id : `custom-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
            name: item.name || "Imported Payload",
            description: item.description || "",
            category: "custom",
            folder: item.folder || "imported",
            tags: Array.isArray(item.tags) ? item.tags : [],
            code: item.code || "",
            permissions: Array.isArray(item.permissions) ? item.permissions : ["read_runtime"],
            expected_output: item.expected_output || "",
            compatibility: item.compatibility || "CPython 3.8+",
            modifies_state: Boolean(item.modifies_state),
            builtin: false,
            created_at: item.created_at || now,
            updated_at: now,
          });
        }
        await refreshPayloadsAndHistory();
      } catch (err) {
        setError(`Failed to import payload JSON: ${err instanceof Error ? err.message : String(err)}`);
      }
    };
    reader.readAsText(file);
    e.target.value = "";
  };

  const exportPayloads = () => {
    const customOnly = payloads.filter((p) => !p.builtin);
    const exportData = selectedPayload ? [selectedPayload] : customOnly;
    downloadTextFile(
      selectedPayload ? `${selectedPayload.id}.payload.json` : "pyhornet-custom-payloads.json",
      JSON.stringify(exportData, null, 2),
      "application/json"
    );
  };

  const exportOutputLog = (format: "json" | "txt") => {
    if (!lastResult) return;
    if (format === "json") {
      downloadTextFile(
        `injection-${lastResult.pid}-${lastResult.execution_id.slice(0, 8)}.json`,
        JSON.stringify(lastResult, null, 2),
        "application/json"
      );
    } else {
      const lines = [
        `Execution ID: ${lastResult.execution_id}`,
        `PID: ${lastResult.pid}`,
        `Timestamp: ${lastResult.timestamp}`,
        `Duration: ${lastResult.duration_ms} ms`,
        `Status: ${lastResult.ok ? "OK" : "ERROR"}`,
        "",
        "--- RETURN VALUE ---",
        lastResult.return_value ?? "(none)",
        "",
        "--- STDOUT ---",
        lastResult.stdout || "(empty)",
        "",
        "--- STDERR ---",
        lastResult.stderr || "(empty)",
        ...(lastResult.traceback ? ["", "--- TRACEBACK ---", lastResult.traceback] : []),
      ];
      downloadTextFile(
        `injection-${lastResult.pid}-${lastResult.execution_id.slice(0, 8)}.log`,
        lines.join("\n"),
        "text/plain"
      );
    }
  };

  return (
    <div className="h-full flex flex-col overflow-hidden bg-app">
      {/* Top Toolbar: Attachment Status + Editor Actions */}
      <div className="h-10 px-3 bg-surface border-b border-border flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <Badge tone={stateTone(attachmentState)}>{stateLabel(attachmentState)}</Badge>
          {attachedSession ? (
            <span className="text-xs font-mono text-fg-primary truncate">
              PID {attachedSession.pid} · {attachedSession.base_name} · Python{" "}
              {attachedSession.python_version} · 127.0.0.1:{attachedSession.port}
            </span>
          ) : (
            <span className="text-xs text-fg-muted truncate">
              No active attachment — select an attachable Python process
            </span>
          )}
          {attachedSession && (
            <Button size="xs" variant="danger" onClick={() => void handleDisconnect()}>
              <Unplug className="w-3 h-3" /> Disconnect
            </Button>
          )}
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          <Button
            size="xs"
            variant="primary"
            disabled={!attachedSession || executing}
            onClick={() => void requestExecute()}
            title="Execute Python code in attached process (Ctrl+Enter)"
          >
            <Play className="w-3 h-3" /> {executing ? "Executing..." : "Execute"}
          </Button>
          <Button
            size="xs"
            onClick={() => setCode((c) => formatPythonBasic(c))}
            title="Normalize indentation & trailing whitespace"
          >
            <Sparkles className="w-3 h-3" /> Format
          </Button>
          <Button
            size="xs"
            onClick={() => {
              setCode("");
              setActivePayloadRef(null);
            }}
            title="Clear code editor"
          >
            <Eraser className="w-3 h-3" /> Clear
          </Button>
          <Button size="xs" onClick={() => pyFileInputRef.current?.click()} title="Load .py file">
            <FolderOpen className="w-3 h-3" /> Load
          </Button>
          <Button
            size="xs"
            onClick={() =>
              downloadTextFile(
                `${selectedPayload ? selectedPayload.id : "injection_script"}.py`,
                code,
                "text/x-python"
              )
            }
            title="Save editor content as .py"
          >
            <Save className="w-3 h-3" /> Save .py
          </Button>
          <input
            ref={pyFileInputRef}
            type="file"
            accept=".py,.txt"
            onChange={handleLoadPyFile}
            className="hidden"
          />
          <input
            ref={importPayloadRef}
            type="file"
            accept=".json"
            onChange={handleImportPayloads}
            className="hidden"
          />
        </div>
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      {/* Main Split Workspace */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        {/* LEFT COLUMN: Process Selector (top) + Payload Library (bottom) */}
        <aside
          style={{ width: prefs.panelSizes.injectionLeftWidth }}
          className="flex flex-col bg-sidebar shrink-0 min-h-0 overflow-hidden"
        >
          {/* Top-Left: Process Selector */}
          <div
            style={{ height: prefs.panelSizes.injectionProcessHeight }}
            className="flex flex-col min-h-0 shrink-0 overflow-hidden"
          >
            <PanelHeader
              title={`Python Processes (${filteredProcesses.length})`}
              right={
                <div className="flex items-center gap-1">
                  <Checkbox
                    checked={attachableOnly}
                    onChange={setAttachableOnly}
                    label="Attachable"
                    className="text-2xs"
                  />
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => void refreshProcesses()}
                    disabled={loadingProcs}
                    title="Refresh processes"
                  >
                    <RefreshCw className={`w-3 h-3 ${loadingProcs ? "animate-spin" : ""}`} />
                  </Button>
                </div>
              }
            />
            <div className="p-1.5 border-b border-border bg-surface flex items-center gap-1.5 shrink-0">
              <Search className="w-3.5 h-3.5 text-fg-muted shrink-0" />
              <Input
                value={procSearch}
                onChange={(e) => setProcSearch(e.target.value)}
                placeholder="Filter PID, name, version..."
                className="flex-1 h-6 text-2xs"
              />
            </div>

            <div className="flex-1 overflow-auto divide-y divide-border-subtle">
              {filteredProcesses.length === 0 ? (
                <EmptyState
                  title={
                    isTauriRuntime()
                      ? "No matching Python processes found. Start any Python app and click Refresh."
                      : "Process discovery runs in the native PyHornet Studio desktop app."
                  }
                />
              ) : (
                filteredProcesses.map((p) => {
                  const isSelected = selectedPid === p.pid;
                  const isAttached = sessions.some((s) => s.pid === p.pid);
                  return (
                    <div
                      key={p.pid}
                      onClick={() => setSelectedPid(p.pid)}
                      onContextMenu={(e) =>
                        showElementContextMenu(e, [
                          {
                            items: [
                              isAttached
                                ? {
                                    id: `inj-det-${p.pid}`,
                                    label: "Disconnect",
                                    icon: Unplug,
                                    onSelect: () => void handleDisconnect(),
                                  }
                                : {
                                    id: `inj-att-${p.pid}`,
                                    label: "Attach for Injection",
                                    icon: Link2,
                                    disabled: !p.attachable,
                                    onSelect: () => void handleAttach(p.pid),
                                  },
                              {
                                id: `inj-copy-pid-${p.pid}`,
                                label: `Copy PID (${p.pid})`,
                                icon: Copy,
                                onSelect: () => void copyToClipboard(String(p.pid)),
                              },
                              {
                                id: `inj-copy-exe-${p.pid}`,
                                label: "Copy Executable Path",
                                onSelect: () => void copyToClipboard(p.executable_path),
                              },
                              {
                                id: `inj-ref-${p.pid}`,
                                label: "Refresh Processes",
                                icon: RefreshCw,
                                onSelect: () => void refreshProcesses(),
                              },
                            ],
                          },
                        ])
                      }
                      className={`px-2.5 py-1.5 cursor-pointer flex items-center justify-between gap-2 text-xs ${
                        isSelected ? "bg-selected" : "hover:bg-hover"
                      }`}
                    >
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="font-mono text-fg-primary font-medium">{p.pid}</span>
                          <span className="truncate text-fg-primary">{p.base_name}</span>
                          <span className="text-2xs font-mono text-fg-muted">
                            {p.python_version}
                          </span>
                        </div>
                        <div className="text-2xs text-fg-muted truncate font-mono">
                          {p.script || p.executable_path}
                        </div>
                      </div>
                      <div className="flex items-center gap-1 shrink-0">
                        {isAttached ? (
                          <Badge tone="accent">Attached</Badge>
                        ) : p.attachable ? (
                          <Button
                            size="xs"
                            variant="primary"
                            onClick={(e) => {
                              e.stopPropagation();
                              void handleAttach(p.pid);
                            }}
                          >
                            <Link2 className="w-3 h-3" /> Attach
                          </Button>
                        ) : (
                          <Badge tone="neutral">Not debuggable</Badge>
                        )}
                      </div>
                    </div>
                  );
                })
              )}
            </div>

            {/* Compact Selected Process Inspection Strip */}
            {selectedProcess && (
              <div className="px-2.5 py-1.5 bg-surface border-t border-border text-2xs space-y-0.5 shrink-0 select-text">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-mono text-fg-primary">
                    PID {selectedProcess.pid} · {selectedProcess.architecture} ·{" "}
                    {formatBytes(selectedProcess.memory_bytes)}
                  </span>
                  {selectedProcess.attachable &&
                    attachedSession?.pid !== selectedProcess.pid && (
                      <Button
                        size="xs"
                        variant="primary"
                        onClick={() => void handleAttach(selectedProcess.pid)}
                      >
                        Attach
                      </Button>
                    )}
                </div>
                <div className="text-fg-secondary truncate" title={selectedProcess.status_detail}>
                  {selectedProcess.status_detail}
                </div>
              </div>
            )}
          </div>

          <ResizeHandle
            orientation="horizontal"
            uiScale={prefs.uiScale}
            onDelta={(dy) =>
              setPanelSize(
                "injectionProcessHeight",
                prefs.panelSizes.injectionProcessHeight + dy
              )
            }
            onReset={() =>
              setPanelSize(
                "injectionProcessHeight",
                DEFAULT_PREFERENCES.panelSizes.injectionProcessHeight
              )
            }
          />

          {/* Bottom-Left: Premade & Custom Payload Library */}
          <div className="flex-1 flex flex-col min-h-0 overflow-hidden">
            <PanelHeader
              title={`Payloads (${filteredPayloads.length})`}
              right={
                <div className="flex items-center gap-1">
                  <Button size="xs" variant="ghost" onClick={createNewCustomPayload} title="New custom payload">
                    <Plus className="w-3 h-3" />
                  </Button>
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => importPayloadRef.current?.click()}
                    title="Import payload JSON"
                  >
                    <Upload className="w-3 h-3" />
                  </Button>
                  <Button size="xs" variant="ghost" onClick={exportPayloads} title="Export payload JSON">
                    <Download className="w-3 h-3" />
                  </Button>
                </div>
              }
            />
            <div className="p-1.5 border-b border-border bg-surface flex flex-col gap-1 shrink-0">
              <div className="flex items-center gap-1">
                <Select
                  value={categoryFilter}
                  onChange={(e) => setCategoryFilter(e.target.value as PayloadCategory | "all")}
                  className="flex-1 h-6 text-2xs"
                >
                  {(Object.keys(CATEGORY_LABELS) as (PayloadCategory | "all")[]).map((cat) => (
                    <option key={cat} value={cat}>
                      {CATEGORY_LABELS[cat]}
                    </option>
                  ))}
                </Select>
              </div>
              <Input
                value={payloadSearch}
                onChange={(e) => setPayloadSearch(e.target.value)}
                placeholder="Search payloads, folders, tags..."
                className="h-6 text-2xs"
              />
            </div>

            <div className="flex-1 overflow-auto divide-y divide-border-subtle">
              {filteredPayloads.length === 0 ? (
                <EmptyState
                  title={
                    isTauriRuntime()
                      ? "No payloads match the current filter."
                      : "Premade and custom payloads load from the native PyHornet backend."
                  }
                  action={
                    <Button size="xs" onClick={createNewCustomPayload}>
                      <Plus className="w-3 h-3" /> New Custom Payload
                    </Button>
                  }
                />
              ) : (
                filteredPayloads.map((p) => {
                  const active = selectedPayloadId === p.id;
                  return (
                    <div
                      key={p.id}
                      onClick={() => loadPayloadIntoEditor(p)}
                      className={`px-2.5 py-1.5 cursor-pointer group ${
                        active ? "bg-selected" : "hover:bg-hover"
                      }`}
                    >
                      <div className="flex items-center justify-between gap-1.5">
                        <span className="text-xs font-medium text-fg-primary truncate">
                          {p.name}
                        </span>
                        <div className="flex items-center gap-1 shrink-0">
                          {p.modifies_state && <Badge tone="warn">Mutates</Badge>}
                          <Badge tone={p.builtin ? "neutral" : "info"}>
                            {p.builtin ? p.folder : "custom"}
                          </Badge>
                        </div>
                      </div>
                      <div className="text-2xs text-fg-muted truncate mt-0.5">{p.description}</div>
                      {active && (
                        <div className="flex items-center gap-1 mt-1.5">
                          <Button
                            size="xs"
                            variant="primary"
                            disabled={!attachedSession || executing}
                            onClick={(e) => {
                              e.stopPropagation();
                              void requestExecute(p.code, p);
                            }}
                          >
                            <Play className="w-3 h-3" /> Run
                          </Button>
                          <Button
                            size="xs"
                            onClick={(e) => {
                              e.stopPropagation();
                              duplicatePayload(p);
                            }}
                            title="Duplicate into custom payload"
                          >
                            <Copy className="w-3 h-3" /> Duplicate
                          </Button>
                          {!p.builtin && (
                            <Button
                              size="xs"
                              variant="danger"
                              onClick={(e) => {
                                e.stopPropagation();
                                void deleteCustomPayload(p.id);
                              }}
                              title="Delete custom payload"
                            >
                              <Trash2 className="w-3 h-3" />
                            </Button>
                          )}
                        </div>
                      )}
                    </div>
                  );
                })
              )}
            </div>
          </div>
        </aside>

        <ResizeHandle
          orientation="vertical"
          uiScale={prefs.uiScale}
          onDelta={(dx) =>
            setPanelSize("injectionLeftWidth", prefs.panelSizes.injectionLeftWidth + dx)
          }
          onReset={() =>
            setPanelSize("injectionLeftWidth", DEFAULT_PREFERENCES.panelSizes.injectionLeftWidth)
          }
        />

        {/* RIGHT COLUMN: Monaco Editor (top) + Output / History / Metadata (bottom) */}
        <div className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden">
          {/* Code Editor Header */}
          <PanelHeader
            title={
              editingPayload
                ? `Custom Payload — ${editingPayload.name}`
                : selectedPayload
                  ? `Payload — ${selectedPayload.name} (${selectedPayload.id})`
                  : "Python Code Editor"
            }
            right={
              <div className="flex items-center gap-1.5">
                {editingPayload && (
                  <Button size="xs" variant="primary" onClick={() => void saveEditingPayload()}>
                    <Save className="w-3 h-3" /> Save Payload
                  </Button>
                )}
                <span className="text-2xs font-mono text-fg-muted">Ctrl+Enter to execute</span>
              </div>
            }
          />

          {/* Monaco Python Editor */}
          <div className="flex-1 min-h-0 overflow-hidden">
            <Editor
              height="100%"
              language="python"
              theme={monacoThemeName(activeThemeId)}
              beforeMount={ensureMonacoThemes}
              onMount={handleEditorMount}
              value={code}
              onChange={(val) => {
                setCode(val ?? "");
                if (editingPayload) {
                  setEditingPayload({ ...editingPayload, code: val ?? "" });
                }
              }}
              options={{
                fontSize: prefs.editor.fontSize,
                fontFamily: prefs.editor.fontFamily,
                lineHeight: Math.round(prefs.editor.fontSize * prefs.editor.lineHeight),
                wordWrap: prefs.editor.wordWrap,
                lineNumbers: prefs.editor.lineNumbers,
                minimap: { enabled: prefs.editor.minimap },
                scrollBeyondLastLine: false,
                automaticLayout: true,
                quickSuggestions: true,
                suggestOnTriggerCharacters: true,
                tabSize: 4,
                insertSpaces: true,
              }}
            />
          </div>

          <ResizeHandle
            orientation="horizontal"
            uiScale={prefs.uiScale}
            onDelta={(dy) =>
              setPanelSize("injectionOutputHeight", prefs.panelSizes.injectionOutputHeight - dy)
            }
            onReset={() =>
              setPanelSize(
                "injectionOutputHeight",
                DEFAULT_PREFERENCES.panelSizes.injectionOutputHeight
              )
            }
          />

          {/* Bottom Output / History / Payload Editor Inspector */}
          <section
            style={{ height: prefs.panelSizes.injectionOutputHeight }}
            className="flex flex-col bg-surface shrink-0 min-h-0 overflow-hidden"
          >
            <div className="h-8 px-2.5 bg-sidebar border-b border-border flex items-center justify-between shrink-0">
              <div className="flex items-center gap-1">
                <Button
                  size="xs"
                  variant={bottomTab === "output" ? "primary" : "ghost"}
                  onClick={() => setBottomTab("output")}
                >
                  <FileCode2 className="w-3 h-3" /> Execution Output
                </Button>
                <Button
                  size="xs"
                  variant={bottomTab === "history" ? "primary" : "ghost"}
                  onClick={() => setBottomTab("history")}
                >
                  <History className="w-3 h-3" /> History ({history.length})
                </Button>
                <Button
                  size="xs"
                  variant={bottomTab === "metadata" ? "primary" : "ghost"}
                  onClick={() => setBottomTab("metadata")}
                >
                  Payload Details
                </Button>
              </div>

              <div className="flex items-center gap-1">
                {bottomTab === "output" && lastResult && (
                  <>
                    <Button size="xs" variant="ghost" onClick={() => exportOutputLog("txt")}>
                      Export .log
                    </Button>
                    <Button size="xs" variant="ghost" onClick={() => exportOutputLog("json")}>
                      Export .json
                    </Button>
                    <Button size="xs" variant="ghost" onClick={() => setLastResult(null)}>
                      Clear
                    </Button>
                  </>
                )}
                {bottomTab === "history" && history.length > 0 && (
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={async () => {
                      await backend.injectClearHistory();
                      setHistory([]);
                    }}
                  >
                    Clear History
                  </Button>
                )}
              </div>
            </div>

            {/* Tab 1: Execution Output */}
            {bottomTab === "output" && (
              <div className="flex-1 overflow-auto p-3 bg-app font-mono text-xs select-text">
                {!lastResult ? (
                  <div className="text-fg-muted font-sans">
                    No execution output yet. Attach to a Python process and execute a script or payload.
                  </div>
                ) : (
                  <div className="space-y-2.5">
                    <div className="flex flex-wrap items-center gap-2 pb-2 border-b border-border-subtle">
                      {lastResult.ok ? (
                        <Badge tone="accent">
                          <CheckCircle2 className="w-3 h-3 mr-1" /> OK
                        </Badge>
                      ) : (
                        <Badge tone="danger">
                          <XCircle className="w-3 h-3 mr-1" />
                          {lastResult.exception_type || "Error"}
                        </Badge>
                      )}
                      <span className="text-fg-secondary">PID {lastResult.pid}</span>
                      <span className="text-fg-secondary">{lastResult.duration_ms} ms</span>
                      <span className="text-fg-muted">{lastResult.timestamp}</span>
                      {lastResult.payload_id && (
                        <Badge tone="info">{lastResult.payload_id}</Badge>
                      )}
                    </div>

                    {lastResult.return_value !== null && (
                      <div>
                        <div className="text-2xs uppercase tracking-wider text-fg-muted mb-0.5">
                          Return Value
                        </div>
                        <pre className="p-2 bg-surface border border-border rounded-xs whitespace-pre-wrap text-accent-bright">
                          {lastResult.return_value}
                        </pre>
                      </div>
                    )}

                    {lastResult.stdout && (
                      <div>
                        <div className="text-2xs uppercase tracking-wider text-fg-muted mb-0.5">
                          Standard Output
                        </div>
                        <pre className="p-2 bg-surface border border-border rounded-xs whitespace-pre-wrap text-fg-primary">
                          {lastResult.stdout}
                        </pre>
                      </div>
                    )}

                    {lastResult.stderr && (
                      <div>
                        <div className="text-2xs uppercase tracking-wider text-semantic-warn mb-0.5">
                          Standard Error
                        </div>
                        <pre className="p-2 bg-surface border border-semantic-warn/40 rounded-xs whitespace-pre-wrap text-semantic-warn">
                          {lastResult.stderr}
                        </pre>
                      </div>
                    )}

                    {(lastResult.exception_message || lastResult.traceback) && (
                      <div>
                        <div className="text-2xs uppercase tracking-wider text-semantic-danger mb-0.5">
                          Exception — {lastResult.exception_type}: {lastResult.exception_message}
                        </div>
                        {lastResult.traceback && (
                          <pre className="p-2 bg-semantic-danger/10 border border-semantic-danger/40 rounded-xs whitespace-pre-wrap text-semantic-danger">
                            {lastResult.traceback}
                          </pre>
                        )}
                      </div>
                    )}

                    {!lastResult.stdout &&
                      !lastResult.stderr &&
                      lastResult.return_value === null &&
                      !lastResult.traceback && (
                        <div className="text-fg-muted">Execution completed with no output.</div>
                      )}
                  </div>
                )}
              </div>
            )}

            {/* Tab 2: Execution History */}
            {bottomTab === "history" && (
              <div className="flex-1 overflow-auto bg-app">
                {history.length === 0 ? (
                  <EmptyState title="No runtime injection executions recorded yet." />
                ) : (
                  <table className="w-full text-xs border-collapse">
                    <thead className="bg-surface border-b border-border text-2xs uppercase text-fg-muted sticky top-0">
                      <tr>
                        <th className="text-left px-2.5 py-1.5 font-medium">Time</th>
                        <th className="text-left px-2.5 py-1.5 font-medium">PID</th>
                        <th className="text-left px-2.5 py-1.5 font-medium">Status</th>
                        <th className="text-right px-2.5 py-1.5 font-medium">Duration</th>
                        <th className="text-left px-2.5 py-1.5 font-medium">Source / Payload</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-border-subtle font-mono">
                      {history.map((item) => (
                        <tr
                          key={item.execution_id}
                          onClick={() => {
                            setLastResult(item);
                            setBottomTab("output");
                          }}
                          className="hover:bg-hover cursor-pointer"
                        >
                          <td className="px-2.5 py-1 text-fg-muted whitespace-nowrap">
                            {item.timestamp.slice(0, 19).replace("T", " ")}
                          </td>
                          <td className="px-2.5 py-1 text-fg-primary">{item.pid}</td>
                          <td className="px-2.5 py-1">
                            <Badge tone={item.ok ? "accent" : "danger"}>
                              {item.ok ? "OK" : item.exception_type || "ERR"}
                            </Badge>
                          </td>
                          <td className="px-2.5 py-1 text-right text-fg-secondary">
                            {item.duration_ms} ms
                          </td>
                          <td className="px-2.5 py-1 text-fg-primary truncate max-w-[360px]">
                            {item.payload_id ? `[${item.payload_id}] ` : ""}
                            {item.code_preview}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                )}
              </div>
            )}

            {/* Tab 3: Payload Metadata & Custom Payload Editor */}
            {bottomTab === "metadata" && (
              <div className="flex-1 overflow-auto p-3 bg-app text-xs">
                {editingPayload ? (
                  <div className="grid grid-cols-2 gap-2.5 max-w-3xl">
                    <label className="flex flex-col gap-1">
                      <span className="text-2xs text-fg-muted">Name</span>
                      <Input
                        value={editingPayload.name}
                        onChange={(e) =>
                          setEditingPayload({ ...editingPayload, name: e.target.value })
                        }
                      />
                    </label>
                    <label className="flex flex-col gap-1">
                      <span className="text-2xs text-fg-muted">Folder</span>
                      <Input
                        value={editingPayload.folder}
                        onChange={(e) =>
                          setEditingPayload({ ...editingPayload, folder: e.target.value })
                        }
                      />
                    </label>
                    <label className="flex flex-col gap-1 col-span-2">
                      <span className="text-2xs text-fg-muted">Description</span>
                      <Input
                        value={editingPayload.description}
                        onChange={(e) =>
                          setEditingPayload({ ...editingPayload, description: e.target.value })
                        }
                      />
                    </label>
                    <label className="flex flex-col gap-1">
                      <span className="text-2xs text-fg-muted">Tags (comma-separated)</span>
                      <Input
                        value={editingPayload.tags.join(", ")}
                        onChange={(e) =>
                          setEditingPayload({
                            ...editingPayload,
                            tags: e.target.value
                              .split(",")
                              .map((t) => t.trim())
                              .filter(Boolean),
                          })
                        }
                      />
                    </label>
                    <label className="flex flex-col gap-1">
                      <span className="text-2xs text-fg-muted">Compatibility</span>
                      <Input
                        value={editingPayload.compatibility}
                        onChange={(e) =>
                          setEditingPayload({ ...editingPayload, compatibility: e.target.value })
                        }
                      />
                    </label>
                    <label className="flex flex-col gap-1 col-span-2">
                      <span className="text-2xs text-fg-muted">Expected Output</span>
                      <Input
                        value={editingPayload.expected_output}
                        onChange={(e) =>
                          setEditingPayload({
                            ...editingPayload,
                            expected_output: e.target.value,
                          })
                        }
                      />
                    </label>
                    <div className="col-span-2 flex items-center justify-between pt-1">
                      <Checkbox
                        checked={editingPayload.modifies_state}
                        onChange={(checked) =>
                          setEditingPayload({
                            ...editingPayload,
                            modifies_state: checked,
                          })
                        }
                        label="Require confirmation before execution (modifies runtime state)"
                        className="text-xs"
                      />
                      <Button size="xs" variant="primary" onClick={() => void saveEditingPayload()}>
                        <Save className="w-3 h-3" /> Save Custom Payload
                      </Button>
                    </div>
                  </div>
                ) : selectedPayload ? (
                  <div className="space-y-1.5 max-w-3xl select-text">
                    <div className="flex items-center gap-2">
                      <span className="font-semibold text-fg-primary">{selectedPayload.name}</span>
                      <Badge tone="neutral">{CATEGORY_LABELS[selectedPayload.category]}</Badge>
                      <Badge tone="info">{selectedPayload.compatibility}</Badge>
                      {selectedPayload.modifies_state && <Badge tone="warn">Modifies State</Badge>}
                    </div>
                    <p className="text-fg-secondary">{selectedPayload.description}</p>
                    <div className="grid grid-cols-2 gap-2 pt-1 font-mono text-2xs">
                      <div>
                        <span className="text-fg-muted">ID: </span>
                        <span className="text-fg-primary">{selectedPayload.id}</span>
                      </div>
                      <div>
                        <span className="text-fg-muted">Permissions: </span>
                        <span className="text-fg-primary">
                          {selectedPayload.permissions.join(", ") || "read_runtime"}
                        </span>
                      </div>
                      <div className="col-span-2">
                        <span className="text-fg-muted">Expected Output: </span>
                        <span className="text-fg-primary">{selectedPayload.expected_output}</span>
                      </div>
                    </div>
                  </div>
                ) : (
                  <div className="text-fg-muted">
                    Select a payload from the library or click + to create a custom payload.
                  </div>
                )}
              </div>
            )}
          </section>
        </div>
      </div>

      {/* State-Modifying Execution Confirmation Modal */}
      {pendingConfirm && (
        <div
          onClick={() => setPendingConfirm(null)}
          className="fixed inset-0 bg-black/60 z-50 flex items-center justify-center p-4"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-[480px] max-w-full bg-surface border border-border-strong shadow-2xl overflow-hidden"
          >
            <div className="px-3.5 py-2.5 bg-sidebar border-b border-border flex items-center gap-2">
              <AlertTriangle className="w-4 h-4 text-semantic-warn shrink-0" />
              <span className="text-xs font-semibold text-fg-primary">
                Confirm State-Modifying Execution (PID {pendingConfirm.pid})
              </span>
            </div>
            <div className="p-3.5 space-y-2.5 text-xs">
              <p className="text-fg-secondary">{pendingConfirm.reason}</p>
              <pre className="p-2 bg-app border border-border rounded-xs font-mono text-2xs max-h-40 overflow-auto whitespace-pre-wrap text-fg-primary">
                {pendingConfirm.code}
              </pre>
              <div className="flex items-center justify-end gap-2 pt-1">
                <Button size="xs" onClick={() => setPendingConfirm(null)}>
                  Cancel
                </Button>
                <Button
                  size="xs"
                  variant="danger"
                  onClick={() => {
                    const req = pendingConfirm;
                    setPendingConfirm(null);
                    void runExecution(req.pid, req.code, req.payloadId);
                  }}
                >
                  Execute in PID {pendingConfirm.pid}
                </Button>
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
