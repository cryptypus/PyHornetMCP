import React, { useEffect, useState } from "react";
import { ShieldCheck } from "lucide-react";
import { backend } from "../lib/tauri";
import type { PluginManifest } from "../types";
import { Badge, Button, EmptyState, ErrorBanner, Input, PanelHeader } from "../components/ui/Primitives";

export const ExtensionsPage: React.FC = () => {
  const [plugins, setPlugins] = useState<PluginManifest[]>([]);
  const [filter, setFilter] = useState("");
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    try {
      setPlugins(await backend.listPlugins());
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const togglePlugin = async (p: PluginManifest) => {
    const updated: PluginManifest = {
      ...p,
      approved: true,
      enabled: !p.enabled,
    };
    try {
      await backend.savePlugin(updated);
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <div className="h-full flex flex-col overflow-hidden bg-app">
      <PanelHeader
        title="Extensions & Plugin API (v1)"
        right={
          <Input
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder="Filter plugins..."
            className="w-40 h-5 text-2xs"
          />
        }
      />
      <ErrorBanner message={error} onDismiss={() => setError(null)} />
      <div className="flex-1 overflow-auto">
        {plugins.length === 0 ? (
          <EmptyState title="No third-party extensions installed. Plugins require explicit approval before execution." />
        ) : (
          <table className="w-full text-xs border-collapse">
            <thead className="bg-panel text-2xs text-fg-secondary border-b border-border">
              <tr>
                <th className="text-left px-3 py-1.5">Plugin</th>
                <th className="text-left px-3 py-1.5">Version</th>
                <th className="text-left px-3 py-1.5">Capabilities</th>
                <th className="text-left px-3 py-1.5">Approval</th>
                <th className="text-right px-3 py-1.5">Action</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-border-subtle">
              {plugins
                .filter((p) => {
                  const q = filter.trim().toLowerCase();
                  return (
                    !q ||
                    p.name.toLowerCase().includes(q) ||
                    p.capabilities.some((c) => c.toLowerCase().includes(q))
                  );
                })
                .map((p) => (
                <tr key={p.id} className="hover:bg-hover">
                  <td className="px-3 py-2 font-medium text-fg-primary">{p.name}</td>
                  <td className="px-3 py-2 font-mono">{p.version}</td>
                  <td className="px-3 py-2 space-x-1">
                    {p.capabilities.map((c) => (
                      <Badge key={c}>{c}</Badge>
                    ))}
                  </td>
                  <td className="px-3 py-2">
                    <Badge tone={p.approved ? "accent" : "warn"}>
                      {p.approved ? "Approved" : "Pending"}
                    </Badge>
                  </td>
                  <td className="px-3 py-2 text-right">
                    <Button size="xs" variant={p.enabled ? "danger" : "primary"} onClick={() => void togglePlugin(p)}>
                      <ShieldCheck className="w-3 h-3" /> {p.enabled ? "Disable" : "Approve & Enable"}
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </div>
  );
};
