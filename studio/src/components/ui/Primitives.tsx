import React from "react";
import { clsx } from "clsx";
import { Check } from "lucide-react";

export interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "default" | "primary" | "ghost" | "danger";
  size?: "xs" | "sm";
}

export const Button: React.FC<ButtonProps> = ({
  variant = "default",
  size = "sm",
  className,
  ...props
}) => (
  <button
    {...props}
    className={clsx(
      "inline-flex items-center justify-center gap-1.5 font-medium border transition-colors disabled:opacity-60 disabled:pointer-events-none select-none",
      size === "xs" ? "h-6 px-2 text-2xs rounded-xs" : "h-7 px-2.5 text-xs rounded-sm",
      variant === "primary" &&
        "bg-accent text-[#04140d] border-accent hover:bg-accent-bright font-semibold",
      variant === "default" &&
        "bg-panel text-fg-primary border-border hover:bg-hover hover:border-border-strong",
      variant === "ghost" &&
        "bg-transparent text-fg-secondary border-transparent hover:bg-hover hover:text-fg-primary",
      variant === "danger" &&
        "bg-semantic-danger/15 text-semantic-danger border-semantic-danger/40 hover:bg-semantic-danger/25",
      className
    )}
  />
);

export const Badge: React.FC<{
  tone?: "neutral" | "accent" | "warn" | "danger" | "info";
  children: React.ReactNode;
  className?: string;
}> = ({ tone = "neutral", children, className }) => (
  <span
    className={clsx(
      "inline-flex items-center px-1.5 py-0.5 text-2xs font-mono border rounded-xs leading-none",
      tone === "neutral" && "bg-panel text-fg-secondary border-border",
      tone === "accent" && "bg-accent/15 text-accent-bright border-accent/40",
      tone === "warn" && "bg-semantic-warn/15 text-semantic-warn border-semantic-warn/40",
      tone === "danger" && "bg-semantic-danger/15 text-semantic-danger border-semantic-danger/40",
      tone === "info" && "bg-semantic-info/15 text-semantic-info border-semantic-info/40",
      className
    )}
  >
    {children}
  </span>
);

export interface CheckboxProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label?: React.ReactNode;
  disabled?: boolean;
  className?: string;
  title?: string;
}

export const Checkbox: React.FC<CheckboxProps> = ({
  checked,
  onChange,
  label,
  disabled = false,
  className,
  title,
}) => (
  <label
    title={title}
    className={clsx(
      "inline-flex items-center gap-2 select-none group",
      disabled ? "opacity-50 pointer-events-none" : "cursor-pointer",
      className
    )}
  >
    <input
      type="checkbox"
      checked={checked}
      disabled={disabled}
      onChange={(e) => onChange(e.target.checked)}
      className="sr-only peer"
    />
    <span
      className={clsx(
        "w-3.5 h-3.5 shrink-0 rounded-[3px] border flex items-center justify-center transition-all duration-100",
        "peer-focus-visible:ring-2 peer-focus-visible:ring-accent/40",
        checked
          ? "bg-accent border-accent text-[#04140d]"
          : "bg-app border-border-strong group-hover:border-accent/70 text-transparent"
      )}
    >
      <Check className="w-2.5 h-2.5" strokeWidth={3.25} />
    </span>
    {label !== undefined && (
      <span className="leading-tight text-fg-secondary group-hover:text-fg-primary transition-colors">
        {label}
      </span>
    )}
  </label>
);

export const Input: React.FC<React.InputHTMLAttributes<HTMLInputElement>> = ({
  className,
  ...props
}) => (
  <input
    {...props}
    className={clsx(
      "h-7 px-2 bg-app text-fg-primary text-xs border border-border rounded-sm placeholder:text-fg-muted focus:outline-none focus:border-accent",
      className
    )}
  />
);

export const Select: React.FC<React.SelectHTMLAttributes<HTMLSelectElement>> = ({
  className,
  ...props
}) => (
  <select
    {...props}
    className={clsx(
      "h-7 px-2 bg-app text-fg-primary text-xs border border-border rounded-sm focus:outline-none focus:border-accent",
      className
    )}
  />
);

export const PanelHeader: React.FC<{
  title: string;
  right?: React.ReactNode;
  className?: string;
}> = ({ title, right, className }) => (
  <div
    className={clsx(
      "h-8 px-3 flex items-center justify-between bg-surface border-b border-border shrink-0",
      className
    )}
  >
    <span className="text-2xs font-semibold uppercase tracking-wider text-fg-secondary">
      {title}
    </span>
    {right && <div className="flex items-center gap-1.5">{right}</div>}
  </div>
);

export const EmptyState: React.FC<{
  title: string;
  action?: React.ReactNode;
}> = ({ title, action }) => (
  <div className="h-full min-h-[140px] flex flex-col items-center justify-center gap-2.5 text-center p-6">
    <p className="text-xs text-fg-secondary">{title}</p>
    {action}
  </div>
);

export const ErrorBanner: React.FC<{ message: string | null; onDismiss?: () => void }> = ({
  message,
  onDismiss,
}) => {
  if (!message) return null;
  return (
    <div className="px-3 py-1.5 bg-semantic-danger/10 border-b border-semantic-danger/40 text-semantic-danger text-xs flex items-center justify-between gap-2 shrink-0">
      <span className="font-mono truncate">{message}</span>
      {onDismiss && (
        <button onClick={onDismiss} className="text-2xs underline shrink-0">
          Dismiss
        </button>
      )}
    </div>
  );
};
