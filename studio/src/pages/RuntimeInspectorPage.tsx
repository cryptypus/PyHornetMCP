import React, {
  Suspense,
  lazy,
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  RefreshCw,
  Search,
  Play,
  Copy,
  Box,
  Braces,
  Database,
  Layers,
  ShieldCheck,
  AlertTriangle,
  Pencil,
  Check,
  X,
} from "lucide-react";
import { backend, formatBytes } from "../lib/tauri";
import { DEFAULT_PREFERENCES, useWorkspace } from "../lib/workspace";
import { ensureMonacoThemes, monacoThemeName } from "../lib/themes";
import type {
  InjectionExecutionResult,
  MemoryScanMatch,
  ProcessInfo,
  RuntimeClassInfo,
  RuntimeFunctionInfo,
  RuntimeInspectorSnapshot,
  RuntimeModuleInfo,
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
import { VirtualList } from "../components/ui/VirtualList";
import { showElementContextMenu } from "../components/ui/ContextMenu";

const MonacoEditor = lazy(() => import("@monaco-editor/react"));

// In-memory cache so switching views back to Runtime Inspector is instant and doesn't re-run introspection.
const snapshotCache = new Map<number, RuntimeInspectorSnapshot>();
let cachedProcesses: ProcessInfo[] = [];
let cachedSelectedPid: number | null = null;

interface RuntimeInspectorPageProps {
  initialPidRequest?: { pid: number; nonce: number } | null;
}

type LeftTab = "modules" | "classes" | "functions";
type RightTab = "vars" | "class" | "function" | "strings" | "memory";
type BottomTab = "exec" | "history";

interface EditTarget {
  kind: "var" | "string" | "memory";
  source: string;
  name: string;
  value: string;
  ownerId?: string;
  location?: string;
  valueType?: string;
}

export const RuntimeInspectorPage: React.FC<RuntimeInspectorPageProps> = ({
  initialPidRequest,
}) => {
  const { prefs, activeThemeId, setPanelSize } = useWorkspace();
  const [processes, setProcesses] = useState<ProcessInfo[]>(cachedProcesses);
  const [selectedPid, setSelectedPid] = useState<number | null>(cachedSelectedPid);
  const [snapshot, setSnapshot] = useState<RuntimeInspectorSnapshot | null>(() =>
    cachedSelectedPid ? snapshotCache.get(cachedSelectedPid) ?? null : null
  );
  const [loadingProcs, setLoadingProcs] = useState(false);
  const [inspecting, setInspecting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [leftTab, setLeftTab] = useState<LeftTab>("modules");
  const [rightTab, setRightTab] = useState<RightTab>("vars");
  const [bottomTab, setBottomTab] = useState<BottomTab>("exec");
  const [showLeftPanel, setShowLeftPanel] = useState(true);
  const [showRightPanel, setShowRightPanel] = useState(true);
  const [showBottomPanel, setShowBottomPanel] = useState(true);
  const [leftFilter, setLeftFilter] = useState("");
  const [varsFilter, setVarsFilter] = useState("");
  const [stringFilter, setStringFilter] = useState("");
  const [userOnlyModules, setUserOnlyModules] = useState(false);

  const deferredLeftFilter = useDeferredValue(leftFilter);
  const deferredVarsFilter = useDeferredValue(varsFilter);
  const deferredStringFilter = useDeferredValue(stringFilter);

  const [selectedClass, setSelectedClass] = useState<RuntimeClassInfo | null>(null);
  const [selectedFunc, setSelectedFunc] = useState<RuntimeFunctionInfo | null>(null);
  const [selectedModule, setSelectedModule] = useState<RuntimeModuleInfo | null>(null);

  // Inline live editing state (strings, ints, floats, bools, lists, dicts, None)
  const [editing, setEditing] = useState<EditTarget | null>(null);
  const [savingEdit, setSavingEdit] = useState(false);

  // Cheat Engine-style live memory scanner state
  const [memQuery, setMemQuery] = useState("");
  const [memType, setMemType] = useState<"str" | "int" | "float" | "bool" | "any">("str");
  const [memExact, setMemExact] = useState(false);
  const [memCaseSensitive, setMemCaseSensitive] = useState(false);
  const [memScanning, setMemScanning] = useState(false);
  const [memMatches, setMemMatches] = useState<MemoryScanMatch[]>([]);
  const [memScannedCount, setMemScannedCount] = useState<number>(0);
  const [memTruncated, setMemTruncated] = useState(false);
  const [memDuration, setMemDuration] = useState<number>(0);
  const [memReplaceValue, setMemReplaceValue] = useState("");
  const [memReplacingAll, setMemReplacingAll] = useState(false);

  // Source viewer state
  const [sourcePath, setSourcePath] = useState<string | null>(null);
  const [sourceContent, setSourceContent] = useState<string>("");
  const [sourceLine, setSourceLine] = useState<number | null>(null);
  const [sourceUnavailable, setSourceUnavailable] = useState<string | null>(null);
  const editorRef = useRef<{
    revealLineInCenter: (line: number) => void;
    setPosition: (pos: { lineNumber: number; column: number }) => void;
  } | null>(null);

  // Bottom quick eval & history
  const [evalCode, setEvalCode] = useState("import sys; print(sys.version)");
  const [executing, setExecuting] = useState(false);
  const [lastExec, setLastExec] = useState<InjectionExecutionResult | null>(null);
  const [execHistory, setExecHistory] = useState<InjectionExecutionResult[]>([]);
  const [toast, setToast] = useState<string | null>(null);

  const flash = useCallback((msg: string) => {
    setToast(msg);
    window.setTimeout(() => setToast(null), 1600);
  }, []);

  const openSource = useCallback(async (file: string | null, line: number | null = null) => {
    if (!file || file.startsWith("<")) {
      setSourcePath(file ?? null);
      setSourceContent("");
      setSourceLine(null);
      setSourceUnavailable("Source file is unavailable for this built-in or frozen object.");
      return;
    }
    setSourcePath(file);
    setSourceLine(line);
    setSourceUnavailable(null);
    try {
      const content = await backend.debugReadSource(file);
      setSourceContent(content);
      if (line && editorRef.current) {
        editorRef.current.revealLineInCenter(line);
        editorRef.current.setPosition({ lineNumber: line, column: 1 });
      }
    } catch (e) {
      setSourceContent("");
      setSourceUnavailable(
        e instanceof Error ? e.message : "Could not read source file from disk."
      );
    }
  }, []);

  const refreshProcesses = useCallback(async (fresh = false) => {
    setLoadingProcs(true);
    try {
      const list = await backend.scanProcesses(fresh);
      cachedProcesses = list;
      setProcesses(list);
      setSelectedPid((prev) => {
        const next =
          prev && list.some((p) => p.pid === prev)
            ? prev
            : list.find((p) => p.attachment_compatible)?.pid ?? null;
        cachedSelectedPid = next;
        return next;
      });
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoadingProcs(false);
    }
  }, []);

  const inspectPid = useCallback(
    async (pid: number) => {
      setSelectedPid(pid);
      cachedSelectedPid = pid;
      // Show cached snapshot immediately if available while refreshing.
      const prevCached = snapshotCache.get(pid);
      if (prevCached) {
        setSnapshot(prevCached);
      }
      setInspecting(true);
      setError(null);
      try {
        const snap = await backend.runtimeInspectorSnapshot(pid);
        snapshotCache.set(pid, snap);
        setSnapshot(snap);
        if (snap.classes.length > 0) setSelectedClass(snap.classes[0]);
        if (snap.functions.length > 0) setSelectedFunc(snap.functions[0]);
        if (snap.modules.length > 0) setSelectedModule(snap.modules[0]);
        const mainMod = snap.modules.find((m) => m.name === "__main__" && m.file);
        if (mainMod?.file) {
          void openSource(mainMod.file, 1);
        }
        const hist = await backend.injectHistory(25).catch(() => []);
        setExecHistory(hist);
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
      } finally {
        setInspecting(false);
      }
    },
    [openSource]
  );

  useEffect(() => {
    // Load cached list immediately and only scan in background if stale/empty.
    if (cachedProcesses.length === 0) {
      void refreshProcesses(false);
    }
  }, [refreshProcesses]);

  useEffect(() => {
    if (initialPidRequest?.pid) {
      void inspectPid(initialPidRequest.pid);
    }
  }, [initialPidRequest?.nonce, initialPidRequest?.pid, inspectPid]);

  useEffect(() => {
    if (sourceLine && editorRef.current) {
      editorRef.current.revealLineInCenter(sourceLine);
      editorRef.current.setPosition({ lineNumber: sourceLine, column: 1 });
    }
  }, [sourceLine, sourceContent]);

  const runMemoryScan = async (narrow: boolean) => {
    if (!selectedPid) return;
    setMemScanning(true);
    setError(null);
    try {
      const narrowTo =
        narrow && memMatches.length > 0
          ? memMatches.map((m) => ({ owner_id: m.owner_id, key: m.key }))
          : null;
      const res = await backend.runtimeMemoryScan(selectedPid, memQuery, {
        exact: memExact,
        caseSensitive: memCaseSensitive,
        valueType: memType,
        narrowTo,
      });
      setMemMatches(res.matches);
      setMemScannedCount(res.scanned_objects);
      setMemTruncated(res.truncated);
      setMemDuration(res.duration_ms);
      flash(
        `${narrow ? "Next Scan" : "First Scan"}: ${res.matches.length} hit(s) in ${res.duration_ms.toFixed(0)} ms`
      );
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setMemScanning(false);
    }
  };

  const replaceAllMemoryMatches = async () => {
    if (!selectedPid) return;
    const targets = memMatches.filter((m) => m.editable && !m.is_redacted);
    if (targets.length === 0) return;
    const ok = window.confirm(
      `Patch ${targets.length} editable live reference(s) in PID ${selectedPid} to "${memReplaceValue}"?`
    );
    if (!ok) return;
    setMemReplacingAll(true);
    setError(null);
    let patched = 0;
    try {
      for (const m of targets) {
        await backend.runtimeMemoryPatch(
          selectedPid,
          m.owner_id,
          m.location,
          m.key,
          m.value_type,
          memReplaceValue
        );
        patched += 1;
      }
      setMemMatches((prev) =>
        prev.map((m) =>
          m.editable && !m.is_redacted ? { ...m, value: memReplaceValue } : m
        )
      );
      flash(`Patched ${patched} live reference(s)`);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setMemReplacingAll(false);
    }
  };

  const saveEdit = async () => {
    if (!editing || !selectedPid) return;
    setSavingEdit(true);
    setError(null);
    try {
      if (editing.kind === "memory" && editing.ownerId && editing.location) {
        const patched = await backend.runtimeMemoryPatch(
          selectedPid,
          editing.ownerId,
          editing.location,
          editing.name,
          editing.valueType ?? "str",
          editing.value
        );
        setMemMatches((prev) =>
          prev.map((m) =>
            m.owner_id === patched.owner_id && m.key === patched.key
              ? { ...m, value: patched.new_value, value_type: patched.value_type }
              : m
          )
        );
        setEditing(null);
        flash(`Patched ${patched.key} (${patched.value_type})`);
        return;
      }
      if (editing.kind === "string" && editing.ownerId && editing.location) {
        const patched = await backend.runtimeMemoryPatch(
          selectedPid,
          editing.ownerId,
          editing.location,
          editing.name,
          "str",
          editing.value
        );
        setSnapshot((prev) => {
          if (!prev) return prev;
          const next: RuntimeInspectorSnapshot = {
            ...prev,
            strings: prev.strings.map((s) =>
              s.owner_id === patched.owner_id && s.name === patched.key
                ? { ...s, value: patched.new_value, length: patched.new_value.length }
                : s
            ),
          };
          snapshotCache.set(selectedPid, next);
          return next;
        });
        setEditing(null);
        flash(`Patched string ${patched.key}`);
        return;
      }
      // In Strings tab fallback, wrap plain text automatically as a JSON/Python string literal.
      const literal =
        editing.kind === "string" ? JSON.stringify(editing.value) : editing.value;
      const updated = await backend.runtimeInspectorSetValue(
        selectedPid,
        editing.source,
        editing.name,
        literal
      );
      setSnapshot((prev) => {
        if (!prev) return prev;
        const next: RuntimeInspectorSnapshot = {
          ...prev,
          globals: prev.globals.map((g) =>
            g.name === updated.name &&
            (g.source === updated.source || updated.source === "__main__")
              ? {
                  ...g,
                  type_name: updated.type_name,
                  value_preview: updated.value_preview,
                }
              : g
          ),
          strings: prev.strings.map((s) =>
            s.name === updated.name &&
            s.source === updated.source &&
            updated.string_value !== null
              ? {
                  ...s,
                  value: updated.string_value,
                  length: updated.string_value.length,
                }
              : s
          ),
        };
        snapshotCache.set(selectedPid, next);
        return next;
      });
      setEditing(null);
      flash(`Updated ${updated.name} (${updated.type_name})`);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setSavingEdit(false);
    }
  };

  const runEval = async () => {
    if (!selectedPid || !evalCode.trim()) return;
    setExecuting(true);
    setError(null);
    try {
      const modifies = await backend.payloadsCheckModifiesState(evalCode).catch(() => false);
      if (modifies) {
        const ok = window.confirm(
          "This Python snippet may modify target process state. Execute anyway?"
        );
        if (!ok) {
          setExecuting(false);
          return;
        }
      }
      const res = await backend.injectExecute(selectedPid, evalCode);
      setLastExec(res);
      setExecHistory((prev) => [res, ...prev.slice(0, 29)]);
      setBottomTab("exec");
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setExecuting(false);
    }
  };

  const copyText = async (val: string, label: string) => {
    try {
      await backend.clipboardWriteText(val);
      flash(`Copied ${label}`);
    } catch {
      try {
        await navigator.clipboard.writeText(val);
        flash(`Copied ${label}`);
      } catch {}
    }
  };

  const filteredModules = useMemo(() => {
    if (!snapshot) return [];
    const q = deferredLeftFilter.trim().toLowerCase();
    const list = snapshot.modules.filter((m) => {
      if (userOnlyModules && !m.is_user) return false;
      if (!q) return true;
      return (
        m.name.toLowerCase().includes(q) || (m.file?.toLowerCase().includes(q) ?? false)
      );
    });
    // Always keep the entrypoint (__main__) pinned first.
    return [...list].sort((a, b) => {
      if (a.name === "__main__" && b.name !== "__main__") return -1;
      if (b.name === "__main__" && a.name !== "__main__") return 1;
      return 0;
    });
  }, [snapshot, deferredLeftFilter, userOnlyModules]);

  const filteredClasses = useMemo(() => {
    if (!snapshot) return [];
    const q = deferredLeftFilter.trim().toLowerCase();
    if (!q) return snapshot.classes;
    return snapshot.classes.filter(
      (c) => c.name.toLowerCase().includes(q) || c.module.toLowerCase().includes(q)
    );
  }, [snapshot, deferredLeftFilter]);

  const filteredFunctions = useMemo(() => {
    if (!snapshot) return [];
    const q = deferredLeftFilter.trim().toLowerCase();
    if (!q) return snapshot.functions;
    return snapshot.functions.filter(
      (f) => f.name.toLowerCase().includes(q) || f.module.toLowerCase().includes(q)
    );
  }, [snapshot, deferredLeftFilter]);

  const filteredVars = useMemo(() => {
    if (!snapshot) return [];
    const q = deferredVarsFilter.trim().toLowerCase();
    if (!q) return snapshot.globals;
    return snapshot.globals.filter(
      (v) =>
        v.name.toLowerCase().includes(q) ||
        v.type_name.toLowerCase().includes(q) ||
        v.value_preview.toLowerCase().includes(q)
    );
  }, [snapshot, deferredVarsFilter]);

  const filteredStrings = useMemo(() => {
    if (!snapshot) return [];
    const q = deferredStringFilter.trim().toLowerCase();
    if (!q) return snapshot.strings;
    return snapshot.strings.filter(
      (s) =>
        s.name.toLowerCase().includes(q) ||
        s.value.toLowerCase().includes(q) ||
        s.source.toLowerCase().includes(q)
    );
  }, [snapshot, deferredStringFilter]);

  const selectedProcInfo = processes.find((p) => p.pid === selectedPid) ?? null;

  return (
    <div className="h-full flex flex-col overflow-hidden bg-app">
      {/* Top Toolbar */}
      <div className="h-9 px-3 flex items-center justify-between gap-2 bg-surface border-b border-border shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <Select
            value={selectedPid ?? ""}
            onChange={(e) => {
              const v = Number(e.target.value);
              if (Number.isFinite(v) && v > 0) {
                setSelectedPid(v);
                cachedSelectedPid = v;
                setSnapshot(snapshotCache.get(v) ?? null);
                setEditing(null);
              }
            }}
            className="w-72 font-mono text-2xs"
          >
            {processes.length === 0 && <option value="">No Python processes found</option>}
            {processes.map((p) => (
              <option key={p.pid} value={p.pid}>
                PID {p.pid} — {p.base_name} (Python {p.python_version}, {formatBytes(p.memory_bytes)})
              </option>
            ))}
          </Select>
          <Button
            size="xs"
            variant="ghost"
            onClick={() => void refreshProcesses(true)}
            disabled={loadingProcs}
            title="Rescan running Python processes"
          >
            <RefreshCw className={`w-3 h-3 ${loadingProcs ? "animate-spin" : ""}`} />
          </Button>
          <Button
            size="xs"
            variant="primary"
            onClick={() => selectedPid && void inspectPid(selectedPid)}
            disabled={!selectedPid || inspecting}
          >
            <Layers className="w-3 h-3" /> {inspecting ? "Inspecting..." : "Inspect Runtime"}
          </Button>
          {!showLeftPanel && (
            <Button size="xs" variant="ghost" onClick={() => setShowLeftPanel(true)}>
              + Explorer
            </Button>
          )}
          {!showBottomPanel && (
            <Button size="xs" variant="ghost" onClick={() => setShowBottomPanel(true)}>
              + Console
            </Button>
          )}
          {!showRightPanel && (
            <Button size="xs" variant="ghost" onClick={() => setShowRightPanel(true)}>
              + Inspector
            </Button>
          )}
        </div>

        <div className="flex items-center gap-2 text-2xs font-mono text-fg-muted">
          {toast && <span className="text-accent-bright">{toast}</span>}
          {snapshot && (
            <>
              <Badge tone="accent">Py {snapshot.python_version}</Badge>
              <span>{snapshot.modules_total} mods</span>
              <span>{snapshot.classes.length} cls</span>
              <span>{snapshot.functions.length} fn</span>
              <span>{snapshot.active_threads} thr</span>
              <span>{snapshot.duration_ms.toFixed(0)} ms</span>
            </>
          )}
        </div>
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      {/* Main 3-column resizable body */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        {/* LEFT PANEL: Modules / Classes / Functions */}
        {showLeftPanel && (
          <>
            <aside
              style={{ width: prefs.panelSizes.inspectorLeftWidth }}
              className="flex flex-col bg-surface shrink-0 min-h-0 border-r border-border"
            >
              <div className="h-8 px-1.5 bg-sidebar border-b border-border flex items-center justify-between gap-1 shrink-0">
                <div className="flex items-center gap-1">
                  <Button
                    size="xs"
                    variant={leftTab === "modules" ? "primary" : "ghost"}
                    onClick={() => setLeftTab("modules")}
                  >
                    <Box className="w-3 h-3" /> Mods
                  </Button>
                  <Button
                    size="xs"
                    variant={leftTab === "classes" ? "primary" : "ghost"}
                    onClick={() => setLeftTab("classes")}
                  >
                    <Layers className="w-3 h-3" /> Class
                  </Button>
                  <Button
                    size="xs"
                    variant={leftTab === "functions" ? "primary" : "ghost"}
                    onClick={() => setLeftTab("functions")}
                  >
                    <Braces className="w-3 h-3" /> Fn
                  </Button>
                </div>
                <button
                  onClick={() => setShowLeftPanel(false)}
                  title="Close panel"
                  className="p-0.5 text-fg-muted hover:text-fg-primary"
                >
                  <X className="w-3 h-3" />
                </button>
              </div>
          <div className="p-1.5 border-b border-border flex items-center gap-1.5 shrink-0">
            <Search className="w-3 h-3 text-fg-muted shrink-0" />
            <Input
              value={leftFilter}
              onChange={(e) => setLeftFilter(e.target.value)}
              placeholder={`Filter ${leftTab}...`}
              className="w-full"
            />
            {leftTab === "modules" && (
              <Button
                size="xs"
                variant={userOnlyModules ? "primary" : "ghost"}
                onClick={() => setUserOnlyModules((v) => !v)}
                title="Show user modules only"
              >
                User
              </Button>
            )}
          </div>

          <div className="flex-1 min-h-0 bg-app">
            {!snapshot ? (
              <EmptyState title="Select a PID and click Inspect Runtime." />
            ) : leftTab === "modules" ? (
              <VirtualList
                items={filteredModules}
                rowHeight={28}
                className="h-full"
                getKey={(m) => m.name}
                emptyState={<EmptyState title="No modules match." />}
                renderRow={(m) => {
                  const isEntry = m.name === "__main__";
                  const isSel = selectedModule?.name === m.name;
                  return (
                    <button
                      onClick={() => {
                        setSelectedModule(m);
                        void openSource(m.file, 1);
                      }}
                      onContextMenu={(e) =>
                        showElementContextMenu(e, [
                          {
                            items: [
                              {
                                id: `mod-open-${m.name}`,
                                label: "Open Source",
                                disabled: !m.file,
                                onSelect: () => void openSource(m.file, 1),
                              },
                              {
                                id: `mod-copy-name-${m.name}`,
                                label: "Copy Module Name",
                                onSelect: () => void copyText(m.name, "module name"),
                              },
                              ...(m.file
                                ? [
                                    {
                                      id: `mod-copy-file-${m.name}`,
                                      label: "Copy File Path",
                                      onSelect: () => void copyText(m.file!, "file path"),
                                    },
                                  ]
                                : []),
                            ],
                          },
                        ])
                      }
                      className={`w-full h-full px-2.5 flex items-center justify-between text-xs font-mono text-left border-b border-border-subtle ${
                        isEntry
                          ? "bg-selected/70 border-l-2 border-l-accent text-accent-bright font-semibold"
                          : isSel
                          ? "bg-selected text-fg-primary"
                          : "hover:bg-hover text-fg-secondary"
                      }`}
                    >
                      <span className="truncate inline-flex items-center gap-1.5">
                        {isEntry ? (
                          <>
                            <span>{m.name}</span>
                            <Badge tone="accent">entry</Badge>
                          </>
                        ) : (
                          <>
                            {m.is_user && <span className="text-accent-bright">•</span>}
                            <span>{m.name}</span>
                          </>
                        )}
                      </span>
                      <span className="text-2xs text-fg-muted shrink-0 ml-2">
                        {m.is_builtin ? "built-in" : m.attr_count}
                      </span>
                    </button>
                  );
                }}
              />
            ) : leftTab === "classes" ? (
              <VirtualList
                items={filteredClasses}
                rowHeight={28}
                className="h-full"
                getKey={(c) => `${c.module}.${c.name}`}
                emptyState={<EmptyState title="No user classes found." />}
                renderRow={(c) => (
                  <button
                    onClick={() => {
                      setSelectedClass(c);
                      setRightTab("class");
                      void openSource(c.file, c.line);
                    }}
                    onContextMenu={(e) =>
                      showElementContextMenu(e, [
                        {
                          items: [
                            {
                              id: `cls-open-${c.name}`,
                              label: "Open Definition",
                              disabled: !c.file,
                              onSelect: () => void openSource(c.file, c.line),
                            },
                            {
                              id: `cls-inspect-${c.name}`,
                              label: "Inspect Class Details",
                              onSelect: () => {
                                setSelectedClass(c);
                                setRightTab("class");
                              },
                            },
                            {
                              id: `cls-copy-${c.name}`,
                              label: "Copy Class Name",
                              onSelect: () => void copyText(`${c.module}.${c.name}`, "class name"),
                            },
                          ],
                        },
                      ])
                    }
                    className={`w-full h-full px-2.5 flex items-center justify-between text-xs font-mono text-left border-b border-border-subtle ${
                      selectedClass?.name === c.name && selectedClass?.module === c.module
                        ? "bg-selected text-fg-primary"
                        : "hover:bg-hover text-fg-secondary"
                    }`}
                  >
                    <span className="truncate">{c.name}</span>
                    <span className="text-2xs text-fg-muted truncate ml-2">{c.module}</span>
                  </button>
                )}
              />
            ) : (
              <VirtualList
                items={filteredFunctions}
                rowHeight={28}
                className="h-full"
                getKey={(f) => `${f.module}.${f.name}`}
                emptyState={<EmptyState title="No user functions found." />}
                renderRow={(f) => (
                  <button
                    onClick={() => {
                      setSelectedFunc(f);
                      setRightTab("function");
                      void openSource(f.file, f.line);
                    }}
                    onContextMenu={(e) =>
                      showElementContextMenu(e, [
                        {
                          items: [
                            {
                              id: `fn-open-${f.name}`,
                              label: "Open Definition",
                              disabled: !f.file,
                              onSelect: () => void openSource(f.file, f.line),
                            },
                            {
                              id: `fn-copy-sig-${f.name}`,
                              label: "Copy Signature",
                              onSelect: () => void copyText(f.signature, "signature"),
                            },
                            {
                              id: `fn-copy-name-${f.name}`,
                              label: "Copy Function Name",
                              onSelect: () => void copyText(`${f.module}.${f.name}`, "function name"),
                            },
                          ],
                        },
                      ])
                    }
                    className={`w-full h-full px-2.5 flex items-center justify-between text-xs font-mono text-left border-b border-border-subtle ${
                      selectedFunc?.name === f.name && selectedFunc?.module === f.module
                        ? "bg-selected text-fg-primary"
                        : "hover:bg-hover text-fg-secondary"
                    }`}
                  >
                    <span className="truncate">{f.name}</span>
                    <span className="text-2xs text-fg-muted shrink-0 ml-2">
                      {f.line ? `:${f.line}` : f.module}
                    </span>
                  </button>
                )}
              />
            )}
          </div>
        </aside>

        <ResizeHandle
          orientation="vertical"
          uiScale={prefs.uiScale}
          onDelta={(dx) =>
            setPanelSize("inspectorLeftWidth", prefs.panelSizes.inspectorLeftWidth + dx)
          }
          onReset={() =>
            setPanelSize("inspectorLeftWidth", DEFAULT_PREFERENCES.panelSizes.inspectorLeftWidth)
          }
        />
          </>
        )}

        {/* CENTER + BOTTOM: Live Source Editor + Quick Eval */}
        <div className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden">
          <div className="flex-1 flex flex-col min-h-0">
            <PanelHeader
              title={
                sourcePath
                  ? `${sourcePath}${sourceLine ? `:${sourceLine}` : ""}`
                  : "No source file selected"
              }
              right={
                sourcePath && (
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => void copyText(sourcePath, "path")}
                  >
                    <Copy className="w-3 h-3" /> Path
                  </Button>
                )
              }
            />
            <div className="flex-1 min-h-0 bg-app">
              {sourceUnavailable ? (
                <div className="h-full flex flex-col items-center justify-center p-6 text-center gap-2">
                  <AlertTriangle className="w-5 h-5 text-semantic-warn" />
                  <p className="text-xs text-fg-secondary max-w-md">{sourceUnavailable}</p>
                  {sourcePath && (
                    <code className="text-2xs font-mono text-fg-muted">{sourcePath}</code>
                  )}
                </div>
              ) : sourceContent ? (
                <Suspense
                  fallback={
                    <div className="h-full flex items-center justify-center text-xs text-fg-muted">
                      Loading source editor...
                    </div>
                  }
                >
                  <MonacoEditor
                    language="python"
                    value={sourceContent}
                    theme={monacoThemeName(activeThemeId)}
                    beforeMount={ensureMonacoThemes}
                    onMount={(ed) => {
                      editorRef.current = ed;
                      if (sourceLine) {
                        ed.revealLineInCenter(sourceLine);
                        ed.setPosition({ lineNumber: sourceLine, column: 1 });
                      }
                    }}
                    options={{
                      readOnly: true,
                      minimap: { enabled: prefs.editor.minimap },
                      fontSize: prefs.editor.fontSize,
                      fontFamily: prefs.editor.fontFamily,
                      lineHeight: prefs.editor.lineHeight,
                      wordWrap: prefs.editor.wordWrap,
                      lineNumbers: prefs.editor.lineNumbers,
                      scrollBeyondLastLine: false,
                      automaticLayout: true,
                    }}
                  />
                </Suspense>
              ) : (
                <EmptyState
                  title={
                    selectedProcInfo
                      ? "Click Inspect Runtime, then pick a module, class, or function to view its source."
                      : "Select a running Python process to inspect."
                  }
                />
              )}
            </div>
          </div>

          {showBottomPanel && (
            <>
              <ResizeHandle
                orientation="horizontal"
                uiScale={prefs.uiScale}
                onDelta={(dy) =>
                  setPanelSize("inspectorBottomHeight", prefs.panelSizes.inspectorBottomHeight - dy)
                }
                onReset={() =>
                  setPanelSize(
                    "inspectorBottomHeight",
                    DEFAULT_PREFERENCES.panelSizes.inspectorBottomHeight
                  )
                }
              />

              {/* BOTTOM PANEL: Live Execution & History */}
              <div
                style={{ height: prefs.panelSizes.inspectorBottomHeight }}
                className="flex flex-col bg-surface shrink-0 min-h-0"
              >
                <div className="h-7 px-2 bg-sidebar border-b border-border flex items-center justify-between shrink-0">
                  <div className="flex items-center gap-1">
                    <Button
                      size="xs"
                      variant={bottomTab === "exec" ? "primary" : "ghost"}
                      onClick={() => setBottomTab("exec")}
                    >
                      Execute Python
                    </Button>
                    <Button
                      size="xs"
                      variant={bottomTab === "history" ? "primary" : "ghost"}
                      onClick={() => setBottomTab("history")}
                    >
                      History ({execHistory.length})
                    </Button>
                  </div>
                  <div className="flex items-center gap-2">
                    {lastExec && (
                      <span className="text-2xs font-mono text-fg-muted">
                        id={lastExec.execution_id.slice(0, 8)} · {lastExec.duration_ms.toFixed(1)} ms
                      </span>
                    )}
                    <button
                      onClick={() => setShowBottomPanel(false)}
                      title="Close console"
                      className="p-0.5 text-fg-muted hover:text-fg-primary"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  </div>
                </div>

            {bottomTab === "exec" ? (
              <div className="flex-1 flex flex-col min-h-0 bg-app">
                <div className="p-1.5 border-b border-border flex items-center gap-1.5 shrink-0">
                  <Input
                    value={evalCode}
                    onChange={(e) => setEvalCode(e.target.value)}
                    onKeyDown={(e) => e.key === "Enter" && void runEval()}
                    placeholder="Read-only inspection or custom Python expression..."
                    className="flex-1 font-mono"
                  />
                  <Button
                    size="xs"
                    variant="primary"
                    disabled={!selectedPid || executing}
                    onClick={() => void runEval()}
                  >
                    <Play className="w-3 h-3" /> {executing ? "Running..." : "Run"}
                  </Button>
                </div>
                <div className="flex-1 overflow-auto p-2 font-mono text-xs whitespace-pre-wrap">
                  {!lastExec ? (
                    <span className="text-fg-muted">
                      Execute Python inside the selected process; stdout, stderr, return values, and tracebacks appear here.
                    </span>
                  ) : (
                    <>
                      {lastExec.stdout && (
                        <div className="text-fg-primary">{lastExec.stdout}</div>
                      )}
                      {lastExec.return_value !== null && (
                        <div className="text-accent-bright">=&gt; {lastExec.return_value}</div>
                      )}
                      {lastExec.stderr && (
                        <div className="text-semantic-warn">{lastExec.stderr}</div>
                      )}
                      {lastExec.traceback && (
                        <div className="text-semantic-danger">{lastExec.traceback}</div>
                      )}
                    </>
                  )}
                </div>
              </div>
            ) : (
              <VirtualList
                items={execHistory}
                rowHeight={26}
                className="flex-1 bg-app font-mono text-xs"
                getKey={(h) => h.execution_id}
                emptyState={<EmptyState title="No executions recorded yet." />}
                renderRow={(h) => (
                  <button
                    onClick={() => {
                      setLastExec(h);
                      setBottomTab("exec");
                    }}
                    className="w-full h-full px-3 flex items-center gap-3 text-left border-b border-border-subtle hover:bg-hover"
                  >
                    <Badge tone={h.ok ? "accent" : "danger"}>{h.ok ? "OK" : "ERR"}</Badge>
                    <span className="text-fg-muted">PID {h.pid}</span>
                    <span className="truncate flex-1 text-fg-primary">{h.code_preview}</span>
                    <span className="text-2xs text-fg-muted">{h.duration_ms.toFixed(1)} ms</span>
                  </button>
                )}
              />
            )}
          </div>
            </>
          )}
        </div>

        {showRightPanel && (
          <>
        <ResizeHandle
          orientation="vertical"
          uiScale={prefs.uiScale}
          onDelta={(dx) =>
            setPanelSize("inspectorRightWidth", prefs.panelSizes.inspectorRightWidth - dx)
          }
          onReset={() =>
            setPanelSize("inspectorRightWidth", DEFAULT_PREFERENCES.panelSizes.inspectorRightWidth)
          }
        />

        {/* RIGHT PANEL: Globals / Class / Function / Strings (Data Inspector + Live Edit) */}
        <aside
          style={{ width: prefs.panelSizes.inspectorRightWidth }}
          className="flex flex-col bg-surface shrink-0 min-h-0"
        >
          <div className="h-8 px-1.5 bg-sidebar border-b border-border flex items-center justify-between gap-1 shrink-0">
            <div className="flex items-center gap-0.5 overflow-x-auto">
            <Button
              size="xs"
              variant={rightTab === "vars" ? "primary" : "ghost"}
              onClick={() => setRightTab("vars")}
            >
              Vars
            </Button>
            <Button
              size="xs"
              variant={rightTab === "class" ? "primary" : "ghost"}
              onClick={() => setRightTab("class")}
            >
              Class
            </Button>
            <Button
              size="xs"
              variant={rightTab === "function" ? "primary" : "ghost"}
              onClick={() => setRightTab("function")}
            >
              Fn
            </Button>
            <Button
              size="xs"
              variant={rightTab === "strings" ? "primary" : "ghost"}
              onClick={() => setRightTab("strings")}
            >
              <Database className="w-3 h-3" /> Strings
            </Button>
            <Button
              size="xs"
              variant={rightTab === "memory" ? "primary" : "ghost"}
              onClick={() => setRightTab("memory")}
            >
              <Search className="w-3 h-3" /> Memory
            </Button>
            </div>
            <button
              onClick={() => setShowRightPanel(false)}
              title="Close inspector panel"
              className="p-0.5 text-fg-muted hover:text-fg-primary shrink-0"
            >
              <X className="w-3 h-3" />
            </button>
          </div>

          <div className="flex-1 min-h-0 bg-app overflow-hidden flex flex-col">
            {!snapshot ? (
              <EmptyState title="No runtime snapshot loaded." />
            ) : rightTab === "vars" ? (
              <>
                <div className="p-1.5 border-b border-border flex items-center gap-1.5 shrink-0">
                  <Search className="w-3 h-3 text-fg-muted shrink-0" />
                  <Input
                    value={varsFilter}
                    onChange={(e) => setVarsFilter(e.target.value)}
                    placeholder="Filter variables, types, values..."
                    className="w-full"
                  />
                  <span className="text-2xs font-mono text-fg-muted shrink-0">
                    {filteredVars.length}
                  </span>
                </div>
                <VirtualList
                  items={filteredVars}
                  rowHeight={46}
                  className="flex-1"
                  getKey={(v) => `${v.source}.${v.name}`}
                  emptyState={<EmptyState title="No variables match filter." />}
                  renderRow={(v) => {
                    const isEditing =
                      editing?.kind === "var" &&
                      editing.name === v.name &&
                      editing.source === v.source;
                    return (
                      <div
                        onContextMenu={(e) =>
                          showElementContextMenu(e, [
                            {
                              items: [
                                {
                                  id: `var-edit-${v.name}`,
                                  label: "Edit Live Value",
                                  icon: Pencil,
                                  disabled: v.is_redacted,
                                  onSelect: () =>
                                    setEditing({
                                      kind: "var",
                                      source: v.source,
                                      name: v.name,
                                      value: v.value_preview,
                                    }),
                                },
                                {
                                  id: `var-copy-name-${v.name}`,
                                  label: "Copy Variable Name",
                                  onSelect: () => void copyText(v.name, "name"),
                                },
                                {
                                  id: `var-copy-val-${v.name}`,
                                  label: "Copy Value",
                                  disabled: v.is_redacted,
                                  onSelect: () => void copyText(v.value_preview, "value"),
                                },
                                {
                                  id: `var-copy-type-${v.name}`,
                                  label: `Copy Type (${v.type_name})`,
                                  onSelect: () => void copyText(v.type_name, "type"),
                                },
                              ],
                            },
                          ])
                        }
                        className="h-full px-2.5 py-1 border-b border-border-subtle hover:bg-hover flex flex-col justify-center"
                      >
                        <div className="flex items-center justify-between gap-2 text-xs font-mono">
                          <span className="text-accent-bright truncate">{v.name}</span>
                          <span className="text-2xs text-fg-muted shrink-0 inline-flex items-center gap-1.5">
                            {v.type_name}
                            {!v.is_redacted && !isEditing && (
                              <button
                                onClick={() =>
                                  setEditing({
                                    kind: "var",
                                    source: v.source,
                                    name: v.name,
                                    value: v.value_preview,
                                  })
                                }
                                title="Edit live value (int, float, bool, str, list, dict, None)"
                                className="hover:text-fg-primary"
                              >
                                <Pencil className="w-2.5 h-2.5" />
                              </button>
                            )}
                          </span>
                        </div>
                        {isEditing ? (
                          <div className="flex items-center gap-1 mt-0.5">
                            <input
                              autoFocus
                              value={editing.value}
                              onChange={(e) =>
                                setEditing({ ...editing, value: e.target.value })
                              }
                              onKeyDown={(e) => {
                                if (e.key === "Enter") void saveEdit();
                                if (e.key === "Escape") setEditing(null);
                              }}
                              className="flex-1 h-5 px-1.5 bg-surface text-fg-primary border border-accent rounded-xs text-2xs font-mono focus:outline-none"
                            />
                            <button
                              disabled={savingEdit}
                              onClick={() => void saveEdit()}
                              title="Save live value"
                              className="text-accent-bright hover:opacity-80"
                            >
                              <Check className="w-3 h-3" />
                            </button>
                            <button
                              onClick={() => setEditing(null)}
                              title="Cancel"
                              className="text-fg-muted hover:text-fg-primary"
                            >
                              <X className="w-3 h-3" />
                            </button>
                          </div>
                        ) : (
                          <div
                            onDoubleClick={() => {
                              if (!v.is_redacted) {
                                setEditing({
                                  kind: "var",
                                  source: v.source,
                                  name: v.name,
                                  value: v.value_preview,
                                });
                              }
                            }}
                            className="text-2xs font-mono text-fg-secondary truncate flex items-center gap-1"
                            title={v.is_redacted ? "Redacted" : "Double-click to edit live value"}
                          >
                            {v.is_redacted && (
                              <ShieldCheck className="w-3 h-3 text-semantic-warn shrink-0" />
                            )}
                            <span className="truncate">{v.value_preview}</span>
                          </div>
                        )}
                      </div>
                    );
                  }}
                />
              </>
            ) : rightTab === "class" ? (
              !selectedClass ? (
                <EmptyState title="Select a class from the left panel." />
              ) : (
                <div className="flex-1 overflow-auto p-3 space-y-3 text-xs">
                  <div>
                    <div className="font-mono text-sm text-fg-primary font-semibold">
                      {selectedClass.name}
                    </div>
                    <div className="font-mono text-2xs text-fg-muted">
                      {selectedClass.module}
                      {selectedClass.bases.length > 0
                        ? `(${selectedClass.bases.join(", ")})`
                        : ""}
                    </div>
                    {selectedClass.file && (
                      <button
                        onClick={() => void openSource(selectedClass.file, selectedClass.line)}
                        className="mt-1 text-2xs font-mono text-accent-bright hover:underline"
                      >
                        {selectedClass.file}
                        {selectedClass.line ? `:${selectedClass.line}` : ""}
                      </button>
                    )}
                  </div>
                  {[
                    ["Methods", selectedClass.methods],
                    ["Class Methods", selectedClass.class_methods],
                    ["Static Methods", selectedClass.static_methods],
                    ["Attributes", selectedClass.attributes],
                  ].map(
                    ([label, list]) =>
                      (list as string[]).length > 0 && (
                        <div key={label as string}>
                          <div className="text-2xs uppercase tracking-wider text-fg-muted mb-1">
                            {label as string} ({(list as string[]).length})
                          </div>
                          <ul className="font-mono text-2xs divide-y divide-border-subtle border border-border rounded-xs bg-surface">
                            {(list as string[]).map((item) => (
                              <li key={item} className="px-2 py-1 text-fg-primary">
                                {item}
                              </li>
                            ))}
                          </ul>
                        </div>
                      )
                  )}
                </div>
              )
            ) : rightTab === "function" ? (
              !selectedFunc ? (
                <EmptyState title="Select a function from the left panel." />
              ) : (
                <div className="flex-1 overflow-auto p-3 space-y-3 text-xs">
                  <div className="font-mono text-sm text-fg-primary font-semibold break-all">
                    {selectedFunc.signature}
                  </div>
                  <div className="font-mono text-2xs text-fg-muted">
                    module: {selectedFunc.module}
                  </div>
                  {selectedFunc.file && (
                    <button
                      onClick={() => void openSource(selectedFunc.file, selectedFunc.line)}
                      className="text-2xs font-mono text-accent-bright hover:underline break-all text-left"
                    >
                      {selectedFunc.file}
                      {selectedFunc.line ? `:${selectedFunc.line}` : ""}
                    </button>
                  )}
                  {selectedFunc.annotations.length > 0 && (
                    <div>
                      <div className="text-2xs uppercase tracking-wider text-fg-muted mb-1">
                        Annotations
                      </div>
                      <ul className="font-mono text-2xs divide-y divide-border-subtle border border-border rounded-xs bg-surface">
                        {selectedFunc.annotations.map((ann, i) => (
                          <li key={i} className="px-2 py-1 text-fg-primary">
                            {ann}
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}
                </div>
              )
            ) : rightTab === "strings" ? (
              <>
                <div className="p-1.5 border-b border-border flex items-center gap-1.5 shrink-0">
                  <Search className="w-3 h-3 text-fg-muted shrink-0" />
                  <Input
                    value={stringFilter}
                    onChange={(e) => setStringFilter(e.target.value)}
                    placeholder="Search runtime strings..."
                    className="w-full"
                  />
                  <span className="text-2xs font-mono text-fg-muted shrink-0">
                    {filteredStrings.length}
                  </span>
                </div>
                <VirtualList
                  items={filteredStrings}
                  rowHeight={48}
                  className="flex-1"
                  getKey={(s, idx) => `${s.source}:${s.name}:${idx}`}
                  emptyState={<EmptyState title="No strings match filter." />}
                  renderRow={(s) => {
                    const isEditable = !s.is_redacted && s.editable !== false;
                    const isEditing =
                      editing?.kind === "string" &&
                      editing.name === s.name &&
                      editing.source === s.source &&
                      editing.ownerId === s.owner_id;
                    const startStrEdit = () =>
                      setEditing({
                        kind: "string",
                        source: s.source,
                        name: s.name,
                        value: s.value,
                        ownerId: s.owner_id,
                        location: s.location,
                        valueType: "str",
                      });
                    return (
                      <div
                        onContextMenu={(e) =>
                          showElementContextMenu(e, [
                            {
                              items: [
                                {
                                  id: `str-edit-${s.name}`,
                                  label: "Edit Live String",
                                  icon: Pencil,
                                  disabled: !isEditable,
                                  onSelect: startStrEdit,
                                },
                                {
                                  id: `str-copy-val-${s.name}`,
                                  label: "Copy String Value",
                                  icon: Copy,
                                  disabled: s.is_redacted,
                                  onSelect: () => void copyText(s.value, s.name),
                                },
                                {
                                  id: `str-copy-name-${s.name}`,
                                  label: "Copy Name",
                                  onSelect: () => void copyText(s.name, "name"),
                                },
                                {
                                  id: `str-copy-src-${s.name}`,
                                  label: `Copy Source (${s.source})`,
                                  onSelect: () => void copyText(s.source, "source"),
                                },
                              ],
                            },
                          ])
                        }
                        className="h-full px-2.5 py-1 border-b border-border-subtle hover:bg-hover flex flex-col justify-center"
                      >
                        <div className="flex items-center justify-between gap-2 text-2xs font-mono">
                          <span className="text-accent-bright truncate inline-flex items-center gap-1">
                            {s.location && (
                              <span className="px-1 rounded-xs bg-panel border border-border text-fg-muted text-[9px] uppercase">
                                {s.location}
                              </span>
                            )}
                            <span className="truncate">{s.name}</span>
                          </span>
                          <span className="text-fg-muted shrink-0 inline-flex items-center gap-1.5">
                            <span className="truncate max-w-[95px]" title={s.source}>
                              {s.source}
                            </span>
                            {isEditable && !isEditing && (
                              <button
                                onClick={startStrEdit}
                                title="Edit string in live runtime"
                                className="hover:text-fg-primary"
                              >
                                <Pencil className="w-2.5 h-2.5" />
                              </button>
                            )}
                            {!s.is_redacted && !isEditing && (
                              <button
                                onClick={() => void copyText(s.value, s.name)}
                                title="Copy string value"
                                className="hover:text-fg-primary"
                              >
                                <Copy className="w-2.5 h-2.5" />
                              </button>
                            )}
                          </span>
                        </div>
                        {isEditing ? (
                          <div className="flex items-center gap-1 mt-0.5">
                            <input
                              autoFocus
                              value={editing.value}
                              onChange={(e) =>
                                setEditing({ ...editing, value: e.target.value })
                              }
                              onKeyDown={(e) => {
                                if (e.key === "Enter") void saveEdit();
                                if (e.key === "Escape") setEditing(null);
                              }}
                              className="flex-1 h-5 px-1.5 bg-surface text-fg-primary border border-accent rounded-xs text-2xs font-mono focus:outline-none"
                            />
                            <button
                              disabled={savingEdit}
                              onClick={() => void saveEdit()}
                              title="Save live string"
                              className="text-accent-bright hover:opacity-80"
                            >
                              <Check className="w-3 h-3" />
                            </button>
                            <button
                              onClick={() => setEditing(null)}
                              title="Cancel"
                              className="text-fg-muted hover:text-fg-primary"
                            >
                              <X className="w-3 h-3" />
                            </button>
                          </div>
                        ) : (
                          <div
                            onDoubleClick={() => {
                              if (isEditable) startStrEdit();
                            }}
                            className="text-2xs font-mono text-fg-secondary truncate flex items-center gap-1"
                            title={
                              s.is_redacted
                                ? "Redacted"
                                : isEditable
                                ? "Double-click to edit live string"
                                : "Immutable container (tuple)"
                            }
                          >
                            {s.is_redacted && (
                              <ShieldCheck className="w-3 h-3 text-semantic-warn shrink-0" />
                            )}
                            <span className="truncate">{s.value}</span>
                          </div>
                        )}
                      </div>
                    );
                  }}
                />
              </>
            ) : (
              /* Cheat Engine-style Live Memory Scanner & Editor */
              <>
                <div className="p-2 border-b border-border bg-surface space-y-1.5 shrink-0">
                  <div className="flex items-center gap-1.5">
                    <Input
                      value={memQuery}
                      onChange={(e) => setMemQuery(e.target.value)}
                      onKeyDown={(e) => e.key === "Enter" && void runMemoryScan(false)}
                      placeholder="Value to scan (empty = all strings)..."
                      className="flex-1 font-mono text-2xs"
                    />
                    <Select
                      value={memType}
                      onChange={(e) =>
                        setMemType(e.target.value as "str" | "int" | "float" | "bool" | "any")
                      }
                      className="w-20 font-mono text-2xs"
                    >
                      <option value="str">str</option>
                      <option value="int">int</option>
                      <option value="float">float</option>
                      <option value="bool">bool</option>
                      <option value="any">any</option>
                    </Select>
                  </div>
                  <div className="flex items-center justify-between gap-2 text-2xs">
                    <div className="flex items-center gap-3">
                      <Checkbox checked={memExact} onChange={setMemExact} label="Exact" />
                      <Checkbox
                        checked={memCaseSensitive}
                        onChange={setMemCaseSensitive}
                        label="Case"
                      />
                    </div>
                    <div className="flex items-center gap-1">
                      <Button
                        size="xs"
                        variant="primary"
                        disabled={!selectedPid || memScanning}
                        onClick={() => void runMemoryScan(false)}
                      >
                        First Scan
                      </Button>
                      <Button
                        size="xs"
                        disabled={!selectedPid || memScanning || memMatches.length === 0}
                        onClick={() => void runMemoryScan(true)}
                      >
                        Next Scan
                      </Button>
                      {memMatches.length > 0 && (
                        <Button
                          size="xs"
                          variant="ghost"
                          onClick={() => {
                            setMemMatches([]);
                            setMemScannedCount(0);
                            setMemTruncated(false);
                          }}
                        >
                          Reset
                        </Button>
                      )}
                    </div>
                  </div>
                  {memMatches.length > 0 && (
                    <div className="pt-1 border-t border-border-subtle flex items-center gap-1.5">
                      <Input
                        value={memReplaceValue}
                        onChange={(e) => setMemReplaceValue(e.target.value)}
                        placeholder="Replace all editable hits with..."
                        className="flex-1 font-mono text-2xs"
                      />
                      <Button
                        size="xs"
                        variant="danger"
                        disabled={memReplacingAll}
                        onClick={() => void replaceAllMemoryMatches()}
                      >
                        Patch All
                      </Button>
                    </div>
                  )}
                  <div className="text-[10px] font-mono text-fg-muted flex items-center justify-between">
                    <span>
                      {memMatches.length} hit(s)
                      {memTruncated ? " (capped at 800)" : ""}
                    </span>
                    {memScannedCount > 0 && (
                      <span>
                        {memScannedCount} objs · {memDuration.toFixed(0)} ms
                      </span>
                    )}
                  </div>
                </div>
                <VirtualList
                  items={memMatches}
                  rowHeight={48}
                  className="flex-1"
                  getKey={(m, idx) => `${m.owner_id}:${m.key}:${idx}`}
                  emptyState={
                    <EmptyState title="Enter a string/number and click First Scan to search live Python objects (classes, instances, dicts, lists, modules)." />
                  }
                  renderRow={(m) => {
                    const isEditing =
                      editing?.kind === "memory" &&
                      editing.ownerId === m.owner_id &&
                      editing.name === m.key;
                    const startMemEdit = () =>
                      setEditing({
                        kind: "memory",
                        source: m.owner_name,
                        name: m.key,
                        value: m.value,
                        ownerId: m.owner_id,
                        location: m.location,
                        valueType: m.value_type,
                      });
                    return (
                      <div
                        onContextMenu={(e) =>
                          showElementContextMenu(e, [
                            {
                              items: [
                                {
                                  id: `mem-patch-${m.owner_id}-${m.key}`,
                                  label: "Patch Live Value",
                                  icon: Pencil,
                                  disabled: !m.editable,
                                  onSelect: startMemEdit,
                                },
                                {
                                  id: `mem-copy-val-${m.owner_id}-${m.key}`,
                                  label: "Copy Value",
                                  icon: Copy,
                                  onSelect: () => void copyText(m.value, m.key),
                                },
                                {
                                  id: `mem-copy-id-${m.owner_id}-${m.key}`,
                                  label: `Copy Owner ID (${m.owner_id})`,
                                  onSelect: () => void copyText(m.owner_id, "owner id"),
                                },
                              ],
                            },
                          ])
                        }
                        className="h-full px-2.5 py-1 border-b border-border-subtle hover:bg-hover flex flex-col justify-center"
                      >
                        <div className="flex items-center justify-between gap-2 text-2xs font-mono">
                          <span className="truncate inline-flex items-center gap-1 text-accent-bright">
                            <span className="px-1 rounded-xs bg-panel border border-border text-fg-muted text-[9px] uppercase">
                              {m.location}
                            </span>
                            <span className="truncate">{m.key}</span>
                          </span>
                          <span className="text-fg-muted shrink-0 inline-flex items-center gap-1.5">
                            <span>{m.value_type}</span>
                            {m.editable && !isEditing && (
                              <button
                                onClick={startMemEdit}
                                title="Patch value in live memory"
                                className="hover:text-fg-primary"
                              >
                                <Pencil className="w-2.5 h-2.5" />
                              </button>
                            )}
                          </span>
                        </div>
                        {isEditing ? (
                          <div className="flex items-center gap-1 mt-0.5">
                            <input
                              autoFocus
                              value={editing.value}
                              onChange={(e) =>
                                setEditing({ ...editing, value: e.target.value })
                              }
                              onKeyDown={(e) => {
                                if (e.key === "Enter") void saveEdit();
                                if (e.key === "Escape") setEditing(null);
                              }}
                              className="flex-1 h-5 px-1.5 bg-surface text-fg-primary border border-accent rounded-xs text-2xs font-mono focus:outline-none"
                            />
                            <button
                              disabled={savingEdit}
                              onClick={() => void saveEdit()}
                              title="Patch live object"
                              className="text-accent-bright hover:opacity-80"
                            >
                              <Check className="w-3 h-3" />
                            </button>
                            <button
                              onClick={() => setEditing(null)}
                              title="Cancel"
                              className="text-fg-muted hover:text-fg-primary"
                            >
                              <X className="w-3 h-3" />
                            </button>
                          </div>
                        ) : (
                          <div
                            onDoubleClick={() => {
                              if (m.editable) startMemEdit();
                            }}
                            className="text-2xs font-mono text-fg-secondary truncate flex items-center justify-between gap-2"
                            title={m.editable ? "Double-click to patch in live memory" : "Immutable tuple"}
                          >
                            <span className="truncate">{m.value}</span>
                            <span className="text-[10px] text-fg-muted shrink-0 truncate max-w-[90px]">
                              {m.owner_name}
                            </span>
                          </div>
                        )}
                      </div>
                    );
                  }}
                />
              </>
            )}
          </div>
        </aside>
          </>
        )}
      </div>
    </div>
  );
};
