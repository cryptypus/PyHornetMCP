import { invoke } from "@tauri-apps/api/core";
import type {
  AppSettings,
  AttachableProcess,
  AttachedSessionInfo,
  BreakpointSpec,
  DebugAuthorizationStatus,
  DebugLaunchConfig,
  DebugSessionInfo,
  DebugSessionSnapshot,
  FileDetectionReport,
  InjectionExecutionResult,
  PayloadDefinition,
  PluginManifest,
  ProcessDetail,
  ProcessInfo,
  ProfileDiff,
  ProfileSession,
  ProjectAnalysis,
  ProjectRecord,
  PythonRuntimeInfo,
  RuntimeConfig,
  MemoryPatchResult,
  MemoryScanKey,
  MemoryScanResult,
  RuntimeEvent,
  RuntimeInspectorSnapshot,
  RuntimeValueUpdate,
  SavedDebugTarget,
  ScriptEntry,
  ScriptExecutionResult,
  StackFrameInfo,
  TargetInspectionReport,
  VariableNode,
  WorkflowDefinition,
  WorkflowExecutionRecord,
} from "../types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function callBackend<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntime()) {
    throw new Error(
      `Desktop backend unavailable in browser preview for '${cmd}'. Run PyHornet Studio via Tauri to execute native Windows/Python operations.`
    );
  }
  return invoke<T>(cmd, args);
}

export const backend = {
  // Processes
  scanProcesses: (fresh = false) => callBackend<ProcessInfo[]>("scan_processes", { fresh }),
  getProcessDetail: (pid: number) => callBackend<ProcessDetail>("get_process_detail", { pid }),
  invalidateCaches: () => callBackend<void>("invalidate_caches"),
  pruneStorageLogs: (keepEvents = 1000, keepHistory = 500) =>
    callBackend<[number, number]>("prune_storage_logs", { keepEvents, keepHistory }),

  // File Analyzer
  analyzeFile: (path: string) => callBackend<FileDetectionReport>("analyze_file", { path }),

  // Projects
  listProjects: () => callBackend<ProjectRecord[]>("list_projects"),
  registerProject: (directory: string, name?: string) =>
    callBackend<ProjectRecord>("register_project", { directory, name }),
  deleteProject: (id: string) => callBackend<boolean>("delete_project", { id }),
  analyzeProject: (directory: string) => callBackend<ProjectAnalysis>("analyze_project", { directory }),

  // Runtimes
  discoverRuntimes: (fresh = false) => callBackend<PythonRuntimeInfo[]>("discover_runtimes", { fresh }),
  listRuntimeConfigs: () => callBackend<RuntimeConfig[]>("list_runtime_configs"),
  saveRuntimeConfig: (config: RuntimeConfig) => callBackend<void>("save_runtime_config", { config }),
  deleteRuntimeConfig: (id: string) => callBackend<boolean>("delete_runtime_config", { id }),

  // Debugger & Unified Target Launch / Runtime Attachment
  debugInspectTarget: (path: string) =>
    callBackend<TargetInspectionReport>("debug_inspect_target", { path }),
  debugLaunch: (config: DebugLaunchConfig) =>
    callBackend<DebugSessionInfo>("debug_launch", { config }),
  debugAttachProcess: (pid: number) =>
    callBackend<DebugSessionInfo>("debug_attach_process", { pid }),
  debugListProcesses: () => callBackend<ProcessInfo[]>("debug_list_processes"),
  debugListSessions: () => callBackend<DebugSessionInfo[]>("debug_list_sessions"),
  debugGetSnapshot: (
    sessionId?: string | null,
    outputSince = 0,
    includeProcessDetail = false
  ) =>
    callBackend<DebugSessionSnapshot>("debug_get_snapshot", {
      sessionId: sessionId ?? null,
      outputSince,
      includeProcessDetail,
    }),
  debugSetBreakpoints: (file: string, breakpoints: BreakpointSpec[], sessionId?: string | null) =>
    callBackend<Record<string, unknown>>("debug_set_breakpoints", {
      sessionId: sessionId ?? null,
      file,
      breakpoints,
    }),
  debugDetachSession: (sessionId?: string | null, pid?: number | null, terminate = false) =>
    callBackend<boolean>("debug_detach_session", {
      sessionId: sessionId ?? null,
      pid: pid ?? null,
      terminate,
    }),
  debugParseArgs: (raw: string) => callBackend<string[]>("debug_parse_args", { raw }),
  debugCheckLaunchAuth: (args: string[]) =>
    callBackend<DebugAuthorizationStatus>("debug_check_launch_auth", { args }),
  debugListSavedTargets: () => callBackend<SavedDebugTarget[]>("debug_list_saved_targets"),
  debugSaveTarget: (target: SavedDebugTarget) =>
    callBackend<SavedDebugTarget>("debug_save_target", { target }),
  debugDeleteSavedTarget: (id: string) =>
    callBackend<boolean>("debug_delete_saved_target", { id }),
  dialogBrowseDebugFile: () => callBackend<string | null>("dialog_browse_debug_file"),
  dialogBrowseFile: (options?: {
    title?: string;
    filterLabel?: string;
    extensions?: string[];
  }) =>
    callBackend<string | null>("dialog_browse_file", {
      title: options?.title ?? null,
      filterLabel: options?.filterLabel ?? null,
      extensions: options?.extensions ?? null,
    }),
  dialogBrowseDirectory: (title?: string) =>
    callBackend<string | null>("dialog_browse_directory", { title: title ?? null }),

  debugStart: (
    scriptPath: string,
    interpreterPath: string,
    instrumentation: string,
    stopOnEntry: boolean,
    breakpoints: { line: number; condition?: string }[]
  ) =>
    callBackend<DebugSessionInfo>("debug_start", {
      scriptPath,
      interpreterPath,
      instrumentation,
      stopOnEntry,
      breakpoints,
    }),
  debugStop: (sessionId?: string | null) =>
    callBackend<void>("debug_stop", { sessionId: sessionId ?? null }),
  debugContinue: (sessionId?: string | null) =>
    callBackend<DebugSessionInfo>("debug_continue", { sessionId: sessionId ?? null }),
  debugStepOver: (sessionId?: string | null) =>
    callBackend<DebugSessionInfo>("debug_step_over", { sessionId: sessionId ?? null }),
  debugStepInto: (sessionId?: string | null) =>
    callBackend<DebugSessionInfo>("debug_step_into", { sessionId: sessionId ?? null }),
  debugStepOut: (sessionId?: string | null) =>
    callBackend<DebugSessionInfo>("debug_step_out", { sessionId: sessionId ?? null }),
  debugPause: (sessionId?: string | null) =>
    callBackend<DebugSessionInfo>("debug_pause", { sessionId: sessionId ?? null }),
  debugGetStack: (sessionId?: string | null) =>
    callBackend<StackFrameInfo[]>("debug_get_stack", { sessionId: sessionId ?? null }),
  debugGetVariables: (frameId: number, sessionId?: string | null) =>
    callBackend<VariableNode[]>("debug_get_variables", {
      frameId,
      sessionId: sessionId ?? null,
    }),
  debugExpandVariables: (variablesReference: number, scope: string, sessionId?: string | null) =>
    callBackend<VariableNode[]>("debug_expand_variables", {
      variablesReference,
      scope,
      sessionId: sessionId ?? null,
    }),
  debugSetVariable: (
    variablesReference: number,
    name: string,
    valueExpr: string,
    sessionId?: string | null
  ) =>
    callBackend<{ succeeded: boolean; new_value: string; var_type: string | null; error: string | null }>(
      "debug_set_variable",
      { variablesReference, name, valueExpr, sessionId: sessionId ?? null }
    ),
  debugEvaluate: (expression: string, frameId: number, sessionId?: string | null) =>
    callBackend<{ result: string; var_type: string | null; variables_reference: number }>(
      "debug_evaluate",
      { expression, frameId, sessionId: sessionId ?? null }
    ),
  debugReadSource: (path: string) => callBackend<string>("debug_read_source", { path }),

  // Profiler
  runProfile: (scriptPath: string, interpreterPath: string) =>
    callBackend<ProfileSession>("run_profile", { scriptPath, interpreterPath }),
  listProfileSessions: () => callBackend<ProfileSession[]>("list_profile_sessions"),
  compareProfileSessions: (baselineId: string, candidateId: string) =>
    callBackend<ProfileDiff>("compare_profile_sessions", { baselineId, candidateId }),

  // Workflows
  listWorkflows: () => callBackend<WorkflowDefinition[]>("list_workflows"),
  saveWorkflow: (workflow: WorkflowDefinition) => callBackend<number>("save_workflow", { workflow }),
  deleteWorkflow: (id: string) => callBackend<boolean>("delete_workflow", { id }),
  runWorkflow: (id: string) => callBackend<WorkflowExecutionRecord>("run_workflow", { id }),
  listWorkflowRuns: () => callBackend<WorkflowExecutionRecord[]>("list_workflow_runs"),
  listWorkflowVersions: (workflowId: string) =>
    callBackend<[number, string, WorkflowDefinition][]>("list_workflow_versions", { workflowId }),

  // Events & Scripts
  listEvents: (limit = 200) => callBackend<RuntimeEvent[]>("list_events", { limit }),
  clearEvents: () => callBackend<void>("clear_events"),
  listScripts: () => callBackend<ScriptEntry[]>("list_scripts"),
  saveScript: (script: ScriptEntry) => callBackend<void>("save_script", { script }),
  deleteScript: (id: string) => callBackend<boolean>("delete_script", { id }),
  runScript: (scriptId: string | null, source: string, interpreterPath: string) =>
    callBackend<ScriptExecutionResult>("run_script", { scriptId, source, interpreterPath }),

  // Plugins & Settings
  listPlugins: () => callBackend<PluginManifest[]>("list_plugins"),
  savePlugin: (plugin: PluginManifest) => callBackend<void>("save_plugin", { plugin }),
  getSettings: () => callBackend<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) => callBackend<void>("save_settings", { settings }),
  getUiPreferences: () => callBackend<Record<string, unknown> | null>("get_ui_preferences"),
  saveUiPreferences: (prefs: Record<string, unknown>) =>
    callBackend<void>("save_ui_preferences", { prefs }),
  clipboardWriteText: (text: string) => callBackend<void>("clipboard_write_text", { text }),
  clipboardReadText: () => callBackend<string>("clipboard_read_text"),
  isElevated: () => callBackend<boolean>("is_elevated"),
  relaunchElevated: () => callBackend<void>("relaunch_elevated"),

  // Runtime Injection & Payloads
  injectListProcesses: () => callBackend<AttachableProcess[]>("inject_list_processes"),
  injectInspectProcess: (pid: number) =>
    callBackend<AttachableProcess>("inject_inspect_process", { pid }),
  injectAttach: (pid: number) => callBackend<AttachedSessionInfo>("inject_attach", { pid }),
  injectDetach: (pid: number) => callBackend<boolean>("inject_detach", { pid }),
  injectStatus: (pid?: number) => callBackend<AttachedSessionInfo[]>("inject_status", { pid }),
  injectExecute: (pid: number, code: string, payloadId?: string | null, timeoutMs?: number) =>
    callBackend<InjectionExecutionResult>("inject_execute", {
      pid,
      code,
      payloadId: payloadId ?? null,
      timeoutMs: timeoutMs ?? null,
    }),
  injectHistory: (limit = 50) => callBackend<InjectionExecutionResult[]>("inject_history", { limit }),
  injectClearHistory: () => callBackend<void>("inject_clear_history"),
  runtimeInspectorSnapshot: (pid: number) =>
    callBackend<RuntimeInspectorSnapshot>("runtime_inspector_snapshot", { pid }),
  runtimeInspectorSetValue: (pid: number, source: string, name: string, valueLiteral: string) =>
    callBackend<RuntimeValueUpdate>("runtime_inspector_set_value", {
      pid,
      source,
      name,
      valueLiteral,
    }),
  runtimeMemoryScan: (
    pid: number,
    query: string,
    options?: {
      exact?: boolean;
      caseSensitive?: boolean;
      valueType?: "str" | "int" | "float" | "bool" | "any";
      narrowTo?: MemoryScanKey[] | null;
    }
  ) =>
    callBackend<MemoryScanResult>("runtime_memory_scan", {
      pid,
      query,
      exact: options?.exact ?? false,
      caseSensitive: options?.caseSensitive ?? false,
      valueType: options?.valueType ?? "str",
      narrowTo: options?.narrowTo ?? null,
    }),
  runtimeMemoryPatch: (
    pid: number,
    ownerId: string,
    location: string,
    key: string,
    valueType: string,
    newValue: string
  ) =>
    callBackend<MemoryPatchResult>("runtime_memory_patch", {
      pid,
      ownerId,
      location,
      key,
      valueType,
      newValue,
    }),
  payloadsList: () => callBackend<PayloadDefinition[]>("payloads_list"),
  payloadsSaveCustom: (payload: PayloadDefinition) =>
    callBackend<PayloadDefinition>("payloads_save_custom", { payload }),
  payloadsDeleteCustom: (id: string) => callBackend<boolean>("payloads_delete_custom", { id }),
  payloadsCheckModifiesState: (code: string) =>
    callBackend<boolean>("payloads_check_modifies_state", { code }),
};

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return "0 B";
  const units = ["B", "KiB", "MiB", "GiB"];
  let idx = 0;
  let val = bytes;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return `${val.toFixed(idx === 0 ? 0 : 1)} ${units[idx]}`;
}
