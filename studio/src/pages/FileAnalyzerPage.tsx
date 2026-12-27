import React, { useCallback, useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { listen } from "@tauri-apps/api/event";
import { FileSearch, FolderOpen } from "lucide-react";
import { backend, formatBytes, isTauriRuntime } from "../lib/tauri";
import type { FileDetectionReport } from "../types";
import { Badge, Button, EmptyState, ErrorBanner, Input, PanelHeader } from "../components/ui/Primitives";

export const FileAnalyzerPage: React.FC = () => {
  const [filePath, setFilePath] = useState("");
  const [report, setReport] = useState<FileDetectionReport | null>(null);
  const [isDragging, setIsDragging] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const analyze = useCallback(async (target?: string) => {
    const p = (target ?? filePath).trim().replace(/^"(.*)"$/, "$1");
    if (!p) return;
    setLoading(true);
    setError(null);
    try {
      const res = await backend.analyzeFile(p);
      setReport(res);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, [filePath]);

  // Tauri 2 on Windows intercepts OS drag-and-drop at the WebView2 layer and delivers
  // full native filesystem paths via `getCurrentWebview().onDragDropEvent`.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unlisten: (() => void) | null = null;

    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (!active) return;
        const payload = event.payload;
        if (payload.type === "enter" || payload.type === "over") {
          setIsDragging(true);
        } else if (payload.type === "leave") {
          setIsDragging(false);
        } else if (payload.type === "drop") {
          setIsDragging(false);
          const dropped = payload.paths?.[0];
          if (dropped) {
            setFilePath(dropped);
            void analyze(dropped);
          }
        }
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [analyze]);

  // Elevated (Admin) drag-and-drop fallback routed through WM_DROPFILES -> Tauri event.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unlisten: (() => void) | null = null;

    listen<string[]>("pyhornet://file-drop", (event) => {
      if (!active) return;
      const dropped = event.payload?.[0];
      if (dropped) {
        setFilePath(dropped);
        void analyze(dropped);
      }
    })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch(() => {});

    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [analyze]);

  const confidenceTone = (c: FileDetectionReport["confidence"]) => {
    if (c === "confirmed") return "accent";
    if (c === "highly_likely") return "info";
    if (c === "possible") return "warn";
    return "neutral";
  };

  return (
    <div
      className="h-full flex flex-col overflow-hidden relative"
      onDragOver={(e) => {
        e.preventDefault();
        setIsDragging(true);
      }}
      onDragLeave={() => setIsDragging(false)}
      onDrop={(e) => {
        e.preventDefault();
        setIsDragging(false);
        if (isTauriRuntime()) return;
        const f = e.dataTransfer.files[0];
        if (f) {
          const p = (f as File & { path?: string }).path ?? f.name;
          setFilePath(p);
          void analyze(p);
        }
      }}
    >
      <div className="h-9 px-3 flex items-center gap-2 bg-surface border-b border-border shrink-0">
        <Input
          value={filePath}
          onChange={(e) => setFilePath(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && void analyze()}
          placeholder="Path to .py, .pyc, .pyd, .dll, .exe, .whl, .zip, .pyz, .spec..."
          className="flex-1 font-mono"
        />
        <Button
          size="xs"
          onClick={async () => {
            try {
              const picked = await backend.dialogBrowseFile({
                title: "Select File to Analyze",
                filterLabel: "Python & Binaries",
                extensions: ["py", "pyw", "pyc", "pyd", "dll", "exe", "whl", "zip", "pyz", "spec"],
              });
              if (picked) {
                setFilePath(picked);
                void analyze(picked);
              }
            } catch (e) {
              setError(e instanceof Error ? e.message : String(e));
            }
          }}
          title="Select file in File Explorer"
        >
          <FolderOpen className="w-3 h-3" /> Select
        </Button>
        <Button size="xs" variant="primary" onClick={() => void analyze()} disabled={loading}>
          <FileSearch className="w-3 h-3" /> Analyze
        </Button>
      </div>

      <ErrorBanner message={error} onDismiss={() => setError(null)} />

      {isDragging && report && (
        <div className="absolute inset-0 top-9 z-20 bg-app/85 flex items-center justify-center pointer-events-none">
          <div className="border-2 border-dashed border-accent bg-surface px-10 py-8 text-center">
            <p className="text-sm font-medium text-accent-bright">Drop file to analyze</p>
          </div>
        </div>
      )}

      {!report ? (
        <div className="flex-1 flex items-center justify-center p-6">
          <div
            className={`border border-dashed px-10 py-10 text-center max-w-lg transition-colors ${
              isDragging
                ? "border-accent bg-selected/60"
                : "border-border-strong bg-surface"
            }`}
          >
            <p className="text-sm font-medium text-fg-primary">
              {isDragging ? "Drop file to analyze" : "Drop a file here or enter a path above"}
            </p>
            <p className="text-xs font-mono text-fg-muted mt-2">
              .py .pyw .pyc .pyd .dll .exe .zip .whl .pyz .spec
            </p>
          </div>
        </div>
      ) : (
        <div className="flex-1 grid grid-cols-12 divide-x divide-border min-h-0 overflow-hidden">
          <div className="col-span-5 flex flex-col bg-app min-h-0 overflow-auto">
            <PanelHeader title="Detection Verdict" />
            <div className="p-3 space-y-2 text-xs font-mono border-b border-border">
              <div className="flex justify-between">
                <span className="text-fg-secondary font-sans">Python Detected</span>
                <Badge tone={report.python_detected ? "accent" : "neutral"}>
                  {report.python_detected ? "YES" : "NO"}
                </Badge>
              </div>
              <div className="flex justify-between">
                <span className="text-fg-secondary font-sans">Confidence</span>
                <Badge tone={confidenceTone(report.confidence)}>
                  {report.confidence} (score {report.score})
                </Badge>
              </div>
              <div className="flex justify-between">
                <span className="text-fg-secondary font-sans">Packaging</span>
                <span className="text-fg-primary">{report.packaging}</span>
              </div>
              <div className="flex justify-between">
                <span className="text-fg-secondary font-sans">Python Version</span>
                <span>{report.detected_version ?? "unknown"}</span>
              </div>
              <div className="flex justify-between">
                <span className="text-fg-secondary font-sans">Architecture</span>
                <span className="uppercase">{report.architecture}</span>
              </div>
              <div className="flex justify-between">
                <span className="text-fg-secondary font-sans">Embedded Runtime</span>
                <span>{report.embedded_runtime ? "yes" : "no"}</span>
              </div>
              <div className="flex justify-between">
                <span className="text-fg-secondary font-sans">File Size</span>
                <span>{formatBytes(report.file_size)}</span>
              </div>
            </div>

            <PanelHeader title={`Evidence Indicators (${report.indicators.length})`} />
            <div className="divide-y divide-border-subtle">
              {report.indicators.map((ind, i) => (
                <div key={i} className="px-3 py-2 text-xs">
                  <div className="flex items-center justify-between font-mono">
                    <span className="text-accent-bright">{ind.kind}</span>
                    <span className="text-fg-muted">+{ind.weight}</span>
                  </div>
                  <p className="text-fg-secondary mt-0.5">{ind.detail}</p>
                </div>
              ))}
            </div>

            {report.warnings.length > 0 && (
              <>
                <PanelHeader title="Warnings" />
                <ul className="p-3 space-y-1 text-xs text-semantic-warn">
                  {report.warnings.map((w, i) => (
                    <li key={i}>{w}</li>
                  ))}
                </ul>
              </>
            )}
          </div>

          <div className="col-span-7 grid grid-rows-2 divide-y divide-border min-h-0 overflow-hidden">
            <div className="flex flex-col min-h-0">
              <PanelHeader title={`Identified Modules (${report.identified_modules.length})`} />
              <div className="flex-1 overflow-auto p-2 font-mono text-xs flex flex-wrap content-start gap-1.5">
                {report.identified_modules.length === 0 ? (
                  <EmptyState title="No Python modules enumerated." />
                ) : (
                  report.identified_modules.map((m) => <Badge key={m}>{m}</Badge>)
                )}
              </div>
            </div>
            <div className="flex flex-col min-h-0">
              <PanelHeader title={`Bundled Dependencies (${report.bundled_dependencies.length})`} />
              <div className="flex-1 overflow-auto p-2 font-mono text-xs flex flex-wrap content-start gap-1.5">
                {report.bundled_dependencies.length === 0 ? (
                  <EmptyState title="No bundled dependencies detected." />
                ) : (
                  report.bundled_dependencies.map((d) => (
                    <Badge key={d} tone="info">
                      {d}
                    </Badge>
                  ))
                )}
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
