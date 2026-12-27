import React, { useEffect, useMemo, useState } from "react";
import {
  RefreshCw,
  Play,
  FolderPlus,
  Search,
  Workflow,
  Zap,
  Bug,
  ScanSearch,
  Copy,
  X,
  Plus,
  ChevronDown,
  ChevronRight,
} from "lucide-react";
import { backend, formatBytes } from "../lib/tauri";
import { useWorkspace } from "../lib/workspace";
import type {
  NavPageId,
  ProcessInfo,
  ProjectRecord,
  PythonRuntimeInfo,
  RuntimeEvent,
  WorkflowExecutionRecord,
} from "../types";
import { Badge, Button, EmptyState, ErrorBanner, Input, PanelHeader } from "../components/ui/Primitives";
import { ResizeHandle } from "../components/ui/SplitPane";
import { copyToClipboard, showElementContextMenu } from "../components/ui/ContextMenu";

interface OverviewCache {
  processes: ProcessInfo[];
  runtimes: PythonRuntimeInfo[];
  projects: ProjectRecord[];
  runs: WorkflowExecutionRecord[];
  events: RuntimeEvent[];
}

interface OverviewLayout {
  showProcesses: boolean;
  showRuntimes: boolean;
  showProjects: boolean;
  showEvents: boolean;
  topRowPct: number;
  topLeftPct: number;
  bottomLeftPct: number;
}

const DEFAULT_LAYOUT: OverviewLayout = {
  showProcesses: true,
  showRuntimes: true,
  showProjects: true,
  showEvents: true,
  topRowPct: 52,
  topLeftPct: 58,
  bottomLeftPct: 50,
};

const LAYOUT_KEY = "pyhornet.overview.layout.v1";

function loadOverviewLayout(): OverviewLayout {
  try {
    const raw = localStorage.getItem(LAYOUT_KEY);
    if (!raw) return DEFAULT_LAYOUT;
    const parsed = JSON.parse(raw) as Partial<OverviewLayout>;
    return {
      showProcesses: parsed.showProcesses !== false,
      showRuntimes: parsed.showRuntimes !== false,
      showProjects: parsed.showProjects !== false,
      showEvents: parsed.showEvents !== false,
      topRowPct: Math.min(80, Math.max(20, Number(parsed.topRowPct) || 52)),
      topLeftPct: Math.min(80, Math.max(20, Number(parsed.topLeftPct) || 58)),
      bottomLeftPct: Math.min(80, Math.max(20, Number(parsed.bottomLeftPct) || 50)),
    };
  } catch {
    return DEFAULT_LAYOUT;
  }
}

// Module-level cache so returning to Overview renders instantly while refreshing in background.
let overviewCache: OverviewCache | null = null;

interface Props {
  onNavigate: (page: NavPageId) => void;
  onInspectRuntime?: (pid: number) => void;
  onAttachInDebugger?: (pid: number) => void;
  onInjectProcess?: (pid: number) => void;
}

export const OverviewPage: React.FC<Props> = ({
  onNavigate,
  onInspectRuntime,
  onAttachInDebugger,
  onInjectProcess,
}) => {
  const { prefs } = useWorkspace();
  const [processes, setProcesses] = useState<ProcessInfo[]>(() => overviewCache?.processes ?? []);
  const [runtimes, setRuntimes] = useState<PythonRuntimeInfo[]>(() => overviewCache?.runtimes ?? []);
  const [projects, setProjects] = useState<ProjectRecord[]>(() => overviewCache?.projects ?? []);
  const [runs, setRuns] = useState<WorkflowExecutionRecord[]>(() => overviewCache?.runs ?? []);
  const [events, setEvents] = useState<RuntimeEvent[]>(() => overviewCache?.events ?? []);
  const [procFilter, setProcFilter] = useState("");
  const [rtFilter, setRtFilter] = useState("");
  const [eventFilter, setEventFilter] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [layout, setLayout] = useState<OverviewLayout>(loadOverviewLayout);
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});

  useEffect(() => {
    try {
      localStorage.setItem(LAYOUT_KEY, JSON.stringify(layout));
    } catch {}
  }, [layout]);

  const toggleCollapse = (key: string) =>
    setCollapsed((prev) => ({ ...prev, [key]: !prev[key] }));

  const refresh = async (fresh = false) => {
    setLoading(true);
    setError(null);
    const [pRes, rRes, prRes, wrRes, evRes] = await Promise.allSettled([
      backend.scanProcesses(fresh),
      backend.discoverRuntimes(fresh),
      backend.listProjects(),
      backend.listWorkflowRuns(),
      backend.listEvents(40),
    ]);
    const next: OverviewCache = {
      processes: pRes.status === "fulfilled" ? pRes.value : processes,
      runtimes: rRes.status === "fulfilled" ? rRes.value : runtimes,
      projects: prRes.status === "fulfilled" ? prRes.value : projects,
      runs: wrRes.status === "fulfilled" ? wrRes.value.slice(0, 8) : runs,
      events: evRes.status === "fulfilled" ? evRes.value : events,
    };
    overviewCache = next;
    if (pRes.status === "fulfilled") setProcesses(next.processes);
    if (rRes.status === "fulfilled") setRuntimes(next.runtimes);
    if (prRes.status === "fulfilled") setProjects(next.projects);
    if (wrRes.status === "fulfilled") setRuns(next.runs);
    if (evRes.status === "fulfilled") setEvents(next.events);
    const firstErr = [pRes, rRes, prRes, wrRes, evRes].find((r) => r.status === "rejected");
    if (firstErr && firstErr.status === "rejected") {
      const e = firstErr.reason;
      setError(e instanceof Error ? e.message : String(e));
    }
    setLoading(false);
  };

  useEffect(() => {
    void refresh(false);
  }, []);

  const filteredProcesses = useMemo(() => {
    const q = procFilter.trim().toLowerCase();
    if (!q) return processes;
    return processes.filter(
      (p) =>
        String(p.pid).includes(q) ||
        p.base_name.toLowerCase().includes(q) ||
        p.python_version.toLowerCase().includes(q) ||
        p.executable_path.toLowerCase().includes(q)
    );
  }, [processes, procFilter]);

  const filteredRuntimes = useMemo(() => {
    const q = rtFilter.trim().toLowerCase();
    if (!q) return runtimes;
    return runtimes.filter(
      (rt) =>
        rt.version.toLowerCase().includes(q) ||
        rt.architecture.toLowerCase().includes(q) ||
        rt.executable_path.toLowerCase().includes(q)
    );
  }, [runtimes, rtFilter]);

  const filteredEvents = useMemo(() => {
    const q = eventFilter.trim().toLowerCase();
    if (!q) return events;
    return events.filter(
      (ev) =>
        ev.category.toLowerCase().includes(q) ||
        String(ev.pid).includes(q) ||
        ev.message.toLowerCase().includes(q)
    );
  }, [events, eventFilter]);

  const totalMem = useMemo(
    () => processes.reduce((acc, p) => acc + p.memory_bytes, 0),
    [processes]
  );

  const showTop = layout.showProcesses || layout.showRuntimes;
  const showBottom = layout.showProjects || layout.showEvents;

  const hiddenPanels: { key: keyof OverviewLayout; label: string }[] = [];
  if (!layout.showProcesses) hiddenPanels.push({ key: "showProcesses", label: "Processes" });
  if (!layout.showRuntimes) hiddenPanels.push({ key: "showRuntimes", label: "Runtimes" });
  if (!layout.showProjects) hiddenPanels.push({ key: "showProjects", label: "Projects & Runs" });
  if (!layout.showEvents) hiddenPanels.push({ key: "showEvents", label: "Events" });

  const openProcessMenu = (e: React.MouseEvent, p: ProcessInfo) =>
    showElementContextMenu(e, [
      {
        items: [
          {
            id: `ov-copy-pid-${p.pid}`,
            label: `Copy PID (${p.pid})`,
            icon: Copy,
            onSelect: () => void copyToClipboard(String(p.pid)),
          },
          {
            id: `ov-copy-name-${p.pid}`,
            label: "Copy Process Name",
            onSelect: () => void copyToClipboard(p.base_name),
          },
          {
            id: `ov-copy-exe-${p.pid}`,
            label: "Copy Executable Path",
            onSelect: () => void copyToClipboard(p.executable_path),
          },
          ...(p.command_line
            ? [
                {
                  id: `ov-copy-cmd-${p.pid}`,
                  label: "Copy Command Line",
                  onSelect: () => void copyToClipboard(p.command_line!),
                },
              ]
            : []),
        ],
      },
      {
        items: [
          {
            id: `ov-inject-${p.pid}`,
            label: "Inject Code / Payloads",
            icon: Zap,
            disabled: !p.attachment_compatible,
            onSelect: () =>
              onInjectProcess ? onInjectProcess(p.pid) : onNavigate("injection"),
          },
          {
            id: `ov-dbg-${p.pid}`,
            label: "Debug / Attach Process",
            icon: Bug,
            disabled: !p.attachment_compatible,
            onSelect: () =>
              onAttachInDebugger ? onAttachInDebugger(p.pid) : onNavigate("debugger"),
          },
          {
            id: `ov-rt-${p.pid}`,
            label: "Open Runtime Inspector",
            icon: ScanSearch,
            disabled: !p.attachment_compatible,
            onSelect: () =>
              onInspectRuntime ? onInspectRuntime(p.pid) : onNavigate("inspector"),
          },
          {
            id: `ov-refresh-${p.pid}`,
            label: "Refresh Processes",
            icon: RefreshCw,
            onSelect: () => void refresh(true),
          },
        ],
      },
    ]);

  const panelControls = (key: string, closeKey: keyof OverviewLayout) => (
    <div className="flex items-center gap-0.5 ml-1">
      <button
        onClick={() => toggleCollapse(key)}
        title={collapsed[key] ? "Expand panel" : "Collapse panel"}
        className="p-0.5 text-fg-muted hover:text-fg-primary"
      >
        {collapsed[key] ? <ChevronRight className="w-3 h-3" /> : <ChevronDown className="w-3 h-3" />}
      </button>
      <button
        onClick={() => setLayout((prev) => ({ ...prev, [closeKey]: false }))}
        title="Close panel (reopen from toolbar)"
        className="p-0.5 text-fg-muted hover:text-fg-primary"
      >
        <X className="w-3 h-3" />
      </button>
    </div>
  );

  return (
    <div className="h-full flex flex-col overflow-hidden">
      <div className="h-9 px-3 flex items-center justify-between bg-surface border-b border-border shrink-0 gap-2 overflow-x-auto">
        <div className="flex items-center gap-4 text-xs tabular-nums shrink-0">
          <span className="font-semibold text-fg-primary">Workspace</span>
          <span className="text-fg-secondary">
            Processes: <strong className="text-fg-primary font-mono">{processes.length}</strong>
          </span>
          <span className="text-fg-secondary">
            Runtimes: <strong className="text-fg-primary font-mono">{runtimes.length}</strong>
          </span>
          <span className="text-fg-secondary">
            Projects: <strong className="text-fg-primary font-mono">{projects.length}</strong>
          </span>
          <span className="text-fg-secondary">
            Python RSS: <strong className="text-fg-primary font-mono">{formatBytes(totalMem)}</strong>
          </span>
          {hiddenPanels.length > 0 && (
            <div className="flex items-center gap-1 pl-2 border-l border-border">
              {hiddenPanels.map((hp) => (
                <Button
                  key={hp.key}
                  size="xs"
                  variant="ghost"
                  onClick={() => setLayout((prev) => ({ ...prev, [hp.key]: true }))}
                  title={`Reopen ${hp.label}`}
                >
                  <Plus className="w-3 h-3" /> {hp.label}
                </Button>
              ))}
            </div>
          )}
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          <Button size="xs" onClick={() => onNavigate("debugger")}>
            <Play className="w-3 h-3" /> Debug
          </Button>
          <Button size="xs" onClick={() => onNavigate("projects")}>
            <FolderPlus className="w-3 h-3" /> Projects
          </Button>
          <Button size="xs" onClick={() => onNavigate("analyzer")}>
            <Search className="w-3 h-3" /> Analyze File
          </Button>
          <Button size="xs" onClick={() => onNavigate("workflows")}>
            <Workflow className="w-3 h-3" /> Workflows
          </Button>
          <Button size="xs" variant="primary" onClick={() => void refresh(true)} disabled={loading}>
            <RefreshCw className={`w-3 h-3 ${loading ? "animate-spin" : ""}`} /> Refresh
          </Button>
        </div>
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      {!showTop && !showBottom ? (
        <EmptyState
          title="All Overview panels are closed."
          action={
            <Button size="xs" variant="primary" onClick={() => setLayout(DEFAULT_LAYOUT)}>
              Restore All Panels
            </Button>
          }
        />
      ) : (
        <div className="flex-1 flex flex-col min-h-0 overflow-hidden">
          {showTop && (
            <div
              style={{
                height: showBottom ? `${layout.topRowPct}%` : "100%",
              }}
              className="flex min-h-0 overflow-hidden shrink-0"
            >
              {layout.showProcesses && (
                <section
                  style={{
                    width: layout.showRuntimes ? `${layout.topLeftPct}%` : "100%",
                  }}
                  className="flex flex-col min-w-0 min-h-0 bg-app shrink-0"
                >
                  <PanelHeader
                    title="Running Python Processes"
                    right={
                      <div className="flex items-center gap-1">
                        <Input
                          value={procFilter}
                          onChange={(e) => setProcFilter(e.target.value)}
                          placeholder="Filter..."
                          className="w-28 h-5 text-2xs"
                        />
                        <Button size="xs" variant="ghost" onClick={() => onNavigate("processes")}>
                          Open
                        </Button>
                        {panelControls("processes", "showProcesses")}
                      </div>
                    }
                  />
                  {!collapsed.processes && (
                    <div className="flex-1 overflow-auto">
                      {filteredProcesses.length === 0 ? (
                        <EmptyState
                          title={
                            processes.length === 0
                              ? "No accessible Python processes detected."
                              : "No matching processes."
                          }
                          action={
                            <Button size="xs" onClick={() => void refresh(true)}>
                              Scan Now
                            </Button>
                          }
                        />
                      ) : (
                        <table className="w-full text-xs border-collapse">
                          <thead className="bg-panel sticky top-0 text-2xs text-fg-secondary border-b border-border">
                            <tr>
                              <th className="text-left font-medium px-3 py-1.5">PID</th>
                              <th className="text-left font-medium px-3 py-1.5">Base</th>
                              <th className="text-left font-medium px-3 py-1.5">Version</th>
                              <th className="text-left font-medium px-3 py-1.5">Arch</th>
                              <th className="text-right font-medium px-3 py-1.5">Memory</th>
                              <th className="text-left font-medium px-3 py-1.5">Status</th>
                            </tr>
                          </thead>
                          <tbody className="divide-y divide-border-subtle font-mono tabular-nums">
                            {filteredProcesses.slice(0, 30).map((p) => (
                              <tr
                                key={p.pid}
                                onContextMenu={(e) => openProcessMenu(e, p)}
                                onDoubleClick={() =>
                                  p.attachment_compatible && onInspectRuntime?.(p.pid)
                                }
                                title="Right-click for Copy PID, Inject, Debug, Inspect"
                                className="hover:bg-hover cursor-context-menu"
                              >
                                <td className="px-3 py-1 text-accent-bright">{p.pid}</td>
                                <td className="px-3 py-1 font-sans text-fg-primary">{p.base_name}</td>
                                <td className="px-3 py-1">{p.python_version}</td>
                                <td className="px-3 py-1 uppercase">{p.architecture}</td>
                                <td className="px-3 py-1 text-right">{formatBytes(p.memory_bytes)}</td>
                                <td className="px-3 py-1">
                                  <Badge tone={p.attachment_compatible ? "accent" : "neutral"}>
                                    {p.attachment_compatible ? "Ready" : p.debug_status}
                                  </Badge>
                                </td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      )}
                    </div>
                  )}
                </section>
              )}

              {layout.showProcesses && layout.showRuntimes && (
                <ResizeHandle
                  orientation="vertical"
                  uiScale={prefs.uiScale}
                  onDelta={(dx) =>
                    setLayout((prev) => ({
                      ...prev,
                      topLeftPct: Math.min(80, Math.max(20, prev.topLeftPct + (dx / Math.max(600, window.innerWidth)) * 100)),
                    }))
                  }
                  onReset={() => setLayout((prev) => ({ ...prev, topLeftPct: DEFAULT_LAYOUT.topLeftPct }))}
                />
              )}

              {layout.showRuntimes && (
                <section className="flex-1 flex flex-col min-w-0 min-h-0 bg-app">
                  <PanelHeader
                    title="Python Installations"
                    right={
                      <div className="flex items-center gap-1">
                        <Input
                          value={rtFilter}
                          onChange={(e) => setRtFilter(e.target.value)}
                          placeholder="Filter..."
                          className="w-24 h-5 text-2xs"
                        />
                        <Button size="xs" variant="ghost" onClick={() => onNavigate("runtimes")}>
                          Manage
                        </Button>
                        {panelControls("runtimes", "showRuntimes")}
                      </div>
                    }
                  />
                  {!collapsed.runtimes && (
                    <div className="flex-1 overflow-auto">
                      {filteredRuntimes.length === 0 ? (
                        <EmptyState
                          title={
                            runtimes.length === 0
                              ? "No Python interpreters discovered yet."
                              : "No matching runtimes."
                          }
                        />
                      ) : (
                        <table className="w-full text-xs border-collapse">
                          <thead className="bg-panel sticky top-0 text-2xs text-fg-secondary border-b border-border">
                            <tr>
                              <th className="text-left font-medium px-3 py-1.5">Version</th>
                              <th className="text-left font-medium px-3 py-1.5">Arch</th>
                              <th className="text-left font-medium px-3 py-1.5">Executable</th>
                            </tr>
                          </thead>
                          <tbody className="divide-y divide-border-subtle font-mono">
                            {filteredRuntimes.map((rt) => (
                              <tr
                                key={rt.id}
                                onContextMenu={(e) =>
                                  showElementContextMenu(e, [
                                    {
                                      items: [
                                        {
                                          id: `ov-rt-copy-exe-${rt.id}`,
                                          label: "Copy Executable Path",
                                          icon: Copy,
                                          onSelect: () => void copyToClipboard(rt.executable_path),
                                        },
                                        {
                                          id: `ov-rt-copy-ver-${rt.id}`,
                                          label: `Copy Version (${rt.version})`,
                                          onSelect: () => void copyToClipboard(rt.version),
                                        },
                                        {
                                          id: `ov-rt-open-${rt.id}`,
                                          label: "Open Runtime Manager",
                                          onSelect: () => onNavigate("runtimes"),
                                        },
                                      ],
                                    },
                                  ])
                                }
                                className="hover:bg-hover cursor-context-menu"
                              >
                                <td className="px-3 py-1 text-accent-bright">{rt.version}</td>
                                <td className="px-3 py-1 uppercase">{rt.architecture}</td>
                                <td className="px-3 py-1 truncate max-w-[260px]" title={rt.executable_path}>
                                  {rt.executable_path}
                                </td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      )}
                    </div>
                  )}
                </section>
              )}
            </div>
          )}

          {showTop && showBottom && (
            <ResizeHandle
              orientation="horizontal"
              uiScale={prefs.uiScale}
              onDelta={(dy) =>
                setLayout((prev) => ({
                  ...prev,
                  topRowPct: Math.min(80, Math.max(20, prev.topRowPct + (dy / Math.max(400, window.innerHeight)) * 100)),
                }))
              }
              onReset={() => setLayout((prev) => ({ ...prev, topRowPct: DEFAULT_LAYOUT.topRowPct }))}
            />
          )}

          {showBottom && (
            <div className="flex-1 flex min-h-0 overflow-hidden">
              {layout.showProjects && (
                <section
                  style={{
                    width: layout.showEvents ? `${layout.bottomLeftPct}%` : "100%",
                  }}
                  className="flex flex-col min-w-0 min-h-0 bg-app shrink-0"
                >
                  <PanelHeader
                    title="Recent Projects & Workflow Runs"
                    right={
                      <div className="flex items-center gap-1">
                        <Button size="xs" variant="ghost" onClick={() => onNavigate("workflows")}>
                          Workflows
                        </Button>
                        {panelControls("projects", "showProjects")}
                      </div>
                    }
                  />
                  {!collapsed.projects && (
                    <div className="flex-1 grid grid-cols-2 divide-x divide-border min-h-0 overflow-hidden">
                      <div className="overflow-auto">
                        {projects.length === 0 ? (
                          <EmptyState
                            title="No registered projects."
                            action={
                              <Button size="xs" onClick={() => onNavigate("projects")}>
                                Register Project
                              </Button>
                            }
                          />
                        ) : (
                          <ul className="divide-y divide-border-subtle">
                            {projects.map((p) => (
                              <li
                                key={p.id}
                                onContextMenu={(e) =>
                                  showElementContextMenu(e, [
                                    {
                                      items: [
                                        {
                                          id: `ov-proj-copy-${p.id}`,
                                          label: "Copy Directory Path",
                                          icon: Copy,
                                          onSelect: () => void copyToClipboard(p.directory),
                                        },
                                        {
                                          id: `ov-proj-open-${p.id}`,
                                          label: "Open Projects",
                                          onSelect: () => onNavigate("projects"),
                                        },
                                      ],
                                    },
                                  ])
                                }
                                className="px-3 py-2 hover:bg-hover cursor-context-menu"
                              >
                                <div className="flex items-center justify-between">
                                  <span className="font-medium text-fg-primary">{p.name}</span>
                                  <Badge>{p.frameworks[0] ?? "standard"}</Badge>
                                </div>
                                <div className="text-2xs font-mono text-fg-muted truncate mt-0.5">
                                  {p.directory}
                                </div>
                              </li>
                            ))}
                          </ul>
                        )}
                      </div>
                      <div className="overflow-auto">
                        {runs.length === 0 ? (
                          <EmptyState title="No workflow executions recorded." />
                        ) : (
                          <ul className="divide-y divide-border-subtle">
                            {runs.map((r) => (
                              <li
                                key={r.run_id}
                                onContextMenu={(e) =>
                                  showElementContextMenu(e, [
                                    {
                                      items: [
                                        {
                                          id: `ov-wf-copy-${r.run_id}`,
                                          label: "Copy Workflow Name",
                                          icon: Copy,
                                          onSelect: () => void copyToClipboard(r.workflow_name),
                                        },
                                        {
                                          id: `ov-wf-open-${r.run_id}`,
                                          label: "Open Workflows",
                                          onSelect: () => onNavigate("workflows"),
                                        },
                                      ],
                                    },
                                  ])
                                }
                                className="px-3 py-2 hover:bg-hover flex items-center justify-between gap-2 cursor-context-menu"
                              >
                                <div className="min-w-0">
                                  <div className="text-xs text-fg-primary truncate">{r.workflow_name}</div>
                                  <div className="text-2xs font-mono text-fg-muted">
                                    {r.steps.length} step(s)
                                  </div>
                                </div>
                                <Badge tone={r.status === "succeeded" ? "accent" : "danger"}>
                                  {r.status}
                                </Badge>
                              </li>
                            ))}
                          </ul>
                        )}
                      </div>
                    </div>
                  )}
                </section>
              )}

              {layout.showProjects && layout.showEvents && (
                <ResizeHandle
                  orientation="vertical"
                  uiScale={prefs.uiScale}
                  onDelta={(dx) =>
                    setLayout((prev) => ({
                      ...prev,
                      bottomLeftPct: Math.min(80, Math.max(20, prev.bottomLeftPct + (dx / Math.max(600, window.innerWidth)) * 100)),
                    }))
                  }
                  onReset={() => setLayout((prev) => ({ ...prev, bottomLeftPct: DEFAULT_LAYOUT.bottomLeftPct }))}
                />
              )}

              {layout.showEvents && (
                <section className="flex-1 flex flex-col min-w-0 min-h-0 bg-app">
                  <PanelHeader
                    title="Recent Runtime Events"
                    right={
                      <div className="flex items-center gap-1">
                        <Input
                          value={eventFilter}
                          onChange={(e) => setEventFilter(e.target.value)}
                          placeholder="Filter..."
                          className="w-28 h-5 text-2xs"
                        />
                        <Button size="xs" variant="ghost" onClick={() => onNavigate("events")}>
                          Monitor
                        </Button>
                        {panelControls("events", "showEvents")}
                      </div>
                    }
                  />
                  {!collapsed.events && (
                    <div className="flex-1 overflow-auto">
                      {filteredEvents.length === 0 ? (
                        <EmptyState
                          title={
                            events.length === 0
                              ? "No runtime events logged."
                              : "No matching events."
                          }
                        />
                      ) : (
                        <table className="w-full text-xs border-collapse font-mono">
                          <thead className="bg-panel sticky top-0 text-2xs text-fg-secondary border-b border-border font-sans">
                            <tr>
                              <th className="text-left font-medium px-3 py-1.5">Category</th>
                              <th className="text-left font-medium px-3 py-1.5">PID</th>
                              <th className="text-left font-medium px-3 py-1.5">Message</th>
                            </tr>
                          </thead>
                          <tbody className="divide-y divide-border-subtle">
                            {filteredEvents.map((ev) => (
                              <tr
                                key={ev.id}
                                onContextMenu={(e) =>
                                  showElementContextMenu(e, [
                                    {
                                      items: [
                                        {
                                          id: `ov-ev-copy-msg-${ev.id}`,
                                          label: "Copy Message",
                                          icon: Copy,
                                          onSelect: () => void copyToClipboard(ev.message),
                                        },
                                        {
                                          id: `ov-ev-copy-pid-${ev.id}`,
                                          label: `Copy PID (${ev.pid})`,
                                          onSelect: () => void copyToClipboard(String(ev.pid)),
                                        },
                                        {
                                          id: `ov-ev-open-${ev.id}`,
                                          label: "Open Event Monitor",
                                          onSelect: () => onNavigate("events"),
                                        },
                                      ],
                                    },
                                  ])
                                }
                                className="hover:bg-hover cursor-context-menu"
                              >
                                <td className="px-3 py-1">
                                  <Badge>{ev.category}</Badge>
                                </td>
                                <td className="px-3 py-1">{ev.pid}</td>
                                <td className="px-3 py-1 truncate max-w-[320px]">{ev.message}</td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      )}
                    </div>
                  )}
                </section>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
};
