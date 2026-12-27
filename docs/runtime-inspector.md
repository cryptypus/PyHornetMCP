# Runtime Inspector

The **Runtime Inspector** (`studio/src/pages/RuntimeInspectorPage.tsx`) provides a single 4-panel resizable view for inspecting a running Python process:

- **Left panel**: Running process picker + virtualized, searchable lists of **Modules** (with `User` filter), **Classes**, and **Functions**.
- **Center panel**: Lazy-loaded Monaco Editor displaying real local source code for the selected module, class, or function (jumping to the definition line when available). Explicitly states when source is unavailable for built-in or frozen objects.
- **Right panel**: Tabbed **Vars** (`__main__` globals with expandable/redacted badges), **Class** (bases, methods, class/static methods, attributes, source link), **Fn** (signature, annotations, source link), and **Strings** (searchable runtime string constants and attributes with secret redaction on by default and copy button).
- **Bottom panel**: Quick Python execution (with state-modification confirmation) and execution history with execution IDs and durations.

## Backend & Safety

- Implemented via [`InjectorService::inspect_runtime_snapshot`](../crates/pyhornet-injector/src/lib.rs) using a single bounded, read-only introspection payload (`RUNTIME_INSPECTOR_PAYLOAD`).
- Keys matching `secret`, `password`, `passwd`, `token`, `api_key`, `apikey`, `private_key`, `auth`, `credential`, and `cookie` are redacted (`[REDACTED]`) by default.
- Never dumps raw process memory or fabricates missing source code.
- Studio executes snapshots on `tauri::async_runtime::spawn_blocking` so the UI remains responsive.
