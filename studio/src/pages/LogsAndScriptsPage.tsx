import React, { useEffect, useState } from "react";
import Editor from "@monaco-editor/react";
import { Play, Plus, Save, Trash2 } from "lucide-react";
import { backend } from "../lib/tauri";
import { ensureMonacoThemes, monacoThemeName } from "../lib/themes";
import { DEFAULT_PREFERENCES, useWorkspace } from "../lib/workspace";
import type { PythonRuntimeInfo, ScriptEntry, ScriptExecutionResult } from "../types";
import { Badge, Button, EmptyState, ErrorBanner, Input, PanelHeader, Select } from "../components/ui/Primitives";
import { ResizeHandle } from "../components/ui/SplitPane";

const STARTER_SCRIPTS: ScriptEntry[] = [
  {
    id: "builtin-runtime-info",
    name: "runtime_info.py",
    folder: "diagnostics",
    description: "Inspect Python version, executable, and paths",
    tags: ["runtime", "diagnostics"],
    content:
      "import json, os, platform, sys\nprint(json.dumps({'pid': os.getpid(), 'python': platform.python_version(), 'exe': sys.executable}, indent=2))\n",
    version: 1,
    created_at: new Date().toISOString(),
    updated_at: new Date().toISOString(),
  },
  {
    id: "builtin-threads",
    name: "inspect_threads.py",
    folder: "diagnostics",
    description: "List active threads",
    tags: ["threads"],
    content: "import threading\nfor t in threading.enumerate():\n    print(t.ident, t.name, 'daemon=' + str(t.daemon))\n",
    version: 1,
    created_at: new Date().toISOString(),
    updated_at: new Date().toISOString(),
  },
];

export const LogsAndScriptsPage: React.FC = () => {
  const { prefs, activeThemeId, setPanelSize } = useWorkspace();
  const [scripts, setScripts] = useState<ScriptEntry[]>(STARTER_SCRIPTS);
  const [active, setActive] = useState<ScriptEntry>(STARTER_SCRIPTS[0]);
  const [runtimes, setRuntimes] = useState<PythonRuntimeInfo[]>([]);
  const [interpreter, setInterpreter] = useState("");
  const [result, setResult] = useState<ScriptExecutionResult | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    Promise.all([backend.listScripts(), backend.discoverRuntimes()])
      .then(([s, r]) => {
        if (s.length > 0) {
          setScripts(s);
          setActive(s[0]);
        }
        setRuntimes(r);
        if (r.length > 0) setInterpreter(r[0].executable_path);
      })
      .catch(() => {});
  }, []);

  const saveScript = async () => {
    setError(null);
    const updated: ScriptEntry = {
      ...active,
      version: active.version + 1,
      updated_at: new Date().toISOString(),
    };
    try {
      await backend.saveScript(updated);
      const list = await backend.listScripts();
      setScripts(list);
      setActive(updated);
    } catch {
      setScripts((prev) => [updated, ...prev.filter((s) => s.id !== updated.id)]);
      setActive(updated);
    }
  };

  const runScript = async () => {
    if (!interpreter) {
      setError("Select a Python interpreter first.");
      return;
    }
    setRunning(true);
    setError(null);
    try {
      const res = await backend.runScript(active.id, active.content, interpreter);
      setResult(res);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setRunning(false);
    }
  };

  return (
    <div className="h-full flex flex-col overflow-hidden">
      <div className="h-9 px-3 flex items-center gap-2 bg-surface border-b border-border shrink-0">
        <Input
          value={active.name}
          onChange={(e) => setActive({ ...active, name: e.target.value })}
          className="w-48 font-mono"
        />
        <Input
          value={active.folder}
          onChange={(e) => setActive({ ...active, folder: e.target.value })}
          className="w-32 font-mono"
          placeholder="Folder"
        />
        <Select value={interpreter} onChange={(e) => setInterpreter(e.target.value)} className="w-48 font-mono">
          {runtimes.length === 0 && <option value="">No runtime</option>}
          {runtimes.map((r) => (
            <option key={r.id} value={r.executable_path}>
              Python {r.version} ({r.architecture})
            </option>
          ))}
        </Select>
        <Button size="xs" variant="primary" onClick={runScript} disabled={running}>
          <Play className="w-3 h-3" /> Execute
        </Button>
        <Button size="xs" onClick={saveScript}>
          <Save className="w-3 h-3" /> Save
        </Button>
        <Button
          size="xs"
          onClick={() => {
            const now = new Date().toISOString();
            const created: ScriptEntry = {
              id: `scr-${Date.now()}`,
              name: "new_script.py",
              folder: "custom",
              description: "",
              tags: [],
              content: "# PyHornet diagnostic script\nimport sys\nprint(sys.version)\n",
              version: 1,
              created_at: now,
              updated_at: now,
            };
            setScripts((prev) => [created, ...prev]);
            setActive(created);
          }}
        >
          <Plus className="w-3 h-3" /> New
        </Button>
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      <div className="flex-1 flex min-h-0 overflow-hidden">
        <aside
          style={{ width: prefs.panelSizes.scriptsListWidth }}
          className="flex flex-col bg-sidebar shrink-0 min-h-0"
        >
          <PanelHeader title={`Script Library (${scripts.length})`} />
          <div className="flex-1 overflow-auto divide-y divide-border-subtle">
            {scripts.map((s) => (
              <div
                key={s.id}
                onClick={() => setActive(s)}
                className={`px-3 py-2 cursor-pointer flex items-center justify-between gap-2 ${
                  active.id === s.id ? "bg-selected" : "hover:bg-hover"
                }`}
              >
                <div className="min-w-0">
                  <div className="text-xs font-mono text-fg-primary truncate">{s.name}</div>
                  <div className="text-2xs text-fg-muted">
                    {s.folder} · v{s.version}
                  </div>
                </div>
                <Button
                  size="xs"
                  variant="ghost"
                  onClick={async (e) => {
                    e.stopPropagation();
                    try {
                      await backend.deleteScript(s.id);
                    } catch {}
                    setScripts((prev) => prev.filter((item) => item.id !== s.id));
                  }}
                >
                  <Trash2 className="w-3 h-3" />
                </Button>
              </div>
            ))}
          </div>
        </aside>

        <ResizeHandle
          orientation="vertical"
          uiScale={prefs.uiScale}
          onDelta={(dx) => setPanelSize("scriptsListWidth", prefs.panelSizes.scriptsListWidth + dx)}
          onReset={() => setPanelSize("scriptsListWidth", DEFAULT_PREFERENCES.panelSizes.scriptsListWidth)}
        />

        <div className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden bg-app">
          <div className="flex-1 min-h-0">
            <Editor
              height="100%"
              defaultLanguage="python"
              beforeMount={ensureMonacoThemes}
              theme={monacoThemeName(activeThemeId)}
              value={active.content}
              onChange={(val) => setActive({ ...active, content: val ?? "" })}
              options={{
                minimap: { enabled: prefs.editor.minimap },
                fontSize: prefs.editor.fontSize,
                fontFamily: prefs.editor.fontFamily,
                lineHeight: Math.round(prefs.editor.fontSize * prefs.editor.lineHeight),
                wordWrap: prefs.editor.wordWrap,
                lineNumbers: prefs.editor.lineNumbers,
                scrollBeyondLastLine: false,
              }}
            />
          </div>

          <ResizeHandle
            orientation="horizontal"
            uiScale={prefs.uiScale}
            onDelta={(dy) =>
              setPanelSize("scriptsOutputHeight", prefs.panelSizes.scriptsOutputHeight - dy)
            }
            onReset={() =>
              setPanelSize("scriptsOutputHeight", DEFAULT_PREFERENCES.panelSizes.scriptsOutputHeight)
            }
          />

          <div
            style={{ height: prefs.panelSizes.scriptsOutputHeight }}
            className="flex flex-col bg-surface shrink-0 min-h-0"
          >
            <PanelHeader
              title="Execution Output Console"
              right={
                result && (
                  <div className="flex items-center gap-2 font-mono text-2xs">
                    <Badge tone={result.exit_code === 0 ? "accent" : "danger"}>
                      exit {result.exit_code}
                    </Badge>
                    <span className="text-fg-muted">{result.duration_ms} ms</span>
                  </div>
                )
              }
            />
            <div className="flex-1 overflow-auto p-3 font-mono text-xs bg-app">
              {!result ? (
                <EmptyState title="Execute a script in a managed Python runtime to view stdout/stderr here." />
              ) : (
                <>
                  {result.stdout && <pre className="whitespace-pre-wrap text-fg-primary">{result.stdout}</pre>}
                  {result.stderr && <pre className="whitespace-pre-wrap text-semantic-danger mt-2">{result.stderr}</pre>}
                </>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
