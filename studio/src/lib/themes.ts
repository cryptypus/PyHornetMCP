import type { Monaco } from "@monaco-editor/react";

export type ThemeId =
  | "pyhornet-dark"
  | "pyhornet-light"
  | "midnight"
  | "monokai"
  | "high-contrast";

export interface ThemeDefinition {
  id: ThemeId;
  name: string;
  isDark: boolean;
  monacoBase: "vs-dark" | "vs" | "hc-black";
  tokens: {
    bgApp: string;
    bgSidebar: string;
    bgSurface: string;
    bgPanel: string;
    bgElevated: string;
    bgHover: string;
    bgSelected: string;
    borderSubtle: string;
    borderDefault: string;
    borderStrong: string;
    textPrimary: string;
    textSecondary: string;
    textMuted: string;
    accent: string;
    accentBright: string;
    accentMuted: string;
    warning: string;
    danger: string;
    info: string;
  };
  monacoSyntax: {
    comment: string;
    keyword: string;
    string: string;
    number: string;
    type: string;
    function: string;
  };
}

export const THEMES: Record<ThemeId, ThemeDefinition> = {
  "pyhornet-dark": {
    id: "pyhornet-dark",
    name: "PyHornet Dark",
    isDark: true,
    monacoBase: "vs-dark",
    tokens: {
      bgApp: "#111315",
      bgSidebar: "#14171a",
      bgSurface: "#181c20",
      bgPanel: "#1c2026",
      bgElevated: "#22272e",
      bgHover: "#262c34",
      bgSelected: "#1b2e26",
      borderSubtle: "#232830",
      borderDefault: "#2b313a",
      borderStrong: "#39414d",
      textPrimary: "#e6edf3",
      textSecondary: "#9ba3ae",
      textMuted: "#6b7280",
      accent: "#10b981",
      accentBright: "#34d399",
      accentMuted: "#064e3b",
      warning: "#f59e0b",
      danger: "#ef4444",
      info: "#38bdf8",
    },
    monacoSyntax: {
      comment: "6b7280",
      keyword: "34d399",
      string: "fbbf24",
      number: "38bdf8",
      type: "60a5fa",
      function: "e6edf3",
    },
  },
  "pyhornet-light": {
    id: "pyhornet-light",
    name: "PyHornet Light",
    isDark: false,
    monacoBase: "vs",
    tokens: {
      bgApp: "#f6f8fa",
      bgSidebar: "#eef1f5",
      bgSurface: "#ffffff",
      bgPanel: "#f9fafb",
      bgElevated: "#ffffff",
      bgHover: "#e6ebf1",
      bgSelected: "#dcfce7",
      borderSubtle: "#e2e8f0",
      borderDefault: "#cbd5e1",
      borderStrong: "#94a3b8",
      textPrimary: "#0f172a",
      textSecondary: "#475569",
      textMuted: "#64748b",
      accent: "#059669",
      accentBright: "#047857",
      accentMuted: "#d1fae5",
      warning: "#d97706",
      danger: "#dc2626",
      info: "#0284c7",
    },
    monacoSyntax: {
      comment: "64748b",
      keyword: "059669",
      string: "b45309",
      number: "0284c7",
      type: "1d4ed8",
      function: "0f172a",
    },
  },
  midnight: {
    id: "midnight",
    name: "Midnight",
    isDark: true,
    monacoBase: "vs-dark",
    tokens: {
      bgApp: "#090d16",
      bgSidebar: "#0d1320",
      bgSurface: "#101829",
      bgPanel: "#141f33",
      bgElevated: "#19263e",
      bgHover: "#1e2e4a",
      bgSelected: "#132c3d",
      borderSubtle: "#1b2840",
      borderDefault: "#243554",
      borderStrong: "#354d78",
      textPrimary: "#e2e8f0",
      textSecondary: "#94a3b8",
      textMuted: "#64748b",
      accent: "#38bdf8",
      accentBright: "#7dd3fc",
      accentMuted: "#0c4a6e",
      warning: "#fbbf24",
      danger: "#f87171",
      info: "#60a5fa",
    },
    monacoSyntax: {
      comment: "64748b",
      keyword: "7dd3fc",
      string: "a5f3fc",
      number: "fbbf24",
      type: "c084fc",
      function: "e2e8f0",
    },
  },
  monokai: {
    id: "monokai",
    name: "Monokai",
    isDark: true,
    monacoBase: "vs-dark",
    tokens: {
      bgApp: "#1e1f1c",
      bgSidebar: "#22231f",
      bgSurface: "#272822",
      bgPanel: "#2d2e27",
      bgElevated: "#34352d",
      bgHover: "#3b3c33",
      bgSelected: "#3a3622",
      borderSubtle: "#33342c",
      borderDefault: "#414339",
      borderStrong: "#595b4e",
      textPrimary: "#f8f8f2",
      textSecondary: "#c2c2b6",
      textMuted: "#75715e",
      accent: "#a6e22e",
      accentBright: "#b8f042",
      accentMuted: "#364615",
      warning: "#fd971f",
      danger: "#f92672",
      info: "#66d9ef",
    },
    monacoSyntax: {
      comment: "75715e",
      keyword: "f92672",
      string: "e6db74",
      number: "ae81ff",
      type: "66d9ef",
      function: "a6e22e",
    },
  },
  "high-contrast": {
    id: "high-contrast",
    name: "High Contrast",
    isDark: true,
    monacoBase: "hc-black",
    tokens: {
      bgApp: "#000000",
      bgSidebar: "#050505",
      bgSurface: "#0a0a0a",
      bgPanel: "#121212",
      bgElevated: "#1a1a1a",
      bgHover: "#242424",
      bgSelected: "#00331e",
      borderSubtle: "#4b5563",
      borderDefault: "#9ca3af",
      borderStrong: "#facc15",
      textPrimary: "#ffffff",
      textSecondary: "#e5e7eb",
      textMuted: "#d1d5db",
      accent: "#facc15",
      accentBright: "#fde047",
      accentMuted: "#422006",
      warning: "#fb923c",
      danger: "#ff5555",
      info: "#38bdf8",
    },
    monacoSyntax: {
      comment: "9ca3af",
      keyword: "fde047",
      string: "4ade80",
      number: "38bdf8",
      type: "f472b6",
      function: "ffffff",
    },
  },
};

export const THEME_LIST: ThemeDefinition[] = Object.values(THEMES);

export function isValidThemeId(val: unknown): val is ThemeId {
  return typeof val === "string" && val in THEMES;
}

export function applyThemeToDocument(themeId: ThemeId): void {
  const theme = THEMES[themeId] ?? THEMES["pyhornet-dark"];
  const root = document.documentElement;
  root.classList.remove("dark", "light");
  root.classList.add(theme.isDark ? "dark" : "light");
  root.setAttribute("data-theme", theme.id);

  const t = theme.tokens;
  root.style.setProperty("--bg-app", t.bgApp);
  root.style.setProperty("--bg-sidebar", t.bgSidebar);
  root.style.setProperty("--bg-surface", t.bgSurface);
  root.style.setProperty("--bg-panel", t.bgPanel);
  root.style.setProperty("--bg-elevated", t.bgElevated);
  root.style.setProperty("--bg-hover", t.bgHover);
  root.style.setProperty("--bg-selected", t.bgSelected);
  root.style.setProperty("--border-subtle", t.borderSubtle);
  root.style.setProperty("--border-default", t.borderDefault);
  root.style.setProperty("--border-strong", t.borderStrong);
  root.style.setProperty("--text-primary", t.textPrimary);
  root.style.setProperty("--text-secondary", t.textSecondary);
  root.style.setProperty("--text-muted", t.textMuted);
  root.style.setProperty("--accent", t.accent);
  root.style.setProperty("--accent-bright", t.accentBright);
  root.style.setProperty("--accent-muted", t.accentMuted);
  root.style.setProperty("--warning", t.warning);
  root.style.setProperty("--danger", t.danger);
  root.style.setProperty("--info", t.info);
}

let registeredMonacoThemes = false;

export function ensureMonacoThemes(monaco: Monaco): void {
  if (registeredMonacoThemes) return;
  registeredMonacoThemes = true;
  for (const theme of THEME_LIST) {
    monaco.editor.defineTheme(`pyhornet-${theme.id}`, {
      base: theme.monacoBase,
      inherit: true,
      rules: [
        { token: "comment", foreground: theme.monacoSyntax.comment },
        { token: "keyword", foreground: theme.monacoSyntax.keyword },
        { token: "string", foreground: theme.monacoSyntax.string },
        { token: "number", foreground: theme.monacoSyntax.number },
        { token: "type", foreground: theme.monacoSyntax.type },
        { token: "identifier", foreground: theme.monacoSyntax.function },
      ],
      colors: {
        "editor.background": theme.tokens.bgApp,
        "editor.foreground": theme.tokens.textPrimary,
        "editorLineNumber.foreground": theme.tokens.textMuted,
        "editorLineNumber.activeForeground": theme.tokens.textPrimary,
        "editor.lineHighlightBackground": theme.tokens.bgPanel,
        "editorCursor.foreground": theme.tokens.accentBright,
        "editor.selectionBackground": theme.tokens.bgSelected,
        "editorWidget.background": theme.tokens.bgSurface,
        "editorWidget.border": theme.tokens.borderDefault,
      },
    });
  }
}

export function monacoThemeName(themeId: ThemeId): string {
  return `pyhornet-${themeId}`;
}
