import React, { useCallback, useEffect, useState } from "react";
import {
  ReactFlow,
  Background,
  Controls,
  MiniMap,
  addEdge,
  useNodesState,
  useEdgesState,
  type Connection,
  type Node,
  type Edge,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { Play, Save, Plus, Copy, Download, Trash2, PanelLeft, PanelRight } from "lucide-react";
import { backend } from "../lib/tauri";
import type { ThemeDefinition } from "../lib/themes";
import { DEFAULT_PREFERENCES, useWorkspace } from "../lib/workspace";
import type { WorkflowDefinition, WorkflowExecutionRecord } from "../types";
import { Badge, Button, ErrorBanner, Input, PanelHeader } from "../components/ui/Primitives";
import { ResizeHandle } from "../components/ui/SplitPane";

const NODE_CATALOG: { group: string; kind: string; label: string; defaultConfig: Record<string, unknown> }[] = [
  { group: "Triggers", kind: "trigger_manual", label: "Manual Trigger", defaultConfig: {} },
  { group: "Triggers", kind: "trigger_app_started", label: "Application Started", defaultConfig: {} },
  { group: "Triggers", kind: "trigger_runtime_available", label: "Runtime Available", defaultConfig: {} },
  { group: "Triggers", kind: "trigger_process_detected", label: "Process Detected", defaultConfig: {} },
  { group: "Triggers", kind: "trigger_breakpoint_hit", label: "Breakpoint Reached", defaultConfig: {} },
  { group: "Triggers", kind: "trigger_exception_occurred", label: "Exception Occurred", defaultConfig: {} },
  { group: "Triggers", kind: "trigger_after_delay", label: "After Delay", defaultConfig: { seconds: 5 } },
  { group: "Actions", kind: "action_execute_script", label: "Execute Python Script", defaultConfig: { source: "print('hello from PyHornet')" } },
  { group: "Actions", kind: "action_capture_snapshot", label: "Check Python Runtime", defaultConfig: {} },
  { group: "Actions", kind: "action_condition", label: "Evaluate Condition", defaultConfig: { variable: "runtime_available", operator: "truthy" } },
  { group: "Actions", kind: "action_wait", label: "Wait Delay", defaultConfig: { seconds: 2 } },
  { group: "Actions", kind: "action_set_variable", label: "Set Variable", defaultConfig: { key: "flag", value: true } },
  { group: "Actions", kind: "action_log_message", label: "Log Message", defaultConfig: { message: "Workflow checkpoint" } },
  { group: "Actions", kind: "action_export_report", label: "Export Report", defaultConfig: {} },
];

const LOCAL_WORKFLOW_KEY = "pyhornet.workflows.v1";

function toFlowNodes(wf: WorkflowDefinition, theme: ThemeDefinition): Node[] {
  const t = theme.tokens;
  return wf.nodes.map((n) => ({
    id: n.id,
    position: n.position,
    data: { label: `${n.label}`, kind: n.kind, config: n.config },
    style: {
      background: t.bgPanel,
      color: t.textPrimary,
      border: n.kind.startsWith("trigger_") ? `1px solid ${t.accent}` : `1px solid ${t.borderStrong}`,
      borderRadius: 3,
      fontSize: 12,
      padding: "6px 10px",
      minWidth: 168,
    },
  }));
}

function toFlowEdges(wf: WorkflowDefinition, theme: ThemeDefinition): Edge[] {
  const t = theme.tokens;
  return wf.edges.map((e) => ({
    id: e.id,
    source: e.source,
    target: e.target,
    label: e.condition_branch ?? undefined,
    labelStyle: { fill: t.textPrimary, fontSize: 11, fontFamily: "JetBrains Mono, monospace" },
    labelBgStyle: { fill: t.bgPanel, stroke: t.borderDefault },
    style: { stroke: e.condition_branch === "false" ? t.danger : t.accent },
  }));
}

function createStarterWorkflow(): WorkflowDefinition {
  const now = new Date().toISOString();
  return {
    schema_version: 1,
    id: `wf-${Date.now()}`,
    name: "startup-monitor",
    description: "Verify Python runtime and run diagnostics",
    enabled: true,
    created_at: now,
    updated_at: now,
    nodes: [
      { id: "n1", kind: "trigger_manual", label: "Application Started", position: { x: 180, y: 40 }, config: {} },
      { id: "n2", kind: "action_capture_snapshot", label: "Check Python Runtime", position: { x: 180, y: 140 }, config: {} },
      { id: "n3", kind: "action_condition", label: "Runtime Available?", position: { x: 180, y: 240 }, config: { variable: "runtime_available", operator: "truthy" } },
      { id: "n4", kind: "action_execute_script", label: "Execute Diagnostic Script", position: { x: 40, y: 360 }, config: { source: "import sys; print(sys.version)" } },
      { id: "n5", kind: "action_log_message", label: "Log Error", position: { x: 320, y: 360 }, config: { message: "No Python runtime found" } },
    ],
    edges: [
      { id: "e1", source: "n1", target: "n2", source_handle: null, target_handle: null, condition_branch: null },
      { id: "e2", source: "n2", target: "n3", source_handle: null, target_handle: null, condition_branch: null },
      { id: "e3", source: "n3", target: "n4", source_handle: "true", target_handle: null, condition_branch: "true" },
      { id: "e4", source: "n3", target: "n5", source_handle: "false", target_handle: null, condition_branch: "false" },
    ],
    variables: {},
    execution_settings: { timeout_secs: 300, max_loop_iterations: 100, stop_on_error: true, authorized_targets: [] },
  };
}

export const WorkflowsPage: React.FC = () => {
  const { prefs, activeTheme, setPanelSize, updatePrefs } = useWorkspace();
  const [workflows, setWorkflows] = useState<WorkflowDefinition[]>([]);
  const [activeWf, setActiveWf] = useState<WorkflowDefinition>(() => createStarterWorkflow());
  const [nodes, setNodes, onNodesChange] = useNodesState<Node>([]);
  const [edges, setEdges, onEdgesChange] = useEdgesState<Edge>([]);
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [runs, setRuns] = useState<WorkflowExecutionRecord[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);

  const paletteOpen = prefs.defaultVisiblePanels.workflowsPalette;
  const inspectorOpen = prefs.defaultVisiblePanels.workflowsInspector;

  const loadWorkflowIntoCanvas = useCallback(
    (wf: WorkflowDefinition) => {
      setActiveWf(wf);
      setNodes(toFlowNodes(wf, activeTheme));
      setEdges(toFlowEdges(wf, activeTheme));
      setSelectedNodeId(null);
    },
    [setNodes, setEdges, activeTheme]
  );

  // Restyle nodes/edges dynamically when active theme changes.
  useEffect(() => {
    const t = activeTheme.tokens;
    setNodes((prev) =>
      prev.map((n) => ({
        ...n,
        style: {
          ...n.style,
          background: t.bgPanel,
          color: t.textPrimary,
          border: String((n.data as Record<string, unknown>).kind ?? "").startsWith("trigger_")
            ? `1px solid ${t.accent}`
            : `1px solid ${t.borderStrong}`,
        },
      }))
    );
    setEdges((prev) =>
      prev.map((e) => ({
        ...e,
        labelStyle: { fill: t.textPrimary, fontSize: 11, fontFamily: "JetBrains Mono, monospace" },
        labelBgStyle: { fill: t.bgPanel, stroke: t.borderDefault },
        style: { stroke: e.label === "false" ? t.danger : t.accent },
      }))
    );
  }, [activeTheme, setNodes, setEdges]);

  useEffect(() => {
    const loadAll = async () => {
      try {
        const [list, history] = await Promise.all([backend.listWorkflows(), backend.listWorkflowRuns()]);
        setWorkflows(list);
        setRuns(history);
        if (list.length > 0) {
          loadWorkflowIntoCanvas(list[0]);
        } else {
          loadWorkflowIntoCanvas(createStarterWorkflow());
        }
      } catch {
        const cached = localStorage.getItem(LOCAL_WORKFLOW_KEY);
        const parsed: WorkflowDefinition[] = cached ? JSON.parse(cached) : [createStarterWorkflow()];
        setWorkflows(parsed);
        loadWorkflowIntoCanvas(parsed[0]);
      }
    };
    void loadAll();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const onConnect = useCallback(
    (params: Connection) =>
      setEdges((eds) =>
        addEdge(
          {
            ...params,
            style: { stroke: activeTheme.tokens.accent },
          },
          eds
        )
      ),
    [setEdges, activeTheme.tokens.accent]
  );

  const buildCurrentDefinition = (): WorkflowDefinition => ({
    ...activeWf,
    updated_at: new Date().toISOString(),
    nodes: nodes.map((n) => ({
      id: n.id,
      kind: String((n.data as Record<string, unknown>).kind ?? "action_log_message"),
      label: String((n.data as Record<string, unknown>).label ?? n.id),
      position: n.position,
      config: ((n.data as Record<string, unknown>).config as Record<string, unknown>) ?? {},
    })),
    edges: edges.map((e) => ({
      id: e.id,
      source: e.source,
      target: e.target,
      source_handle: e.sourceHandle ?? null,
      target_handle: e.targetHandle ?? null,
      condition_branch: typeof e.label === "string" ? e.label : null,
    })),
  });

  const saveCurrent = async () => {
    setError(null);
    const def = buildCurrentDefinition();
    try {
      const ver = await backend.saveWorkflow(def);
      setStatusMsg(`Saved '${def.name}' (v${ver})`);
      const list = await backend.listWorkflows();
      setWorkflows(list);
    } catch {
      const next = [def, ...workflows.filter((w) => w.id !== def.id)];
      setWorkflows(next);
      localStorage.setItem(LOCAL_WORKFLOW_KEY, JSON.stringify(next));
      setStatusMsg(`Saved '${def.name}' locally`);
    }
  };

  const runCurrent = async () => {
    setError(null);
    await saveCurrent();
    try {
      const rec = await backend.runWorkflow(activeWf.id);
      setRuns((prev) => [rec, ...prev]);
      setStatusMsg(`Run finished: ${rec.status} (${rec.steps.length} steps)`);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const addNodeFromCatalog = (item: (typeof NODE_CATALOG)[number]) => {
    const t = activeTheme.tokens;
    const id = `n-${Date.now().toString(36)}`;
    const newNode: Node = {
      id,
      position: { x: 140 + (nodes.length % 3) * 180, y: 60 + nodes.length * 60 },
      data: { label: item.label, kind: item.kind, config: { ...item.defaultConfig } },
      style: {
        background: t.bgPanel,
        color: t.textPrimary,
        border: item.kind.startsWith("trigger_") ? `1px solid ${t.accent}` : `1px solid ${t.borderStrong}`,
        borderRadius: 3,
        fontSize: 12,
        padding: "6px 10px",
        minWidth: 168,
      },
    };
    setNodes((prev) => [...prev, newNode]);
    setSelectedNodeId(id);
  };

  const selectedNode = nodes.find((n) => n.id === selectedNodeId) ?? null;

  const updateSelectedNode = (patch: { label?: string; configJson?: string }) => {
    if (!selectedNode) return;
    setNodes((prev) =>
      prev.map((n) => {
        if (n.id !== selectedNode.id) return n;
        const data = { ...(n.data as Record<string, unknown>) };
        if (patch.label !== undefined) data.label = patch.label;
        if (patch.configJson !== undefined) {
          try {
            data.config = JSON.parse(patch.configJson);
            setError(null);
          } catch {
            setError("Node config must be valid JSON");
          }
        }
        return { ...n, data };
      })
    );
  };

  const exportJson = () => {
    const def = buildCurrentDefinition();
    const blob = new Blob([JSON.stringify(def, null, 2)], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${def.name || "workflow"}.pyhornet.json`;
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div className="h-full flex flex-col overflow-hidden">
      <div className="h-9 px-3 flex items-center gap-2 bg-surface border-b border-border shrink-0">
        <Input
          value={activeWf.name}
          onChange={(e) => setActiveWf({ ...activeWf, name: e.target.value })}
          className="w-48 font-mono"
          placeholder="Workflow name"
        />
        <Button size="xs" variant="primary" onClick={saveCurrent}>
          <Save className="w-3 h-3" /> Save
        </Button>
        <Button size="xs" onClick={runCurrent}>
          <Play className="w-3 h-3" /> Run
        </Button>
        <Button
          size="xs"
          onClick={() => {
            const copy = createStarterWorkflow();
            copy.name = `workflow-${workflows.length + 1}`;
            loadWorkflowIntoCanvas(copy);
          }}
        >
          <Plus className="w-3 h-3" /> New
        </Button>
        <Button
          size="xs"
          onClick={() => {
            const dup = { ...buildCurrentDefinition(), id: `wf-${Date.now()}`, name: `${activeWf.name}-copy` };
            loadWorkflowIntoCanvas(dup);
          }}
        >
          <Copy className="w-3 h-3" /> Duplicate
        </Button>
        <Button size="xs" onClick={exportJson}>
          <Download className="w-3 h-3" /> Export
        </Button>
        <div className="ml-auto flex items-center gap-1.5">
          {statusMsg && <span className="text-2xs font-mono text-accent-bright mr-2">{statusMsg}</span>}
          <Button
            size="xs"
            variant={paletteOpen ? "default" : "ghost"}
            title="Toggle Node Palette"
            onClick={() =>
              updatePrefs((p) => ({
                ...p,
                defaultVisiblePanels: { ...p.defaultVisiblePanels, workflowsPalette: !paletteOpen },
              }))
            }
          >
            <PanelLeft className="w-3 h-3" />
          </Button>
          <Button
            size="xs"
            variant={inspectorOpen ? "default" : "ghost"}
            title="Toggle Inspector"
            onClick={() =>
              updatePrefs((p) => ({
                ...p,
                defaultVisiblePanels: { ...p.defaultVisiblePanels, workflowsInspector: !inspectorOpen },
              }))
            }
          >
            <PanelRight className="w-3 h-3" />
          </Button>
        </div>
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      <div className="flex-1 flex min-h-0 overflow-hidden">
        {paletteOpen && (
          <>
            <aside
              style={{ width: prefs.panelSizes.workflowsPaletteWidth }}
              className="flex flex-col bg-sidebar shrink-0 min-h-0 overflow-auto"
            >
              <PanelHeader title="Node Palette" />
              <div className="p-2 space-y-1">
                {NODE_CATALOG.map((item) => (
                  <button
                    key={item.kind}
                    onClick={() => addNodeFromCatalog(item)}
                    className="w-full text-left px-2 py-1 text-xs bg-panel hover:bg-hover border border-border rounded-xs flex items-center justify-between"
                  >
                    <span className="truncate">{item.label}</span>
                    <span className="text-2xs font-mono text-fg-muted">
                      {item.group === "Triggers" ? "TRG" : "ACT"}
                    </span>
                  </button>
                ))}
              </div>
              <PanelHeader title={`Saved (${workflows.length})`} />
              <div className="divide-y divide-border-subtle">
                {workflows.map((w) => (
                  <button
                    key={w.id}
                    onClick={() => loadWorkflowIntoCanvas(w)}
                    className={`w-full text-left px-2.5 py-1.5 text-xs truncate ${
                      activeWf.id === w.id ? "bg-selected text-fg-primary" : "hover:bg-hover text-fg-secondary"
                    }`}
                  >
                    {w.name}
                  </button>
                ))}
              </div>
            </aside>
            <ResizeHandle
              orientation="vertical"
              uiScale={prefs.uiScale}
              onDelta={(dx) =>
                setPanelSize("workflowsPaletteWidth", prefs.panelSizes.workflowsPaletteWidth + dx)
              }
              onReset={() =>
                setPanelSize(
                  "workflowsPaletteWidth",
                  DEFAULT_PREFERENCES.panelSizes.workflowsPaletteWidth
                )
              }
            />
          </>
        )}

        <div className="flex-1 flex flex-col min-w-0 min-h-0 bg-app">
          <div className="flex-1 min-h-0">
            <ReactFlow
              colorMode={activeTheme.isDark ? "dark" : "light"}
              nodes={nodes}
              edges={edges}
              onNodesChange={onNodesChange}
              onEdgesChange={onEdgesChange}
              onConnect={onConnect}
              onNodeClick={(_, node) => setSelectedNodeId(node.id)}
              fitView
            >
              <Background gap={18} size={1} color={activeTheme.tokens.borderDefault} />
              <Controls />
              {prefs.defaultVisiblePanels.workflowMinimap && <MiniMap />}
            </ReactFlow>
          </div>
        </div>

        {inspectorOpen && (
          <>
            <ResizeHandle
              orientation="vertical"
              uiScale={prefs.uiScale}
              onDelta={(dx) =>
                setPanelSize(
                  "workflowsInspectorWidth",
                  prefs.panelSizes.workflowsInspectorWidth - dx
                )
              }
              onReset={() =>
                setPanelSize(
                  "workflowsInspectorWidth",
                  DEFAULT_PREFERENCES.panelSizes.workflowsInspectorWidth
                )
              }
            />
            <aside
              style={{ width: prefs.panelSizes.workflowsInspectorWidth }}
              className="grid grid-rows-12 divide-y divide-border bg-surface shrink-0 min-h-0 overflow-hidden"
            >
              <div className="row-span-7 flex flex-col min-h-0">
                <PanelHeader
                  title="Node Inspector"
                  right={
                    selectedNode && (
                      <Button
                        size="xs"
                        variant="danger"
                        onClick={() => {
                          setNodes((prev) => prev.filter((n) => n.id !== selectedNode.id));
                          setEdges((prev) =>
                            prev.filter((e) => e.source !== selectedNode.id && e.target !== selectedNode.id)
                          );
                          setSelectedNodeId(null);
                        }}
                      >
                        <Trash2 className="w-3 h-3" />
                      </Button>
                    )
                  }
                />
                <div className="flex-1 overflow-auto p-3 space-y-2.5 text-xs">
                  {!selectedNode ? (
                    <p className="text-fg-muted">Select a node on the canvas to edit its label and JSON config.</p>
                  ) : (
                    <>
                      <div>
                        <label className="text-2xs text-fg-secondary block mb-1">Node ID / Kind</label>
                        <div className="font-mono text-accent-bright">
                          {selectedNode.id} · {String((selectedNode.data as Record<string, unknown>).kind)}
                        </div>
                      </div>
                      <div>
                        <label className="text-2xs text-fg-secondary block mb-1">Label</label>
                        <Input
                          value={String((selectedNode.data as Record<string, unknown>).label ?? "")}
                          onChange={(e) => updateSelectedNode({ label: e.target.value })}
                          className="w-full"
                        />
                      </div>
                      <div>
                        <label className="text-2xs text-fg-secondary block mb-1">Config (JSON)</label>
                        <textarea
                          rows={8}
                          value={JSON.stringify((selectedNode.data as Record<string, unknown>).config ?? {}, null, 2)}
                          onChange={(e) => updateSelectedNode({ configJson: e.target.value })}
                          className="w-full p-2 bg-app text-fg-primary font-mono text-xs border border-border rounded-sm focus:outline-none focus:border-accent"
                        />
                      </div>
                    </>
                  )}
                </div>
              </div>

              <div className="row-span-5 flex flex-col min-h-0">
                <PanelHeader title={`Run History (${runs.length})`} />
                <div className="flex-1 overflow-auto divide-y divide-border-subtle text-xs">
                  {runs.length === 0 ? (
                    <p className="p-3 text-fg-muted">No runs recorded yet.</p>
                  ) : (
                    runs.map((r) => (
                      <div key={r.run_id} className="px-3 py-2">
                        <div className="flex items-center justify-between">
                          <span className="font-medium text-fg-primary truncate">{r.workflow_name}</span>
                          <Badge tone={r.status === "succeeded" ? "accent" : "danger"}>{r.status}</Badge>
                        </div>
                        <div className="text-2xs font-mono text-fg-muted mt-0.5">
                          {r.steps.length} step(s)
                        </div>
                      </div>
                    ))
                  )}
                </div>
              </div>
            </aside>
          </>
        )}
      </div>
    </div>
  );
};
