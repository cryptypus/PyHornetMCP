import React, { useEffect, useMemo, useState } from "react";
import { RefreshCw, Download, Trash2 } from "lucide-react";
import { backend } from "../lib/tauri";
import { DEFAULT_PREFERENCES, useWorkspace } from "../lib/workspace";
import type { RuntimeEvent } from "../types";
import { Badge, Button, EmptyState, ErrorBanner, Input, PanelHeader, Select } from "../components/ui/Primitives";
import { ResizeHandle } from "../components/ui/SplitPane";

export const EventsPage: React.FC = () => {
  const { prefs, setPanelSize } = useWorkspace();
  const [events, setEvents] = useState<RuntimeEvent[]>([]);
  const [selected, setSelected] = useState<RuntimeEvent | null>(null);
  const [category, setCategory] = useState("all");
  const [severity, setSeverity] = useState("all");
  const [search, setSearch] = useState("");
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    setError(null);
    try {
      setEvents(await backend.listEvents(300));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return events.filter((ev) => {
      if (category !== "all" && ev.category !== category) return false;
      if (severity !== "all" && ev.severity !== severity) return false;
      if (!q) return true;
      return (
        ev.message.toLowerCase().includes(q) ||
        String(ev.pid).includes(q) ||
        (ev.module ?? "").toLowerCase().includes(q) ||
        (ev.function ?? "").toLowerCase().includes(q)
      );
    });
  }, [events, category, severity, search]);

  const exportFile = (format: "json" | "csv") => {
    const content =
      format === "json"
        ? JSON.stringify(filtered, null, 2)
        : [
            "timestamp,category,severity,pid,thread_id,module,function,message",
            ...filtered.map(
              (e) =>
                `"${e.timestamp}","${e.category}","${e.severity}",${e.pid},${e.thread_id},"${e.module ?? ""}","${e.function ?? ""}","${e.message.replace(/"/g, '""')}"`
            ),
          ].join("\n");
    const blob = new Blob([content], { type: format === "json" ? "application/json" : "text/csv" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `pyhornet-events.${format}`;
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div className="h-full flex flex-col overflow-hidden">
      <div className="h-9 px-3 flex items-center gap-2 bg-surface border-b border-border shrink-0">
        <Input value={search} onChange={(e) => setSearch(e.target.value)} placeholder="Search PID, module, function, message..." className="w-64" />
        <Select value={category} onChange={(e) => setCategory(e.target.value)} className="w-36">
          <option value="all">All categories</option>
          <option value="app_lifecycle">app_lifecycle</option>
          <option value="function_execution">function_execution</option>
          <option value="import">import</option>
          <option value="exception">exception</option>
          <option value="thread_create">thread_create</option>
          <option value="file_op">file_op</option>
          <option value="network_op">network_op</option>
          <option value="warning">warning</option>
          <option value="garbage_collection">garbage_collection</option>
          <option value="debugger">debugger</option>
        </Select>
        <Select value={severity} onChange={(e) => setSeverity(e.target.value)} className="w-28">
          <option value="all">All levels</option>
          <option value="info">info</option>
          <option value="debug">debug</option>
          <option value="warn">warn</option>
          <option value="error">error</option>
        </Select>
        <div className="ml-auto flex items-center gap-1.5">
          <Button size="xs" onClick={() => exportFile("json")}>
            <Download className="w-3 h-3" /> JSON
          </Button>
          <Button size="xs" onClick={() => exportFile("csv")}>
            <Download className="w-3 h-3" /> CSV
          </Button>
          <Button
            size="xs"
            variant="danger"
            onClick={async () => {
              await backend.clearEvents();
              setEvents([]);
              setSelected(null);
            }}
          >
            <Trash2 className="w-3 h-3" /> Clear
          </Button>
          <Button size="xs" variant="primary" onClick={load}>
            <RefreshCw className="w-3 h-3" /> Refresh
          </Button>
        </div>
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      <div className="flex-1 flex min-h-0 overflow-hidden">
        <div className="flex-1 flex flex-col bg-app min-w-0 min-h-0 overflow-auto">
          {filtered.length === 0 ? (
            <EmptyState title="No runtime events match current filters." />
          ) : (
            <table className="w-full text-xs font-mono border-collapse">
              <thead className="bg-panel sticky top-0 text-2xs text-fg-secondary font-sans border-b border-border">
                <tr>
                  <th className="text-left px-3 py-1.5">Time</th>
                  <th className="text-left px-3 py-1.5">Category</th>
                  <th className="text-left px-3 py-1.5">Severity</th>
                  <th className="text-left px-3 py-1.5">PID</th>
                  <th className="text-left px-3 py-1.5">Message</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-border-subtle">
                {filtered.map((ev) => (
                  <tr
                    key={ev.id}
                    onClick={() => {
                      if (window.getSelection()?.toString()) return;
                      setSelected(ev);
                    }}
                    className={`cursor-pointer ${selected?.id === ev.id ? "bg-selected" : "hover:bg-hover"}`}
                  >
                    <td className="px-3 py-1 text-fg-muted whitespace-nowrap">
                      {ev.timestamp.slice(11, 19)}
                    </td>
                    <td className="px-3 py-1">
                      <Badge>{ev.category}</Badge>
                    </td>
                    <td className="px-3 py-1">
                      <Badge tone={ev.severity === "error" ? "danger" : ev.severity === "warn" ? "warn" : "neutral"}>
                        {ev.severity}
                      </Badge>
                    </td>
                    <td className="px-3 py-1">{ev.pid}</td>
                    <td className="px-3 py-1 truncate max-w-[340px]">{ev.message}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>

        <ResizeHandle
          orientation="vertical"
          uiScale={prefs.uiScale}
          onDelta={(dx) => setPanelSize("eventsMetaWidth", prefs.panelSizes.eventsMetaWidth - dx)}
          onReset={() => setPanelSize("eventsMetaWidth", DEFAULT_PREFERENCES.panelSizes.eventsMetaWidth)}
        />

        <aside
          style={{ width: prefs.panelSizes.eventsMetaWidth }}
          className="flex flex-col bg-surface shrink-0 min-h-0"
        >
          <PanelHeader title="Event Metadata" />
          <div className="flex-1 overflow-auto p-3 font-mono text-xs bg-app">
            {!selected ? (
              <p className="text-fg-muted font-sans">Select an event row to inspect metadata.</p>
            ) : (
              <pre className="whitespace-pre-wrap text-fg-primary">
                {JSON.stringify(selected, null, 2)}
              </pre>
            )}
          </div>
        </aside>
      </div>
    </div>
  );
};
