import React, { useRef, useState } from "react";
import { clsx } from "clsx";

interface ResizeHandleProps {
  /** "vertical" resizes side-by-side panes (drag left/right); "horizontal" resizes stacked panes (drag up/down). */
  orientation: "vertical" | "horizontal";
  /** Called with pointer delta in CSS pixels (already adjusted for UI scale). */
  onDelta: (deltaPx: number) => void;
  /** Optional double-click handler to restore default panel size. */
  onReset?: () => void;
  /** Current UI scale factor so dragging stays 1:1 with cursor movement when zoomed. */
  uiScale?: number;
  className?: string;
}

export const ResizeHandle: React.FC<ResizeHandleProps> = ({
  orientation,
  onDelta,
  onReset,
  uiScale = 1,
  className,
}) => {
  const [dragging, setDragging] = useState(false);
  const lastPosRef = useRef(0);

  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    lastPosRef.current = orientation === "vertical" ? e.clientX : e.clientY;
    setDragging(true);
    document.body.style.cursor = orientation === "vertical" ? "col-resize" : "row-resize";
    document.body.style.userSelect = "none";
  };

  const onPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragging) return;
    const pos = orientation === "vertical" ? e.clientX : e.clientY;
    const rawDelta = pos - lastPosRef.current;
    if (rawDelta !== 0) {
      lastPosRef.current = pos;
      onDelta(rawDelta / (uiScale || 1));
    }
  };

  const endDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragging) return;
    setDragging(false);
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    document.body.style.cursor = "";
    document.body.style.userSelect = "";
  };

  return (
    <div
      role="separator"
      aria-orientation={orientation}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onDoubleClick={onReset}
      title="Drag to resize (double-click to reset)"
      className={clsx(
        "shrink-0 relative z-20 transition-colors select-none",
        orientation === "vertical" ? "w-[4px] cursor-col-resize" : "h-[4px] cursor-row-resize",
        dragging ? "bg-accent" : "bg-border hover:bg-accent/70",
        className
      )}
    />
  );
};
