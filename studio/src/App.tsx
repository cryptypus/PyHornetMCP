import React, { Suspense, lazy, useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { listen } from "@tauri-apps/api/event";
import {
  LayoutGrid,
  Cpu,
  ScanSearch,
  FolderKanban,
  FileSearch,
  Bug,
  Zap,
  Flame,
  Workflow,
  TerminalSquare,
  Activity,
  ScrollText,
  Puzzle,
  Settings,
  Command,
  PanelLeft,
  PanelRight,
  PanelBottom,
  Minus,
  Square,
  X,
  Plus,
  Play,
  ShieldAlert,
  ShieldCheck,
} from "lucide-react";
import type { NavPageId, PythonRuntimeInfo, RuntimeEvent } from "./types";
import { backend, isTauriRuntime } from "./lib/tauri";
import { DEFAULT_PREFERENCES, useWorkspace } from "./lib/workspace";
import { THEMES } from "./lib/themes";
import { ResizeHandle } from "./components/ui/SplitPane";
import {
  GlobalContextMenu,
  copyToClipboard,
  showElementContextMenu,
} from "./components/ui/ContextMenu";
import { Button, Input, Select } from "./components/ui/Primitives";
const OverviewPage = lazy(() =>
  import("./pages/OverviewPage").then((m) => ({ default: m.OverviewPage }))
);
const ProcessesPage = lazy(() =>
  import("./pages/ProcessesPage").then((m) => ({ default: m.ProcessesPage }))
);
const RuntimeInspectorPage = lazy(() =>
  import("./pages/RuntimeInspectorPage").then((m) => ({ default: m.RuntimeInspectorPage }))
);
const ProjectsPage = lazy(() =>
  import("./pages/ProjectsPage").then((m) => ({ default: m.ProjectsPage }))
);
const FileAnalyzerPage = lazy(() =>
  import("./pages/FileAnalyzerPage").then((m) => ({ default: m.FileAnalyzerPage }))
);
const DebuggerPage = lazy(() =>
  import("./pages/DebuggerPage").then((m) => ({ default: m.DebuggerPage }))
);
const InjectionPage = lazy(() =>
  import("./pages/InjectionPage").then((m) => ({ default: m.InjectionPage }))
);
const ProfilerPage = lazy(() =>
  import("./pages/ProfilerPage").then((m) => ({ default: m.ProfilerPage }))
);
const WorkflowsPage = lazy(() =>
  import("./pages/WorkflowsPage").then((m) => ({ default: m.WorkflowsPage }))
);
const RuntimesPage = lazy(() =>
  import("./pages/RuntimesPage").then((m) => ({ default: m.RuntimesPage }))
);
const EventsPage = lazy(() =>
  import("./pages/EventsPage").then((m) => ({ default: m.EventsPage }))
);
const LogsAndScriptsPage = lazy(() =>
  import("./pages/LogsAndScriptsPage").then((m) => ({ default: m.LogsAndScriptsPage }))
);
const ExtensionsPage = lazy(() =>
  import("./pages/ExtensionsPage").then((m) => ({ default: m.ExtensionsPage }))
);
const SettingsPage = lazy(() =>
  import("./pages/SettingsPage").then((m) => ({ default: m.SettingsPage }))
);

interface NavItem {
  id: NavPageId;
  label: string;
  icon: React.ComponentType<{ className?: string }>;
}

const NAV_GROUPS: { label: string; items: NavItem[] }[] = [
  {
    label: "Workspace",
    items: [
      { id: "overview", label: "Overview", icon: LayoutGrid },
      { id: "projects", label: "Projects", icon: FolderKanban },
    ],
  },
  {
    label: "Inspect & Debug",
    items: [
      { id: "processes", label: "Processes", icon: Cpu },
      { id: "inspector", label: "Runtime Inspector", icon: ScanSearch },
      { id: "debugger", label: "Debugger", icon: Bug },
      { id: "injection", label: "Runtime Injection", icon: Zap },
    ],
  },
  {
    label: "Analyze",
    items: [
      { id: "analyzer", label: "File Analyzer", icon: FileSearch },
      { id: "profiler", label: "Profiler", icon: Flame },
      { id: "workflows", label: "Workflows", icon: Workflow },
      { id: "events", label: "Event Monitor", icon: Activity },
    ],
  },
  {
    label: "System",
    items: [
      { id: "runtimes", label: "Runtime Manager", icon: TerminalSquare },
      { id: "logs", label: "Logs & Scripts", icon: ScrollText },
      { id: "extensions", label: "Extensions", icon: Puzzle },
      { id: "settings", label: "Settings", icon: Settings },
    ],
  },
];

const NAV_ITEMS: NavItem[] = NAV_GROUPS.flatMap((g) => g.items);

export const App: React.FC = () => {
  const {
    prefs,
    activeTheme,
    previewTheme,
    setPreviewTheme,
    updatePrefs,
    setPanelSize,
    resetZoom,
    toggleSidebar,
    toggleBottomPanel,
  } = useWorkspace();

  const [activePage, setActivePage] = useState<NavPageId>(() => {
    const saved = localStorage.getItem("pyhornet.activePage") as NavPageId | null;
    return saved && NAV_ITEMS.some((i) => i.id === saved) ? saved : "overview";
  });
  const [openTabs, setOpenTabs] = useState<NavPageId[]>(["overview"]);
  const [closedTabs, setClosedTabs] = useState<NavPageId[]>([]);
  const [tabMenuOpen, setTabMenuOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteQuery, setPaletteQuery] = useState("");
  const [toastMsg, setToastMsg] = useState<string | null>(null);
  const [globalDragActive, setGlobalDragActive] = useState(false);
  const [droppedDebugTarget, setDroppedDebugTarget] = useState<{ path: string; nonce: number } | null>(null);
  const [attachDebugPid, setAttachDebugPid] = useState<{ pid: number; nonce: number } | null>(null);
  const [inspectRuntimePid, setInspectRuntimePid] = useState<{ pid: number; nonce: number } | null>(null);
  const [injectPidRequest, setInjectPidRequest] = useState<{ pid: number; nonce: number } | null>(null);
  const [elevated, setElevated] = useState(false);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    backend
      .isElevated()
      .then(setElevated)
      .catch(() => {});
  }, []);

  const handleElevate = async () => {
    try {
      await backend.relaunchElevated();
    } catch (e) {
      showToast(e instanceof Error ? e.message : String(e));
    }
  };

  const showToast = (msg: string) => {
    setToastMsg(msg);
  };

  useEffect(() => {
    if (!toastMsg) return;
    const t = window.setTimeout(() => setToastMsg(null), 1800);
    return () => window.clearTimeout(t);
  }, [toastMsg]);

  // Dockable Bottom Panel state (Terminal Runner / Recent Events)
  const [bottomTab, setBottomTab] = useState<"terminal" | "events">("terminal");
  const [termCode, setTermCode] = useState("import platform, sys; print(platform.python_version(), sys.executable)");
  const [termOutput, setTermOutput] = useState<string[]>([]);
  const [runtimes, setRuntimes] = useState<PythonRuntimeInfo[]>([]);
  const [termInterp, setTermInterp] = useState("");
  const [recentEvents, setRecentEvents] = useState<RuntimeEvent[]>([]);

  useEffect(() => {
    localStorage.setItem("pyhornet.activePage", activePage);
    setOpenTabs((prev) => (prev.includes(activePage) ? prev : [...prev, activePage]));
  }, [activePage]);

  // Global Studio drag-and-drop: dropping an executable or Python file anywhere in the Studio
  // window (outside File Analyzer, which handles its own static scan drops) inspects it in Debugger.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unlisten: (() => void) | null = null;

    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (!active) return;
        if (activePage === "analyzer") {
          setGlobalDragActive(false);
          return;
        }
        const payload = event.payload;
        if (payload.type === "enter" || payload.type === "over") {
          setGlobalDragActive(true);
        } else if (payload.type === "leave") {
          setGlobalDragActive(false);
        } else if (payload.type === "drop") {
          setGlobalDragActive(false);
          const dropped = payload.paths?.[0];
          if (dropped) {
            setDroppedDebugTarget({ path: dropped, nonce: Date.now() });
            setActivePage("debugger");
          }
        }
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [activePage]);

  // Fallback WM_DROPFILES event emitted by Rust when Studio runs elevated (Admin),
  // where Windows UIPI blocks standard WebView2 OLE drag-and-drop from Explorer.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unlisten: (() => void) | null = null;

    listen<string[]>("pyhornet://file-drop", (event) => {
      if (!active || activePage === "analyzer") return;
      const dropped = event.payload?.[0];
      if (dropped) {
        setDroppedDebugTarget({ path: dropped, nonce: Date.now() });
        setActivePage("debugger");
      }
    })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch(() => {});

    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [activePage]);

  useEffect(() => {
    if (!prefs.bottomPanelVisible) return;
    backend
      .discoverRuntimes()
      .then((list) => {
        setRuntimes(list);
        setTermInterp((cur) => (cur || list.length === 0 ? cur : list[0].executable_path));
      })
      .catch(() => {});
    backend
      .listEvents(40)
      .then(setRecentEvents)
      .catch(() => {});
  }, [prefs.bottomPanelVisible]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((v) => !v);
        setPaletteQuery("");
      } else if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "t") {
        e.preventDefault();
        setClosedTabs((prev) => {
          if (prev.length === 0) return prev;
          const [last, ...rest] = prev;
          setActivePage(last);
          setOpenTabs((tabs) => (tabs.includes(last) ? tabs : [...tabs, last]));
          return rest;
        });
      } else if ((e.ctrlKey || e.metaKey) && (e.key.toLowerCase() === "p" || e.key.toLowerCase() === "r")) {
        // Prevent browser Print / Page Reload popups in the desktop shell
        if (isTauriRuntime()) e.preventDefault();
      } else if (e.key === "Escape") {
        setPaletteOpen(false);
        setTabMenuOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const navigate = (page: NavPageId) => {
    setActivePage(page);
    setPaletteOpen(false);
  };

  const closeTab = (id: NavPageId) => {
    if (openTabs.length <= 1) return;
    const next = openTabs.filter((t) => t !== id);
    setOpenTabs(next);
    setClosedTabs((prev) => [id, ...prev.filter((t) => t !== id)].slice(0, 12));
    if (activePage === id) {
      setActivePage(next[next.length - 1]);
    }
  };

  const reopenClosedTab = () => {
    if (closedTabs.length === 0) return;
    const [last, ...rest] = closedTabs;
    setClosedTabs(rest);
    navigate(last);
  };

  const runQuickPython = async () => {
    if (!termCode.trim()) return;
    if (!termInterp) {
      setTermOutput((prev) => [...prev, "[error] No Python interpreter selected."]);
      return;
    }
    try {
      const res = await backend.runScript(null, termCode, termInterp);
      setTermOutput((prev) => [
        ...prev,
        `$ python -c "${termCode}" (${res.duration_ms} ms, exit ${res.exit_code})`,
        ...(res.stdout ? [res.stdout.trimEnd()] : []),
        ...(res.stderr ? [`[stderr] ${res.stderr.trimEnd()}`] : []),
      ]);
    } catch (e) {
      setTermOutput((prev) => [...prev, `[error] ${e instanceof Error ? e.message : String(e)}`]);
    }
  };

  const handleWindowAction = async (action: "min" | "max" | "close") => {
    if (!isTauriRuntime()) return;
    try {
      const win = getCurrentWindow();
      if (action === "min") await win.minimize();
      else if (action === "max") await win.toggleMaximize();
      else if (action === "close") await win.close();
    } catch {}
  };

  const renderPage = () => {
    switch (activePage) {
      case "overview":
        return (
          <OverviewPage
            onNavigate={navigate}
            onInspectRuntime={(pid) => {
              setInspectRuntimePid({ pid, nonce: Date.now() });
              setActivePage("inspector");
            }}
            onAttachInDebugger={(pid) => {
              setAttachDebugPid({ pid, nonce: Date.now() });
              setActivePage("debugger");
            }}
            onInjectProcess={(pid) => {
              setInjectPidRequest({ pid, nonce: Date.now() });
              setActivePage("injection");
            }}
          />
        );
      case "processes":
        return (
          <ProcessesPage
            onAttachInDebugger={(pid) => {
              setAttachDebugPid({ pid, nonce: Date.now() });
              setActivePage("debugger");
            }}
            onInspectRuntime={(pid) => {
              setInspectRuntimePid({ pid, nonce: Date.now() });
              setActivePage("inspector");
            }}
            onInjectProcess={(pid) => {
              setInjectPidRequest({ pid, nonce: Date.now() });
              setActivePage("injection");
            }}
          />
        );
      case "inspector":
        return <RuntimeInspectorPage initialPidRequest={inspectRuntimePid} />;
      case "projects":
        return <ProjectsPage />;
      case "analyzer":
        return <FileAnalyzerPage />;
      case "debugger":
        return (
          <DebuggerPage
            droppedTarget={droppedDebugTarget}
            attachPidRequest={attachDebugPid}
          />
        );
      case "injection":
        return <InjectionPage initialPidRequest={injectPidRequest} />;
      case "profiler":
        return <ProfilerPage />;
      case "workflows":
        return <WorkflowsPage />;
      case "runtimes":
        return <RuntimesPage />;
      case "events":
        return <EventsPage />;
      case "logs":
        return <LogsAndScriptsPage />;
      case "extensions":
        return <ExtensionsPage />;
      case "settings":
        return <SettingsPage />;
    }
  };

  const paletteMatches = NAV_ITEMS.filter((i) =>
    i.label.toLowerCase().includes(paletteQuery.trim().toLowerCase())
  );

  const sidebarNode = prefs.sidebarVisible ? (
    <nav
      style={{ width: prefs.panelSizes.sidebarWidth }}
      className="bg-sidebar flex flex-col py-2 shrink-0 overflow-y-auto select-none space-y-2.5"
    >
      {NAV_GROUPS.map((group) => (
        <div key={group.label} className="space-y-0.5">
          <div className="px-3 pb-0.5 text-[10px] font-semibold uppercase tracking-wider text-fg-muted">
            {group.label}
          </div>
          {group.items.map((item) => {
            const Icon = item.icon;
            const active = activePage === item.id;
            return (
              <button
                key={item.id}
                onClick={() => navigate(item.id)}
                onContextMenu={(e) =>
                  showElementContextMenu(e, [
                    {
                      items: [
                        {
                          id: `nav-open-${item.id}`,
                          label: `Open ${item.label}`,
                          icon: Icon,
                          onSelect: () => navigate(item.id),
                        },
                        {
                          id: `nav-copy-${item.id}`,
                          label: "Copy View Name",
                          onSelect: async () => {
                            if (await copyToClipboard(item.label)) {
                              showToast(`Copied ${item.label}`);
                            }
                          },
                        },
                      ],
                    },
                  ])
                }
                className={`h-7 px-3 mx-1.5 w-[calc(100%-12px)] rounded-xs flex items-center gap-2 text-xs transition-colors ${
                  active
                    ? "bg-selected text-fg-primary border-l-2 border-accent font-medium"
                    : "text-fg-secondary hover:bg-hover hover:text-fg-primary"
                }`}
              >
                <Icon className={`w-3.5 h-3.5 shrink-0 ${active ? "text-accent-bright" : "text-fg-muted"}`} />
                <span className="truncate">{item.label}</span>
              </button>
            );
          })}
        </div>
      ))}
    </nav>
  ) : null;

  const sidebarSplitter = prefs.sidebarVisible ? (
    <ResizeHandle
      orientation="vertical"
      uiScale={prefs.uiScale}
      onDelta={(dx) => {
        const delta = prefs.sidebarPosition === "left" ? dx : -dx;
        setPanelSize("sidebarWidth", prefs.panelSizes.sidebarWidth + delta);
      }}
      onReset={() => setPanelSize("sidebarWidth", DEFAULT_PREFERENCES.panelSizes.sidebarWidth)}
    />
  ) : null;

  const scalePct = Math.round(prefs.uiScale * 100);

  return (
    <div
      style={{
        zoom: prefs.uiScale,
        width: `${100 / prefs.uiScale}vw`,
        height: `${100 / prefs.uiScale}vh`,
      }}
      onDragOver={(e) => {
        if (activePage === "analyzer") return;
        e.preventDefault();
        setGlobalDragActive(true);
      }}
      onDragLeave={(e) => {
        if (e.currentTarget === e.target) setGlobalDragActive(false);
      }}
      onDrop={(e) => {
        if (activePage === "analyzer") return;
        e.preventDefault();
        setGlobalDragActive(false);
        if (isTauriRuntime()) return;
        const f = e.dataTransfer.files[0];
        if (f) {
          const p = (f as File & { path?: string }).path ?? f.name;
          setDroppedDebugTarget({ path: p, nonce: Date.now() });
          setActivePage("debugger");
        }
      }}
      className="flex flex-col bg-app text-fg-primary overflow-hidden relative"
    >
      {globalDragActive && (
        <div className="absolute inset-0 z-40 bg-app/85 flex items-center justify-center pointer-events-none">
          <div className="border-2 border-dashed border-accent bg-surface px-10 py-7 text-center shadow-2xl">
            <p className="text-sm font-medium text-accent-bright">
              Drop executable or Python file to inspect & debug
            </p>
            <p className="text-2xs font-mono text-fg-muted mt-1">
              .exe · .py · .pyw
            </p>
          </div>
        </div>
      )}
      {/* Single Unified Frameless Title Bar (VS Code style, eliminates double title bar) */}
      <header
        data-tauri-drag-region
        onDoubleClick={() => void handleWindowAction("max")}
        className="h-9 pl-3 flex items-center justify-between bg-sidebar border-b border-border shrink-0 select-none"
      >
        <div data-tauri-drag-region className="flex items-center gap-2 min-w-0">
          <svg viewBox="0 0 256 256" className="w-4 h-4 shrink-0 pointer-events-none" aria-hidden="true">
            <polygon points="128,12 228,70 228,186 128,244 28,186 28,70" fill="#14161a" stroke="#39414d" strokeWidth="14" />
            <polygon points="122,94 46,66 64,116 116,120" fill="#f59e0b" />
            <polygon points="134,94 210,66 192,116 140,120" fill="#f59e0b" />
            <polygon points="104,76 128,54 152,76 142,96 114,96" fill="#fbbf24" />
            <polygon points="102,138 154,138 148,156 108,156" fill="#f59e0b" />
            <polygon points="116,184 140,184 134,198 122,198" fill="#f59e0b" />
            <polygon points="122,202 134,202 128,228" fill="#fbbf24" />
          </svg>
          <span data-tauri-drag-region className="font-semibold text-xs tracking-wide text-fg-primary truncate">
            PyHornet Studio
          </span>
          <span data-tauri-drag-region className="text-2xs font-mono text-fg-muted hidden sm:inline">
            v0.2.0
          </span>
          {elevated && (
            <span
              data-tauri-drag-region
              title="Running with Administrator privileges"
              className="inline-flex items-center gap-1 px-1.5 py-0.5 text-2xs font-mono font-semibold text-semantic-warn bg-semantic-warn/15 border border-semantic-warn/40 rounded-xs leading-none"
            >
              <ShieldCheck className="w-3 h-3" />
              [ELEVATED]
            </span>
          )}
        </div>

        <button
          onClick={() => setPaletteOpen(true)}
          className="h-6 px-2.5 w-64 md:w-72 bg-app border border-border hover:border-border-strong rounded-sm flex items-center justify-between text-2xs text-fg-muted"
        >
          <span className="inline-flex items-center gap-1.5">
            <Command className="w-3 h-3" /> Search everywhere...
          </span>
          <span className="font-mono">Ctrl+K</span>
        </button>

        <div className="flex items-center h-full">
          {/* Workspace layout & zoom controls */}
          <div className="flex items-center gap-1 pr-2">
            {isTauriRuntime() && !elevated && (
              <button
                onClick={() => void handleElevate()}
                title="Restart PyHornet Studio as Administrator"
                className="h-6 px-2 inline-flex items-center gap-1 text-2xs font-medium border border-border rounded-xs bg-panel text-fg-secondary hover:text-semantic-warn hover:border-semantic-warn/50 hover:bg-hover"
              >
                <ShieldAlert className="w-3 h-3" />
                Elevate
              </button>
            )}
            <button
              onClick={toggleSidebar}
              title={`Toggle Sidebar (Ctrl+B)`}
              className={`h-6 w-6 flex items-center justify-center rounded-xs border ${
                prefs.sidebarVisible
                  ? "border-border bg-panel text-fg-primary"
                  : "border-transparent text-fg-muted hover:bg-hover"
              }`}
            >
              {prefs.sidebarPosition === "left" ? (
                <PanelLeft className="w-3.5 h-3.5" />
              ) : (
                <PanelRight className="w-3.5 h-3.5" />
              )}
            </button>
            <button
              onClick={toggleBottomPanel}
              title="Toggle Bottom Panel (Ctrl+J)"
              className={`h-6 w-6 flex items-center justify-center rounded-xs border ${
                prefs.bottomPanelVisible
                  ? "border-border bg-panel text-fg-primary"
                  : "border-transparent text-fg-muted hover:bg-hover"
              }`}
            >
              <PanelBottom className="w-3.5 h-3.5" />
            </button>
            {scalePct !== 100 && (
              <button
                onClick={resetZoom}
                title="Reset UI scale (Ctrl+0)"
                className="h-6 px-1.5 text-2xs font-mono border border-border rounded-xs bg-panel text-accent-bright hover:bg-hover"
              >
                {scalePct}%
              </button>
            )}
          </div>

          {/* Native Windows caption buttons when running frameless in Tauri */}
          {isTauriRuntime() && (
            <div className="flex items-center h-full border-l border-border">
              <button
                onClick={() => void handleWindowAction("min")}
                title="Minimize"
                className="h-full w-11 flex items-center justify-center text-fg-secondary hover:bg-hover hover:text-fg-primary"
              >
                <Minus className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => void handleWindowAction("max")}
                title="Maximize / Restore"
                className="h-full w-11 flex items-center justify-center text-fg-secondary hover:bg-hover hover:text-fg-primary"
              >
                <Square className="w-3 h-3" />
              </button>
              <button
                onClick={() => void handleWindowAction("close")}
                title="Close"
                className="h-full w-11 flex items-center justify-center text-fg-secondary hover:bg-semantic-danger hover:text-white"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          )}
        </div>
      </header>

      {/* Theme Preview Banner */}
      {previewTheme && (
        <div className="h-8 px-3 bg-selected border-b border-accent flex items-center justify-between text-xs shrink-0">
          <span className="text-fg-primary">
            Previewing theme: <strong className="font-mono text-accent-bright">{THEMES[previewTheme].name}</strong>
          </span>
          <div className="flex items-center gap-1.5">
            <Button
              size="xs"
              variant="primary"
              onClick={() => {
                updatePrefs((p) => ({ ...p, theme: previewTheme }));
                setPreviewTheme(null);
              }}
            >
              Apply Theme
            </Button>
            <Button size="xs" onClick={() => setPreviewTheme(null)}>
              Cancel
            </Button>
          </div>
        </div>
      )}

      {/* Main Workspace Body */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        {prefs.sidebarPosition === "left" && (
          <>
            {sidebarNode}
            {sidebarSplitter}
          </>
        )}

        {/* Center Tabs + Active Page + Dockable Bottom Panel */}
        <div className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden">
          <div className="h-7 bg-sidebar border-b border-border flex items-center shrink-0 relative">
            <div className="flex-1 flex items-center h-full overflow-x-auto min-w-0">
              {openTabs.map((tabId, tabIdx) => {
                const meta = NAV_ITEMS.find((i) => i.id === tabId)!;
                const isCurrent = tabId === activePage;
                return (
                  <div
                    key={tabId}
                    onClick={() => setActivePage(tabId)}
                    onContextMenu={(e) =>
                      showElementContextMenu(e, [
                        {
                          items: [
                            {
                              id: `tab-close-${tabId}`,
                              label: "Close Tab",
                              disabled: openTabs.length <= 1,
                              onSelect: () => closeTab(tabId),
                            },
                            {
                              id: `tab-close-others-${tabId}`,
                              label: "Close Other Tabs",
                              disabled: openTabs.length <= 1,
                              onSelect: () => {
                                setClosedTabs((prev) => [
                                  ...openTabs.filter((t) => t !== tabId),
                                  ...prev,
                                ].slice(0, 12));
                                setOpenTabs([tabId]);
                                setActivePage(tabId);
                              },
                            },
                            {
                              id: `tab-close-right-${tabId}`,
                              label: "Close Tabs to the Right",
                              disabled: tabIdx >= openTabs.length - 1,
                              onSelect: () => {
                                const kept = openTabs.slice(0, tabIdx + 1);
                                const removed = openTabs.slice(tabIdx + 1);
                                setClosedTabs((prev) => [...removed, ...prev].slice(0, 12));
                                setOpenTabs(kept);
                                if (!kept.includes(activePage)) setActivePage(tabId);
                              },
                            },
                            {
                              id: `tab-reopen-${tabId}`,
                              label: "Reopen Closed Tab",
                              shortcut: "Ctrl+Shift+T",
                              disabled: closedTabs.length === 0,
                              onSelect: reopenClosedTab,
                            },
                            {
                              id: `tab-copy-${tabId}`,
                              label: "Copy Tab Name",
                              onSelect: async () => {
                                if (await copyToClipboard(meta.label)) {
                                  showToast(`Copied ${meta.label}`);
                                }
                              },
                            },
                          ],
                        },
                      ])
                    }
                    className={`h-full px-3 flex items-center gap-2 text-2xs border-r border-border cursor-pointer select-none shrink-0 ${
                      isCurrent
                        ? "bg-app text-fg-primary border-t-2 border-t-accent"
                        : "bg-sidebar text-fg-secondary hover:bg-hover"
                    }`}
                  >
                    <span>{meta.label}</span>
                    {openTabs.length > 1 && (
                      <button
                        onClick={(e) => {
                          e.stopPropagation();
                          closeTab(tabId);
                        }}
                        title="Close tab"
                        className="text-fg-muted hover:text-fg-primary"
                      >
                        <X className="w-3 h-3" />
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
            <button
              onClick={() => setTabMenuOpen((v) => !v)}
              title="Open or reopen tab (Ctrl+Shift+T)"
              className="h-full px-2 flex items-center justify-center text-fg-muted hover:text-fg-primary hover:bg-hover border-l border-border shrink-0"
            >
              <Plus className="w-3.5 h-3.5" />
            </button>
            {tabMenuOpen && (
              <div
                onMouseLeave={() => setTabMenuOpen(false)}
                className="fixed right-3 top-16 z-50 w-56 max-h-80 overflow-y-auto bg-elevated border border-border-strong shadow-2xl rounded-sm py-1 text-xs"
              >
                {closedTabs.length > 0 && (
                  <>
                    <div className="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-fg-muted">
                      Recently Closed
                    </div>
                    {closedTabs.map((id) => {
                      const meta = NAV_ITEMS.find((i) => i.id === id);
                      if (!meta) return null;
                      return (
                        <button
                          key={`closed-${id}`}
                          onClick={() => {
                            setClosedTabs((prev) => prev.filter((x) => x !== id));
                            navigate(id);
                            setTabMenuOpen(false);
                          }}
                          className="w-full px-2.5 py-1.5 flex items-center gap-2 text-left text-accent-bright hover:bg-selected"
                        >
                          <meta.icon className="w-3.5 h-3.5" />
                          <span className="truncate">{meta.label}</span>
                        </button>
                      );
                    })}
                    <div className="my-1 border-t border-border" />
                  </>
                )}
                <div className="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-fg-muted">
                  Open View
                </div>
                {NAV_ITEMS.filter((i) => !openTabs.includes(i.id)).map((meta) => (
                  <button
                    key={`open-${meta.id}`}
                    onClick={() => {
                      navigate(meta.id);
                      setTabMenuOpen(false);
                    }}
                    className="w-full px-2.5 py-1.5 flex items-center gap-2 text-left text-fg-primary hover:bg-selected"
                  >
                    <meta.icon className="w-3.5 h-3.5 text-fg-secondary" />
                    <span className="truncate">{meta.label}</span>
                  </button>
                ))}
                {NAV_ITEMS.every((i) => openTabs.includes(i.id)) && (
                  <div className="px-2.5 py-1.5 text-fg-muted">All views are open.</div>
                )}
              </div>
            )}
          </div>

          <div className="flex-1 min-h-0 overflow-hidden">
            <Suspense
              fallback={
                <div className="h-full flex items-center justify-center text-xs text-fg-muted bg-app">
                  Loading view...
                </div>
              }
            >
              {renderPage()}
            </Suspense>
          </div>

          {prefs.bottomPanelVisible && (
            <>
              <ResizeHandle
                orientation="horizontal"
                uiScale={prefs.uiScale}
                onDelta={(dy) =>
                  setPanelSize("bottomPanelHeight", prefs.panelSizes.bottomPanelHeight - dy)
                }
                onReset={() =>
                  setPanelSize("bottomPanelHeight", DEFAULT_PREFERENCES.panelSizes.bottomPanelHeight)
                }
              />
              <section
                style={{ height: prefs.panelSizes.bottomPanelHeight }}
                className="flex flex-col bg-surface shrink-0 overflow-hidden"
              >
                <div className="h-7 px-2.5 bg-sidebar border-b border-border flex items-center justify-between shrink-0">
                  <div className="flex items-center gap-1">
                    <Button
                      size="xs"
                      variant={bottomTab === "terminal" ? "primary" : "ghost"}
                      onClick={() => setBottomTab("terminal")}
                    >
                      Python Console
                    </Button>
                    <Button
                      size="xs"
                      variant={bottomTab === "events" ? "primary" : "ghost"}
                      onClick={() => setBottomTab("events")}
                    >
                      Events ({recentEvents.length})
                    </Button>
                  </div>
                  <button
                    onClick={toggleBottomPanel}
                    title="Hide Panel (Ctrl+J)"
                    className="text-fg-muted hover:text-fg-primary"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>

                {bottomTab === "terminal" ? (
                  <div className="flex-1 flex flex-col min-h-0 bg-app">
                    <div className="flex-1 overflow-auto p-2 font-mono text-xs space-y-0.5">
                      {termOutput.length === 0 ? (
                        <div className="text-fg-muted">
                          Run quick Python snippets against any discovered interpreter.
                        </div>
                      ) : (
                        termOutput.map((line, i) => (
                          <div key={i} className="whitespace-pre-wrap text-fg-primary">
                            {line}
                          </div>
                        ))
                      )}
                    </div>
                    <div className="p-1.5 border-t border-border bg-surface flex items-center gap-1.5">
                      <Select
                        value={termInterp}
                        onChange={(e) => setTermInterp(e.target.value)}
                        className="w-40 font-mono"
                      >
                        {runtimes.length === 0 && <option value="">No runtime</option>}
                        {runtimes.map((r) => (
                          <option key={r.id} value={r.executable_path}>
                            Python {r.version}
                          </option>
                        ))}
                      </Select>
                      <Input
                        value={termCode}
                        onChange={(e) => setTermCode(e.target.value)}
                        onKeyDown={(e) => e.key === "Enter" && void runQuickPython()}
                        placeholder="Python snippet..."
                        className="flex-1 font-mono"
                      />
                      <Button size="xs" variant="primary" onClick={() => void runQuickPython()}>
                        <Play className="w-3 h-3" /> Run
                      </Button>
                    </div>
                  </div>
                ) : (
                  <div className="flex-1 overflow-auto bg-app font-mono text-xs divide-y divide-border-subtle">
                    {recentEvents.length === 0 ? (
                      <div className="p-3 text-fg-muted font-sans">No runtime events recorded yet.</div>
                    ) : (
                      recentEvents.map((ev) => (
                        <div key={ev.id} className="px-3 py-1 flex items-center gap-3">
                          <span className="text-fg-muted">{ev.timestamp.slice(11, 19)}</span>
                          <span className="text-accent-bright">{ev.category}</span>
                          <span className="truncate text-fg-primary">{ev.message}</span>
                        </div>
                      ))
                    )}
                  </div>
                )}
              </section>
            </>
          )}
        </div>

        {prefs.sidebarPosition === "right" && (
          <>
            {sidebarSplitter}
            {sidebarNode}
          </>
        )}
      </div>

      {/* Compact Status Bar */}
      <footer className="h-6 px-3 bg-sidebar border-t border-border flex items-center justify-between text-2xs font-mono text-fg-muted shrink-0 select-none">
        <span>PyHornet — {activeTheme.name}</span>
        <div className="flex items-center gap-3">
          {toastMsg && <span className="text-accent-bright">{toastMsg}</span>}
          <span>Scale {scalePct}%</span>
          <span>Sidebar: {prefs.sidebarVisible ? prefs.sidebarPosition : "hidden"}</span>
          <span>{isTauriRuntime() ? "Native Core" : "Web Preview"}</span>
        </div>
      </footer>

      <GlobalContextMenu
        onOpenPalette={() => {
          setPaletteOpen(true);
          setPaletteQuery("");
        }}
        onToast={showToast}
      />

      {/* Command Palette Modal */}
      {paletteOpen && (
        <div
          onClick={() => setPaletteOpen(false)}
          className="fixed inset-0 bg-black/55 z-50 flex items-start justify-center pt-16"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-[460px] bg-surface border border-border-strong shadow-2xl overflow-hidden"
          >
            <input
              autoFocus
              value={paletteQuery}
              onChange={(e) => setPaletteQuery(e.target.value)}
              placeholder="Jump to view..."
              className="w-full h-9 px-3 bg-app text-fg-primary text-xs border-b border-border focus:outline-none"
            />
            <ul className="max-h-72 overflow-auto divide-y divide-border-subtle">
              {paletteMatches.map((m) => (
                <li key={m.id}>
                  <button
                    onClick={() => navigate(m.id)}
                    className="w-full px-3 py-2 text-left text-xs hover:bg-hover flex items-center gap-2 text-fg-primary"
                  >
                    <m.icon className="w-3.5 h-3.5 text-accent-bright" />
                    <span>{m.label}</span>
                  </button>
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
    </div>
  );
};

export default App;
