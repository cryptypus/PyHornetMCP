import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from "react";
import { backend, isTauriRuntime } from "./tauri";
import {
  applyThemeToDocument,
  isValidThemeId,
  THEMES,
  type ThemeDefinition,
  type ThemeId,
} from "./themes";

export type DensityMode = "compact" | "comfortable";
export type SidebarPosition = "left" | "right";
export type LayoutPreset =
  | "default"
  | "sidebar-right"
  | "editor-focus"
  | "editor-terminal"
  | "debug-expanded";

export interface EditorPreferences {
  fontSize: number;
  fontFamily: string;
  lineHeight: number;
  wordWrap: "off" | "on";
  minimap: boolean;
  lineNumbers: "on" | "off";
}

export interface PanelSizes {
  sidebarWidth: number;
  bottomPanelHeight: number;
  processesInspectorHeight: number;
  projectsListWidth: number;
  debuggerLeftWidth: number;
  debuggerStackHeight: number;
  debuggerConsoleHeight: number;
  profilerSessionsWidth: number;
  profilerTopHeight: number;
  workflowsPaletteWidth: number;
  workflowsInspectorWidth: number;
  eventsMetaWidth: number;
  scriptsListWidth: number;
  scriptsOutputHeight: number;
  injectionLeftWidth: number;
  injectionProcessHeight: number;
  injectionOutputHeight: number;
  inspectorLeftWidth: number;
  inspectorRightWidth: number;
  inspectorBottomHeight: number;
}

export interface DefaultVisiblePanels {
  processesInspector: boolean;
  debuggerSidePanel: boolean;
  debuggerConsole: boolean;
  workflowsPalette: boolean;
  workflowsInspector: boolean;
  workflowMinimap: boolean;
}

export interface WorkspacePreferences {
  schemaVersion: number;
  theme: ThemeId;
  uiScale: number;
  density: DensityMode;
  uiFont: string;
  sidebarVisible: boolean;
  sidebarPosition: SidebarPosition;
  bottomPanelVisible: boolean;
  layoutPreset: LayoutPreset;
  panelSizes: PanelSizes;
  defaultVisiblePanels: DefaultVisiblePanels;
  editor: EditorPreferences;
}

export const DEFAULT_PREFERENCES: WorkspacePreferences = {
  schemaVersion: 1,
  theme: "pyhornet-dark",
  uiScale: 1.0,
  density: "compact",
  uiFont: "Segoe UI",
  sidebarVisible: true,
  sidebarPosition: "left",
  bottomPanelVisible: false,
  layoutPreset: "default",
  panelSizes: {
    sidebarWidth: 196,
    bottomPanelHeight: 196,
    processesInspectorHeight: 240,
    projectsListWidth: 260,
    debuggerLeftWidth: 340,
    debuggerStackHeight: 210,
    debuggerConsoleHeight: 190,
    profilerSessionsWidth: 250,
    profilerTopHeight: 240,
    workflowsPaletteWidth: 205,
    workflowsInspectorWidth: 280,
    eventsMetaWidth: 340,
    scriptsListWidth: 240,
    scriptsOutputHeight: 210,
    injectionLeftWidth: 340,
    injectionProcessHeight: 260,
    injectionOutputHeight: 230,
    inspectorLeftWidth: 270,
    inspectorRightWidth: 330,
    inspectorBottomHeight: 190,
  },
  defaultVisiblePanels: {
    processesInspector: true,
    debuggerSidePanel: true,
    debuggerConsole: true,
    workflowsPalette: true,
    workflowsInspector: true,
    workflowMinimap: true,
  },
  editor: {
    fontSize: 13,
    fontFamily: "JetBrains Mono, Cascadia Code, Consolas, monospace",
    lineHeight: 1.5,
    wordWrap: "off",
    minimap: false,
    lineNumbers: "on",
  },
};

const STORAGE_KEY = "pyhornet.workspace.prefs.v1";

function clamp(val: unknown, min: number, max: number, fallback: number): number {
  if (typeof val !== "number" || !Number.isFinite(val)) return fallback;
  return Math.min(max, Math.max(min, val));
}

function boolOr(val: unknown, fallback: boolean): boolean {
  return typeof val === "boolean" ? val : fallback;
}

/** Validate raw loaded JSON and gracefully recover from missing or corrupted fields. */
export function validatePreferences(raw: unknown): WorkspacePreferences {
  if (!raw || typeof raw !== "object") return DEFAULT_PREFERENCES;
  const obj = raw as Record<string, unknown>;
  const ps = (obj.panelSizes && typeof obj.panelSizes === "object"
    ? obj.panelSizes
    : {}) as Record<string, unknown>;
  const dp = (obj.defaultVisiblePanels && typeof obj.defaultVisiblePanels === "object"
    ? obj.defaultVisiblePanels
    : {}) as Record<string, unknown>;
  const ed = (obj.editor && typeof obj.editor === "object"
    ? obj.editor
    : {}) as Record<string, unknown>;

  const d = DEFAULT_PREFERENCES;
  return {
    schemaVersion: 1,
    theme: isValidThemeId(obj.theme) ? obj.theme : d.theme,
    uiScale: Math.round(clamp(obj.uiScale, 0.75, 1.5, d.uiScale) * 100) / 100,
    density: obj.density === "comfortable" ? "comfortable" : "compact",
    uiFont:
      typeof obj.uiFont === "string" && obj.uiFont.trim().length > 0
        ? obj.uiFont
        : d.uiFont,
    sidebarVisible: boolOr(obj.sidebarVisible, d.sidebarVisible),
    sidebarPosition: obj.sidebarPosition === "right" ? "right" : "left",
    bottomPanelVisible: boolOr(obj.bottomPanelVisible, d.bottomPanelVisible),
    layoutPreset:
      obj.layoutPreset === "sidebar-right" ||
      obj.layoutPreset === "editor-focus" ||
      obj.layoutPreset === "editor-terminal" ||
      obj.layoutPreset === "debug-expanded"
        ? obj.layoutPreset
        : "default",
    panelSizes: {
      sidebarWidth: clamp(ps.sidebarWidth, 150, 360, d.panelSizes.sidebarWidth),
      bottomPanelHeight: clamp(ps.bottomPanelHeight, 110, 440, d.panelSizes.bottomPanelHeight),
      processesInspectorHeight: clamp(ps.processesInspectorHeight, 120, 460, d.panelSizes.processesInspectorHeight),
      projectsListWidth: clamp(ps.projectsListWidth, 180, 420, d.panelSizes.projectsListWidth),
      debuggerLeftWidth: clamp(ps.debuggerLeftWidth, 220, 560, d.panelSizes.debuggerLeftWidth),
      debuggerStackHeight: clamp(ps.debuggerStackHeight, 110, 420, d.panelSizes.debuggerStackHeight),
      debuggerConsoleHeight: clamp(ps.debuggerConsoleHeight, 110, 420, d.panelSizes.debuggerConsoleHeight),
      profilerSessionsWidth: clamp(ps.profilerSessionsWidth, 180, 380, d.panelSizes.profilerSessionsWidth),
      profilerTopHeight: clamp(ps.profilerTopHeight, 140, 440, d.panelSizes.profilerTopHeight),
      workflowsPaletteWidth: clamp(ps.workflowsPaletteWidth, 160, 320, d.panelSizes.workflowsPaletteWidth),
      workflowsInspectorWidth: clamp(ps.workflowsInspectorWidth, 220, 460, d.panelSizes.workflowsInspectorWidth),
      eventsMetaWidth: clamp(ps.eventsMetaWidth, 220, 540, d.panelSizes.eventsMetaWidth),
      scriptsListWidth: clamp(ps.scriptsListWidth, 170, 380, d.panelSizes.scriptsListWidth),
      scriptsOutputHeight: clamp(ps.scriptsOutputHeight, 120, 420, d.panelSizes.scriptsOutputHeight),
      injectionLeftWidth: clamp(ps.injectionLeftWidth, 240, 560, d.panelSizes.injectionLeftWidth),
      injectionProcessHeight: clamp(ps.injectionProcessHeight, 140, 480, d.panelSizes.injectionProcessHeight),
      injectionOutputHeight: clamp(ps.injectionOutputHeight, 130, 480, d.panelSizes.injectionOutputHeight),
      inspectorLeftWidth: clamp(ps.inspectorLeftWidth, 190, 480, d.panelSizes.inspectorLeftWidth),
      inspectorRightWidth: clamp(ps.inspectorRightWidth, 220, 560, d.panelSizes.inspectorRightWidth),
      inspectorBottomHeight: clamp(ps.inspectorBottomHeight, 110, 420, d.panelSizes.inspectorBottomHeight),
    },
    defaultVisiblePanels: {
      processesInspector: boolOr(dp.processesInspector, d.defaultVisiblePanels.processesInspector),
      debuggerSidePanel: boolOr(dp.debuggerSidePanel, d.defaultVisiblePanels.debuggerSidePanel),
      debuggerConsole: boolOr(dp.debuggerConsole, d.defaultVisiblePanels.debuggerConsole),
      workflowsPalette: boolOr(dp.workflowsPalette, d.defaultVisiblePanels.workflowsPalette),
      workflowsInspector: boolOr(dp.workflowsInspector, d.defaultVisiblePanels.workflowsInspector),
      workflowMinimap: boolOr(dp.workflowMinimap, d.defaultVisiblePanels.workflowMinimap),
    },
    editor: {
      fontSize: Math.round(clamp(ed.fontSize, 10, 24, d.editor.fontSize)),
      fontFamily:
        typeof ed.fontFamily === "string" && ed.fontFamily.trim().length > 0
          ? ed.fontFamily
          : d.editor.fontFamily,
      lineHeight: Math.round(clamp(ed.lineHeight, 1.2, 2.0, d.editor.lineHeight) * 10) / 10,
      wordWrap: ed.wordWrap === "on" ? "on" : "off",
      minimap: boolOr(ed.minimap, d.editor.minimap),
      lineNumbers: ed.lineNumbers === "off" ? "off" : "on",
    },
  };
}

function loadLocalPreferences(): WorkspacePreferences {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return DEFAULT_PREFERENCES;
    return validatePreferences(JSON.parse(raw));
  } catch {
    return DEFAULT_PREFERENCES;
  }
}

interface WorkspaceContextValue {
  prefs: WorkspacePreferences;
  activeThemeId: ThemeId;
  activeTheme: ThemeDefinition;
  previewTheme: ThemeId | null;
  setPreviewTheme: (id: ThemeId | null) => void;
  updatePrefs: (updater: (prev: WorkspacePreferences) => WorkspacePreferences) => void;
  setPanelSize: <K extends keyof PanelSizes>(key: K, value: number) => void;
  applyLayoutPreset: (preset: LayoutPreset) => void;
  resetLayout: () => void;
  resetAllDefaults: () => void;
  zoomIn: () => void;
  zoomOut: () => void;
  resetZoom: () => void;
  toggleSidebar: () => void;
  toggleBottomPanel: () => void;
}

const WorkspaceContext = createContext<WorkspaceContextValue | null>(null);

export const WorkspaceProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [prefs, setPrefs] = useState<WorkspacePreferences>(loadLocalPreferences);
  const [previewTheme, setPreviewTheme] = useState<ThemeId | null>(null);
  const [hydratedFromDb, setHydratedFromDb] = useState(!isTauriRuntime());

  // Load persisted SQLite preferences when running inside native Tauri Studio.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    backend
      .getUiPreferences()
      .then((saved) => {
        if (saved) {
          setPrefs(validatePreferences(saved));
        }
      })
      .catch(() => {})
      .finally(() => setHydratedFromDb(true));
  }, []);

  const activeThemeId: ThemeId = previewTheme ?? prefs.theme;
  const activeTheme = THEMES[activeThemeId];

  // Apply theme CSS variables, UI font, and density class to document root.
  useEffect(() => {
    applyThemeToDocument(activeThemeId);
  }, [activeThemeId]);

  useEffect(() => {
    const root = document.documentElement;
    root.classList.remove("density-compact", "density-comfortable");
    root.classList.add(prefs.density === "comfortable" ? "density-comfortable" : "density-compact");
    root.style.setProperty("--font-ui", `"${prefs.uiFont}", Inter, "Segoe UI", system-ui, sans-serif`);
  }, [prefs.density, prefs.uiFont]);

  // Persist validated preferences locally and to SQLite (debounced).
  useEffect(() => {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
    } catch {}
    if (!hydratedFromDb || !isTauriRuntime()) return;
    const timer = window.setTimeout(() => {
      backend
        .saveUiPreferences(prefs as unknown as Record<string, unknown>)
        .catch(() => {});
    }, 250);
    return () => window.clearTimeout(timer);
  }, [prefs, hydratedFromDb]);

  const updatePrefs = useCallback(
    (updater: (prev: WorkspacePreferences) => WorkspacePreferences) => {
      setPrefs((prev) => validatePreferences(updater(prev)));
    },
    []
  );

  const setPanelSize = useCallback(
    <K extends keyof PanelSizes>(key: K, value: number) => {
      updatePrefs((prev) => ({
        ...prev,
        panelSizes: { ...prev.panelSizes, [key]: Math.round(value) },
      }));
    },
    [updatePrefs]
  );

  const zoomIn = useCallback(() => {
    updatePrefs((p) => ({ ...p, uiScale: Math.min(1.5, Math.round((p.uiScale + 0.05) * 100) / 100) }));
  }, [updatePrefs]);

  const zoomOut = useCallback(() => {
    updatePrefs((p) => ({ ...p, uiScale: Math.max(0.75, Math.round((p.uiScale - 0.05) * 100) / 100) }));
  }, [updatePrefs]);

  const resetZoom = useCallback(() => {
    updatePrefs((p) => ({ ...p, uiScale: 1.0 }));
  }, [updatePrefs]);

  const toggleSidebar = useCallback(() => {
    updatePrefs((p) => ({ ...p, sidebarVisible: !p.sidebarVisible }));
  }, [updatePrefs]);

  const toggleBottomPanel = useCallback(() => {
    updatePrefs((p) => ({ ...p, bottomPanelVisible: !p.bottomPanelVisible }));
  }, [updatePrefs]);

  const applyLayoutPreset = useCallback(
    (preset: LayoutPreset) => {
      updatePrefs((p) => {
        switch (preset) {
          case "sidebar-right":
            return {
              ...p,
              layoutPreset: preset,
              sidebarVisible: true,
              sidebarPosition: "right",
              bottomPanelVisible: false,
            };
          case "editor-focus":
            return {
              ...p,
              layoutPreset: preset,
              sidebarVisible: false,
              bottomPanelVisible: false,
              defaultVisiblePanels: {
                ...p.defaultVisiblePanels,
                debuggerSidePanel: false,
                debuggerConsole: false,
                workflowsPalette: false,
                workflowsInspector: false,
              },
            };
          case "editor-terminal":
            return {
              ...p,
              layoutPreset: preset,
              sidebarVisible: true,
              sidebarPosition: "left",
              bottomPanelVisible: true,
              panelSizes: { ...p.panelSizes, bottomPanelHeight: 220 },
            };
          case "debug-expanded":
            return {
              ...p,
              layoutPreset: preset,
              sidebarVisible: true,
              sidebarPosition: "left",
              bottomPanelVisible: false,
              panelSizes: {
                ...p.panelSizes,
                sidebarWidth: 170,
                debuggerLeftWidth: 400,
                debuggerConsoleHeight: 210,
              },
              defaultVisiblePanels: {
                ...p.defaultVisiblePanels,
                debuggerSidePanel: true,
                debuggerConsole: true,
              },
            };
          case "default":
          default:
            return {
              ...p,
              layoutPreset: "default",
              sidebarVisible: DEFAULT_PREFERENCES.sidebarVisible,
              sidebarPosition: DEFAULT_PREFERENCES.sidebarPosition,
              bottomPanelVisible: DEFAULT_PREFERENCES.bottomPanelVisible,
              panelSizes: { ...DEFAULT_PREFERENCES.panelSizes },
              defaultVisiblePanels: { ...DEFAULT_PREFERENCES.defaultVisiblePanels },
            };
        }
      });
    },
    [updatePrefs]
  );

  const resetLayout = useCallback(() => applyLayoutPreset("default"), [applyLayoutPreset]);

  const resetAllDefaults = useCallback(() => {
    setPreviewTheme(null);
    setPrefs(DEFAULT_PREFERENCES);
  }, []);

  // Global keyboard shortcuts (Ctrl++, Ctrl+-, Ctrl+0, Ctrl+B, Ctrl+J) and Ctrl+Wheel scaling.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const key = e.key;
      const code = e.code;

      if (key === "+" || key === "=" || code === "Equal" || code === "NumpadAdd") {
        e.preventDefault();
        zoomIn();
      } else if (key === "-" || key === "_" || code === "Minus" || code === "NumpadSubtract") {
        e.preventDefault();
        zoomOut();
      } else if (key === "0" || code === "Digit0" || code === "Numpad0") {
        e.preventDefault();
        resetZoom();
      } else if (key.toLowerCase() === "b" && !e.shiftKey) {
        // Avoid hijacking bold/text shortcuts inside text inputs
        const tag = (e.target as HTMLElement | null)?.tagName;
        if (tag !== "INPUT" && tag !== "TEXTAREA") {
          e.preventDefault();
          toggleSidebar();
        }
      } else if (key.toLowerCase() === "j" && !e.shiftKey) {
        const tag = (e.target as HTMLElement | null)?.tagName;
        if (tag !== "INPUT" && tag !== "TEXTAREA") {
          e.preventDefault();
          toggleBottomPanel();
        }
      }
    };

    const onWheel = (e: WheelEvent) => {
      // Only intercept when Ctrl is held; normal editor/panel scrolling is completely untouched.
      if (!e.ctrlKey) return;
      e.preventDefault();
      if (e.deltaY < 0) {
        zoomIn();
      } else if (e.deltaY > 0) {
        zoomOut();
      }
    };

    window.addEventListener("keydown", onKeyDown, { capture: true });
    window.addEventListener("wheel", onWheel, { passive: false, capture: true });
    return () => {
      window.removeEventListener("keydown", onKeyDown, { capture: true });
      window.removeEventListener("wheel", onWheel, { capture: true });
    };
  }, [zoomIn, zoomOut, resetZoom, toggleSidebar, toggleBottomPanel]);

  const value = useMemo<WorkspaceContextValue>(
    () => ({
      prefs,
      activeThemeId,
      activeTheme,
      previewTheme,
      setPreviewTheme,
      updatePrefs,
      setPanelSize,
      applyLayoutPreset,
      resetLayout,
      resetAllDefaults,
      zoomIn,
      zoomOut,
      resetZoom,
      toggleSidebar,
      toggleBottomPanel,
    }),
    [
      prefs,
      activeThemeId,
      activeTheme,
      previewTheme,
      updatePrefs,
      setPanelSize,
      applyLayoutPreset,
      resetLayout,
      resetAllDefaults,
      zoomIn,
      zoomOut,
      resetZoom,
      toggleSidebar,
      toggleBottomPanel,
    ]
  );

  return <WorkspaceContext.Provider value={value}>{children}</WorkspaceContext.Provider>;
};

export function useWorkspace(): WorkspaceContextValue {
  const ctx = useContext(WorkspaceContext);
  if (!ctx) throw new Error("useWorkspace must be used inside WorkspaceProvider");
  return ctx;
}
