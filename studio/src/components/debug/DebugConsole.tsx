import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDownToLine,
  Clock,
  Copy,
  Eraser,
  Search,
  Terminal,
  WrapText,
} from "lucide-react";
import { backend, isTauriRuntime } from "../../lib/tauri";
import type { DebugExceptionInfo, DebugOutputLine } from "../../types";
import { Button, Input } from "../ui/Primitives";

const MAX_RENDERED_LINES = 800;

interface DebugConsoleProps {
  outputLines: DebugOutputLine[];
  exceptions: DebugExceptionInfo[];
  evalHistory: string[];
  evalEnabled: boolean;
  evalUnavailableReason?: string;
  onEvaluate: (expr: string) => Promise<void> | void;
  onClearOutput: () => void;
  onClearEval: () => void;
}

export const DebugConsole: React.FC<DebugConsoleProps> = React.memo(
  ({
    outputLines,
    exceptions,
    evalHistory,
    evalEnabled,
    evalUnavailableReason,
    onEvaluate,
    onClearOutput,
    onClearEval,
  }) => {
    const [activeTab, setActiveTab] = useState<"output" | "eval" | "exceptions">("output");
    const [streamFilter, setStreamFilter] = useState<"all" | "stdout" | "stderr" | "debug">("all");
    const [searchText, setSearchText] = useState("");
    const [autoScroll, setAutoScroll] = useState(true);
    const [wrapLines, setWrapLines] = useState(true);
    const [showTimestamps, setShowTimestamps] = useState(false);
    const [evalExpr, setEvalExpr] = useState("");
    const [copied, setCopied] = useState(false);

    const outputScrollRef = useRef<HTMLDivElement | null>(null);
    const evalScrollRef = useRef<HTMLDivElement | null>(null);

    const filteredLines = useMemo(() => {
      const q = searchText.trim().toLowerCase();
      let list = outputLines;
      if (streamFilter !== "all") {
        list = list.filter((l) => l.stream === streamFilter);
      }
      if (q) {
        list = list.filter((l) => l.text.toLowerCase().includes(q));
      }
      return list;
    }, [outputLines, streamFilter, searchText]);

    const visibleLines = useMemo(() => {
      if (filteredLines.length <= MAX_RENDERED_LINES) return filteredLines;
      return filteredLines.slice(filteredLines.length - MAX_RENDERED_LINES);
    }, [filteredLines]);

    const hiddenCount = filteredLines.length - visibleLines.length;

    // Auto-scroll output console smoothly when pinned to bottom
    useEffect(() => {
      if (!autoScroll || activeTab !== "output") return;
      const el = outputScrollRef.current;
      if (!el) return;
      const raf = window.requestAnimationFrame(() => {
        el.scrollTop = el.scrollHeight;
      });
      return () => window.cancelAnimationFrame(raf);
    }, [visibleLines.length, activeTab, autoScroll]);

    // Auto-scroll eval console on new REPL entries
    useEffect(() => {
      if (activeTab !== "eval") return;
      const el = evalScrollRef.current;
      if (!el) return;
      el.scrollTop = el.scrollHeight;
    }, [evalHistory.length, activeTab]);

    const handleOutputScroll = () => {
      const el = outputScrollRef.current;
      if (!el) return;
      const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
      const nearBottom = distanceFromBottom < 24;
      if (nearBottom && !autoScroll) {
        setAutoScroll(true);
      } else if (!nearBottom && autoScroll) {
        setAutoScroll(false);
      }
    };

    const jumpToBottom = () => {
      setAutoScroll(true);
      const el = outputScrollRef.current;
      if (el) {
        el.scrollTop = el.scrollHeight;
      }
    };

    const handleCopyOutput = async () => {
      const text =
        activeTab === "output"
          ? filteredLines.map((l) => l.text).join("\n")
          : activeTab === "eval"
          ? evalHistory.join("\n")
          : exceptions.map((e) => `${e.exc_type}: ${e.message}\n${e.traceback ?? ""}`).join("\n\n");
      if (!text) return;
      try {
        if (isTauriRuntime()) {
          await backend.clipboardWriteText(text);
        } else {
          await navigator.clipboard.writeText(text);
        }
        setCopied(true);
        window.setTimeout(() => setCopied(false), 1200);
      } catch {}
    };

    const submitEval = async () => {
      const expr = evalExpr.trim();
      if (!expr || !evalEnabled) return;
      setEvalExpr("");
      await onEvaluate(expr);
    };

    return (
      <div className="h-full flex flex-col min-h-0 bg-surface overflow-hidden">
        {/* Console Header & Controls */}
        <div className="h-8 px-2.5 bg-surface border-b border-border flex items-center justify-between gap-2 shrink-0 overflow-x-auto">
          <div className="flex items-center gap-1 shrink-0">
            <Terminal className="w-3.5 h-3.5 text-accent-bright mr-0.5" />
            <Button
              size="xs"
              variant={activeTab === "output" ? "primary" : "ghost"}
              onClick={() => setActiveTab("output")}
            >
              Console ({outputLines.length})
            </Button>
            <Button
              size="xs"
              variant={activeTab === "eval" ? "primary" : "ghost"}
              onClick={() => setActiveTab("eval")}
            >
              REPL
            </Button>
            <Button
              size="xs"
              variant={activeTab === "exceptions" ? "primary" : "ghost"}
              onClick={() => setActiveTab("exceptions")}
            >
              Exceptions ({exceptions.length})
            </Button>
          </div>

          <div className="flex items-center gap-1 shrink-0">
            {activeTab === "output" && (
              <>
                <div className="flex items-center gap-1 bg-app border border-border rounded-xs px-1.5 h-6">
                  <Search className="w-3 h-3 text-fg-muted shrink-0" />
                  <input
                    value={searchText}
                    onChange={(e) => setSearchText(e.target.value)}
                    placeholder="Filter..."
                    className="w-24 bg-transparent text-2xs text-fg-primary focus:outline-none font-mono"
                  />
                </div>
                <select
                  value={streamFilter}
                  onChange={(e) =>
                    setStreamFilter(e.target.value as "all" | "stdout" | "stderr" | "debug")
                  }
                  className="h-6 px-1.5 bg-app text-fg-primary text-2xs border border-border rounded-xs focus:outline-none"
                  title="Filter output stream"
                >
                  <option value="all">All</option>
                  <option value="stdout">stdout</option>
                  <option value="stderr">stderr</option>
                  <option value="debug">debug</option>
                </select>
                <Button
                  size="xs"
                  variant={autoScroll ? "default" : "ghost"}
                  onClick={jumpToBottom}
                  title={autoScroll ? "Auto-scroll active" : "Resume auto-scroll & jump to bottom"}
                >
                  <ArrowDownToLine className="w-3 h-3" />
                </Button>
                <Button
                  size="xs"
                  variant={wrapLines ? "default" : "ghost"}
                  onClick={() => setWrapLines((w) => !w)}
                  title="Toggle line wrapping"
                >
                  <WrapText className="w-3 h-3" />
                </Button>
                <Button
                  size="xs"
                  variant={showTimestamps ? "default" : "ghost"}
                  onClick={() => setShowTimestamps((t) => !t)}
                  title="Toggle timestamps"
                >
                  <Clock className="w-3 h-3" />
                </Button>
              </>
            )}

            <Button
              size="xs"
              variant="ghost"
              onClick={() => void handleCopyOutput()}
              title="Copy console output"
            >
              <Copy className="w-3 h-3" /> {copied ? "Copied" : ""}
            </Button>
            <Button
              size="xs"
              variant="ghost"
              onClick={() => (activeTab === "eval" ? onClearEval() : onClearOutput())}
              title="Clear console"
            >
              <Eraser className="w-3 h-3" />
            </Button>
          </div>
        </div>

        {/* Console Output Body */}
        {activeTab === "output" && (
          <div className="flex-1 flex flex-col min-h-0 bg-[#0b0d10] relative">
            <div
              ref={outputScrollRef}
              onScroll={handleOutputScroll}
              className={`flex-1 overflow-auto px-3 py-2 font-mono text-xs leading-5 select-text ${
                wrapLines ? "whitespace-pre-wrap break-words" : "whitespace-pre"
              }`}
            >
              {visibleLines.length === 0 ? (
                <div className="text-fg-muted">
                  Ready. Output from debugged applications streams here automatically.
                </div>
              ) : (
                <>
                  {hiddenCount > 0 && (
                    <div className="text-2xs text-fg-muted pb-1 mb-1 border-b border-border-subtle">
                      Showing latest {visibleLines.length} of {filteredLines.length} lines ({hiddenCount} older lines trimmed from view for performance)
                    </div>
                  )}
                  {visibleLines.map((line, i) => (
                    <div
                      key={i}
                      className={
                        line.stream === "stderr"
                          ? "text-semantic-danger"
                          : line.stream === "debug"
                          ? "text-accent-bright/90"
                          : "text-fg-primary"
                      }
                    >
                      {showTimestamps && (
                        <span className="text-fg-muted mr-2 select-none">
                          {line.timestamp.slice(11, 19)}
                        </span>
                      )}
                      {line.stream !== "stdout" && (
                        <span className="text-fg-muted mr-1.5 select-none">[{line.stream}]</span>
                      )}
                      {line.text}
                    </div>
                  ))}
                </>
              )}
            </div>

            {!autoScroll && visibleLines.length > 0 && (
              <button
                onClick={jumpToBottom}
                className="absolute bottom-2 right-4 px-2 py-1 text-2xs font-mono bg-panel border border-accent text-accent-bright shadow-lg hover:bg-hover flex items-center gap-1"
              >
                <ArrowDownToLine className="w-3 h-3" /> Scroll to bottom
              </button>
            )}
          </div>
        )}

        {/* REPL Evaluation Body */}
        {activeTab === "eval" && (
          <div className="flex-1 flex flex-col min-h-0 bg-[#0b0d10]">
            <div
              ref={evalScrollRef}
              className="flex-1 overflow-auto px-3 py-2 font-mono text-xs leading-5 space-y-0.5 select-text"
            >
              {evalHistory.length === 0 ? (
                <div className="text-fg-muted">
                  {!evalEnabled
                    ? evalUnavailableReason ??
                      "Pause in a stack frame or attach to a --debuggable process to evaluate Python expressions."
                    : "Evaluate Python expressions in the active stack frame or attached runtime."}
                </div>
              ) : (
                evalHistory.map((line, i) => (
                  <div
                    key={i}
                    className={
                      line.startsWith(">>> ")
                        ? "text-accent-bright"
                        : line.startsWith("Error:")
                        ? "text-semantic-danger"
                        : "text-fg-primary whitespace-pre-wrap"
                    }
                  >
                    {line}
                  </div>
                ))
              )}
            </div>
          </div>
        )}

        {/* Exceptions Body */}
        {activeTab === "exceptions" && (
          <div className="flex-1 overflow-auto p-2.5 font-mono text-xs bg-[#0b0d10] space-y-2 select-text">
            {exceptions.length === 0 ? (
              <div className="text-fg-muted">No exceptions reported during this session.</div>
            ) : (
              exceptions.map((ex, i) => (
                <div
                  key={i}
                  className="border border-semantic-danger/40 bg-semantic-danger/10 p-2 space-y-1"
                >
                  <div className="text-semantic-danger font-semibold">
                    {ex.exc_type}: {ex.message}
                  </div>
                  {ex.traceback && (
                    <pre className="text-2xs text-fg-secondary whitespace-pre-wrap overflow-x-auto">
                      {ex.traceback}
                    </pre>
                  )}
                </div>
              ))
            )}
          </div>
        )}

        {/* Always-accessible REPL input bar at bottom of console */}
        <div className="p-1.5 border-t border-border flex items-center gap-1.5 bg-surface shrink-0">
          <span className="font-mono text-xs text-accent-bright pl-1">&gt;&gt;&gt;</span>
          <Input
            value={evalExpr}
            onChange={(e) => setEvalExpr(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                setActiveTab("eval");
                void submitEval();
              }
            }}
            placeholder={
              evalEnabled
                ? "Evaluate Python expression (Enter)..."
                : "Pause at a breakpoint or attach to evaluate..."
            }
            className="flex-1 font-mono"
            disabled={!evalEnabled}
          />
          <Button
            size="xs"
            onClick={() => {
              setActiveTab("eval");
              void submitEval();
            }}
            disabled={!evalEnabled || !evalExpr.trim()}
          >
            Eval
          </Button>
        </div>
      </div>
    );
  }
);
