use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use clap::Subcommand;
use colored::Colorize;
use comfy_table::{Cell, ContentArrangement, Table};
use pyhornet_core::auth::{
    args_contain_debuggable, parse_windows_command_line, DebugAuthorizationStatus, DEBUGGABLE_FLAG,
};
use pyhornet_core::config::default_database_path;
use pyhornet_core::debugger::{
    BreakpointSpec, DebugLaunchConfig, DebugMode, DebugSessionStatus, InstrumentationLevel,
};
use pyhornet_debugger::DebugService;
use pyhornet_storage::Storage;

#[derive(Debug, Subcommand)]
pub enum DebugAction {
    /// Launch a Python script or supported Python executable under PyHornet debugging
    Launch {
        /// Target executable (.exe) or Python script (.py / .pyw)
        target: PathBuf,
        /// Explicit --debuggable authorization flag (passed through to target)
        #[arg(long)]
        debuggable: bool,
        /// Command-line argument string passed intact to the target application
        #[arg(long, allow_hyphen_values = true)]
        args: Option<String>,
        /// Working directory for the launched application
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// Environment variables in KEY=VALUE form (repeatable)
        #[arg(long = "env")]
        env_vars: Vec<String>,
        /// Python interpreter path (for .py / .pyw scripts)
        #[arg(long)]
        interpreter: Option<PathBuf>,
        /// Debug mode: auto, dap, monitor
        #[arg(long, default_value = "auto")]
        mode: String,
        /// Instrumentation level: basic, standard, detailed, deep
        #[arg(long, default_value = "standard")]
        level: String,
        /// Pause on first executable line (DAP sessions)
        #[arg(long)]
        stop_on_entry: bool,
        /// Break on raised exceptions (DAP sessions)
        #[arg(long)]
        break_on_exceptions: bool,
        /// Open target application in a separate Windows console window
        #[arg(long)]
        external_console: bool,
        /// Breakpoint line numbers in target script (repeatable)
        #[arg(long = "bp")]
        breakpoints: Vec<u32>,
        /// Additional arguments after `--` passed verbatim to the target
        #[arg(last = true)]
        trailing_args: Vec<String>,
    },
    /// List running Python processes with --debuggable authorization and compatibility status
    Processes,
    /// Inspect a running process (--pid) or inspect an executable/script file (--file)
    Inspect {
        #[arg(long)]
        pid: Option<u32>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Show --debuggable authorization and session status for a running PID
    Status {
        #[arg(long)]
        pid: u32,
    },
    /// Attach to an already-running --debuggable Python process
    Attach {
        #[arg(long)]
        pid: u32,
    },
    /// List active / tracked PyHornet debug sessions
    Sessions,
    /// Detach cleanly from an attached debug session without terminating the target process
    Detach {
        #[arg(long)]
        pid: u32,
    },
}

pub fn run_debug(action: DebugAction, as_json: bool) -> Result<()> {
    let storage = Storage::open(&default_database_path())?;
    let service = DebugService::new(storage);

    match action {
        DebugAction::Launch {
            target,
            debuggable,
            args,
            cwd,
            env_vars,
            interpreter,
            mode,
            level,
            stop_on_entry,
            break_on_exceptions,
            external_console,
            breakpoints,
            trailing_args,
        } => {
            let mut final_args = Vec::new();
            if let Some(raw_args) = args {
                final_args.extend(parse_windows_command_line(&raw_args));
            }
            final_args.extend(trailing_args);
            if debuggable && !args_contain_debuggable(&final_args) {
                final_args.push(DEBUGGABLE_FLAG.to_string());
            }

            let mut env_map = BTreeMap::new();
            for entry in env_vars {
                let Some((k, v)) = entry.split_once('=') else {
                    bail!("invalid --env entry '{entry}'; expected KEY=VALUE");
                };
                env_map.insert(k.to_string(), v.to_string());
            }

            let parsed_mode = match mode.to_ascii_lowercase().as_str() {
                "dap" | "full_dap" => DebugMode::FullDap,
                "monitor" | "launch_monitor" => DebugMode::LaunchMonitor,
                _ => DebugMode::Auto,
            };

            let inst = match level.to_ascii_lowercase().as_str() {
                "basic" => InstrumentationLevel::Basic,
                "detailed" => InstrumentationLevel::Detailed,
                "deep" => InstrumentationLevel::Deep,
                _ => InstrumentationLevel::Standard,
            };

            let bp_specs: Vec<BreakpointSpec> = breakpoints
                .into_iter()
                .map(|line| BreakpointSpec {
                    file: target.to_string_lossy().into_owned(),
                    line,
                    condition: None,
                    hit_condition: None,
                    log_message: None,
                    enabled: true,
                })
                .collect();

            // Inspect first so we can report rich metadata even if launch is rejected.
            let inspection = service.inspect_target(&target)?;
            if !inspection.supported {
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "supported": false,
                            "inspection": inspection,
                            "error": inspection.summary,
                        }))?
                    );
                }
                bail!("{}", inspection.summary);
            }

            let cfg = DebugLaunchConfig {
                target_path: target.to_string_lossy().into_owned(),
                args: final_args,
                working_dir: cwd.map(|p| p.to_string_lossy().into_owned()),
                env_vars: env_map,
                interpreter_path: interpreter.map(|p| p.to_string_lossy().into_owned()),
                mode: parsed_mode,
                instrumentation: inst,
                stop_on_entry,
                break_on_exceptions,
                use_external_console: external_console,
                breakpoints: bp_specs,
            };

            let session = service.launch(cfg)?;
            let sid = session.session_id.clone();

            let mut frames = Vec::new();
            if session.mode == DebugMode::FullDap {
                if session.status == DebugSessionStatus::Paused {
                    frames = service.stack_trace(Some(&sid)).unwrap_or_default();
                    let _ = service.continue_execution(Some(&sid));
                }
                // Wait briefly for target output to flush before finishing CLI run.
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline {
                    if let Ok(snap) = service.get_snapshot(Some(&sid))
                        && matches!(
                            snap.info.status,
                            DebugSessionStatus::Terminated | DebugSessionStatus::Stopped
                        )
                    {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            } else {
                // Allow short-lived packaged apps to emit output/exit, while letting long-running apps continue.
                let deadline = Instant::now() + Duration::from_millis(1200);
                while Instant::now() < deadline {
                    if let Ok(snap) = service.get_snapshot(Some(&sid))
                        && matches!(
                            snap.info.status,
                            DebugSessionStatus::Terminated | DebugSessionStatus::Stopped
                        )
                    {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }

            let snapshot = service.get_snapshot(Some(&sid))?;
            if session.mode == DebugMode::FullDap {
                let _ = service.stop_or_detach(Some(&sid), None, true);
            }

            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "inspection": inspection,
                        "session": snapshot.info,
                        "frames": frames,
                        "output": snapshot.output,
                        "exceptions": snapshot.exceptions,
                    }))?
                );
                return Ok(());
            }

            println!(
                "{}",
                format!(
                    "PyHornet Debug Launch — {} ({})",
                    inspection.file_name, inspection.target_kind_label
                )
                .green()
                .bold()
            );
            println!("  Session ID    : {}", snapshot.info.session_id);
            println!(
                "  PID           : {}",
                snapshot
                    .info
                    .pid
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "-".to_string())
            );
            println!("  Mode          : {}", snapshot.info.mode);
            println!("  Backend       : {}", snapshot.info.adapter_backend);
            println!("  Authorization : {}", snapshot.info.authorization);
            println!("  Arguments     : {:?}", snapshot.info.launch_args);
            println!(
                "  Working Dir   : {}",
                snapshot.info.working_dir.as_deref().unwrap_or("(default)")
            );
            println!("  Status        : {:?}", snapshot.info.status);

            if !frames.is_empty() {
                println!("\n{}", "Paused Stack Frames:".cyan().bold());
                for fr in &frames {
                    println!(
                        "  #{} {} ({}:{})",
                        fr.id,
                        fr.name,
                        fr.file.as_deref().unwrap_or("<unknown>"),
                        fr.line
                    );
                }
            }

            if !snapshot.output.is_empty() {
                println!("\n{}", "Execution Output:".cyan().bold());
                for line in &snapshot.output {
                    println!("  [{}] {}", line.stream, line.text);
                }
            }

            if !snapshot.exceptions.is_empty() {
                println!("\n{}", "Exceptions:".red().bold());
                for ex in &snapshot.exceptions {
                    println!("  {}: {}", ex.exc_type, ex.message);
                }
            }
            Ok(())
        }

        DebugAction::Processes => {
            let procs = service.list_processes()?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&procs)?);
                return Ok(());
            }
            println!("{}", "PyHornet — Python Processes (Runtime Discovery)".green().bold());
            let mut table = new_table(&[
                "PID",
                "NAME",
                "PYTHON",
                "RUNTIME TYPE",
                "COMPATIBLE",
                "AUTHORIZATION",
                "EXECUTABLE",
            ]);
            for p in &procs {
                let auth_text = format!("{}: {}", p.authorization.label(), p.authorization.detail());
                table.add_row(vec![
                    Cell::new(p.pid),
                    Cell::new(&p.base_name),
                    Cell::new(&p.python_version),
                    Cell::new(&p.runtime_type),
                    Cell::new(if p.attachment_compatible { "yes" } else { "no" }),
                    Cell::new(auth_text),
                    Cell::new(&p.executable_path),
                ]);
            }
            println!("{table}");
            let attachable_count = procs.iter().filter(|p| p.attachment_compatible).count();
            println!(
                "Found {} Python process(es) ({} attachable).",
                procs.len(),
                attachable_count
            );
            Ok(())
        }

        DebugAction::Inspect { pid, file } => match (pid, file) {
            (Some(target_pid), None) => {
                let detail = service.inspect_process(target_pid)?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&detail)?);
                    return Ok(());
                }
                let p = &detail.process;
                println!(
                    "{}",
                    format!("Process Inspection — PID {} ({})", p.pid, p.base_name)
                        .green()
                        .bold()
                );
                println!("  Executable    : {}", p.executable_path);
                println!("  Python        : {} ({})", p.python_version, p.python_dll);
                println!("  Architecture  : {}", p.architecture);
                println!("  Runtime Type  : {}", p.runtime_type);
                println!(
                    "  Compatible    : {}",
                    if p.attachment_compatible { "Yes" } else { "No" }
                );
                println!("  Authorization : {}", p.authorization);
                println!(
                    "  Command Line  : {}",
                    p.command_line.as_deref().unwrap_or("<inaccessible>")
                );
                println!("  Modules       : {}", detail.modules.len());
                println!("  Threads       : {}", detail.threads.len());
                for w in &detail.access_warnings {
                    println!("  {} {w}", "note:".yellow());
                }
                Ok(())
            }
            (None, Some(path)) => {
                let report = service.inspect_target(&path)?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                    return Ok(());
                }
                println!(
                    "{}",
                    format!("Target Inspection — {}", report.file_name)
                        .green()
                        .bold()
                );
                println!("  Path           : {}", report.path);
                println!("  Target Type    : {}", report.target_kind_label);
                println!(
                    "  Supported      : {}",
                    if report.supported { "Yes" } else { "No" }
                );
                println!("  Recommended    : {}", report.recommended_mode);
                println!(
                    "  Python Version : {}",
                    report.detected_python_version.as_deref().unwrap_or("unknown")
                );
                println!("  Architecture   : {}", report.architecture);
                println!("  Summary        : {}", report.summary);
                println!(
                    "  Capabilities   : breakpoints={}, stepping={}, stack={}, vars={}, var_edit={}, eval={}, output={}, runtime_info={}",
                    report.capabilities.breakpoints,
                    report.capabilities.stepping,
                    report.capabilities.call_stack,
                    report.capabilities.locals_globals,
                    report.capabilities.variable_modification,
                    report.capabilities.expression_eval,
                    report.capabilities.execution_output,
                    report.capabilities.runtime_info
                );
                for note in &report.notes {
                    println!("  - {note}");
                }
                Ok(())
            }
            _ => bail!("specify either --pid <PID> or --file <PATH>"),
        },

        DebugAction::Status { pid } => {
            let detail = service.inspect_process(pid)?;
            let sessions = service.list_sessions()?;
            let active_session = sessions.into_iter().find(|s| s.pid == Some(pid));

            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "pid": pid,
                        "process": detail.process,
                        "authorization": detail.process.authorization,
                        "authorized": detail.process.is_debuggable,
                        "session": active_session,
                    }))?
                );
                return Ok(());
            }

            let p = &detail.process;
            let auth_badge = match p.authorization {
                DebugAuthorizationStatus::Inaccessible => {
                    format!("Restricted: {}", p.authorization.detail())
                        .yellow()
                        .bold()
                }
                _ => format!("Ready: {}", p.authorization.detail())
                    .green()
                    .bold(),
            };
            println!(
                "{}",
                format!("Debug Status — PID {} ({})", p.pid, p.base_name)
                    .green()
                    .bold()
            );
            println!("  Authorization : {auth_badge}");
            println!("  Python        : {} ({})", p.python_version, p.runtime_type);
            println!(
                "  Compatible    : {}",
                if p.attachment_compatible { "Yes" } else { "No" }
            );
            println!("  Executable    : {}", p.executable_path);
            println!(
                "  Command Line  : {}",
                p.command_line.as_deref().unwrap_or("<inaccessible>")
            );
            if let Some(sess) = active_session {
                println!(
                    "  Active Session: {} ({}, {:?})",
                    sess.session_id, sess.adapter_backend, sess.status
                );
            } else {
                println!("  Active Session: none");
            }
            Ok(())
        }

        DebugAction::Attach { pid } => {
            let session = service.attach(pid)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&session)?);
                return Ok(());
            }
            println!(
                "{}",
                format!(
                    "Attached to PID {} ({}) — {} [{}]",
                    pid,
                    session.target_kind.label(),
                    session.adapter_backend,
                    session.authorization
                )
                .green()
                .bold()
            );
            println!("  Session ID   : {}", session.session_id);
            println!("  Executable   : {}", session.target_path);
            println!(
                "  Capabilities : runtime_info={}, eval={}, breakpoints={}, stepping={}",
                session.capabilities.runtime_info,
                session.capabilities.expression_eval,
                session.capabilities.breakpoints,
                session.capabilities.stepping
            );
            Ok(())
        }

        DebugAction::Sessions => {
            let sessions = service.list_sessions()?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&sessions)?);
                return Ok(());
            }
            if sessions.is_empty() {
                println!("No active debug sessions.");
                return Ok(());
            }
            let mut table = new_table(&[
                "SESSION",
                "PID",
                "TYPE",
                "MODE",
                "STATUS",
                "AUTH",
                "TARGET",
            ]);
            for s in &sessions {
                table.add_row(vec![
                    Cell::new(s.session_id.chars().take(8).collect::<String>()),
                    Cell::new(s.pid.map(|p| p.to_string()).unwrap_or_else(|| "-".to_string())),
                    Cell::new(s.target_kind.label()),
                    Cell::new(s.mode.to_string()),
                    Cell::new(format!("{:?}", s.status)),
                    Cell::new(s.authorization.label()),
                    Cell::new(&s.target_path),
                ]);
            }
            println!("{table}");
            Ok(())
        }

        DebugAction::Detach { pid } => {
            let detached = service.stop_or_detach(None, Some(pid), false)?;
            if as_json {
                println!(
                    "{}",
                    serde_json::json!({ "pid": pid, "detached": detached })
                );
            } else if detached {
                println!("Detached from PID {pid} (target process remains running).");
            } else {
                println!("No active tracked debug session found for PID {pid}.");
            }
            Ok(())
        }
    }
}

fn new_table(headers: &[&str]) -> Table {
    let mut table = Table::new();
    table.set_content_arrangement(ContentArrangement::Dynamic);
    table.set_header(headers.iter().copied());
    table
}
