import React, { useEffect, useMemo, useState } from "react";
import { RefreshCw, Search, ChevronDown, ChevronUp, Link2, ScanSearch, Zap, X } from "lucide-react";
import { backend, formatBytes } from "../lib/tauri";
import { DEFAULT_PREFERENCES, useWorkspace } from "../lib/workspace";
import type { ProcessDetail, ProcessInfo } from "../types";
import { Badge, Button, EmptyState, ErrorBanner, Input, PanelHeader } from "../components/ui/Primitives";
import { copyToClipboard, showElementContextMenu } from "../components/ui/ContextMenu";
import { ResizeHandle } from "../components/ui/SplitPane";

export const ProcessesPage: React.FC<{
  onAttachInDebugger?: (pid: number) => void;
  onInspectRuntime?: (pid: number) => void;
  onInjectProcess?: (pid: number) => void;
}> = ({ onAttachInDebugger, onInspectRuntime, onInjectProcess }) => {
  const { prefs, setPanelSize, updatePrefs } = useWorkspace();
  const [processes, setProcesses] = useState<ProcessInfo[]>([]);
  const [selectedPid, setSelectedPid] = useState<number | null>(null);
  const [detail, setDetail] = useState<ProcessDetail | null>(null);
  const [query, setQuery] = useState("");
  const [detailFilter, setDetailFilter] = useState("");
  const [detailTab, setDetailTab] = useState<"modules" | "threads" | "warnings">("modules");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const inspectorOpen = prefs.defaultVisiblePanels.processesInspector;
  const setInspectorOpen = (open: boolean) =>
    updatePrefs((p) => ({
      ...p,
      defaultVisiblePanels: { ...p.defaultVisiblePanels, processesInspector: open },
    }));

  const scan = async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await backend.scanProcesses();
      setProcesses(list);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void scan();
  }, []);

  const selectProcess = async (pid: number) => {
    setSelectedPid(pid);
    if (!inspectorOpen) setInspectorOpen(true);
    try {
      const d = await backend.getProcessDetail(pid);
      setDetail(d);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return processes;
    return processes.filter(
      (p) =>
        String(p.pid).includes(q) ||
        p.base_name.toLowerCase().includes(q) ||
        p.python_dll.toLowerCase().includes(q) ||
        p.executable_path.toLowerCase().includes(q)
    );
  }, [processes, query]);

  return (
    <div className="h-full flex flex-col overflow-hidden">
      <div className="h-9 px-3 flex items-center justify-between bg-surface border-b border-border shrink-0 gap-3">
        <div className="flex items-center gap-2 flex-1 max-w-md">
          <Search className="w-3.5 h-3.5 text-fg-muted" />
          <Input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Filter by PID, executable, or Python DLL..."
            className="w-full"
          />
        </div>
        <div className="flex items-center gap-2">
          <span className="text-2xs font-mono text-fg-secondary tabular-nums">
            {filtered.length} / {processes.length} processes
          </span>
          <Button size="xs" variant="ghost" onClick={() => setInspectorOpen(!inspectorOpen)}>
            {inspectorOpen ? <ChevronDown className="w-3 h-3" /> : <ChevronUp className="w-3 h-3" />} Inspector
          </Button>
          <Button size="xs" variant="primary" onClick={scan} disabled={loading}>
            <RefreshCw className={`w-3 h-3 ${loading ? "animate-spin" : ""}`} /> Scan
          </Button>
        </div>
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      <div className="flex-1 flex flex-col min-h-0 overflow-hidden">
        <div className="flex-1 overflow-auto min-h-0">
          {filtered.length === 0 ? (
            <EmptyState
              title="No matching Python processes."
              action={
                <Button size="xs" onClick={scan}>
                  Rescan Processes
                </Button>
              }
            />
          ) : (
            <table className="w-full text-xs border-collapse">
              <thead className="bg-panel sticky top-0 text-2xs text-fg-secondary border-b border-border">
                <tr>
                  <th className="text-left font-medium px-3 py-1.5">PID</th>
                  <th className="text-left font-medium px-3 py-1.5">Base</th>
                  <th className="text-left font-medium px-3 py-1.5">Python</th>
                  <th className="text-left font-medium px-3 py-1.5">Runtime Type</th>
                  <th className="text-left font-medium px-3 py-1.5">Authorization</th>
                  <th className="text-right font-medium px-3 py-1.5">Memory</th>
                  <th className="text-left font-medium px-3 py-1.5">Executable</th>
                  <th className="text-right font-medium px-3 py-1.5">Action</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-border-subtle font-mono tabular-nums">
                {filtered.map((p) => (
                  <tr
                    key={p.pid}
                    onClick={() => {
                      if (window.getSelection()?.toString()) return;
                      void selectProcess(p.pid);
                    }}
                    onContextMenu={(e) =>
                      showElementContextMenu(e, [
                        {
                          items: [
                            {
                              id: `proc-inject-${p.pid}`,
                              label: "Inject Code / Payloads",
                              icon: Zap,
                              disabled: !p.attachment_compatible || !onInjectProcess,
                              onSelect: () => onInjectProcess?.(p.pid),
                            },
                            {
                              id: `proc-inspect-rt-${p.pid}`,
                              label: "Open Runtime Inspector",
                              icon: ScanSearch,
                              disabled: !p.attachment_compatible || !onInspectRuntime,
                              onSelect: () => onInspectRuntime?.(p.pid),
                            },
                            {
                              id: `proc-attach-${p.pid}`,
                              label: "Attach Debugger",
                              icon: Link2,
                              disabled: !p.attachment_compatible || !onAttachInDebugger,
                              onSelect: () => onAttachInDebugger?.(p.pid),
                            },
                            {
                              id: `proc-detail-${p.pid}`,
                              label: "Inspect Modules & Threads",
                              onSelect: () => void selectProcess(p.pid),
                            },
                            {
                              id: `proc-refresh-${p.pid}`,
                              label: "Refresh Process List",
                              icon: RefreshCw,
                              onSelect: () => void scan(),
                            },
                          ],
                        },
                        {
                          items: [
                            {
                              id: `proc-copy-pid-${p.pid}`,
                              label: `Copy PID (${p.pid})`,
                              onSelect: () => void copyToClipboard(String(p.pid)),
                            },
                            {
                              id: `proc-copy-exe-${p.pid}`,
                              label: "Copy Executable Path",
                              onSelect: () => void copyToClipboard(p.executable_path),
                            },
                            ...(p.command_line
                              ? [
                                  {
                                    id: `proc-copy-cmd-${p.pid}`,
                                    label: "Copy Command Line",
                                    onSelect: () => void copyToClipboard(p.command_line!),
                                  },
                                ]
                              : []),
                          ],
                        },
                      ])
                    }
                    className={`cursor-pointer ${
                      selectedPid === p.pid ? "bg-selected" : "hover:bg-hover"
                    }`}
                  >
                    <td className="px-3 py-1 text-accent-bright">{p.pid}</td>
                    <td className="px-3 py-1 font-sans text-fg-primary">{p.base_name}</td>
                    <td className="px-3 py-1">
                      {p.python_version} <span className="text-fg-muted">({p.python_dll})</span>
                    </td>
                    <td className="px-3 py-1 font-sans text-fg-secondary">{p.runtime_type}</td>
                    <td className="px-3 py-1">
                      <Badge tone={p.attachment_compatible ? "accent" : "neutral"}>
                        {p.attachment_compatible ? "Ready" : "No runtime"}
                      </Badge>
                    </td>
                    <td className="px-3 py-1 text-right">{formatBytes(p.memory_bytes)}</td>
                    <td className="px-3 py-1 truncate max-w-[260px]" title={p.executable_path}>
                      {p.executable_path}
                    </td>
                    <td className="px-3 py-1 text-right">
                      <div className="inline-flex items-center gap-1">
                        {onInjectProcess && (
                          <Button
                            size="xs"
                            variant="default"
                            disabled={!p.attachment_compatible}
                            onClick={(e) => {
                              e.stopPropagation();
                              onInjectProcess(p.pid);
                            }}
                            title="Inject Python code or payloads"
                          >
                            <Zap className="w-3 h-3" /> Inject
                          </Button>
                        )}
                        {onInspectRuntime && (
                          <Button
                            size="xs"
                            variant="default"
                            disabled={!p.attachment_compatible}
                            onClick={(e) => {
                              e.stopPropagation();
                              onInspectRuntime(p.pid);
                            }}
                            title="Open Runtime Inspector for this process"
                          >
                            <ScanSearch className="w-3 h-3" /> Inspect
                          </Button>
                        )}
                        {onAttachInDebugger && (
                          <Button
                            size="xs"
                            variant={p.attachment_compatible ? "primary" : "ghost"}
                            disabled={!p.attachment_compatible}
                            onClick={(e) => {
                              e.stopPropagation();
                              onAttachInDebugger(p.pid);
                            }}
                            title={
                              p.attachment_compatible
                                ? "Attach debugger to this process"
                                : "No detectable Python runtime"
                            }
                          >
                            <Link2 className="w-3 h-3" /> Attach
                          </Button>
                        )}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>

        {inspectorOpen && (
          <>
            <ResizeHandle
              orientation="horizontal"
              uiScale={prefs.uiScale}
              onDelta={(dy) =>
                setPanelSize(
                  "processesInspectorHeight",
                  prefs.panelSizes.processesInspectorHeight - dy
                )
              }
              onReset={() =>
                setPanelSize(
                  "processesInspectorHeight",
                  DEFAULT_PREFERENCES.panelSizes.processesInspectorHeight
                )
              }
            />
            <div
              style={{ height: prefs.panelSizes.processesInspectorHeight }}
              className="flex flex-col bg-surface shrink-0 min-h-0"
            >
              <PanelHeader
                title={
                  detail
                    ? `Inspector — PID ${detail.process.pid} (${detail.process.base_name})`
                    : "Process Inspector"
                }
                right={
                  <div className="flex items-center gap-1">
                    {detail && detailTab !== "warnings" && (
                      <Input
                        value={detailFilter}
                        onChange={(e) => setDetailFilter(e.target.value)}
                        placeholder={`Filter ${detailTab}...`}
                        className="w-36 h-5 text-2xs mr-1"
                      />
                    )}
                    {(["modules", "threads", "warnings"] as const).map((t) => (
                      <Button
                        key={t}
                        size="xs"
                        variant={detailTab === t ? "primary" : "ghost"}
                        onClick={() => setDetailTab(t)}
                      >
                        {t}
                        {detail && t === "modules" ? ` (${detail.modules.length})` : ""}
                        {detail && t === "threads" ? ` (${detail.threads.length})` : ""}
                      </Button>
                    ))}
                    <button
                      onClick={() => setInspectorOpen(false)}
                      title="Close Inspector (reopen from toolbar)"
                      className="ml-1 p-0.5 text-fg-muted hover:text-fg-primary"
                    >
                      <X className="w-3.5 h-3.5" />
                    </button>
                  </div>
                }
              />
              {detail && (
                <div className="px-3 py-1 bg-panel border-b border-border text-2xs font-mono text-fg-secondary truncate">
                  <span className="text-fg-muted mr-2">CMD:</span>
                  {detail.process.command_line ?? "<inaccessible>"}
                </div>
              )}
              <div className="flex-1 overflow-auto bg-app font-mono text-xs">
                {!detail ? (
                  <EmptyState title="Select a process row to inspect loaded modules and threads." />
                ) : detailTab === "modules" ? (
                  <table className="w-full border-collapse">
                    <tbody className="divide-y divide-border-subtle">
                      {detail.modules
                        .filter((m) => {
                          const q = detailFilter.trim().toLowerCase();
                          return !q || m.name.toLowerCase().includes(q) || m.path.toLowerCase().includes(q);
                        })
                        .map((m, idx) => (
                        <tr key={`${m.name}-${idx}`} className="hover:bg-hover">
                          <td className="px-3 py-1 text-fg-primary w-56">{m.name}</td>
                          <td className="px-3 py-1 text-fg-secondary">{m.path}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                ) : detailTab === "threads" ? (
                  <table className="w-full border-collapse">
                    <thead className="bg-panel text-2xs text-fg-secondary font-sans">
                      <tr>
                        <th className="text-left px-3 py-1">Thread ID</th>
                        <th className="text-left px-3 py-1">Base Priority</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-border-subtle">
                      {detail.threads
                        .filter((th) => {
                          const q = detailFilter.trim().toLowerCase();
                          return !q || String(th.thread_id).includes(q) || String(th.base_priority).includes(q);
                        })
                        .map((th) => (
                        <tr key={th.thread_id}>
                          <td className="px-3 py-1 text-accent-bright">{th.thread_id}</td>
                          <td className="px-3 py-1">{th.base_priority}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                ) : (
                  <ul className="p-3 space-y-1.5 font-sans">
                    {detail.access_warnings.length === 0 ? (
                      <li className="text-fg-muted">No access warnings.</li>
                    ) : (
                      detail.access_warnings.map((w, i) => (
                        <li key={i} className="text-semantic-warn">
                          {w}
                        </li>
                      ))
                    )}
                  </ul>
                )}
              </div>
            </div>
          </>
        )}
      </div>
    </div>
  );
};
