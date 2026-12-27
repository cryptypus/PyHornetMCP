import React, { useEffect, useState } from "react";
import { RefreshCw, Plus, Trash2, FolderOpen } from "lucide-react";
import { backend } from "../lib/tauri";
import type { PythonRuntimeInfo, RuntimeConfig } from "../types";
import { Badge, Button, EmptyState, ErrorBanner, Input, PanelHeader } from "../components/ui/Primitives";

export const RuntimesPage: React.FC = () => {
  const [runtimes, setRuntimes] = useState<PythonRuntimeInfo[]>([]);
  const [configs, setConfigs] = useState<RuntimeConfig[]>([]);
  const [name, setName] = useState("");
  const [rtFilter, setRtFilter] = useState("");
  const [interpreterPath, setInterpreterPath] = useState("");
  const [workingDir, setWorkingDir] = useState("");
  const [launchArgs, setLaunchArgs] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    setLoading(true);
    setError(null);
    try {
      const [r, c] = await Promise.all([backend.discoverRuntimes(), backend.listRuntimeConfigs()]);
      setRuntimes(r);
      setConfigs(c);
      if (r.length > 0 && !interpreterPath) setInterpreterPath(r[0].executable_path);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const saveConfig = async () => {
    if (!name.trim() || !interpreterPath.trim()) return;
    try {
      const cfg: RuntimeConfig = {
        id: `rc-${Date.now()}`,
        name: name.trim(),
        interpreter_path: interpreterPath.trim(),
        venv_path: null,
        working_dir: workingDir.trim() || null,
        env_vars: {},
        launch_args: launchArgs
          .split(" ")
          .map((s) => s.trim())
          .filter(Boolean),
        updated_at: new Date().toISOString(),
      };
      await backend.saveRuntimeConfig(cfg);
      setName("");
      setLaunchArgs("");
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <div className="h-full flex flex-col overflow-hidden">
      <div className="h-9 px-3 flex items-center justify-between bg-surface border-b border-border shrink-0">
        <span className="text-xs font-semibold text-fg-primary">
          Python Runtime Discovery & Configurations
        </span>
        <Button size="xs" variant="primary" onClick={load} disabled={loading}>
          <RefreshCw className={`w-3 h-3 ${loading ? "animate-spin" : ""}`} /> Rescan Interpreters
        </Button>
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      <div className="flex-1 grid grid-rows-12 divide-y divide-border min-h-0 overflow-hidden">
        <div className="row-span-6 flex flex-col min-h-0 bg-app">
          <PanelHeader
            title={`Discovered Interpreters (${runtimes.length})`}
            right={
              <Input
                value={rtFilter}
                onChange={(e) => setRtFilter(e.target.value)}
                placeholder="Filter version, arch, path..."
                className="w-48 h-5 text-2xs"
              />
            }
          />
          <div className="flex-1 overflow-auto font-mono text-xs">
            {runtimes.length === 0 ? (
              <EmptyState title="No Python interpreters discovered." />
            ) : (
              <table className="w-full border-collapse">
                <thead className="bg-panel sticky top-0 text-2xs text-fg-secondary font-sans border-b border-border">
                  <tr>
                    <th className="text-left px-3 py-1.5">Version</th>
                    <th className="text-left px-3 py-1.5">Arch</th>
                    <th className="text-left px-3 py-1.5">Source</th>
                    <th className="text-left px-3 py-1.5">Type</th>
                    <th className="text-left px-3 py-1.5">debugpy</th>
                    <th className="text-left px-3 py-1.5">Executable</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-border-subtle">
                  {runtimes
                    .filter((r) => {
                      const q = rtFilter.trim().toLowerCase();
                      return (
                        !q ||
                        r.version.toLowerCase().includes(q) ||
                        r.architecture.toLowerCase().includes(q) ||
                        r.discovery_source.toLowerCase().includes(q) ||
                        r.executable_path.toLowerCase().includes(q)
                      );
                    })
                    .map((r) => (
                    <tr key={r.id} className="hover:bg-hover">
                      <td className="px-3 py-1 text-accent-bright">{r.version}</td>
                      <td className="px-3 py-1 uppercase">{r.architecture}</td>
                      <td className="px-3 py-1">{r.discovery_source}</td>
                      <td className="px-3 py-1">
                        <Badge>{r.is_venv ? "venv" : r.is_embedded ? "embedded" : "system"}</Badge>
                      </td>
                      <td className="px-3 py-1">
                        <Badge tone={r.has_debugpy ? "accent" : "neutral"}>
                          {r.has_debugpy ? "installed" : "stdlib-dap"}
                        </Badge>
                      </td>
                      <td className="px-3 py-1">{r.executable_path}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        </div>

        <div className="row-span-6 flex flex-col min-h-0 bg-app">
          <PanelHeader title={`Saved Runtime Configurations (${configs.length})`} />
          <div className="p-2.5 bg-surface border-b border-border flex flex-wrap items-center gap-2">
            <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="Config name" className="w-40" />
            <div className="flex items-center gap-1 flex-1 min-w-[260px]">
              <Input
                value={interpreterPath}
                onChange={(e) => setInterpreterPath(e.target.value)}
                placeholder="Interpreter executable path"
                className="flex-1 font-mono"
              />
              <Button
                size="xs"
                onClick={async () => {
                  try {
                    const picked = await backend.dialogBrowseFile({
                      title: "Select Python Interpreter",
                      filterLabel: "Python Executables",
                      extensions: ["exe"],
                    });
                    if (picked) setInterpreterPath(picked);
                  } catch (e) {
                    setError(e instanceof Error ? e.message : String(e));
                  }
                }}
                title="Select interpreter executable in File Explorer"
              >
                <FolderOpen className="w-3 h-3" /> Select
              </Button>
            </div>
            <div className="flex items-center gap-1">
              <Input value={workingDir} onChange={(e) => setWorkingDir(e.target.value)} placeholder="Working dir" className="w-40 font-mono" />
              <Button
                size="xs"
                onClick={async () => {
                  try {
                    const picked = await backend.dialogBrowseDirectory("Select Working Directory");
                    if (picked) setWorkingDir(picked);
                  } catch (e) {
                    setError(e instanceof Error ? e.message : String(e));
                  }
                }}
                title="Select working directory in File Explorer"
              >
                <FolderOpen className="w-3 h-3" />
              </Button>
            </div>
            <Input value={launchArgs} onChange={(e) => setLaunchArgs(e.target.value)} placeholder="Launch args" className="w-36 font-mono" />
            <Button size="xs" variant="primary" onClick={saveConfig}>
              <Plus className="w-3 h-3" /> Save
            </Button>
          </div>
          <div className="flex-1 overflow-auto divide-y divide-border-subtle text-xs font-mono">
            {configs.length === 0 ? (
              <EmptyState title="No saved runtime configurations." />
            ) : (
              configs.map((c) => (
                <div key={c.id} className="px-3 py-1.5 flex items-center justify-between hover:bg-hover">
                  <div>
                    <span className="font-sans font-medium text-fg-primary mr-3">{c.name}</span>
                    <span className="text-fg-secondary">{c.interpreter_path}</span>
                  </div>
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={async () => {
                      await backend.deleteRuntimeConfig(c.id);
                      await load();
                    }}
                  >
                    <Trash2 className="w-3 h-3" />
                  </Button>
                </div>
              ))
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
