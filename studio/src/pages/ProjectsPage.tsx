import React, { useEffect, useState } from "react";
import { FolderPlus, FolderOpen, Trash2, RefreshCw } from "lucide-react";
import { backend } from "../lib/tauri";
import { DEFAULT_PREFERENCES, useWorkspace } from "../lib/workspace";
import type { ProjectAnalysis, ProjectRecord } from "../types";
import { Badge, Button, EmptyState, ErrorBanner, Input, PanelHeader } from "../components/ui/Primitives";
import { ResizeHandle } from "../components/ui/SplitPane";

export const ProjectsPage: React.FC = () => {
  const { prefs, setPanelSize } = useWorkspace();
  const [projects, setProjects] = useState<ProjectRecord[]>([]);
  const [selected, setSelected] = useState<ProjectRecord | null>(null);
  const [analysis, setAnalysis] = useState<ProjectAnalysis | null>(null);
  const [dirInput, setDirInput] = useState("");
  const [depFilter, setDepFilter] = useState("");
  const [nameInput, setNameInput] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadProjects = async () => {
    setError(null);
    try {
      const list = await backend.listProjects();
      setProjects(list);
      if (list.length > 0 && !selected) {
        void inspectProject(list[0]);
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  useEffect(() => {
    void loadProjects();
  }, []);

  const inspectProject = async (proj: ProjectRecord) => {
    setSelected(proj);
    setLoading(true);
    setError(null);
    try {
      const rep = await backend.analyzeProject(proj.directory);
      setAnalysis(rep);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  };

  const register = async () => {
    if (!dirInput.trim()) return;
    setLoading(true);
    setError(null);
    try {
      const rec = await backend.registerProject(dirInput.trim(), nameInput.trim() || undefined);
      setDirInput("");
      setNameInput("");
      await loadProjects();
      await inspectProject(rec);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  };

  const remove = async (id: string) => {
    try {
      await backend.deleteProject(id);
      if (selected?.id === id) {
        setSelected(null);
        setAnalysis(null);
      }
      await loadProjects();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <div className="h-full flex flex-col overflow-hidden">
      <div className="h-9 px-3 flex items-center gap-2 bg-surface border-b border-border shrink-0">
        <Input
          value={dirInput}
          onChange={(e) => setDirInput(e.target.value)}
          placeholder="Project directory path (e.g. C:\path\to\my-project)"
          className="flex-1 max-w-lg font-mono"
        />
        <Button
          size="xs"
          onClick={async () => {
            try {
              const picked = await backend.dialogBrowseDirectory("Select Python Project Directory");
              if (picked) setDirInput(picked);
            } catch (e) {
              setError(e instanceof Error ? e.message : String(e));
            }
          }}
          title="Select project directory in File Explorer"
        >
          <FolderOpen className="w-3 h-3" /> Select
        </Button>
        <Input
          value={nameInput}
          onChange={(e) => setNameInput(e.target.value)}
          placeholder="Optional name"
          className="w-44"
        />
        <Button size="xs" variant="primary" onClick={register} disabled={loading}>
          <FolderPlus className="w-3 h-3" /> Register
        </Button>
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      <div className="flex-1 flex min-h-0 overflow-hidden">
        <aside
          style={{ width: prefs.panelSizes.projectsListWidth }}
          className="flex flex-col bg-sidebar shrink-0 min-h-0"
        >
          <PanelHeader title={`Projects (${projects.length})`} />
          <div className="flex-1 overflow-auto">
            {projects.length === 0 ? (
              <EmptyState title="No projects registered." />
            ) : (
              <ul className="divide-y divide-border-subtle">
                {projects.map((p) => (
                  <li
                    key={p.id}
                    onClick={() => void inspectProject(p)}
                    className={`px-3 py-2 cursor-pointer flex items-center justify-between gap-2 ${
                      selected?.id === p.id ? "bg-selected" : "hover:bg-hover"
                    }`}
                  >
                    <div className="min-w-0">
                      <div className="text-xs font-medium text-fg-primary truncate">{p.name}</div>
                      <div className="text-2xs font-mono text-fg-muted truncate">{p.directory}</div>
                    </div>
                    <Button
                      size="xs"
                      variant="ghost"
                      onClick={(e) => {
                        e.stopPropagation();
                        void remove(p.id);
                      }}
                    >
                      <Trash2 className="w-3 h-3" />
                    </Button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </aside>

        <ResizeHandle
          orientation="vertical"
          uiScale={prefs.uiScale}
          onDelta={(dx) => setPanelSize("projectsListWidth", prefs.panelSizes.projectsListWidth + dx)}
          onReset={() => setPanelSize("projectsListWidth", DEFAULT_PREFERENCES.panelSizes.projectsListWidth)}
        />

        <main className="flex-1 flex flex-col bg-app min-w-0 min-h-0 overflow-hidden">
          {!selected || !analysis ? (
            <EmptyState title="Register or select a Python project to inspect dependencies, virtual environments, and import issues." />
          ) : (
            <>
              <PanelHeader
                title={`${selected.name} — ${analysis.directory}`}
                right={
                  <Button size="xs" onClick={() => void inspectProject(selected)} disabled={loading}>
                    <RefreshCw className={`w-3 h-3 ${loading ? "animate-spin" : ""}`} /> Re-analyze
                  </Button>
                }
              />
              <div className="px-3 py-2 border-b border-border bg-panel flex flex-wrap items-center gap-4 text-xs">
                <span>
                  Frameworks:{" "}
                  {analysis.frameworks.map((f) => (
                    <Badge key={f} tone="accent" className="mr-1">
                      {f}
                    </Badge>
                  ))}
                </span>
                <span className="font-mono text-fg-secondary">
                  Manifests: {analysis.detected_manifests.join(", ") || "none"}
                </span>
                <span className="font-mono text-fg-secondary">
                  Python: {analysis.python_requires ?? "any"}
                </span>
                <span className="font-mono text-fg-secondary">
                  Venvs: {analysis.virtual_envs.length}
                </span>
                <span className="font-mono text-fg-secondary">
                  Entrypoints: {analysis.entry_points.join(", ") || "none"}
                </span>
              </div>

              <div className="flex-1 grid grid-cols-12 divide-x divide-border min-h-0 overflow-hidden">
                <div className="col-span-5 flex flex-col min-h-0">
                  <PanelHeader
                    title={`Dependencies (${analysis.dependencies.length})`}
                    right={
                      <Input
                        value={depFilter}
                        onChange={(e) => setDepFilter(e.target.value)}
                        placeholder="Filter..."
                        className="w-28 h-5 text-2xs"
                      />
                    }
                  />
                  <div className="flex-1 overflow-auto">
                    <table className="w-full text-xs font-mono border-collapse">
                      <thead className="bg-panel sticky top-0 text-2xs text-fg-secondary font-sans border-b border-border">
                        <tr>
                          <th className="text-left px-3 py-1">Package</th>
                          <th className="text-left px-3 py-1">Constraint</th>
                          <th className="text-left px-3 py-1">Source</th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-border-subtle">
                        {analysis.dependencies
                          .filter((d) => {
                            const q = depFilter.trim().toLowerCase();
                            return (
                              !q ||
                              d.name.toLowerCase().includes(q) ||
                              d.source_file.toLowerCase().includes(q) ||
                              (d.version_constraint?.toLowerCase().includes(q) ?? false)
                            );
                          })
                          .map((d, i) => (
                          <tr key={`${d.name}-${i}`} className="hover:bg-hover">
                            <td className="px-3 py-1 text-fg-primary">{d.name}</td>
                            <td className="px-3 py-1 text-accent-bright">{d.version_constraint ?? "*"}</td>
                            <td className="px-3 py-1 text-fg-muted">{d.source_file}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </div>

                <div className="col-span-4 flex flex-col min-h-0">
                  <PanelHeader title={`Import Graph (${analysis.dependency_graph.length} edges)`} />
                  <div className="flex-1 overflow-auto font-mono text-xs divide-y divide-border-subtle">
                    {analysis.dependency_graph.map((edge, i) => (
                      <div key={i} className="px-3 py-1 flex items-center justify-between gap-2">
                        <span className="truncate">
                          {edge.from} <span className="text-fg-muted">-&gt;</span> {edge.to}
                        </span>
                        <Badge tone={edge.kind === "internal" ? "info" : "neutral"}>{edge.kind}</Badge>
                      </div>
                    ))}
                  </div>
                </div>

                <div className="col-span-3 flex flex-col min-h-0">
                  <PanelHeader title={`Issues (${analysis.issues.length})`} />
                  <div className="flex-1 overflow-auto p-2 space-y-1.5">
                    {analysis.issues.length === 0 ? (
                      <p className="text-xs text-fg-muted p-2">No issues detected.</p>
                    ) : (
                      analysis.issues.map((iss, i) => (
                        <div key={i} className="p-2 bg-panel border border-border rounded-xs text-xs">
                          <div className="flex items-center justify-between mb-1">
                            <Badge tone={iss.severity === "error" ? "danger" : "warn"}>
                              {iss.kind}
                            </Badge>
                          </div>
                          <p className="text-fg-primary">{iss.message}</p>
                        </div>
                      ))
                    )}
                  </div>
                </div>
              </div>
            </>
          )}
        </main>
      </div>
    </div>
  );
};
