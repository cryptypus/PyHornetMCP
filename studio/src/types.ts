export type NavPageId =
  | "overview"
  | "processes"
  | "inspector"
  | "projects"
  | "analyzer"
  | "debugger"
  | "injection"
  | "profiler"
  | "workflows"
  | "runtimes"
  | "events"
  | "logs"
  | "extensions"
  | "settings";

export type DebugAuthorizationStatus = "debuggable" | "not_debuggable" | "inaccessible";

export type DebugTargetKind =
  | "python_script"
  | "python_executable"
  | "py_installer_app"
  | "packaged_python_app"
  | "embedded_python_executable"
  | "unsupported_executable";

export type DebugMode = "auto" | "full_dap" | "launch_monitor" | "runtime_inspect" | "unsupported";

export interface DebugCapabilities {
  can_launch_debug: boolean;
  can_attach: boolean;
  breakpoints: boolean;
  stepping: boolean;
  pause_resume: boolean;
  call_stack: boolean;
  locals_globals: boolean;
  variable_modification: boolean;
  expression_eval: boolean;
  exception_reporting: boolean;
  source_navigation: boolean;
  runtime_info: boolean;
  execution_output: boolean;
  unavailable_reasons: Record<string, string>;
}

export interface TargetInspectionReport {
  path: string;
  file_name: string;
  target_kind: DebugTargetKind;
  target_kind_label: string;
  supported: boolean;
  recommended_mode: DebugMode;
  available_modes: DebugMode[];
  requires_interpreter: boolean;
  detected_python_version: string | null;
  architecture: string;
  default_working_dir: string | null;
  capabilities: DebugCapabilities;
  scanner_report: FileDetectionReport;
  summary: string;
  notes: string[];
}

export interface BreakpointSpec {
  file: string;
  line: number;
  condition: string | null;
  hit_condition: string | null;
  log_message: string | null;
  enabled: boolean;
}

export interface DebugLaunchConfig {
  target_path: string;
  args: string[];
  working_dir: string | null;
  env_vars: Record<string, string>;
  interpreter_path: string | null;
  mode: DebugMode;
  instrumentation: "basic" | "standard" | "detailed" | "deep";
  stop_on_entry: boolean;
  break_on_exceptions: boolean;
  use_external_console: boolean;
  breakpoints: BreakpointSpec[];
}

export interface SavedDebugTarget {
  id: string;
  name: string;
  target_path: string;
  args: string[];
  working_dir: string | null;
  env_vars: Record<string, string>;
  interpreter_path: string | null;
  mode: DebugMode;
  instrumentation: "basic" | "standard" | "detailed" | "deep";
  pinned: boolean;
  last_used_at: string;
}

export interface DebugOutputLine {
  stream: string;
  text: string;
  timestamp: string;
}

export interface DebugExceptionInfo {
  exc_type: string;
  message: string;
  traceback: string | null;
  file: string | null;
  line: number | null;
  timestamp: string;
}

export interface ProcessInfo {
  pid: number;
  base_name: string;
  python_dll: string;
  python_version: string;
  architecture: string;
  executable_path: string;
  runtime_path: string;
  runtime_type: string;
  command_line: string | null;
  command_line_args: string[];
  authorization: DebugAuthorizationStatus;
  authorization_detail: string;
  attachment_compatible: boolean;
  is_debuggable: boolean;
  debug_status: string;
  memory_bytes: number;
  cpu_percent: number;
  is_embedded: boolean;
  is_managed: boolean;
}

export interface ProcessDetail {
  process: ProcessInfo;
  modules: { name: string; path: string }[];
  threads: { thread_id: number; base_priority: number }[];
  environment: Record<string, string>;
  access_warnings: string[];
}

export interface PythonRuntimeInfo {
  id: string;
  executable_path: string;
  version: string;
  architecture: string;
  is_embedded: boolean;
  is_venv: boolean;
  site_packages: string | null;
  has_debugpy: boolean;
  has_pip: boolean;
  discovery_source: string;
}

export interface RuntimeConfig {
  id: string;
  name: string;
  interpreter_path: string;
  venv_path: string | null;
  working_dir: string | null;
  env_vars: Record<string, string>;
  launch_args: string[];
  updated_at: string;
}

export interface FileDetectionReport {
  path: string;
  file_size: number;
  extension: string;
  python_detected: boolean;
  confidence: "confirmed" | "highly_likely" | "possible" | "not_detected";
  score: number;
  detected_version: string | null;
  packaging: string;
  embedded_runtime: boolean;
  identified_modules: string[];
  bundled_dependencies: string[];
  architecture: string;
  indicators: { kind: string; detail: string; weight: number }[];
  warnings: string[];
}

export interface DependencySpec {
  name: string;
  version_constraint: string | null;
  source_file: string;
  is_dev: boolean;
  installed_version: string | null;
}

export interface ProjectIssue {
  kind: string;
  severity: string;
  message: string;
  location: string | null;
}

export interface ProjectAnalysis {
  directory: string;
  detected_manifests: string[];
  virtual_envs: string[];
  entry_points: string[];
  packages: string[];
  frameworks: string[];
  python_requires: string | null;
  dependencies: DependencySpec[];
  dependency_graph: { from: string; to: string; kind: string }[];
  issues: ProjectIssue[];
}

export interface ProjectRecord {
  id: string;
  name: string;
  directory: string;
  interpreter_path: string | null;
  venv_path: string | null;
  entry_point: string | null;
  frameworks: string[];
  dependencies: DependencySpec[];
  env_vars: Record<string, string>;
  launch_args: string[];
  debug_config: { instrumentation_level: string; stop_on_entry: boolean; just_my_code: boolean };
  profile_config: { capture_memory: boolean; sample_interval_ms: number };
  workflow_ids: string[];
  created_at: string;
  updated_at: string;
}

export interface StackFrameInfo {
  id: number;
  name: string;
  module: string | null;
  file: string | null;
  line: number;
  column: number;
  thread_id: number;
}

export interface VariableNode {
  name: string;
  value: string;
  var_type: string;
  object_id: string | null;
  scope: string;
  parent_variables_reference: number;
  variables_reference: number;
  expandable: boolean;
}

export interface DebugSessionInfo {
  session_id: string;
  target_path: string;
  target_kind: DebugTargetKind;
  script_path: string;
  interpreter_path: string;
  pid: number | null;
  dap_port: number;
  adapter_backend: string;
  mode: DebugMode;
  instrumentation: "basic" | "standard" | "detailed" | "deep";
  launch_args: string[];
  working_dir: string | null;
  authorization: DebugAuthorizationStatus;
  capabilities: DebugCapabilities;
  status: "starting" | "running" | "paused" | "stopped" | "terminated" | "failed";
  stop_reason: string | null;
  active_thread_id: number | null;
  exit_code: number | null;
  attached: boolean;
  started_at: string;
  last_exception: DebugExceptionInfo | null;
}

export interface DebugSessionSnapshot {
  info: DebugSessionInfo;
  output: DebugOutputLine[];
  total_output_count: number;
  exceptions: DebugExceptionInfo[];
  process_detail: ProcessDetail | null;
}

export interface RuntimeEvent {
  id: string;
  timestamp: string;
  category: string;
  severity: string;
  pid: number;
  thread_id: number;
  module: string | null;
  function: string | null;
  source_file: string | null;
  source_line: number | null;
  message: string;
  metadata: Record<string, unknown>;
}

export interface FlameNode {
  name: string;
  value_ms: number;
  calls: number;
  children: FlameNode[];
}

export interface ProfileSession {
  id: string;
  name: string;
  script_path: string;
  interpreter_path: string;
  started_at: string;
  duration_ms: number;
  peak_memory_bytes: number;
  functions: {
    function_name: string;
    module: string;
    file: string;
    line: number;
    call_count: number;
    total_time_ms: number;
    self_time_ms: number;
    avg_time_ms: number;
  }[];
  modules: { module: string; call_count: number; total_time_ms: number; self_time_ms: number }[];
  threads: { thread_id: number; thread_name: string; call_count: number; total_time_ms: number }[];
  flame_root: FlameNode | null;
  samples: { timestamp_ms: number; cpu_percent: number; memory_bytes: number }[];
}

export interface ProfileDiff {
  baseline_id: string;
  candidate_id: string;
  duration_delta_ms: number;
  memory_delta_bytes: number;
  function_diffs: {
    function_name: string;
    module: string;
    baseline_total_ms: number;
    candidate_total_ms: number;
    delta_ms: number;
    delta_percent: number;
    baseline_calls: number;
    candidate_calls: number;
  }[];
}

export interface WorkflowNodeData {
  id: string;
  kind: string;
  label: string;
  position: { x: number; y: number };
  config: Record<string, unknown>;
}

export interface WorkflowEdgeData {
  id: string;
  source: string;
  target: string;
  source_handle: string | null;
  target_handle: string | null;
  condition_branch: string | null;
}

export interface WorkflowDefinition {
  schema_version: number;
  id: string;
  name: string;
  description: string;
  enabled: boolean;
  created_at: string;
  updated_at: string;
  nodes: WorkflowNodeData[];
  edges: WorkflowEdgeData[];
  variables: Record<string, unknown>;
  execution_settings: {
    timeout_secs: number;
    max_loop_iterations: number;
    stop_on_error: boolean;
    authorized_targets: string[];
  };
}

export interface WorkflowExecutionRecord {
  run_id: string;
  workflow_id: string;
  workflow_name: string;
  status: "running" | "succeeded" | "failed" | "cancelled";
  started_at: string;
  finished_at: string | null;
  steps: {
    node_id: string;
    node_label: string;
    status: string;
    started_at: string;
    duration_ms: number;
    output: unknown;
    error: string | null;
  }[];
  error: string | null;
}

export interface ScriptEntry {
  id: string;
  name: string;
  folder: string;
  description: string;
  tags: string[];
  content: string;
  version: number;
  created_at: string;
  updated_at: string;
}

export interface ScriptExecutionResult {
  script_id: string | null;
  interpreter_path: string;
  exit_code: number;
  stdout: string;
  stderr: string;
  duration_ms: number;
}

export interface PluginManifest {
  api_version: number;
  id: string;
  name: string;
  version: string;
  author: string;
  description: string;
  entry_point: string;
  capabilities: string[];
  approved: boolean;
  enabled: boolean;
}

export interface AppSettings {
  theme: "dark" | "light";
  workspace_dir: string;
  default_instrumentation: "basic" | "standard" | "detailed" | "deep";
  log_level: string;
  redact_secrets: boolean;
  auto_save_workflows: boolean;
  first_launch_completed: boolean;
}

export type AttachmentState =
  | "disconnected"
  | "connecting"
  | "connected"
  | "executing"
  | "connection_lost"
  | "error";

export interface AttachableProcess {
  pid: number;
  base_name: string;
  python_version: string;
  architecture: string;
  executable_path: string;
  runtime_type: string;
  command_line: string | null;
  script: string | null;
  memory_bytes: number;
  authorization: DebugAuthorizationStatus;
  attachable: boolean;
  has_eval_bridge: boolean;
  attach_port: number | null;
  attachment_state: AttachmentState;
  status_detail: string;
}

export interface AttachedSessionInfo {
  pid: number;
  base_name: string;
  python_version: string;
  executable_path: string;
  cwd: string;
  port: number;
  protocol_version: number;
  state: AttachmentState;
  connected_at: string;
}

export interface InjectionExecutionResult {
  execution_id: string;
  pid: number;
  timestamp: string;
  ok: boolean;
  stdout: string;
  stderr: string;
  return_value: string | null;
  exception_type: string | null;
  exception_message: string | null;
  traceback: string | null;
  duration_ms: number;
  payload_id: string | null;
  code_preview: string;
}

export type PayloadCategory =
  | "runtime_inspection"
  | "diagnostics"
  | "profiling"
  | "developer_utilities"
  | "custom";

export interface PayloadDefinition {
  id: string;
  name: string;
  description: string;
  category: PayloadCategory;
  folder: string;
  tags: string[];
  code: string;
  permissions: string[];
  expected_output: string;
  compatibility: string;
  modifies_state: boolean;
  builtin: boolean;
  created_at: string;
  updated_at: string;
}

export interface RuntimeModuleInfo {
  name: string;
  file: string | null;
  is_builtin: boolean;
  is_package: boolean;
  attr_count: number;
  is_user: boolean;
}

export interface RuntimeClassInfo {
  name: string;
  module: string;
  bases: string[];
  file: string | null;
  line: number | null;
  methods: string[];
  class_methods: string[];
  static_methods: string[];
  attributes: string[];
}

export interface RuntimeFunctionInfo {
  name: string;
  module: string;
  file: string | null;
  line: number | null;
  signature: string;
  annotations: string[];
}

export interface RuntimeVarInfo {
  name: string;
  type_name: string;
  value_preview: string;
  is_expandable: boolean;
  is_redacted: boolean;
  source: string;
}

export interface RuntimeStringEntry {
  owner_id?: string;
  location?: string;
  source: string;
  name: string;
  value: string;
  length: number;
  is_redacted: boolean;
  editable?: boolean;
}

export interface MemoryScanMatch {
  owner_id: string;
  owner_type: string;
  owner_name: string;
  location: string;
  key: string;
  value_type: string;
  value: string;
  is_redacted: boolean;
  editable: boolean;
}

export interface MemoryScanKey {
  owner_id: string;
  key: string;
}

export interface MemoryScanResult {
  matches: MemoryScanMatch[];
  scanned_objects: number;
  truncated: boolean;
  duration_ms: number;
}

export interface MemoryPatchResult {
  owner_id: string;
  location: string;
  key: string;
  value_type: string;
  new_value: string;
}

export interface RuntimeInspectorSnapshot {
  pid: number;
  python_version: string;
  executable: string;
  cwd: string;
  active_threads: number;
  modules_total: number;
  duration_ms: number;
  captured_at: string;
  modules: RuntimeModuleInfo[];
  classes: RuntimeClassInfo[];
  functions: RuntimeFunctionInfo[];
  globals: RuntimeVarInfo[];
  strings: RuntimeStringEntry[];
}

export interface RuntimeValueUpdate {
  name: string;
  source: string;
  type_name: string;
  value_preview: string;
  string_value: string | null;
}
