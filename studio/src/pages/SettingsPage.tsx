import React, { useEffect, useState } from "react";
import { RotateCcw, Save, Eye, Check, Download, FolderOpen } from "lucide-react";
import { backend } from "../lib/tauri";
import { THEME_LIST, type ThemeId } from "../lib/themes";
import { useWorkspace, type LayoutPreset } from "../lib/workspace";
import type { AppSettings } from "../types";
import { Badge, Button, Checkbox, ErrorBanner, Input, PanelHeader, Select } from "../components/ui/Primitives";

type SettingsSection = "appearance" | "layout" | "editor" | "general";

const SHORTCUTS: [string, string][] = [
  ["Ctrl+K", "Open Command Palette / Search Everywhere"],
  ["Ctrl+B", "Toggle Primary Sidebar"],
  ["Ctrl+J", "Toggle Bottom Panel"],
  ["Ctrl++ / Ctrl+Wheel Up", "Increase UI Scaling"],
  ["Ctrl+- / Ctrl+Wheel Down", "Decrease UI Scaling"],
  ["Ctrl+0", "Reset UI Scaling to 100%"],
  ["F5 / F10 / F11", "Debugger Continue / Step Over / Step Into"],
];

const PRESETS: { id: LayoutPreset; label: string }[] = [
  { id: "default", label: "Default (Sidebar Left)" },
  { id: "sidebar-right", label: "Sidebar Right" },
  { id: "editor-focus", label: "Editor Focus" },
  { id: "editor-terminal", label: "Editor + Bottom Terminal" },
  { id: "debug-expanded", label: "Expanded Debugging" },
];

export const SettingsPage: React.FC = () => {
  const {
    prefs,
    previewTheme,
    setPreviewTheme,
    updatePrefs,
    applyLayoutPreset,
    resetLayout,
    resetAllDefaults,
    zoomIn,
    zoomOut,
    resetZoom,
  } = useWorkspace();

  const [section, setSection] = useState<SettingsSection>("appearance");
  const [appSettings, setAppSettings] = useState<AppSettings>({
    theme: "dark",
    workspace_dir: "",
    default_instrumentation: "standard",
    log_level: "info",
    redact_secrets: true,
    auto_save_workflows: true,
    first_launch_completed: true,
  });
  const [savedMsg, setSavedMsg] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    backend
      .getSettings()
      .then((s) => setAppSettings(s))
      .catch(() => {});
  }, []);

  const saveBackendSettings = async () => {
    setError(null);
    try {
      await backend.saveSettings(appSettings);
      setSavedMsg("Saved to local SQLite database.");
    } catch {
      setSavedMsg("UI preferences saved locally.");
    }
  };

  const applyTheme = (id: ThemeId) => {
    setPreviewTheme(null);
    updatePrefs((p) => ({ ...p, theme: id }));
  };

  const exportPreferences = () => {
    const blob = new Blob([JSON.stringify({ workspace: prefs, app: appSettings }, null, 2)], {
      type: "application/json",
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "pyhornet-preferences.json";
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div className="h-full flex flex-col overflow-hidden bg-app">
      <PanelHeader
        title="Settings"
        right={
          <div className="flex items-center gap-2">
            {savedMsg && <span className="text-2xs font-mono text-accent-bright">{savedMsg}</span>}
            <Button size="xs" variant="primary" onClick={() => void saveBackendSettings()}>
              <Save className="w-3 h-3" /> Save
            </Button>
          </div>
        }
      />
      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      <div className="flex-1 flex min-h-0 overflow-hidden">
        {/* Settings Category Rail */}
        <aside className="w-44 bg-sidebar border-r border-border py-2 shrink-0">
          {(
            [
              ["appearance", "Appearance"],
              ["layout", "Layout"],
              ["editor", "Editor"],
              ["general", "General"],
            ] as [SettingsSection, string][]
          ).map(([id, label]) => (
            <button
              key={id}
              onClick={() => setSection(id)}
              className={`w-full text-left px-3.5 py-2 text-xs transition-colors ${
                section === id
                  ? "bg-selected text-fg-primary border-l-2 border-accent font-medium"
                  : "text-fg-secondary hover:bg-hover hover:text-fg-primary"
              }`}
            >
              {label}
            </button>
          ))}
        </aside>

        {/* Active Settings Section */}
        <main className="flex-1 overflow-auto p-4 max-w-4xl space-y-4 text-xs">
          {section === "appearance" && (
            <>
              <section className="border border-border bg-surface">
                <PanelHeader
                  title="Theme"
                  right={
                    previewTheme && (
                      <Button size="xs" onClick={() => setPreviewTheme(null)}>
                        Exit Preview
                      </Button>
                    )
                  }
                />
                <div className="divide-y divide-border-subtle">
                  {THEME_LIST.map((t) => {
                    const isApplied = prefs.theme === t.id;
                    const isPreviewing = previewTheme === t.id;
                    return (
                      <div
                        key={t.id}
                        className="px-3 py-2 flex items-center justify-between gap-3 hover:bg-hover"
                      >
                        <div className="flex items-center gap-3 min-w-0">
                          <div className="flex items-center border border-border overflow-hidden rounded-xs shrink-0">
                            <span className="w-4 h-4" style={{ background: t.tokens.bgApp }} />
                            <span className="w-4 h-4" style={{ background: t.tokens.bgPanel }} />
                            <span className="w-4 h-4" style={{ background: t.tokens.accent }} />
                            <span className="w-4 h-4" style={{ background: t.tokens.textPrimary }} />
                          </div>
                          <span className="font-medium text-fg-primary">{t.name}</span>
                          {isApplied && <Badge tone="accent">Active</Badge>}
                          {isPreviewing && <Badge tone="warn">Preview</Badge>}
                        </div>
                        <div className="flex items-center gap-1.5">
                          <Button
                            size="xs"
                            variant="ghost"
                            onClick={() => setPreviewTheme(isPreviewing ? null : t.id)}
                          >
                            <Eye className="w-3 h-3" /> {isPreviewing ? "Stop" : "Preview"}
                          </Button>
                          <Button
                            size="xs"
                            variant={isApplied ? "default" : "primary"}
                            onClick={() => applyTheme(t.id)}
                          >
                            <Check className="w-3 h-3" /> Apply
                          </Button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              </section>

              <section className="border border-border bg-surface divide-y divide-border-subtle">
                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">UI Scaling</span>
                  <div className="flex items-center gap-2">
                    <Button size="xs" onClick={zoomOut}>
                      -
                    </Button>
                    <input
                      type="range"
                      min={75}
                      max={150}
                      step={5}
                      value={Math.round(prefs.uiScale * 100)}
                      onChange={(e) =>
                        updatePrefs((p) => ({ ...p, uiScale: Number(e.target.value) / 100 }))
                      }
                      className="w-32 accent-accent"
                    />
                    <Button size="xs" onClick={zoomIn}>
                      +
                    </Button>
                    <Button size="xs" variant="ghost" onClick={resetZoom} className="font-mono w-14">
                      {Math.round(prefs.uiScale * 100)}%
                    </Button>
                  </div>
                </div>

                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Interface Font</span>
                  <Select
                    value={prefs.uiFont}
                    onChange={(e) => updatePrefs((p) => ({ ...p, uiFont: e.target.value }))}
                    className="w-44"
                  >
                    <option value="Segoe UI">Segoe UI</option>
                    <option value="Inter">Inter</option>
                    <option value="system-ui">System Default</option>
                  </Select>
                </div>

                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Interface Density</span>
                  <Select
                    value={prefs.density}
                    onChange={(e) =>
                      updatePrefs((p) => ({
                        ...p,
                        density: e.target.value as "compact" | "comfortable",
                      }))
                    }
                    className="w-44"
                  >
                    <option value="compact">Compact</option>
                    <option value="comfortable">Comfortable</option>
                  </Select>
                </div>
              </section>
            </>
          )}

          {section === "layout" && (
            <>
              <section className="border border-border bg-surface">
                <PanelHeader
                  title="Workspace Presets"
                  right={
                    <Button size="xs" onClick={resetLayout}>
                      <RotateCcw className="w-3 h-3" /> Reset Layout
                    </Button>
                  }
                />
                <div className="p-3 flex flex-wrap gap-2">
                  {PRESETS.map((preset) => (
                    <Button
                      key={preset.id}
                      size="sm"
                      variant={prefs.layoutPreset === preset.id ? "primary" : "default"}
                      onClick={() => applyLayoutPreset(preset.id)}
                    >
                      {preset.label}
                    </Button>
                  ))}
                </div>
              </section>

              <section className="border border-border bg-surface divide-y divide-border-subtle">
                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Primary Sidebar Position</span>
                  <Select
                    value={prefs.sidebarPosition}
                    onChange={(e) => {
                      const pos = e.target.value as "left" | "right";
                      updatePrefs((p) => ({
                        ...p,
                        sidebarPosition: pos,
                        layoutPreset: pos === "right" ? "sidebar-right" : "default",
                      }));
                    }}
                    className="w-40"
                  >
                    <option value="left">Left</option>
                    <option value="right">Right</option>
                  </Select>
                </div>

                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Show Primary Sidebar</span>
                  <Checkbox
                    checked={prefs.sidebarVisible}
                    onChange={(checked) => updatePrefs((p) => ({ ...p, sidebarVisible: checked }))}
                  />
                </div>

                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Show Bottom Console Panel</span>
                  <Checkbox
                    checked={prefs.bottomPanelVisible}
                    onChange={(checked) =>
                      updatePrefs((p) => ({ ...p, bottomPanelVisible: checked }))
                    }
                  />
                </div>

                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Processes: Show Inspector Panel</span>
                  <Checkbox
                    checked={prefs.defaultVisiblePanels.processesInspector}
                    onChange={(checked) =>
                      updatePrefs((p) => ({
                        ...p,
                        defaultVisiblePanels: {
                          ...p.defaultVisiblePanels,
                          processesInspector: checked,
                        },
                      }))
                    }
                  />
                </div>

                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Debugger: Show Variables & Stack Panel</span>
                  <Checkbox
                    checked={prefs.defaultVisiblePanels.debuggerSidePanel}
                    onChange={(checked) =>
                      updatePrefs((p) => ({
                        ...p,
                        defaultVisiblePanels: {
                          ...p.defaultVisiblePanels,
                          debuggerSidePanel: checked,
                        },
                      }))
                    }
                  />
                </div>

                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Debugger: Show Evaluation Console</span>
                  <Checkbox
                    checked={prefs.defaultVisiblePanels.debuggerConsole}
                    onChange={(checked) =>
                      updatePrefs((p) => ({
                        ...p,
                        defaultVisiblePanels: {
                          ...p.defaultVisiblePanels,
                          debuggerConsole: checked,
                        },
                      }))
                    }
                  />
                </div>

                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Workflows: Show Canvas MiniMap</span>
                  <Checkbox
                    checked={prefs.defaultVisiblePanels.workflowMinimap}
                    onChange={(checked) =>
                      updatePrefs((p) => ({
                        ...p,
                        defaultVisiblePanels: {
                          ...p.defaultVisiblePanels,
                          workflowMinimap: checked,
                        },
                      }))
                    }
                  />
                </div>
              </section>
            </>
          )}

          {section === "editor" && (
            <section className="border border-border bg-surface divide-y divide-border-subtle">
              <div className="p-3 flex items-center justify-between gap-4">
                <span className="font-medium text-fg-primary">Font Size</span>
                <div className="flex items-center gap-2 font-mono">
                  <input
                    type="range"
                    min={10}
                    max={24}
                    step={1}
                    value={prefs.editor.fontSize}
                    onChange={(e) =>
                      updatePrefs((p) => ({
                        ...p,
                        editor: { ...p.editor, fontSize: Number(e.target.value) },
                      }))
                    }
                    className="w-36 accent-accent"
                  />
                  <span className="w-10 text-right">{prefs.editor.fontSize}px</span>
                </div>
              </div>

              <div className="p-3 flex items-center justify-between gap-4">
                <span className="font-medium text-fg-primary">Font Family</span>
                <Select
                  value={prefs.editor.fontFamily}
                  onChange={(e) =>
                    updatePrefs((p) => ({
                      ...p,
                      editor: { ...p.editor, fontFamily: e.target.value },
                    }))
                  }
                  className="w-72 font-mono"
                >
                  <option value="JetBrains Mono, Cascadia Code, Consolas, monospace">JetBrains Mono</option>
                  <option value="Cascadia Code, Consolas, monospace">Cascadia Code</option>
                  <option value="Consolas, monospace">Consolas</option>
                  <option value="Fira Code, Consolas, monospace">Fira Code</option>
                </Select>
              </div>

              <div className="p-3 flex items-center justify-between gap-4">
                <span className="font-medium text-fg-primary">Line Spacing</span>
                <div className="flex items-center gap-2 font-mono">
                  <input
                    type="range"
                    min={12}
                    max={20}
                    step={1}
                    value={Math.round(prefs.editor.lineHeight * 10)}
                    onChange={(e) =>
                      updatePrefs((p) => ({
                        ...p,
                        editor: { ...p.editor, lineHeight: Number(e.target.value) / 10 },
                      }))
                    }
                    className="w-36 accent-accent"
                  />
                  <span className="w-10 text-right">{prefs.editor.lineHeight.toFixed(1)}</span>
                </div>
              </div>

              <div className="p-3 flex items-center justify-between gap-4">
                <span className="font-medium text-fg-primary">Word Wrap</span>
                <Select
                  value={prefs.editor.wordWrap}
                  onChange={(e) =>
                    updatePrefs((p) => ({
                      ...p,
                      editor: { ...p.editor, wordWrap: e.target.value as "off" | "on" },
                    }))
                  }
                  className="w-36"
                >
                  <option value="off">Off</option>
                  <option value="on">On</option>
                </Select>
              </div>

              <div className="p-3 flex items-center justify-between gap-4">
                <span className="font-medium text-fg-primary">Show Line Numbers</span>
                <Checkbox
                  checked={prefs.editor.lineNumbers === "on"}
                  onChange={(checked) =>
                    updatePrefs((p) => ({
                      ...p,
                      editor: { ...p.editor, lineNumbers: checked ? "on" : "off" },
                    }))
                  }
                />
              </div>

              <div className="p-3 flex items-center justify-between gap-4">
                <span className="font-medium text-fg-primary">Show Editor Minimap</span>
                <Checkbox
                  checked={prefs.editor.minimap}
                  onChange={(checked) =>
                    updatePrefs((p) => ({
                      ...p,
                      editor: { ...p.editor, minimap: checked },
                    }))
                  }
                />
              </div>
            </section>
          )}

          {section === "general" && (
            <>
              <section className="border border-border bg-surface divide-y divide-border-subtle">
                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Default Workspace Directory</span>
                  <div className="flex items-center gap-1.5">
                    <Input
                      value={appSettings.workspace_dir}
                      onChange={(e) => setAppSettings({ ...appSettings, workspace_dir: e.target.value })}
                      className="w-72 font-mono"
                    />
                    <Button
                      size="xs"
                      onClick={async () => {
                        try {
                          const picked = await backend.dialogBrowseDirectory("Select Default Workspace Directory");
                          if (picked) setAppSettings({ ...appSettings, workspace_dir: picked });
                        } catch (e) {
                          setError(e instanceof Error ? e.message : String(e));
                        }
                      }}
                      title="Select workspace directory in File Explorer"
                    >
                      <FolderOpen className="w-3 h-3" /> Select
                    </Button>
                  </div>
                </div>
                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Default Instrumentation Level</span>
                  <Select
                    value={appSettings.default_instrumentation}
                    onChange={(e) =>
                      setAppSettings({
                        ...appSettings,
                        default_instrumentation: e.target.value as AppSettings["default_instrumentation"],
                      })
                    }
                    className="w-40"
                  >
                    <option value="basic">Basic</option>
                    <option value="standard">Standard</option>
                    <option value="detailed">Detailed</option>
                    <option value="deep">Deep</option>
                  </Select>
                </div>
                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Log Level</span>
                  <Select
                    value={appSettings.log_level}
                    onChange={(e) => setAppSettings({ ...appSettings, log_level: e.target.value })}
                    className="w-40"
                  >
                    <option value="error">error</option>
                    <option value="warn">warn</option>
                    <option value="info">info</option>
                    <option value="debug">debug</option>
                  </Select>
                </div>
                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Redact secrets in snapshots and exports</span>
                  <Checkbox
                    checked={appSettings.redact_secrets}
                    onChange={(checked) => setAppSettings({ ...appSettings, redact_secrets: checked })}
                  />
                </div>
                <div className="p-3 flex items-center justify-between gap-4">
                  <span className="font-medium text-fg-primary">Saved Preferences</span>
                  <div className="flex items-center gap-2">
                    <Button size="xs" onClick={exportPreferences}>
                      <Download className="w-3 h-3" /> Export JSON
                    </Button>
                    <Button
                      size="xs"
                      variant="danger"
                      onClick={() => {
                        resetAllDefaults();
                        setSavedMsg("Restored all UI preferences to defaults.");
                      }}
                    >
                      <RotateCcw className="w-3 h-3" /> Restore Defaults
                    </Button>
                  </div>
                </div>
              </section>

              <section className="border border-border bg-surface">
                <PanelHeader title="Keyboard Shortcuts" />
                <table className="w-full text-xs border-collapse">
                  <tbody className="divide-y divide-border-subtle">
                    {SHORTCUTS.map(([keys, desc]) => (
                      <tr key={keys}>
                        <td className="px-3 py-1.5 font-mono text-accent-bright w-48">{keys}</td>
                        <td className="px-3 py-1.5 text-fg-secondary">{desc}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </section>
            </>
          )}
        </main>
      </div>
    </div>
  );
};
