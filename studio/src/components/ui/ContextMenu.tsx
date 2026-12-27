import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  Copy,
  Scissors,
  ClipboardPaste,
  TextSelect,
  PanelLeft,
  PanelRight,
  PanelBottom,
  Command,
  ZoomIn,
  ZoomOut,
  RotateCcw,
} from "lucide-react";
import { useWorkspace } from "../../lib/workspace";
import { backend, isTauriRuntime } from "../../lib/tauri";

export interface MenuItem {
  id: string;
  label: string;
  shortcut?: string;
  icon?: React.ComponentType<{ className?: string }>;
  disabled?: boolean;
  danger?: boolean;
  onSelect: () => void;
}

export interface MenuGroup {
  items: MenuItem[];
}

interface MenuState {
  x: number;
  y: number;
  groups: MenuGroup[];
}

type CustomMenuHandler = (x: number, y: number, extraGroups: MenuGroup[]) => void;
let customMenuHandler: CustomMenuHandler | null = null;

/**
 * Open the global PyHornet context menu at a React/DOM MouseEvent position with
 * element-specific action groups prepended above standard workspace actions.
 */
export function showElementContextMenu(
  e: React.MouseEvent | MouseEvent,
  extraGroups: MenuGroup[]
): void {
  e.preventDefault();
  e.stopPropagation();
  if (customMenuHandler) {
    customMenuHandler(e.clientX, e.clientY, extraGroups);
  }
}

export async function copyToClipboard(text: string): Promise<boolean> {
  return writeClipboard(text);
}

interface Props {
  onOpenPalette: () => void;
  onToast: (msg: string) => void;
}

/** Update a React-controlled <input> or <textarea> value cleanly so onChange fires. */
function setNativeInputValue(
  el: HTMLInputElement | HTMLTextAreaElement,
  nextValue: string,
  caretPos: number
) {
  const proto =
    el instanceof HTMLTextAreaElement
      ? HTMLTextAreaElement.prototype
      : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
  if (setter) {
    setter.call(el, nextValue);
  } else {
    el.value = nextValue;
  }
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.focus();
  el.setSelectionRange(caretPos, caretPos);
}

async function writeClipboard(text: string): Promise<boolean> {
  if (isTauriRuntime()) {
    try {
      await backend.clipboardWriteText(text);
      return true;
    } catch {
      // Fall through to browser clipboard API
    }
  }
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    try {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand("copy");
      document.body.removeChild(ta);
      return ok;
    } catch {
      return false;
    }
  }
}

async function readClipboard(): Promise<string> {
  if (isTauriRuntime()) {
    return backend.clipboardReadText();
  }
  return navigator.clipboard.readText();
}

export const GlobalContextMenu: React.FC<Props> = ({ onOpenPalette, onToast }) => {
  const { prefs, updatePrefs, toggleSidebar, toggleBottomPanel, zoomIn, zoomOut, resetZoom } =
    useWorkspace();
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: 0, top: 0 });
  const [activeIndex, setActiveIndex] = useState<number>(-1);
  const menuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const buildWorkspaceGroups = (): MenuGroup[] => [
      {
        items: [
          {
            id: "toggle-sidebar",
            label: prefs.sidebarVisible ? "Hide Primary Sidebar" : "Show Primary Sidebar",
            shortcut: "Ctrl+B",
            icon: prefs.sidebarPosition === "left" ? PanelLeft : PanelRight,
            onSelect: toggleSidebar,
          },
          {
            id: "move-sidebar",
            label:
              prefs.sidebarPosition === "left" ? "Move Sidebar to Right" : "Move Sidebar to Left",
            icon: prefs.sidebarPosition === "left" ? PanelRight : PanelLeft,
            onSelect: () =>
              updatePrefs((p) => ({
                ...p,
                sidebarVisible: true,
                sidebarPosition: p.sidebarPosition === "left" ? "right" : "left",
                layoutPreset: p.sidebarPosition === "left" ? "sidebar-right" : "default",
              })),
          },
          {
            id: "toggle-bottom",
            label: prefs.bottomPanelVisible ? "Hide Bottom Panel" : "Show Bottom Panel",
            shortcut: "Ctrl+J",
            icon: PanelBottom,
            onSelect: toggleBottomPanel,
          },
        ],
      },
      {
        items: [
          {
            id: "palette",
            label: "Command Palette...",
            shortcut: "Ctrl+K",
            icon: Command,
            onSelect: onOpenPalette,
          },
          {
            id: "zoom-in",
            label: "Zoom In",
            shortcut: "Ctrl++",
            icon: ZoomIn,
            onSelect: zoomIn,
          },
          {
            id: "zoom-out",
            label: "Zoom Out",
            shortcut: "Ctrl+-",
            icon: ZoomOut,
            onSelect: zoomOut,
          },
          {
            id: "zoom-reset",
            label: `Reset Zoom (${Math.round(prefs.uiScale * 100)}%)`,
            shortcut: "Ctrl+0",
            icon: RotateCcw,
            disabled: Math.round(prefs.uiScale * 100) === 100,
            onSelect: resetZoom,
          },
        ],
      },
    ];

    customMenuHandler = (clientX: number, clientY: number, extraGroups: MenuGroup[]) => {
      const scale = prefs.uiScale || 1;
      const x = clientX / scale;
      const y = clientY / scale;
      setPos({ left: x, top: y });
      setActiveIndex(-1);
      setMenu({
        x,
        y,
        groups: [...extraGroups.filter((g) => g.items.length > 0), ...buildWorkspaceGroups()],
      });
    };

    const onContextMenu = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null;
      if (!target) return;

      // Let Monaco Editor render its own full code-editor context menu.
      if (target.closest(".monaco-editor")) {
        return;
      }

      e.preventDefault();
      e.stopPropagation();

      const scale = prefs.uiScale || 1;
      const clickX = e.clientX / scale;
      const clickY = e.clientY / scale;

      const editable = target.closest("input, textarea") as
        | HTMLInputElement
        | HTMLTextAreaElement
        | null;
      const isTextInput =
        editable !== null &&
        !(
          editable instanceof HTMLInputElement &&
          ["checkbox", "radio", "range", "button", "submit", "color"].includes(editable.type)
        );

      const selectionText = window.getSelection()?.toString() ?? "";
      const td = target.closest("td, th") as HTMLElement | null;
      const tr = target.closest("tr") as HTMLTableRowElement | null;
      const pre = target.closest("pre, code") as HTMLElement | null;

      const groups: MenuGroup[] = [];

      // Group 1: Clipboard & Selection actions
      if (isTextInput && editable) {
        const start = editable.selectionStart ?? 0;
        const end = editable.selectionEnd ?? 0;
        const selectedSlice = editable.value.slice(start, end);
        const hasSel = selectedSlice.length > 0;
        const readOnly = editable.readOnly || editable.disabled;

        groups.push({
          items: [
            {
              id: "cut",
              label: "Cut",
              shortcut: "Ctrl+X",
              icon: Scissors,
              disabled: !hasSel || readOnly,
              onSelect: async () => {
                if (!hasSel || readOnly) return;
                await writeClipboard(selectedSlice);
                const next = editable.value.slice(0, start) + editable.value.slice(end);
                setNativeInputValue(editable, next, start);
                onToast("Cut to clipboard");
              },
            },
            {
              id: "copy",
              label: "Copy",
              shortcut: "Ctrl+C",
              icon: Copy,
              disabled: !hasSel,
              onSelect: async () => {
                if (!hasSel) return;
                if (await writeClipboard(selectedSlice)) onToast("Copied to clipboard");
              },
            },
            {
              id: "paste",
              label: "Paste",
              shortcut: "Ctrl+V",
              icon: ClipboardPaste,
              disabled: readOnly,
              onSelect: async () => {
                if (readOnly) return;
                try {
                  const clip = await readClipboard();
                  const next = editable.value.slice(0, start) + clip + editable.value.slice(end);
                  setNativeInputValue(editable, next, start + clip.length);
                } catch {
                  onToast("Clipboard read blocked — use Ctrl+V");
                }
              },
            },
            {
              id: "select-all-input",
              label: "Select All",
              shortcut: "Ctrl+A",
              icon: TextSelect,
              disabled: editable.value.length === 0,
              onSelect: () => {
                editable.focus();
                editable.select();
              },
            },
          ],
        });
      } else {
        const clipItems: MenuItem[] = [];
        if (selectionText.length > 0) {
          clipItems.push({
            id: "copy-selection",
            label: "Copy",
            shortcut: "Ctrl+C",
            icon: Copy,
            onSelect: async () => {
              if (await writeClipboard(selectionText)) onToast("Copied selection");
            },
          });
        }
        if (td && td.innerText.trim().length > 0) {
          const cellText = td.innerText.trim();
          clipItems.push({
            id: "copy-cell",
            label: "Copy Value",
            icon: Copy,
            onSelect: async () => {
              if (await writeClipboard(cellText)) onToast("Copied cell value");
            },
          });
        }
        if (tr) {
          const rowText = Array.from(tr.cells)
            .map((c) => c.innerText.trim())
            .filter(Boolean)
            .join("\t");
          if (rowText.length > 0) {
            clipItems.push({
              id: "copy-row",
              label: "Copy Row",
              onSelect: async () => {
                if (await writeClipboard(rowText)) onToast("Copied table row");
              },
            });
          }
        } else if (pre && pre.innerText.trim().length > 0 && selectionText.length === 0) {
          const blockText = pre.innerText;
          clipItems.push({
            id: "copy-block",
            label: "Copy Block",
            icon: Copy,
            onSelect: async () => {
              if (await writeClipboard(blockText)) onToast("Copied output block");
            },
          });
        }

        const selectableContainer = (pre ?? target.closest("table, main, section")) as HTMLElement | null;
        if (selectableContainer) {
          clipItems.push({
            id: "select-panel",
            label: "Select Section Text",
            icon: TextSelect,
            onSelect: () => {
              const range = document.createRange();
              range.selectNodeContents(selectableContainer);
              const sel = window.getSelection();
              sel?.removeAllRanges();
              sel?.addRange(range);
            },
          });
        }

        if (clipItems.length > 0) {
          groups.push({ items: clipItems });
        }
      }

      // Group 2: Workspace & Layout actions
      groups.push({
        items: [
          {
            id: "toggle-sidebar",
            label: prefs.sidebarVisible ? "Hide Primary Sidebar" : "Show Primary Sidebar",
            shortcut: "Ctrl+B",
            icon: prefs.sidebarPosition === "left" ? PanelLeft : PanelRight,
            onSelect: toggleSidebar,
          },
          {
            id: "move-sidebar",
            label:
              prefs.sidebarPosition === "left" ? "Move Sidebar to Right" : "Move Sidebar to Left",
            icon: prefs.sidebarPosition === "left" ? PanelRight : PanelLeft,
            onSelect: () =>
              updatePrefs((p) => ({
                ...p,
                sidebarVisible: true,
                sidebarPosition: p.sidebarPosition === "left" ? "right" : "left",
                layoutPreset: p.sidebarPosition === "left" ? "sidebar-right" : "default",
              })),
          },
          {
            id: "toggle-bottom",
            label: prefs.bottomPanelVisible ? "Hide Bottom Panel" : "Show Bottom Panel",
            shortcut: "Ctrl+J",
            icon: PanelBottom,
            onSelect: toggleBottomPanel,
          },
        ],
      });

      // Group 3: View & Command Palette
      groups.push({
        items: [
          {
            id: "palette",
            label: "Command Palette...",
            shortcut: "Ctrl+K",
            icon: Command,
            onSelect: onOpenPalette,
          },
          {
            id: "zoom-in",
            label: "Zoom In",
            shortcut: "Ctrl++",
            icon: ZoomIn,
            onSelect: zoomIn,
          },
          {
            id: "zoom-out",
            label: "Zoom Out",
            shortcut: "Ctrl+-",
            icon: ZoomOut,
            onSelect: zoomOut,
          },
          {
            id: "zoom-reset",
            label: `Reset Zoom (${Math.round(prefs.uiScale * 100)}%)`,
            shortcut: "Ctrl+0",
            icon: RotateCcw,
            disabled: Math.round(prefs.uiScale * 100) === 100,
            onSelect: resetZoom,
          },
        ],
      });

      setPos({ left: clickX, top: clickY });
      setMenu({ x: clickX, y: clickY, groups });
    };

    const closeMenu = () => {
      setMenu(null);
      setActiveIndex(-1);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (!menu) return;
      const flat = menu.groups.flatMap((g) => g.items);
      if (e.key === "Escape") {
        e.preventDefault();
        closeMenu();
      } else if (e.key === "ArrowDown" && flat.length > 0) {
        e.preventDefault();
        let next = (activeIndex + 1) % flat.length;
        for (let i = 0; i < flat.length && flat[next].disabled; i++) {
          next = (next + 1) % flat.length;
        }
        setActiveIndex(next);
      } else if (e.key === "ArrowUp" && flat.length > 0) {
        e.preventDefault();
        let next = (activeIndex - 1 + flat.length) % flat.length;
        for (let i = 0; i < flat.length && flat[next].disabled; i++) {
          next = (next - 1 + flat.length) % flat.length;
        }
        setActiveIndex(next);
      } else if (e.key === "Enter" && activeIndex >= 0 && flat[activeIndex] && !flat[activeIndex].disabled) {
        e.preventDefault();
        const chosen = flat[activeIndex];
        closeMenu();
        chosen.onSelect();
      }
    };

    window.addEventListener("contextmenu", onContextMenu, true);
    window.addEventListener("mousedown", closeMenu);
    window.addEventListener("blur", closeMenu);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      customMenuHandler = null;
      window.removeEventListener("contextmenu", onContextMenu, true);
      window.removeEventListener("mousedown", closeMenu);
      window.removeEventListener("blur", closeMenu);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [
    menu,
    activeIndex,
    prefs.uiScale,
    prefs.sidebarVisible,
    prefs.sidebarPosition,
    prefs.bottomPanelVisible,
    toggleSidebar,
    toggleBottomPanel,
    updatePrefs,
    zoomIn,
    zoomOut,
    resetZoom,
    onOpenPalette,
    onToast,
  ]);

  // Clamp position inside the scaled viewport so the menu never overflows off-screen.
  useLayoutEffect(() => {
    if (!menu || !menuRef.current) return;
    const rect = menuRef.current.getBoundingClientRect();
    const scale = prefs.uiScale || 1;
    const vw = window.innerWidth / scale;
    const vh = window.innerHeight / scale;
    const mw = rect.width / scale;
    const mh = rect.height / scale;

    const clampedLeft = Math.max(6, Math.min(menu.x, vw - mw - 6));
    const clampedTop = Math.max(6, Math.min(menu.y, vh - mh - 6));
    setPos({ left: clampedLeft, top: clampedTop });
  }, [menu, prefs.uiScale]);

  if (!menu) return null;

  let runningIndex = -1;

  return (
    <div
      ref={menuRef}
      role="menu"
      onMouseDown={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
      onContextMenu={(e) => e.preventDefault()}
      style={{ left: pos.left, top: pos.top }}
      className="fixed z-[100] min-w-[232px] py-1 bg-elevated border border-border-strong shadow-2xl rounded-sm select-none text-xs"
    >
      {menu.groups.map((group, gi) => (
        <React.Fragment key={gi}>
          {gi > 0 && <div className="my-1 border-t border-border" />}
          {group.items.map((item) => {
            runningIndex += 1;
            const myIndex = runningIndex;
            const isActive = myIndex === activeIndex;
            const Icon = item.icon;
            return (
              <button
                key={item.id}
                role="menuitem"
                disabled={item.disabled}
                onMouseEnter={() => setActiveIndex(myIndex)}
                onClick={() => {
                  setMenu(null);
                  setActiveIndex(-1);
                  item.onSelect();
                }}
                className={`w-full px-2.5 py-1.5 flex items-center justify-between gap-4 text-left disabled:opacity-40 disabled:pointer-events-none ${
                  isActive ? "bg-selected" : "hover:bg-selected"
                } ${item.danger ? "text-semantic-danger" : "text-fg-primary"}`}
              >
                <span className="inline-flex items-center gap-2 min-w-0">
                  {Icon ? (
                    <Icon className="w-3.5 h-3.5 text-fg-secondary shrink-0" />
                  ) : (
                    <span className="w-3.5 h-3.5 shrink-0" />
                  )}
                  <span className="truncate">{item.label}</span>
                </span>
                {item.shortcut && (
                  <span className="text-2xs font-mono text-fg-muted shrink-0">
                    {item.shortcut}
                  </span>
                )}
              </button>
            );
          })}
        </React.Fragment>
      ))}
    </div>
  );
};
