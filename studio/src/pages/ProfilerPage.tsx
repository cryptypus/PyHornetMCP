import React, { useEffect, useState } from "react";
import { Play, GitCompare, FolderOpen } from "lucide-react";
import { ResponsiveContainer, AreaChart, Area, XAxis, YAxis, Tooltip, CartesianGrid } from "recharts";
import { backend, formatBytes } from "../lib/tauri";
import { DEFAULT_PREFERENCES, useWorkspace } from "../lib/workspace";
import type { ProfileDiff, ProfileSession, PythonRuntimeInfo } from "../types";
import { Badge, Button, EmptyState, ErrorBanner, Input, PanelHeader, Select } from "../components/ui/Primitives";
import { ResizeHandle } from "../components/ui/SplitPane";

export const ProfilerPage: React.FC = () => {
  const { prefs, activeTheme, setPanelSize } = useWorkspace();
  const [sessions, setSessions] = useState<ProfileSession[]>([]);
  const [selected, setSelected] = useState<ProfileSession | null>(null);
  const [compareId, setCompareId] = useState("");
  const [fnFilter, setFnFilter] = useState("");
  const [diff, setDiff] = useState<ProfileDiff | null>(null);
  const [scriptPath, setScriptPath] = useState("");
  const [runtimes, setRuntimes] = useState<PythonRuntimeInfo[]>([]);
  const [interpreter, setInterpreter] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    try {
      const [s, r] = await Promise.all([backend.listProfileSessions(), backend.discoverRuntimes()]);
      setSessions(s);
      if (s.length > 0 && !selected) setSelected(s[0]);
      setRuntimes(r);
      if (r.length > 0 && !interpreter) setInterpreter(r[0].executable_path);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const runProfile = async () => {
    if (!scriptPath.trim() || !interpreter) return;
    setLoading(true);
    setError(null);
    try {
      const res = await backend.runProfile(scriptPath.trim(), interpreter);
      setSelected(res);
      setDiff(null);
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  };

  const runCompare = async () => {
    if (!selected || !compareId) return;
    try {
      const d = await backend.compareProfileSessions(compareId, selected.id);
      setDiff(d);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const maxTotal = selected ? Math.max(...selected.functions.map((f) => f.total_time_ms), 0.001) : 1;

  return (
    <div className="h-full flex flex-col overflow-hidden">
      <div className="h-9 px-3 flex items-center gap-2 bg-surface border-b border-border shrink-0">
        <Input
          value={scriptPath}
          onChange={(e) => setScriptPath(e.target.value)}
          placeholder="Python script path to profile..."
          className="w-72 font-mono"
        />
        <Button
          size="xs"
          onClick={async () => {
            try {
              const picked = await backend.dialogBrowseFile({
                title: "Select Python Script to Profile",
                filterLabel: "Python Scripts",
                extensions: ["py", "pyw"],
              });
              if (picked) setScriptPath(picked);
            } catch (e) {
              setError(e instanceof Error ? e.message : String(e));
            }
          }}
          title="Select script in File Explorer"
        >
          <FolderOpen className="w-3 h-3" /> Select
        </Button>
        <Select value={interpreter} onChange={(e) => setInterpreter(e.target.value)} className="w-44 font-mono">
          {runtimes.map((r) => (
            <option key={r.id} value={r.executable_path}>
              Python {r.version}
            </option>
          ))}
        </Select>
        <Button size="xs" variant="primary" onClick={runProfile} disabled={loading}>
          <Play className="w-3 h-3" /> Profile Script
        </Button>

        {sessions.length >= 2 && selected && (
          <div className="ml-auto flex items-center gap-1.5">
            <Select value={compareId} onChange={(e) => setCompareId(e.target.value)} className="w-44">
              <option value="">Compare against...</option>
              {sessions
                .filter((s) => s.id !== selected.id)
                .map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.name} ({s.duration_ms.toFixed(1)} ms)
                  </option>
                ))}
            </Select>
            <Button size="xs" onClick={runCompare} disabled={!compareId}>
              <GitCompare className="w-3 h-3" /> Diff
            </Button>
          </div>
        )}
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      <div className="flex-1 flex min-h-0 overflow-hidden">
        <aside
          style={{ width: prefs.panelSizes.profilerSessionsWidth }}
          className="flex flex-col bg-sidebar shrink-0 min-h-0"
        >
          <PanelHeader title={`Sessions (${sessions.length})`} />
          <div className="flex-1 overflow-auto divide-y divide-border-subtle">
            {sessions.length === 0 ? (
              <EmptyState title="No profiling sessions yet." />
            ) : (
              sessions.map((s) => (
                <div
                  key={s.id}
                  onClick={() => {
                    setSelected(s);
                    setDiff(null);
                  }}
                  className={`px-3 py-2 cursor-pointer ${
                    selected?.id === s.id ? "bg-selected" : "hover:bg-hover"
                  }`}
                >
                  <div className="text-xs font-medium text-fg-primary truncate">{s.name}</div>
                  <div className="text-2xs font-mono text-fg-secondary flex justify-between mt-0.5 tabular-nums">
                    <span>{s.duration_ms.toFixed(1)} ms</span>
                    <span>{formatBytes(s.peak_memory_bytes)}</span>
                  </div>
                </div>
              ))
            )}
          </div>
        </aside>

        <ResizeHandle
          orientation="vertical"
          uiScale={prefs.uiScale}
          onDelta={(dx) =>
            setPanelSize("profilerSessionsWidth", prefs.panelSizes.profilerSessionsWidth + dx)
          }
          onReset={() =>
            setPanelSize(
              "profilerSessionsWidth",
              DEFAULT_PREFERENCES.panelSizes.profilerSessionsWidth
            )
          }
        />

        <main className="flex-1 flex flex-col bg-app min-w-0 min-h-0 overflow-hidden">
          {!selected ? (
            <EmptyState title="Run a profile session or select an existing run to inspect flame bars, function timings, and memory timeline." />
          ) : (
            <div className="flex-1 flex flex-col min-h-0 overflow-hidden">
              <div
                style={{ height: prefs.panelSizes.profilerTopHeight }}
                className="grid grid-cols-12 divide-x divide-border shrink-0 min-h-0 overflow-hidden"
              >
                <div className="col-span-7 flex flex-col min-h-0">
                  <PanelHeader
                    title={`Flame Bars — ${selected.duration_ms.toFixed(2)} ms total`}
                    right={<Badge tone="accent">Peak {formatBytes(selected.peak_memory_bytes)}</Badge>}
                  />
                  <div className="flex-1 overflow-auto p-2 space-y-1 font-mono text-2xs">
                    {selected.functions.slice(0, 14).map((f, idx) => {
                      const pct = Math.max((f.total_time_ms / maxTotal) * 100, 2);
                      return (
                        <div key={idx} className="relative h-5 bg-panel border border-border-subtle overflow-hidden">
                          <div
                            className="h-full bg-accent/25 border-r border-accent"
                            style={{ width: `${pct}%` }}
                          />
                          <div className="absolute inset-0 px-2 flex items-center justify-between">
                            <span className="truncate text-fg-primary">
                              {f.module}.{f.function_name}
                            </span>
                            <span className="text-fg-secondary tabular-nums shrink-0 ml-2">
                              {f.total_time_ms.toFixed(2)} ms ({f.call_count}x)
                            </span>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>

                <div className="col-span-5 flex flex-col min-h-0">
                  <PanelHeader title="Traced Memory Timeline" />
                  <div className="flex-1 p-2 min-h-0">
                    {selected.samples.length === 0 ? (
                      <EmptyState title="No memory samples captured." />
                    ) : (
                      <ResponsiveContainer width="100%" height="100%">
                        <AreaChart data={selected.samples}>
                          <CartesianGrid strokeDasharray="2 2" stroke={activeTheme.tokens.borderDefault} />
                          <XAxis
                            dataKey="timestamp_ms"
                            tick={{ fontSize: 10, fill: activeTheme.tokens.textSecondary }}
                          />
                          <YAxis
                            tick={{ fontSize: 10, fill: activeTheme.tokens.textSecondary }}
                            tickFormatter={(v) => `${Math.round(v / 1024)}K`}
                          />
                          <Tooltip
                            contentStyle={{
                              backgroundColor: activeTheme.tokens.bgSurface,
                              borderColor: activeTheme.tokens.borderDefault,
                              color: activeTheme.tokens.textPrimary,
                              fontSize: 12,
                            }}
                          />
                          <Area
                            type="monotone"
                            dataKey="memory_bytes"
                            stroke={activeTheme.tokens.accent}
                            fill={activeTheme.tokens.accent}
                            fillOpacity={0.18}
                          />
                        </AreaChart>
                      </ResponsiveContainer>
                    )}
                  </div>
                </div>
              </div>

              <ResizeHandle
                orientation="horizontal"
                uiScale={prefs.uiScale}
                onDelta={(dy) =>
                  setPanelSize("profilerTopHeight", prefs.panelSizes.profilerTopHeight + dy)
                }
                onReset={() =>
                  setPanelSize("profilerTopHeight", DEFAULT_PREFERENCES.panelSizes.profilerTopHeight)
                }
              />

              <div className="flex-1 flex flex-col min-h-0">
                <PanelHeader
                  title={
                    diff
                      ? `Session Diff (${diff.duration_delta_ms >= 0 ? "+" : ""}${diff.duration_delta_ms.toFixed(2)} ms)`
                      : `Function Timings (${selected.functions.length})`
                  }
                  right={
                    <Input
                      value={fnFilter}
                      onChange={(e) => setFnFilter(e.target.value)}
                      placeholder="Filter function or module..."
                      className="w-44 h-5 text-2xs"
                    />
                  }
                />
                <div className="flex-1 overflow-auto font-mono text-xs tabular-nums">
                  {diff ? (
                    <table className="w-full border-collapse">
                      <thead className="bg-panel sticky top-0 text-2xs text-fg-secondary font-sans border-b border-border">
                        <tr>
                          <th className="text-left px-3 py-1.5">Function</th>
                          <th className="text-right px-3 py-1.5">Baseline (ms)</th>
                          <th className="text-right px-3 py-1.5">Candidate (ms)</th>
                          <th className="text-right px-3 py-1.5">Delta</th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-border-subtle">
                        {diff.function_diffs
                          .filter((fd) => {
                            const q = fnFilter.trim().toLowerCase();
                            return (
                              !q ||
                              fd.function_name.toLowerCase().includes(q) ||
                              fd.module.toLowerCase().includes(q)
                            );
                          })
                          .slice(0, 60)
                          .map((fd, i) => (
                          <tr key={i} className="hover:bg-hover">
                            <td className="px-3 py-1">
                              {fd.module}.{fd.function_name}
                            </td>
                            <td className="px-3 py-1 text-right">{fd.baseline_total_ms.toFixed(3)}</td>
                            <td className="px-3 py-1 text-right">{fd.candidate_total_ms.toFixed(3)}</td>
                            <td
                              className={`px-3 py-1 text-right ${
                                fd.delta_ms > 0 ? "text-semantic-danger" : "text-accent-bright"
                              }`}
                            >
                              {fd.delta_ms >= 0 ? "+" : ""}
                              {fd.delta_ms.toFixed(3)} ms ({fd.delta_percent.toFixed(1)}%)
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  ) : (
                    <table className="w-full border-collapse">
                      <thead className="bg-panel sticky top-0 text-2xs text-fg-secondary font-sans border-b border-border">
                        <tr>
                          <th className="text-left px-3 py-1.5">Function</th>
                          <th className="text-left px-3 py-1.5">Module</th>
                          <th className="text-right px-3 py-1.5">Calls</th>
                          <th className="text-right px-3 py-1.5">Total (ms)</th>
                          <th className="text-right px-3 py-1.5">Self (ms)</th>
                          <th className="text-right px-3 py-1.5">Avg (ms)</th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-border-subtle">
                        {selected.functions
                          .filter((f) => {
                            const q = fnFilter.trim().toLowerCase();
                            return (
                              !q ||
                              f.function_name.toLowerCase().includes(q) ||
                              f.module.toLowerCase().includes(q)
                            );
                          })
                          .map((f, i) => (
                          <tr key={i} className="hover:bg-hover">
                            <td className="px-3 py-1 text-fg-primary">{f.function_name}</td>
                            <td className="px-3 py-1 text-fg-secondary">{f.module}</td>
                            <td className="px-3 py-1 text-right">{f.call_count}</td>
                            <td className="px-3 py-1 text-right text-accent-bright">{f.total_time_ms.toFixed(3)}</td>
                            <td className="px-3 py-1 text-right">{f.self_time_ms.toFixed(3)}</td>
                            <td className="px-3 py-1 text-right">{f.avg_time_ms.toFixed(4)}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  )}
                </div>
              </div>
            </div>
          )}
        </main>
      </div>
    </div>
  );
};
