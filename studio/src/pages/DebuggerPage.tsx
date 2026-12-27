import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Editor from "@monaco-editor/react";
import {
  ArrowDownToLine,
  ArrowUpFromLine,
  Bookmark,
  Check,
  ChevronDown,
  ChevronRight,
  Circle,
  Cpu,
  FileCode2,
  FolderOpen,
  Link2,
  Minus,
  PanelBottom,
  PanelLeft,
  Pause,
  Pin,
  Play,
  Plus,
  RefreshCw,
  Search,
  Square,
  StepForward,
  Trash2,
  Unplug,
  Upload,
} from "lucide-react";
import { backend, formatBytes, isTauriRuntime } from "../lib/tauri";
import { ensureMonacoThemes, monacoThemeName } from "../lib/themes";
import { DEFAULT_PREFERENCES, useWorkspace } from "../lib/workspace";
import type {
  DebugExceptionInfo,
  DebugMode,
  DebugOutputLine,
  DebugSessionInfo,
  ProcessDetail,
  ProcessInfo,
  ProjectRecord,
  PythonRuntimeInfo,
  SavedDebugTarget,
  StackFrameInfo,
  TargetInspectionReport,
  VariableNode,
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
import { DebugConsole } from "../components/debug/DebugConsole";

interface DebuggerPageProps {
  droppedTarget?: { path: string; nonce: number } | null;
  attachPidRequest?: { pid: number; nonce: number } | null;
}

/** Windows CommandLineToArgvW-compatible tokenizer for instant UI feedback. */
function parseWindowsArgsClient(cmdline: string): string[] {
  const args: string[] = [];
  const len = cmdline.length;
  let i = 0;
  while (i < len) {
    while (i < len && /\s/.test(cmdline[i])) i++;
    if (i >= len) break;
    let arg = "";
    let inQuotes = false;
    while (i < len) {
      const ch = cmdline[i];
      if (!inQuotes && /\s/.test(ch)) break;
      if (ch === "\\") {
        let bs = 0;
        while (i < len && cmdline[i] === "\\") {
          bs++;
          i++;
        }
        if (i < len && cmdline[i] === '"') {
          arg += "\\".repeat(Math.floor(bs / 2));
          if (bs % 2 === 1) arg += '"';
          else inQuotes = !inQuotes;
          i++;
        } else {
          arg += "\\".repeat(bs);
        }
      } else if (ch === '"') {
        if (inQuotes && i + 1 < len && cmdline[i + 1] === '"') {
          arg += '"';
          i += 2;
        } else {
          inQuotes = !inQuotes;
          i++;
        }
      } else {
        arg += ch;
        i++;
      }
    }
    args.push(arg);
  }
  return args;
}

function formatArgsToString(args: string[]): string {
  return args
    .map((a) => (/\s|"/.test(a) ? `"${a.replace(/"/g, '\\"')}"` : a))
    .join(" ");
}

function targetKindTone(
  kind: TargetInspectionReport["target_kind"]
): "accent" | "info" | "warn" | "danger" | "neutral" {
  switch (kind) {
    case "python_script":
    case "python_executable":
      return "accent";
    case "py_installer_app":
    case "packaged_python_app":
    case "embedded_python_executable":
      return "info";
    default:
      return "danger";
  }
}

export const DebuggerPage: React.FC<DebuggerPageProps> = ({
  droppedTarget,
  attachPidRequest,
}) => {
  const { prefs, activeThemeId, setPanelSize, updatePrefs } = useWorkspace();

  // Left panel mode tab
  const [leftTab, setLeftTab] = useState<"launch" | "attach" | "inspect">("launch");

  // Target selection & inspection state
  const [targetPath, setTargetPath] = useState("");
  const [inspection, setInspection] = useState<TargetInspectionReport | null>(null);
  const [inspecting, setInspecting] = useState(false);
  const [dropHighlight, setDropHighlight] = useState(false);

  // Launch configuration state
  const [argsText, setArgsText] = useState("");
  const [workingDir, setWorkingDir] = useState("");
  const [runtimes, setRuntimes] = useState<PythonRuntimeInfo[]>([]);
  const [interpreter, setInterpreter] = useState("");
  const [debugMode, setDebugMode] = useState<DebugMode>("auto");
  const [instrumentation, setInstrumentation] = useState<"basic" | "standard" | "detailed" | "deep">("standard");
  const [breakpointsText, setBreakpointsText] = useState("");
  const [stopOnEntry, setStopOnEntry] = useState(true);
  const [breakOnExceptions, setBreakOnExceptions] = useState(false);
  const [useExternalConsole, setUseExternalConsole] = useState(false);
  const [envPairs, setEnvPairs] = useState<{ key: string; value: string }[]>([]);
  const [newEnvKey, setNewEnvKey] = useState("");
  const [newEnvVal, setNewEnvVal] = useState("");

  // Projects & saved targets for quick access
  const [projects, setProjects] = useState<ProjectRecord[]>([]);
  const [savedTargets, setSavedTargets] = useState<SavedDebugTarget[]>([]);

  // Running processes (Runtime Attachment) state
  const [processes, setProcesses] = useState<ProcessInfo[]>([]);
  const [procSearch, setProcSearch] = useState("");
  const [autoDetectProcesses, setAutoDetectProcesses] = useState(true);
  const [selectedProcPid, setSelectedProcPid] = useState<number | null>(null);
  const [loadingProcs, setLoadingProcs] = useState(false);

  // Active debug session state
  const [session, setSession] = useState<DebugSessionInfo | null>(null);
  const [processDetail, setProcessDetail] = useState<ProcessDetail | null>(null);
  const [sourceCode, setSourceCode] = useState("");
  const [sourceFile, setSourceFile] = useState("");
  const [mainView, setMainView] = useState<"source" | "runtime">("source");
  const [frames, setFrames] = useState<StackFrameInfo[]>([]);
  const [activeFrameId, setActiveFrameId] = useState<number>(0);
  const [variables, setVariables] = useState<VariableNode[]>([]);
  const [expandedChildren, setExpandedChildren] = useState<Record<number, VariableNode[]>>({});
  const [editVar, setEditVar] = useState<{ ref: number; name: string; value: string } | null>(null);

  // Bottom output / eval / exceptions console state
  const [outputLines, setOutputLines] = useState<DebugOutputLine[]>([]);
  const [exceptions, setExceptions] = useState<DebugExceptionInfo[]>([]);
  const [evalHistory, setEvalHistory] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);

  const outputCursorRef = useRef<number>(0);
  const pollInFlightRef = useRef<boolean>(false);
  const prevStatusRef = useRef<string | null>(null);

  const sideOpen = prefs.defaultVisiblePanels.debuggerSidePanel;
  const consoleOpen = prefs.defaultVisiblePanels.debuggerConsole;

  const parsedLaunchArgs = useMemo(() => parseWindowsArgsClient(argsText), [argsText]);

  // Initial load: runtimes, projects, saved targets, running processes
  const refreshReferenceData = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [rts, projs, saved] = await Promise.all([
        backend.discoverRuntimes(),
        backend.listProjects().catch(() => [] as ProjectRecord[]),
        backend.debugListSavedTargets().catch(() => [] as SavedDebugTarget[]),
      ]);
      setRuntimes(rts);
      if (rts.length > 0) {
        setInterpreter((prev) => prev || rts[0].executable_path);
      }
      setProjects(projs);
      setSavedTargets(saved);
    } catch {}
  }, []);

  const refreshProcesses = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setLoadingProcs(true);
    try {
      const list = await backend.debugListProcesses();
      setProcesses(list);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoadingProcs(false);
    }
  }, []);

  useEffect(() => {
    void refreshReferenceData();
    void refreshProcesses();
  }, [refreshReferenceData, refreshProcesses]);

  // Auto-detect & refresh running Python processes while Attach tab is active
  useEffect(() => {
    if (!isTauriRuntime() || leftTab !== "attach" || !autoDetectProcesses) return;
    const timer = window.setInterval(() => {
      void refreshProcesses();
    }, 3000);
    return () => window.clearInterval(timer);
  }, [leftTab, autoDetectProcesses, refreshProcesses]);

  // Auto-detect target file type, Python version, and capabilities when typing/pasting a path
  const lastInspectedPathRef = useRef<string>("");
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const cleaned = targetPath.trim().replace(/^"(.*)"$/, "$1");
    if (!cleaned || cleaned === lastInspectedPathRef.current) return;
    if (!/\.(py|pyw|pyz|exe)$/i.test(cleaned)) return;
    const timer = window.setTimeout(() => {
      lastInspectedPathRef.current = cleaned;
      setInspecting(true);
      backend
        .debugInspectTarget(cleaned)
        .then((report) => {
          setInspection(report);
          setError(null);
          if (report.default_working_dir) {
            setWorkingDir((prev) => prev || report.default_working_dir!);
          }
          if (report.target_kind === "python_script") {
            backend
              .debugReadSource(report.path)
              .then((code) => {
                setSourceCode(code);
                setSourceFile(report.path);
                setMainView("source");
              })
              .catch(() => {});
          }
        })
        .catch(() => {})
        .finally(() => setInspecting(false));
    }, 350);
    return () => window.clearTimeout(timer);
  }, [targetPath]);

  // Inspect selected/dropped file
  const inspectPath = useCallback(async (rawPath: string) => {
    const cleaned = rawPath.trim().replace(/^"(.*)"$/, "$1");
    if (!cleaned) return;
    setTargetPath(cleaned);
    setError(null);
    setInspecting(true);
    try {
      const report = await backend.debugInspectTarget(cleaned);
      setInspection(report);
      if (report.default_working_dir) {
        setWorkingDir(report.default_working_dir);
      }
      setDebugMode("auto");
      if (report.target_kind === "python_script") {
        try {
          const code = await backend.debugReadSource(report.path);
          setSourceCode(code);
          setSourceFile(report.path);
          setMainView("source");
        } catch {}
      }
      setLeftTab("launch");
    } catch (e) {
      setInspection(null);
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setInspecting(false);
    }
  }, []);

  // React to global Studio drag-and-drop
  const lastDropNonce = useRef<number | null>(null);
  useEffect(() => {
    if (!droppedTarget || droppedTarget.nonce === lastDropNonce.current) return;
    lastDropNonce.current = droppedTarget.nonce;
    void inspectPath(droppedTarget.path);
  }, [droppedTarget, inspectPath]);

  const refreshPausedState = useCallback(async (sessionId?: string | null) => {
    try {
      const st = await backend.debugGetStack(sessionId);
      setFrames(st);
      if (st.length > 0) {
        setActiveFrameId(st[0].id);
        const vars = await backend.debugGetVariables(st[0].id, sessionId);
        setVariables(vars);
        if (st[0].file) {
          try {
            const code = await backend.debugReadSource(st[0].file);
            setSourceCode(code);
            setSourceFile(st[0].file);
            setMainView("source");
          } catch {}
        }
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  const refreshSessionSnapshot = useCallback(
    async (sid: string, resetOutput = false, includeProcessDetail = false) => {
      if (pollInFlightRef.current && !resetOutput) return;
      pollInFlightRef.current = true;
      try {
        const since = resetOutput ? 0 : outputCursorRef.current;
        const snap = await backend.debugGetSnapshot(sid, since, includeProcessDetail);
        const prevStatus = prevStatusRef.current;
        prevStatusRef.current = snap.info.status;

        setSession((cur) => {
          if (
            cur &&
            cur.session_id === snap.info.session_id &&
            cur.status === snap.info.status &&
            cur.stop_reason === snap.info.stop_reason &&
            cur.exit_code === snap.info.exit_code &&
            cur.active_thread_id === snap.info.active_thread_id
          ) {
            return cur;
          }
          return snap.info;
        });

        outputCursorRef.current = snap.total_output_count;
        if (resetOutput) {
          setOutputLines(snap.output);
        } else if (snap.output.length > 0) {
          setOutputLines((prev) => {
            const combined = [...prev, ...snap.output];
            return combined.length > 2000 ? combined.slice(combined.length - 2000) : combined;
          });
        }

        setExceptions((prev) =>
          prev.length === snap.exceptions.length ? prev : snap.exceptions
        );
        if (snap.process_detail) {
          setProcessDetail(snap.process_detail);
        }

        // Automatically refresh call stack & variables whenever async breakpoint/pause triggers!
        if (
          snap.info.status === "paused" &&
          prevStatus !== "paused" &&
          snap.info.capabilities.call_stack
        ) {
          void refreshPausedState(sid);
        }
      } catch {
      } finally {
        pollInFlightRef.current = false;
      }
    },
    [refreshPausedState]
  );

  // Lightweight adaptive polling: fast (300ms) when running, gentle (1800ms) when paused;
  // also performs one final flush fetch after termination so trailing stdout lines never drop.
  useEffect(() => {
    if (!session || !isTauriRuntime()) return;
    if (session.status === "stopped" || session.status === "terminated") {
      const flushTimer = window.setTimeout(() => {
        void refreshSessionSnapshot(session.session_id, false, false);
      }, 220);
      return () => window.clearTimeout(flushTimer);
    }
    const intervalMs = session.status === "running" ? 300 : 1800;
    const timer = window.setInterval(() => {
      void refreshSessionSnapshot(session.session_id, false, mainView === "runtime");
    }, intervalMs);
    return () => window.clearInterval(timer);
  }, [session?.session_id, session?.status, mainView, refreshSessionSnapshot]);

  // Fetch process detail once immediately when switching to Runtime Info tab
  useEffect(() => {
    if (mainView === "runtime" && session && isTauriRuntime()) {
      void refreshSessionSnapshot(session.session_id, false, true);
    }
  }, [mainView, session?.session_id, refreshSessionSnapshot]);

  const handleAttachPid = useCallback(
    async (pid: number) => {
      setError(null);
      setStarting(true);
      try {
        const info = await backend.debugAttachProcess(pid);
        outputCursorRef.current = 0;
        prevStatusRef.current = info.status;
        setSession(info);
        setFrames([]);
        setVariables([]);
        setOutputLines([]);
        setExceptions([]);
        setLeftTab("inspect");
        setMainView("runtime");
        await refreshSessionSnapshot(info.session_id, true, true);
        await refreshProcesses();
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
      } finally {
        setStarting(false);
      }
    },
    [refreshProcesses, refreshSessionSnapshot]
  );

  // React to attach request coming from ProcessesPage
  const lastAttachNonce = useRef<number | null>(null);
  useEffect(() => {
    if (!attachPidRequest || attachPidRequest.nonce === lastAttachNonce.current) return;
    lastAttachNonce.current = attachPidRequest.nonce;
    setLeftTab("attach");
    setSelectedProcPid(attachPidRequest.pid);
    void handleAttachPid(attachPidRequest.pid);
  }, [attachPidRequest, handleAttachPid]);

  const handleBrowseFile = async () => {
    setError(null);
    try {
      const picked = await backend.dialogBrowseDebugFile();
      if (picked) {
        await inspectPath(picked);
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const handleBrowseCwd = async () => {
    setError(null);
    try {
      const picked = await backend.dialogBrowseDirectory();
      if (picked) setWorkingDir(picked);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const handleSaveCurrentTarget = async (pinned = true) => {
    if (!targetPath.trim()) return;
    setError(null);
    const name = targetPath.split(/[\\/]/).pop() || targetPath;
    const envObj: Record<string, string> = {};
    for (const p of envPairs) {
      if (p.key.trim()) envObj[p.key.trim()] = p.value;
    }
    const existing = savedTargets.find(
      (t) => t.target_path.toLowerCase() === targetPath.trim().toLowerCase()
    );
    const payload: SavedDebugTarget = {
      id: existing?.id ?? "",
      name,
      target_path: targetPath.trim(),
      args: parsedLaunchArgs,
      working_dir: workingDir.trim() || null,
      env_vars: envObj,
      interpreter_path: interpreter || null,
      mode: debugMode,
      instrumentation,
      pinned,
      last_used_at: new Date().toISOString(),
    };
    try {
      await backend.debugSaveTarget(payload);
      const refreshed = await backend.debugListSavedTargets();
      setSavedTargets(refreshed);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const loadSavedTarget = (t: SavedDebugTarget) => {
    setArgsText(formatArgsToString(t.args));
    setWorkingDir(t.working_dir ?? "");
    if (t.interpreter_path) setInterpreter(t.interpreter_path);
    setDebugMode(t.mode);
    setInstrumentation(t.instrumentation);
    setEnvPairs(Object.entries(t.env_vars).map(([key, value]) => ({ key, value })));
    void inspectPath(t.target_path);
  };

  const deleteSavedTarget = async (id: string) => {
    try {
      await backend.debugDeleteSavedTarget(id);
      setSavedTargets((prev) => prev.filter((t) => t.id !== id));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const startDebugLaunch = async () => {
    if (!targetPath.trim()) {
      setError("Select or drop an executable (.exe) or Python script (.py/.pyw) first.");
      return;
    }
    if (inspection && !inspection.supported) {
      setError(inspection.summary);
      return;
    }
    setError(null);
    setStarting(true);
    try {
      const exactArgs = isTauriRuntime()
        ? await backend.debugParseArgs(argsText)
        : parsedLaunchArgs;

      const bps = breakpointsText
        .split(",")
        .map((s) => parseInt(s.trim(), 10))
        .filter((n) => Number.isFinite(n) && n > 0)
        .map((line) => ({
          file: targetPath.trim(),
          line,
          condition: null,
          hit_condition: null,
          log_message: null,
          enabled: true,
        }));

      const envObj: Record<string, string> = {};
      for (const p of envPairs) {
        if (p.key.trim()) envObj[p.key.trim()] = p.value;
      }

      const info = await backend.debugLaunch({
        target_path: targetPath.trim(),
        args: exactArgs,
        working_dir: workingDir.trim() || null,
        env_vars: envObj,
        interpreter_path: interpreter || null,
        mode: debugMode,
        instrumentation,
        stop_on_entry: stopOnEntry && bps.length === 0,
        break_on_exceptions: breakOnExceptions,
        use_external_console: useExternalConsole,
        breakpoints: bps,
      });

      outputCursorRef.current = 0;
      prevStatusRef.current = info.status;
      setSession(info);
      setFrames([]);
      setVariables([]);
      setExpandedChildren({});
      setOutputLines([]);
      setExceptions([]);
      setLeftTab("inspect");
      setMainView(info.capabilities.source_navigation ? "source" : "runtime");

      // Remember recently launched target automatically (without forcing pinned)
      void handleSaveCurrentTarget(
        savedTargets.some(
          (s) => s.target_path.toLowerCase() === targetPath.trim().toLowerCase() && s.pinned
        )
      );

      await refreshSessionSnapshot(info.session_id, true, !info.capabilities.source_navigation);
      if (info.status === "paused" && info.capabilities.call_stack) {
        await refreshPausedState(info.session_id);
      }
      void refreshProcesses();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setStarting(false);
    }
  };

  const runControl = async (
    action: (sid?: string | null) => Promise<DebugSessionInfo>,
    clearsPausedFrames = false
  ) => {
    if (!session) return;
    setError(null);
    if (clearsPausedFrames) {
      setFrames([]);
      setVariables([]);
      setExpandedChildren({});
      setEditVar(null);
    }
    try {
      const info = await action(session.session_id);
      prevStatusRef.current = info.status;
      setSession(info);
      await refreshSessionSnapshot(info.session_id, false, mainView === "runtime");
      if (info.status === "paused" && info.capabilities.call_stack) {
        await refreshPausedState(info.session_id);
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const stopOrDetachSession = async () => {
    if (!session) return;
    setError(null);
    try {
      await backend.debugDetachSession(session.session_id, session.pid, !session.attached);
      setSession(null);
      setFrames([]);
      setVariables([]);
      setProcessDetail(null);
      void refreshProcesses();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const toggleExpand = async (v: VariableNode) => {
    if (!v.expandable || !session) return;
    if (expandedChildren[v.variables_reference]) {
      const next = { ...expandedChildren };
      delete next[v.variables_reference];
      setExpandedChildren(next);
      return;
    }
    try {
      const children = await backend.debugExpandVariables(
        v.variables_reference,
        v.scope,
        session.session_id
      );
      setExpandedChildren((prev) => ({ ...prev, [v.variables_reference]: children }));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const applyEditVariable = async () => {
    if (!editVar || !session) return;
    try {
      const res = await backend.debugSetVariable(
        editVar.ref,
        editVar.name,
        editVar.value,
        session.session_id
      );
      if (res.succeeded) {
        setEvalHistory((l) => [...l, `[set] ${editVar.name} = ${res.new_value}`]);
        setEditVar(null);
        await refreshPausedState(session.session_id);
      } else {
        setError(res.error ?? "Variable modification failed");
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const runEvaluate = useCallback(
    async (expr: string) => {
      if (!expr.trim() || !session) return;
      const trimmed = expr.trim();
      try {
        const res = await backend.debugEvaluate(trimmed, activeFrameId, session.session_id);
        setEvalHistory((l) => [
          ...l,
          `>>> ${trimmed}`,
          `${res.result}${res.var_type ? ` (${res.var_type})` : ""}`,
        ]);
        await refreshSessionSnapshot(session.session_id, false, false);
      } catch (e) {
        setEvalHistory((l) => [
          ...l,
          `>>> ${trimmed}`,
          `Error: ${e instanceof Error ? e.message : String(e)}`,
        ]);
      }
    },
    [session, activeFrameId, refreshSessionSnapshot]
  );

  const filteredProcesses = useMemo(() => {
    const q = procSearch.trim().toLowerCase();
    return processes.filter((p) => {
      if (!q) return true;
      return (
        String(p.pid).includes(q) ||
        p.base_name.toLowerCase().includes(q) ||
        p.python_version.toLowerCase().includes(q) ||
        p.runtime_type.toLowerCase().includes(q) ||
        p.executable_path.toLowerCase().includes(q) ||
        (p.command_line ?? "").toLowerCase().includes(q)
      );
    });
  }, [processes, procSearch]);

  const selectedProcess = useMemo(
    () => processes.find((p) => p.pid === selectedProcPid) ?? null,
    [processes, selectedProcPid]
  );

  const canStartLaunch =
    !starting &&
    !session &&
    targetPath.trim().length > 0 &&
    (inspection === null || inspection.supported);

  const caps = session?.capabilities ?? inspection?.capabilities ?? null;

  const capabilityRows: { key: keyof NonNullable<typeof caps>; label: string }[] = [
    { key: "breakpoints", label: "Breakpoints" },
    { key: "stepping", label: "Stepping" },
    { key: "pause_resume", label: "Pause / Resume" },
    { key: "call_stack", label: "Call Stack" },
    { key: "locals_globals", label: "Locals & Globals" },
    { key: "variable_modification", label: "Modify Variables" },
    { key: "expression_eval", label: "Eval REPL" },
    { key: "exception_reporting", label: "Exceptions" },
    { key: "source_navigation", label: "Source Nav" },
    { key: "runtime_info", label: "Runtime Info" },
    { key: "execution_output", label: "Exec Output" },
  ];

  return (
    <div
      className="h-full flex flex-col overflow-hidden relative"
      onDragOver={(e) => {
        e.preventDefault();
        setDropHighlight(true);
      }}
      onDragLeave={(e) => {
        if (e.currentTarget === e.target) setDropHighlight(false);
      }}
      onDrop={(e) => {
        e.preventDefault();
        setDropHighlight(false);
        if (isTauriRuntime()) return;
        const f = e.dataTransfer.files[0];
        if (f) {
          const p = (f as File & { path?: string }).path ?? f.name;
          void inspectPath(p);
        }
      }}
    >
      {dropHighlight && (
        <div className="absolute inset-0 z-30 bg-app/80 flex items-center justify-center pointer-events-none">
          <div className="border-2 border-dashed border-accent bg-surface px-8 py-6 text-center">
            <p className="text-sm font-medium text-accent-bright">
              Drop .exe or .py/.pyw onto Debugger Workspace
            </p>
          </div>
        </div>
      )}

      {/* Top Compact Debug Toolbar */}
      <div className="h-9 px-2.5 flex items-center gap-1.5 bg-surface border-b border-border shrink-0 overflow-x-auto">
        <Input
          value={targetPath}
          onChange={(e) => setTargetPath(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && void inspectPath(targetPath)}
          placeholder="Select or drop .exe, .py, or .pyw..."
          className="w-64 font-mono"
        />
        <Button size="xs" onClick={() => void handleBrowseFile()} title="Browse for .exe or .py/.pyw">
          <FolderOpen className="w-3 h-3" /> Browse
        </Button>
        <Button
          size="xs"
          onClick={() => void inspectPath(targetPath)}
          disabled={!targetPath.trim() || inspecting}
        >
          {inspecting ? "Inspecting..." : "Inspect"}
        </Button>
        <Button
          size="xs"
          variant="ghost"
          onClick={() => void handleSaveCurrentTarget(true)}
          disabled={!targetPath.trim()}
          title="Save / pin application for quick access"
        >
          <Bookmark className="w-3 h-3" />
        </Button>

        <div className="h-4 w-px bg-border mx-1" />

        <Button
          size="xs"
          variant="primary"
          onClick={() => void startDebugLaunch()}
          disabled={!canStartLaunch}
          title={
            inspection && !inspection.supported
              ? "Unsupported executable"
              : "Start debug session"
          }
        >
          <Play className="w-3 h-3" /> {starting ? "Starting..." : "Start"}
        </Button>
        <Button
          size="xs"
          onClick={() => void runControl(backend.debugContinue, true)}
          disabled={!session || !session.capabilities.pause_resume}
          title="Continue"
        >
          <Play className="w-3 h-3" />
        </Button>
        <Button
          size="xs"
          onClick={() => void runControl(backend.debugPause)}
          disabled={!session || !session.capabilities.pause_resume}
          title="Pause"
        >
          <Pause className="w-3 h-3" />
        </Button>
        <Button
          size="xs"
          onClick={() => void runControl(backend.debugStepOver)}
          disabled={!session || !session.capabilities.stepping}
          title="Step Over"
        >
          <StepForward className="w-3 h-3" />
        </Button>
        <Button
          size="xs"
          onClick={() => void runControl(backend.debugStepInto)}
          disabled={!session || !session.capabilities.stepping}
          title="Step Into"
        >
          <ArrowDownToLine className="w-3 h-3" />
        </Button>
        <Button
          size="xs"
          onClick={() => void runControl(backend.debugStepOut)}
          disabled={!session || !session.capabilities.stepping}
          title="Step Out"
        >
          <ArrowUpFromLine className="w-3 h-3" />
        </Button>
        <Button
          size="xs"
          variant="danger"
          onClick={() => void stopOrDetachSession()}
          disabled={!session}
          title={session?.attached ? "Detach without terminating target" : "Stop debugged process"}
        >
          {session?.attached ? (
            <>
              <Unplug className="w-3 h-3" /> Detach
            </>
          ) : (
            <>
              <Square className="w-3 h-3" /> Stop
            </>
          )}
        </Button>

        <div className="ml-auto flex items-center gap-1.5 shrink-0">
          {session && (
            <Badge
              tone={
                session.status === "paused"
                  ? "warn"
                  : session.status === "terminated" || session.status === "stopped"
                  ? "neutral"
                  : "accent"
              }
            >
              {session.adapter_backend} · {session.status}
              {session.pid ? ` · PID ${session.pid}` : ""}
            </Badge>
          )}
          <Button
            size="xs"
            variant={sideOpen ? "default" : "ghost"}
            title="Toggle Left Workspace Panel"
            onClick={() =>
              updatePrefs((p) => ({
                ...p,
                defaultVisiblePanels: { ...p.defaultVisiblePanels, debuggerSidePanel: !sideOpen },
              }))
            }
          >
            <PanelLeft className="w-3 h-3" />
          </Button>
          <Button
            size="xs"
            variant={consoleOpen ? "default" : "ghost"}
            title="Toggle Output & Eval Console"
            onClick={() =>
              updatePrefs((p) => ({
                ...p,
                defaultVisiblePanels: { ...p.defaultVisiblePanels, debuggerConsole: !consoleOpen },
              }))
            }
          >
            <PanelBottom className="w-3 h-3" />
          </Button>
        </div>
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      {/* Main Split Body */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        {sideOpen && (
          <>
            <div
              style={{ width: prefs.panelSizes.debuggerLeftWidth }}
              className="flex flex-col shrink-0 min-h-0 bg-sidebar overflow-hidden"
            >
              {/* Left Panel Mode Tabs */}
              <div className="h-8 px-2 bg-surface border-b border-border flex items-center gap-1 shrink-0">
                <Button
                  size="xs"
                  variant={leftTab === "launch" ? "primary" : "ghost"}
                  onClick={() => setLeftTab("launch")}
                >
                  Launch
                </Button>
                <Button
                  size="xs"
                  variant={leftTab === "attach" ? "primary" : "ghost"}
                  onClick={() => {
                    setLeftTab("attach");
                    void refreshProcesses();
                  }}
                >
                  Attach ({processes.length})
                </Button>
                <Button
                  size="xs"
                  variant={leftTab === "inspect" ? "primary" : "ghost"}
                  onClick={() => setLeftTab("inspect")}
                >
                  Session
                </Button>
              </div>

              {/* TAB 1: LAUNCH & TARGET SELECTION */}
              {leftTab === "launch" && (
                <div className="flex-1 overflow-auto p-2.5 space-y-3 text-xs">
                  {/* Drag-and-Drop / Quick Pick Zone */}
                  <div
                    onClick={() => void handleBrowseFile()}
                    className="border border-dashed border-border-strong hover:border-accent bg-app px-3 py-2.5 text-center cursor-pointer transition-colors"
                  >
                    <div className="inline-flex items-center gap-1.5 text-fg-primary font-medium">
                      <Upload className="w-3.5 h-3.5 text-accent-bright" />
                      Drop .exe / .py / .pyw or click to browse
                    </div>
                  </div>

                  {/* Previously Opened Projects & Saved Applications */}
                  {(projects.length > 0 || savedTargets.length > 0) && (
                    <div className="space-y-2 border border-border bg-app p-2">
                      {projects.length > 0 && (
                        <div className="space-y-1">
                          <div className="text-2xs uppercase tracking-wider text-fg-muted font-semibold">
                            Project Entry Points
                          </div>
                          <Select
                            value=""
                            onChange={(e) => {
                              const proj = projects.find((p) => p.id === e.target.value);
                              if (!proj) return;
                              const entry = proj.entry_point
                                ? `${proj.directory}\\${proj.entry_point}`
                                : "";
                              setWorkingDir(proj.directory);
                              if (proj.interpreter_path) setInterpreter(proj.interpreter_path);
                              if (entry) void inspectPath(entry);
                            }}
                            className="w-full font-mono"
                          >
                            <option value="">Select from opened projects...</option>
                            {projects.map((p) => (
                              <option key={p.id} value={p.id}>
                                {p.name} {p.entry_point ? `(${p.entry_point})` : ""}
                              </option>
                            ))}
                          </Select>
                        </div>
                      )}

                      {savedTargets.length > 0 && (
                        <div className="space-y-1">
                          <div className="text-2xs uppercase tracking-wider text-fg-muted font-semibold">
                            Saved & Recent Applications
                          </div>
                          <div className="divide-y divide-border-subtle max-h-28 overflow-auto border border-border-subtle">
                            {savedTargets.map((t) => (
                              <div
                                key={t.id}
                                onClick={() => loadSavedTarget(t)}
                                className="px-2 py-1 hover:bg-hover cursor-pointer flex items-center justify-between gap-1.5"
                              >
                                <div className="min-w-0 flex items-center gap-1.5">
                                  {t.pinned && (
                                    <Pin className="w-3 h-3 text-accent-bright shrink-0" />
                                  )}
                                  <span className="font-mono truncate text-fg-primary" title={t.target_path}>
                                    {t.name}
                                  </span>
                                </div>
                                <button
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    void deleteSavedTarget(t.id);
                                  }}
                                  className="text-fg-muted hover:text-semantic-danger shrink-0"
                                  title="Remove saved target"
                                >
                                  <Trash2 className="w-3 h-3" />
                                </button>
                              </div>
                            ))}
                          </div>
                        </div>
                      )}
                    </div>
                  )}

                  {/* Automatic Target Inspection Verdict */}
                  {inspection && (
                    <div
                      className={`border p-2.5 space-y-2 ${
                        inspection.supported
                          ? "border-border bg-app"
                          : "border-semantic-danger/50 bg-semantic-danger/10"
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="font-mono font-medium text-fg-primary truncate">
                          {inspection.file_name}
                        </span>
                        <Badge tone={targetKindTone(inspection.target_kind)}>
                          {inspection.target_kind_label}
                        </Badge>
                      </div>

                      <p
                        className={`text-2xs ${
                          inspection.supported ? "text-fg-secondary" : "text-semantic-danger"
                        }`}
                      >
                        {inspection.summary}
                      </p>

                      <div className="grid grid-cols-2 gap-x-2 gap-y-1 text-2xs font-mono border-t border-border pt-1.5">
                        <span className="text-fg-muted">Python</span>
                        <span className="text-fg-primary">
                          {inspection.detected_python_version ?? "runtime-determined"}
                        </span>
                        <span className="text-fg-muted">Arch</span>
                        <span className="uppercase text-fg-primary">{inspection.architecture}</span>
                        <span className="text-fg-muted">Mode</span>
                        <span className="text-fg-primary">{inspection.recommended_mode}</span>
                      </div>

                      {/* Capabilities Matrix */}
                      <div className="border-t border-border pt-1.5">
                        <div className="text-2xs uppercase tracking-wider text-fg-muted font-semibold mb-1">
                          Capabilities
                        </div>
                        <div className="grid grid-cols-2 gap-1.5 text-2xs">
                          {capabilityRows.map((row) => {
                            const supported = Boolean(inspection.capabilities[row.key]);
                            const reason =
                              inspection.capabilities.unavailable_reasons[row.key] ?? "";
                            return (
                              <div
                                key={row.key}
                                title={supported ? "Supported" : reason || "Unavailable for this target"}
                                className={`flex items-center gap-1.5 px-1.5 py-0.5 rounded-[3px] border ${
                                  supported
                                    ? "bg-accent/10 border-accent/25 text-fg-primary"
                                    : "bg-panel/40 border-border-subtle text-fg-muted"
                                }`}
                              >
                                <span
                                  className={`w-3.5 h-3.5 rounded-[3px] flex items-center justify-center shrink-0 ${
                                    supported
                                      ? "bg-accent text-[#04140d]"
                                      : "bg-panel border border-border text-fg-muted"
                                  }`}
                                >
                                  {supported ? (
                                    <Check className="w-2.5 h-2.5" strokeWidth={3.25} />
                                  ) : (
                                    <Minus className="w-2.5 h-2.5" strokeWidth={2.5} />
                                  )}
                                </span>
                                <span className="truncate">{row.label}</span>
                              </div>
                            );
                          })}
                        </div>
                      </div>
                    </div>
                  )}

                  {/* Launch Configuration Form */}
                  <div className="border border-border bg-app p-2.5 space-y-2.5">
                    <div className="flex items-center justify-between">
                      <span className="text-2xs uppercase tracking-wider text-fg-muted font-semibold">
                        Launch Configuration
                      </span>
                      {inspecting && (
                        <Badge tone="info">Detecting...</Badge>
                      )}
                    </div>

                    {/* Arguments */}
                    <div className="space-y-1">
                      <label className="text-2xs text-fg-secondary">Arguments (passed intact)</label>
                      <Input
                        value={argsText}
                        onChange={(e) => setArgsText(e.target.value)}
                        placeholder="--config prod.json"
                        className="w-full font-mono"
                      />
                    </div>

                    {/* Working Directory */}
                    <div className="space-y-1">
                      <label className="text-2xs text-fg-secondary">Working Directory</label>
                      <div className="flex items-center gap-1">
                        <Input
                          value={workingDir}
                          onChange={(e) => setWorkingDir(e.target.value)}
                          placeholder="Default: target parent folder"
                          className="flex-1 font-mono"
                        />
                        <Button size="xs" onClick={() => void handleBrowseCwd()} title="Browse folder">
                          <FolderOpen className="w-3 h-3" />
                        </Button>
                      </div>
                    </div>

                    {/* Python Interpreter (shown when applicable) */}
                    {(!inspection || inspection.requires_interpreter) && (
                      <div className="space-y-1">
                        <label className="text-2xs text-fg-secondary">Python Interpreter</label>
                        <Select
                          value={interpreter}
                          onChange={(e) => setInterpreter(e.target.value)}
                          className="w-full font-mono"
                        >
                          {runtimes.length === 0 && <option value="">Auto-detect runtime</option>}
                          {runtimes.map((r) => (
                            <option key={r.id} value={r.executable_path}>
                              Python {r.version} ({r.architecture}) — {r.discovery_source}
                            </option>
                          ))}
                        </Select>
                      </div>
                    )}

                    {/* Mode & Instrumentation */}
                    <div className="grid grid-cols-2 gap-1.5">
                      <div className="space-y-1">
                        <label className="text-2xs text-fg-secondary">Debug Mode</label>
                        <Select
                          value={debugMode}
                          onChange={(e) => setDebugMode(e.target.value as DebugMode)}
                          className="w-full"
                        >
                          <option value="auto">Auto</option>
                          <option value="full_dap">Full Python DAP</option>
                          <option value="launch_monitor">Launch & Monitor</option>
                        </Select>
                      </div>
                      <div className="space-y-1">
                        <label className="text-2xs text-fg-secondary">Instrumentation</label>
                        <Select
                          value={instrumentation}
                          onChange={(e) =>
                            setInstrumentation(
                              e.target.value as "basic" | "standard" | "detailed" | "deep"
                            )
                          }
                          className="w-full"
                        >
                          <option value="basic">Basic</option>
                          <option value="standard">Standard</option>
                          <option value="detailed">Detailed</option>
                          <option value="deep">Deep</option>
                        </Select>
                      </div>
                    </div>

                    {/* Breakpoints & Stop options (relevant for DAP) */}
                    {(!inspection || inspection.capabilities.breakpoints) && (
                      <div className="space-y-1.5">
                        <Input
                          value={breakpointsText}
                          onChange={(e) => setBreakpointsText(e.target.value)}
                          placeholder="Breakpoint lines (e.g. 12, 28)"
                          className="w-full font-mono"
                        />
                        <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-2xs">
                          <Checkbox
                            checked={stopOnEntry}
                            onChange={setStopOnEntry}
                            label="Stop on entry"
                          />
                          <Checkbox
                            checked={breakOnExceptions}
                            onChange={setBreakOnExceptions}
                            label="Break on exceptions"
                          />
                        </div>
                      </div>
                    )}

                    <Checkbox
                      checked={useExternalConsole}
                      onChange={setUseExternalConsole}
                      label="Run app in separate console window"
                      className="text-2xs"
                    />

                    {/* Environment Variables */}
                    <div className="space-y-1 border-t border-border pt-2">
                      <label className="text-2xs text-fg-secondary">Environment Variables</label>
                      {envPairs.map((pair, idx) => (
                        <div key={idx} className="flex items-center gap-1 font-mono text-2xs">
                          <span className="px-1.5 py-0.5 bg-panel border border-border truncate flex-1">
                            {pair.key}={pair.value}
                          </span>
                          <button
                            type="button"
                            onClick={() => setEnvPairs((prev) => prev.filter((_, i) => i !== idx))}
                            className="text-fg-muted hover:text-semantic-danger"
                          >
                            <Trash2 className="w-3 h-3" />
                          </button>
                        </div>
                      ))}
                      <div className="flex items-center gap-1">
                        <Input
                          value={newEnvKey}
                          onChange={(e) => setNewEnvKey(e.target.value)}
                          placeholder="KEY"
                          className="w-24 font-mono"
                        />
                        <Input
                          value={newEnvVal}
                          onChange={(e) => setNewEnvVal(e.target.value)}
                          placeholder="VALUE"
                          className="flex-1 font-mono"
                        />
                        <Button
                          size="xs"
                          onClick={() => {
                            if (!newEnvKey.trim()) return;
                            setEnvPairs((prev) => [
                              ...prev,
                              { key: newEnvKey.trim(), value: newEnvVal },
                            ]);
                            setNewEnvKey("");
                            setNewEnvVal("");
                          }}
                          title="Add environment variable"
                        >
                          <Plus className="w-3 h-3" />
                        </Button>
                      </div>
                    </div>

                    <Button
                      variant="primary"
                      className="w-full"
                      disabled={!canStartLaunch}
                      onClick={() => void startDebugLaunch()}
                    >
                      <Play className="w-3.5 h-3.5" /> Start Debug Session
                    </Button>
                  </div>
                </div>
              )}

              {/* TAB 2: ATTACH RUNNING PROCESSES */}
              {leftTab === "attach" && (
                <div className="flex-1 flex flex-col min-h-0 overflow-hidden">
                  <div className="p-2 bg-surface border-b border-border space-y-1.5 shrink-0">
                    <div className="flex items-center gap-1.5">
                      <Search className="w-3.5 h-3.5 text-fg-muted shrink-0" />
                      <Input
                        value={procSearch}
                        onChange={(e) => setProcSearch(e.target.value)}
                        placeholder="Filter PID, app, version, command..."
                        className="flex-1 h-6 text-2xs"
                      />
                      <Button
                        size="xs"
                        variant="ghost"
                        onClick={() => void refreshProcesses()}
                        disabled={loadingProcs}
                        title="Refresh running Python processes"
                      >
                        <RefreshCw className={`w-3 h-3 ${loadingProcs ? "animate-spin" : ""}`} />
                      </Button>
                    </div>
                    <Checkbox
                      checked={autoDetectProcesses}
                      onChange={setAutoDetectProcesses}
                      label="Auto-detect running Python processes"
                      className="text-2xs"
                    />
                  </div>

                  <div className="flex-1 overflow-auto divide-y divide-border-subtle">
                    {filteredProcesses.length === 0 ? (
                      <EmptyState
                        title="No running Python processes detected."
                        action={
                          <Button size="xs" onClick={() => void refreshProcesses()}>
                            Rescan
                          </Button>
                        }
                      />
                    ) : (
                      filteredProcesses.map((p) => {
                        const isSelected = selectedProcPid === p.pid;
                        const isAttachedHere = session?.pid === p.pid;
                        return (
                          <div
                            key={p.pid}
                            onClick={() => setSelectedProcPid(p.pid)}
                            className={`px-2.5 py-2 cursor-pointer space-y-1 text-xs ${
                              isSelected ? "bg-selected" : "hover:bg-hover"
                            }`}
                          >
                            <div className="flex items-center justify-between gap-2">
                              <div className="flex items-center gap-1.5 min-w-0">
                                <span className="font-mono text-accent-bright font-medium">
                                  {p.pid}
                                </span>
                                <span className="truncate font-medium text-fg-primary">
                                  {p.base_name}
                                </span>
                                <span className="text-2xs font-mono text-fg-muted">
                                  Py {p.python_version}
                                </span>
                              </div>
                              <div className="shrink-0">
                                {isAttachedHere ? (
                                  <Badge tone="accent">Attached</Badge>
                                ) : p.attachment_compatible ? (
                                  <Button
                                    size="xs"
                                    variant="primary"
                                    disabled={starting}
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      void handleAttachPid(p.pid);
                                    }}
                                  >
                                    <Link2 className="w-3 h-3" /> Attach
                                  </Button>
                                ) : (
                                  <Badge tone="neutral">No runtime</Badge>
                                )}
                              </div>
                            </div>
                            <div className="flex items-center justify-between gap-2 text-2xs">
                              <span className="text-fg-secondary truncate">{p.runtime_type}</span>
                              <span className="font-mono shrink-0 text-accent-bright">
                                {p.architecture} · {formatBytes(p.memory_bytes)}
                              </span>
                            </div>
                            <div
                              className="text-2xs font-mono text-fg-muted truncate"
                              title={p.executable_path}
                            >
                              {p.executable_path}
                            </div>
                          </div>
                        );
                      })
                    )}
                  </div>

                  {selectedProcess && (
                    <div className="p-2.5 bg-surface border-t border-border text-2xs space-y-1 shrink-0">
                      <div className="flex items-center justify-between">
                        <span className="font-mono text-fg-primary">
                          PID {selectedProcess.pid} · {selectedProcess.architecture} ·{" "}
                          {formatBytes(selectedProcess.memory_bytes)}
                        </span>
                        <Badge tone={selectedProcess.is_debuggable ? "accent" : "neutral"}>
                          {selectedProcess.is_debuggable ? "Debuggable" : "Not debuggable"}
                        </Badge>
                      </div>
                      <div
                        className="font-mono text-fg-secondary truncate"
                        title={selectedProcess.command_line ?? "Command line inaccessible"}
                      >
                        {selectedProcess.command_line ?? "Command line inaccessible"}
                      </div>
                    </div>
                  )}
                </div>
              )}

              {/* TAB 3: ACTIVE SESSION VARIABLES & CALL STACK */}
              {leftTab === "inspect" && (
                <div className="flex-1 flex flex-col min-h-0 bg-app overflow-hidden">
                  <div className="flex-1 flex flex-col min-h-0 overflow-hidden">
                    <PanelHeader title={`Variables (${variables.length})`} />
                    <div className="flex-1 overflow-auto font-mono text-xs">
                      {!session ? (
                        <EmptyState title="Start or attach a debug session to inspect variables." />
                      ) : !session.capabilities.locals_globals ? (
                        <EmptyState
                          title={
                            session.capabilities.unavailable_reasons.locals_globals ??
                            "Live variable inspection is unavailable for this runtime mode."
                          }
                        />
                      ) : variables.length === 0 ? (
                        <EmptyState title="Pause execution at a breakpoint to inspect locals & globals." />
                      ) : (
                        <table className="w-full border-collapse">
                          <thead className="bg-panel sticky top-0 text-2xs text-fg-secondary font-sans border-b border-border">
                            <tr>
                              <th className="text-left px-2 py-1">Name</th>
                              <th className="text-left px-2 py-1">Value</th>
                              <th className="text-left px-2 py-1">Type</th>
                            </tr>
                          </thead>
                          <tbody className="divide-y divide-border-subtle">
                            {variables.map((v, i) => (
                              <React.Fragment key={`${v.scope}-${v.name}-${i}`}>
                                <tr className="hover:bg-hover">
                                  <td className="px-2 py-1 text-fg-primary whitespace-nowrap">
                                    {v.expandable ? (
                                      <button
                                        onClick={() => void toggleExpand(v)}
                                        className="inline-flex items-center gap-1"
                                      >
                                        {expandedChildren[v.variables_reference] ? (
                                          <ChevronDown className="w-3 h-3" />
                                        ) : (
                                          <ChevronRight className="w-3 h-3" />
                                        )}
                                        {v.name}
                                      </button>
                                    ) : (
                                      <span className="pl-4">{v.name}</span>
                                    )}
                                  </td>
                                  <td
                                    className={`px-2 py-1 text-accent-bright truncate max-w-[140px] ${
                                      session.capabilities.variable_modification
                                        ? "cursor-pointer"
                                        : ""
                                    }`}
                                    title={
                                      session.capabilities.variable_modification
                                        ? "Click to modify variable value"
                                        : v.value
                                    }
                                    onClick={() => {
                                      if (!session.capabilities.variable_modification) return;
                                      setEditVar({
                                        ref: v.parent_variables_reference,
                                        name: v.name,
                                        value: v.value,
                                      });
                                    }}
                                  >
                                    {v.value}
                                  </td>
                                  <td className="px-2 py-1 text-fg-muted">{v.var_type}</td>
                                </tr>
                                {expandedChildren[v.variables_reference]?.map((child, ci) => (
                                  <tr key={`${v.name}-${ci}`} className="bg-surface/60 hover:bg-hover">
                                    <td className="px-2 py-0.5 pl-7 text-fg-secondary">
                                      {child.name}
                                    </td>
                                    <td
                                      className={`px-2 py-0.5 text-fg-primary truncate max-w-[140px] ${
                                        session.capabilities.variable_modification
                                          ? "cursor-pointer hover:text-accent-bright"
                                          : ""
                                      }`}
                                      title={
                                        session.capabilities.variable_modification
                                          ? "Click to modify value"
                                          : child.value
                                      }
                                      onClick={() => {
                                        if (!session.capabilities.variable_modification) return;
                                        setEditVar({
                                          ref: child.parent_variables_reference,
                                          name: child.name,
                                          value: child.value,
                                        });
                                      }}
                                    >
                                      {child.value}
                                    </td>
                                    <td className="px-2 py-0.5 text-fg-muted">{child.var_type}</td>
                                  </tr>
                                ))}
                              </React.Fragment>
                            ))}
                          </tbody>
                        </table>
                      )}
                    </div>
                    {editVar && (
                      <div className="p-2 bg-panel border-t border-border flex items-center gap-1.5">
                        <span className="text-2xs font-mono text-fg-secondary">
                          {editVar.name} =
                        </span>
                        <Input
                          value={editVar.value}
                          onChange={(e) => setEditVar({ ...editVar, value: e.target.value })}
                          className="flex-1 font-mono"
                        />
                        <Button size="xs" variant="primary" onClick={() => void applyEditVariable()}>
                          Set
                        </Button>
                        <Button size="xs" variant="ghost" onClick={() => setEditVar(null)}>
                          Cancel
                        </Button>
                      </div>
                    )}
                  </div>

                  <ResizeHandle
                    orientation="horizontal"
                    uiScale={prefs.uiScale}
                    onDelta={(dy) =>
                      setPanelSize(
                        "debuggerStackHeight",
                        prefs.panelSizes.debuggerStackHeight - dy
                      )
                    }
                    onReset={() =>
                      setPanelSize(
                        "debuggerStackHeight",
                        DEFAULT_PREFERENCES.panelSizes.debuggerStackHeight
                      )
                    }
                  />

                  <div
                    style={{ height: prefs.panelSizes.debuggerStackHeight }}
                    className="flex flex-col shrink-0 min-h-0"
                  >
                    <PanelHeader title={`Call Stack (${frames.length})`} />
                    <div className="flex-1 overflow-auto font-mono text-xs divide-y divide-border-subtle">
                      {frames.length === 0 ? (
                        <EmptyState
                          title={
                            session && !session.capabilities.call_stack
                              ? "Call stack requires Full Python DAP mode."
                              : "No active call frames."
                          }
                        />
                      ) : (
                        frames.map((fr) => (
                          <div
                            key={fr.id}
                            onClick={async () => {
                              setActiveFrameId(fr.id);
                              try {
                                setVariables(
                                  await backend.debugGetVariables(fr.id, session?.session_id)
                                );
                                if (fr.file) {
                                  setSourceCode(await backend.debugReadSource(fr.file));
                                  setSourceFile(fr.file);
                                  setMainView("source");
                                }
                              } catch {}
                            }}
                            className={`px-3 py-1.5 cursor-pointer flex items-center justify-between gap-2 ${
                              activeFrameId === fr.id ? "bg-selected" : "hover:bg-hover"
                            }`}
                          >
                            <span className="text-fg-primary truncate">{fr.name}</span>
                            <span className="text-fg-muted shrink-0">
                              {fr.module ?? "<file>"}:{fr.line}
                            </span>
                          </div>
                        ))
                      )}
                    </div>
                  </div>
                </div>
              )}
            </div>

            <ResizeHandle
              orientation="vertical"
              uiScale={prefs.uiScale}
              onDelta={(dx) =>
                setPanelSize("debuggerLeftWidth", prefs.panelSizes.debuggerLeftWidth + dx)
              }
              onReset={() =>
                setPanelSize("debuggerLeftWidth", DEFAULT_PREFERENCES.panelSizes.debuggerLeftWidth)
              }
            />
          </>
        )}

        {/* Right: Source Viewer / Runtime Inspector + Resizable Output / Eval / Exceptions */}
        <div className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden bg-app">
          <div className="flex-1 flex flex-col min-h-0">
            <PanelHeader
              title={
                mainView === "source"
                  ? frames[0]?.file ?? (sourceFile || targetPath || "Source Viewer")
                  : session
                  ? `Runtime Inspector — PID ${session.pid ?? "-"}`
                  : "Runtime Inspector"
              }
              right={
                <div className="flex items-center gap-1.5">
                  {frames[0] && mainView === "source" && (
                    <span className="inline-flex items-center gap-1 text-2xs font-mono text-accent-bright mr-1">
                      <Circle className="w-2.5 h-2.5 fill-accent text-accent" /> Line{" "}
                      {frames[0].line}
                    </span>
                  )}
                  <Button
                    size="xs"
                    variant={mainView === "source" ? "primary" : "ghost"}
                    onClick={() => setMainView("source")}
                  >
                    <FileCode2 className="w-3 h-3" /> Source
                  </Button>
                  <Button
                    size="xs"
                    variant={mainView === "runtime" ? "primary" : "ghost"}
                    onClick={() => setMainView("runtime")}
                  >
                    <Cpu className="w-3 h-3" /> Runtime Info
                  </Button>
                </div>
              }
            />

            {mainView === "source" ? (
              <div className="flex-1 min-h-0">
                <Editor
                  height="100%"
                  defaultLanguage="python"
                  beforeMount={ensureMonacoThemes}
                  theme={monacoThemeName(activeThemeId)}
                  value={
                    sourceCode ||
                    "# Drop a .py/.pyw script or supported Python .exe into PyHornet Studio,\n# or attach to any running Python process.\n"
                  }
                  options={{
                    readOnly: true,
                    minimap: { enabled: prefs.editor.minimap },
                    fontSize: prefs.editor.fontSize,
                    fontFamily: prefs.editor.fontFamily,
                    lineHeight: Math.round(prefs.editor.fontSize * prefs.editor.lineHeight),
                    wordWrap: prefs.editor.wordWrap,
                    lineNumbers: prefs.editor.lineNumbers,
                    scrollBeyondLastLine: false,
                    lineNumbersMinChars: 4,
                  }}
                />
              </div>
            ) : (
              <div className="flex-1 overflow-auto p-3 space-y-3 text-xs font-mono">
                {!session ? (
                  <EmptyState title="Start a debug session or attach to any running Python process to inspect live runtime state." />
                ) : (
                  <>
                    <div className="grid grid-cols-2 lg:grid-cols-3 gap-2 border border-border bg-surface p-2.5">
                      <div>
                        <div className="text-2xs font-sans text-fg-muted">Target</div>
                        <div className="text-fg-primary truncate" title={session.target_path}>
                          {session.target_path}
                        </div>
                      </div>
                      <div>
                        <div className="text-2xs font-sans text-fg-muted">PID / Status</div>
                        <div className="text-accent-bright">
                          {session.pid ?? "-"} · {session.status}
                          {session.exit_code !== null ? ` (exit ${session.exit_code})` : ""}
                        </div>
                      </div>
                      <div>
                        <div className="text-2xs font-sans text-fg-muted">Access</div>
                        <div className="text-accent-bright">
                          {session.authorization === "inaccessible"
                            ? "Restricted"
                            : "Ready"}
                        </div>
                      </div>
                      <div>
                        <div className="text-2xs font-sans text-fg-muted">Python / Runtime</div>
                        <div className="text-fg-primary">
                          {processDetail
                            ? `${processDetail.process.python_version} (${processDetail.process.runtime_type})`
                            : session.adapter_backend}
                        </div>
                      </div>
                      <div>
                        <div className="text-2xs font-sans text-fg-muted">Launch Arguments</div>
                        <div className="text-fg-primary truncate" title={session.launch_args.join(" ")}>
                          {session.launch_args.join(" ") || "(none)"}
                        </div>
                      </div>
                      <div>
                        <div className="text-2xs font-sans text-fg-muted">Working Directory</div>
                        <div className="text-fg-primary truncate">
                          {session.working_dir ?? "(inherited)"}
                        </div>
                      </div>
                    </div>

                    {caps && (
                      <div className="border border-border bg-surface p-2.5">
                        <div className="text-2xs font-sans uppercase tracking-wider text-fg-muted font-semibold mb-1.5">
                          Session Capabilities
                        </div>
                        <div className="grid grid-cols-3 gap-1.5 text-2xs">
                          {capabilityRows.map((row) => {
                            const ok = Boolean(caps[row.key]);
                            return (
                              <div
                                key={row.key}
                                title={
                                  ok
                                    ? "Supported"
                                    : caps.unavailable_reasons[row.key] ?? "Unavailable"
                                }
                                className={`flex items-center gap-1.5 px-1.5 py-0.5 rounded-[3px] border ${
                                  ok
                                    ? "bg-accent/10 border-accent/25 text-fg-primary"
                                    : "bg-panel/40 border-border-subtle text-fg-muted"
                                }`}
                              >
                                <span
                                  className={`w-3.5 h-3.5 rounded-[3px] flex items-center justify-center shrink-0 ${
                                    ok
                                      ? "bg-accent text-[#04140d]"
                                      : "bg-panel border border-border text-fg-muted"
                                  }`}
                                >
                                  {ok ? (
                                    <Check className="w-2.5 h-2.5" strokeWidth={3.25} />
                                  ) : (
                                    <Minus className="w-2.5 h-2.5" strokeWidth={2.5} />
                                  )}
                                </span>
                                <span>{row.label}</span>
                              </div>
                            );
                          })}
                        </div>
                      </div>
                    )}

                    {processDetail && (
                      <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
                        <div className="border border-border bg-surface overflow-hidden">
                          <PanelHeader title={`Loaded Modules (${processDetail.modules.length})`} />
                          <div className="max-h-56 overflow-auto divide-y divide-border-subtle bg-app">
                            {processDetail.modules.map((m, idx) => (
                              <div key={`${m.name}-${idx}`} className="px-2.5 py-1 flex gap-2 text-2xs">
                                <span className="text-fg-primary w-40 shrink-0 truncate">
                                  {m.name}
                                </span>
                                <span className="text-fg-muted truncate">{m.path}</span>
                              </div>
                            ))}
                          </div>
                        </div>
                        <div className="border border-border bg-surface overflow-hidden">
                          <PanelHeader title={`Threads (${processDetail.threads.length})`} />
                          <div className="max-h-56 overflow-auto divide-y divide-border-subtle bg-app">
                            {processDetail.threads.map((th) => (
                              <div
                                key={th.thread_id}
                                className="px-2.5 py-1 flex justify-between text-2xs"
                              >
                                <span className="text-accent-bright">TID {th.thread_id}</span>
                                <span className="text-fg-muted">Priority {th.base_priority}</span>
                              </div>
                            ))}
                          </div>
                        </div>
                      </div>
                    )}
                  </>
                )}
              </div>
            )}
          </div>

          {consoleOpen && (
            <>
              <ResizeHandle
                orientation="horizontal"
                uiScale={prefs.uiScale}
                onDelta={(dy) =>
                  setPanelSize(
                    "debuggerConsoleHeight",
                    prefs.panelSizes.debuggerConsoleHeight - dy
                  )
                }
                onReset={() =>
                  setPanelSize(
                    "debuggerConsoleHeight",
                    DEFAULT_PREFERENCES.panelSizes.debuggerConsoleHeight
                  )
                }
              />
              <div
                style={{ height: prefs.panelSizes.debuggerConsoleHeight }}
                className="flex flex-col shrink-0 min-h-0 bg-surface"
              >
                <DebugConsole
                  outputLines={outputLines}
                  exceptions={exceptions}
                  evalHistory={evalHistory}
                  evalEnabled={Boolean(session && session.capabilities.expression_eval)}
                  evalUnavailableReason={session?.capabilities.unavailable_reasons.expression_eval}
                  onEvaluate={runEvaluate}
                  onClearOutput={() => setOutputLines([])}
                  onClearEval={() => setEvalHistory([])}
                />
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
};
