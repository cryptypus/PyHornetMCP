mod debug;
mod inject;

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use colored::Colorize;
use comfy_table::{Cell, ContentArrangement, Table};
use pyhornet_core::config::default_database_path;
use pyhornet_core::debugger::InstrumentationLevel;
use pyhornet_storage::Storage;

#[derive(Debug, Parser)]
#[command(
    name = "pyhornet",
    version,
    about = "PyHornet — Get inside your Python runtime."
)]
struct Cli {
    /// Emit machine-readable JSON output
    #[arg(long, global = true)]
    json: bool,

    /// Suppress non-essential output
    #[arg(short, long, global = true)]
    quiet: bool,

    /// Enable verbose diagnostic logging
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Discover accessible running Python processes
    Scan,
    /// Inspect a Python project directory, dependencies, and issues
    Inspect { path: PathBuf },
    /// Statically detect whether a file or binary contains Python code/runtimes
    Detect { file: PathBuf },
    /// Discover installed Python interpreters on this machine
    Runtimes,
    /// Inspect runtime details for a specific PID
    Runtime {
        #[command(subcommand)]
        action: RuntimeAction,
    },
    /// Launch a Python script under PyHornet managed monitoring, profiling, or debugging
    Launch {
        script: PathBuf,
        #[arg(long)]
        debug: bool,
        #[arg(long)]
        profile: bool,
        #[arg(long)]
        interpreter: Option<PathBuf>,
        #[arg(long, default_value = "standard")]
        level: String,
    },
    /// Manage and execute automation workflows
    Workflow {
        #[command(subcommand)]
        action: WorkflowAction,
    },
    /// Launch, attach, inspect, and manage PyHornet debugging sessions
    Debug {
        #[command(subcommand)]
        action: debug::DebugAction,
    },
    /// Attach to an authorized running Python process and execute payloads or code
    Inject {
        #[command(subcommand)]
        action: inject::InjectAction,
    },
    /// View stored runtime event logs
    Logs {
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Run first-launch environment diagnostics
    Doctor,
}

#[derive(Debug, Subcommand)]
enum RuntimeAction {
    /// Show detailed process modules, threads, and debug availability for PID
    Info { pid: u32 },
}

#[derive(Debug, Subcommand)]
enum WorkflowAction {
    /// List saved workflows and built-in templates
    List,
    /// Execute a saved workflow or template by ID or name
    Run { target: String },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    init_tracing(cli.verbose, cli.quiet);

    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{} {err:#}", "error:".red().bold());
            ExitCode::FAILURE
        }
    }
}

fn init_tracing(verbose: bool, quiet: bool) {
    let level = if quiet {
        "error"
    } else if verbose {
        "debug"
    } else {
        "warn"
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter(level)
        .without_time()
        .try_init();
}

async fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Commands::Scan => cmd_scan(cli.json),
        Commands::Inspect { path } => cmd_inspect(path, cli.json),
        Commands::Detect { file } => cmd_detect(file, cli.json),
        Commands::Runtimes => cmd_runtimes(cli.json),
        Commands::Runtime {
            action: RuntimeAction::Info { pid },
        } => cmd_runtime_info(pid, cli.json),
        Commands::Launch {
            script,
            debug,
            profile,
            interpreter,
            level,
        } => cmd_launch(script, debug, profile, interpreter, &level, cli.json),
        Commands::Workflow { action } => cmd_workflow(action, cli.json).await,
        Commands::Debug { action } => debug::run_debug(action, cli.json),
        Commands::Inject { action } => inject::run_inject(action, cli.json),
        Commands::Logs { limit } => cmd_logs(limit, cli.json),
        Commands::Doctor => cmd_doctor(cli.json),
    }
}

fn cmd_scan(as_json: bool) -> Result<()> {
    let procs = pyhornet_process::scan_python_processes(&HashSet::new())?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&procs)?);
        return Ok(());
    }
    println!("{}", "PyHornet — Python Process Scanner".emerald_title());
    let mut table = new_table(&[
        "PID",
        "BASE",
        "VERSION",
        "ARCH",
        "RUNTIME TYPE",
        "AUTHORIZATION",
        "MEMORY",
        "CPU",
        "RUNTIME",
    ]);
    for p in &procs {
        table.add_row(vec![
            Cell::new(p.pid),
            Cell::new(&p.base_name),
            Cell::new(&p.python_version),
            Cell::new(p.architecture.to_string()),
            Cell::new(&p.runtime_type),
            Cell::new(p.authorization.to_string()),
            Cell::new(format_bytes(p.memory_bytes)),
            Cell::new(format!("{:.1}%", p.cpu_percent)),
            Cell::new(&p.runtime_path),
        ]);
    }
    println!("{table}");
    println!("Found {} Python process(es).", procs.len());
    Ok(())
}

fn cmd_inspect(path: PathBuf, as_json: bool) -> Result<()> {
    let report = pyhornet_projects::analyze_project(&path)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!("{}", format!("PyHornet Project Analysis — {}", report.directory).emerald_title());
    println!("  Manifests      : {}", join_or_none(&report.detected_manifests));
    println!("  Virtual Envs   : {}", join_or_none(&report.virtual_envs));
    println!("  Entry Points   : {}", join_or_none(&report.entry_points));
    println!("  Python Requires: {}", report.python_requires.as_deref().unwrap_or("unspecified"));
    println!(
        "  Frameworks     : {}",
        report
            .frameworks
            .iter()
            .map(|f| format!("{f:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    );

    if !report.dependencies.is_empty() {
        let mut table = new_table(&["PACKAGE", "CONSTRAINT", "SOURCE", "DEV"]);
        for d in &report.dependencies {
            table.add_row(vec![
                Cell::new(&d.name),
                Cell::new(d.version_constraint.as_deref().unwrap_or("*")),
                Cell::new(&d.source_file),
                Cell::new(if d.is_dev { "yes" } else { "no" }),
            ]);
        }
        println!("\n{table}");
    }

    if !report.issues.is_empty() {
        println!("\n{}", "Issues:".yellow().bold());
        for issue in &report.issues {
            println!("  [{}] {}", issue.severity.to_uppercase(), issue.message);
        }
    }
    Ok(())
}

fn cmd_detect(file: PathBuf, as_json: bool) -> Result<()> {
    let report = pyhornet_scanner::analyze_file(&file)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!("{}", format!("PyHornet File Detector — {}", report.path).emerald_title());
    println!(
        "  Python Detected : {}",
        if report.python_detected {
            "Yes".green().bold()
        } else {
            "No".dimmed()
        }
    );
    println!("  Confidence      : {} (score {})", report.confidence, report.score);
    println!("  Packaging       : {}", report.packaging);
    println!("  Version         : {}", report.detected_version.as_deref().unwrap_or("unknown"));
    println!("  Architecture    : {}", report.architecture);
    println!("  Embedded Runtime: {}", if report.embedded_runtime { "yes" } else { "no" });
    if !report.identified_modules.is_empty() {
        println!("  Modules         : {}", report.identified_modules.join(", "));
    }
    if !report.bundled_dependencies.is_empty() {
        println!("  Bundled Deps    : {}", report.bundled_dependencies.join(", "));
    }
    for ind in &report.indicators {
        println!("  + [{}] {} (w={})", ind.kind, ind.detail, ind.weight);
    }
    for w in &report.warnings {
        println!("  {} {w}", "warn:".yellow());
    }
    Ok(())
}

fn cmd_runtimes(as_json: bool) -> Result<()> {
    let runtimes = pyhornet_runtime::discover_runtimes(&[]);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&runtimes)?);
        return Ok(());
    }
    println!("{}", "PyHornet — Discovered Python Runtimes".emerald_title());
    let mut table = new_table(&["VERSION", "ARCH", "SOURCE", "VENV", "DEBUGPY", "EXECUTABLE"]);
    for rt in &runtimes {
        table.add_row(vec![
            Cell::new(&rt.version),
            Cell::new(rt.architecture.to_string()),
            Cell::new(&rt.discovery_source),
            Cell::new(if rt.is_venv { "yes" } else { "no" }),
            Cell::new(if rt.has_debugpy { "yes" } else { "no" }),
            Cell::new(&rt.executable_path),
        ]);
    }
    println!("{table}");
    Ok(())
}

fn cmd_runtime_info(pid: u32, as_json: bool) -> Result<()> {
    let detail = pyhornet_process::get_process_detail(pid, false)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&detail)?);
        return Ok(());
    }
    let p = &detail.process;
    println!("{}", format!("PyHornet Runtime Info — PID {} ({})", p.pid, p.base_name).emerald_title());
    println!("  Executable   : {}", p.executable_path);
    println!("  Python DLL   : {} ({})", p.python_dll, p.python_version);
    println!("  Architecture : {}", p.architecture);
    println!("  Debug Status : {}", p.debug_status);
    println!("  Memory       : {}", format_bytes(p.memory_bytes));
    println!("  Threads      : {}", detail.threads.len());
    println!("  Modules      : {}", detail.modules.len());
    for w in &detail.access_warnings {
        println!("  {} {w}", "note:".yellow());
    }
    Ok(())
}

fn cmd_launch(
    script: PathBuf,
    debug: bool,
    profile: bool,
    interpreter: Option<PathBuf>,
    level: &str,
    as_json: bool,
) -> Result<()> {
    let interp = match interpreter {
        Some(p) => p,
        None => pyhornet_runtime::discover_runtimes(&[])
            .into_iter()
            .next()
            .map(|r| PathBuf::from(r.executable_path))
            .context("no Python interpreter discovered; specify --interpreter")?,
    };
    let agent_dir = pyhornet_debugger::locate_python_agent_dir()
        .context("could not locate PyHornet python-agent directory")?;

    if profile {
        let session = pyhornet_profiler::run_profile_session(
            &interp,
            &agent_dir,
            &script,
            script.parent(),
            &BTreeMap::new(),
        )?;
        let store = Storage::open(&default_database_path())?;
        store.save_profile_session(&session)?;

        if as_json {
            println!("{}", serde_json::to_string_pretty(&session)?);
            return Ok(());
        }
        println!(
            "{}",
            format!(
                "Profile complete: {:.2} ms, peak memory {}",
                session.duration_ms,
                format_bytes(session.peak_memory_bytes)
            )
            .emerald_title()
        );
        let mut table = new_table(&["FUNCTION", "MODULE", "CALLS", "TOTAL (ms)", "SELF (ms)"]);
        for f in session.functions.iter().take(15) {
            table.add_row(vec![
                Cell::new(&f.function_name),
                Cell::new(&f.module),
                Cell::new(f.call_count),
                Cell::new(format!("{:.3}", f.total_time_ms)),
                Cell::new(format!("{:.3}", f.self_time_ms)),
            ]);
        }
        println!("{table}");
        return Ok(());
    }

    if debug {
        let inst = match level {
            "basic" => InstrumentationLevel::Basic,
            "detailed" => InstrumentationLevel::Detailed,
            "deep" => InstrumentationLevel::Deep,
            _ => InstrumentationLevel::Standard,
        };
        let mut session = pyhornet_debugger::ManagedDebugSession::launch(
            &interp,
            &agent_dir,
            &script,
            inst,
            true,
            &BTreeMap::new(),
        )?;
        session.configuration_done()?;
        let _ = session.wait_until_stopped();
        let frames = session.stack_trace().unwrap_or_default();
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "session": session.info,
                    "stack": frames,
                }))?
            );
        } else {
            println!(
                "{}",
                format!(
                    "Debug session started (backend={}, port={}, paused at {} frame(s))",
                    session.info.adapter_backend,
                    session.info.dap_port,
                    frames.len()
                )
                .emerald_title()
            );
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
        session.continue_execution()?;
        session.stop()?;
        return Ok(());
    }

    let source = std::fs::read_to_string(&script)
        .with_context(|| format!("failed to read '{}'", script.display()))?;
    let res = pyhornet_runtime::execute_script_source(
        &interp,
        None,
        &source,
        script.parent(),
        &BTreeMap::new(),
    )?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&res)?);
    } else {
        if !res.stdout.is_empty() {
            print!("{}", res.stdout);
        }
        if !res.stderr.is_empty() {
            eprint!("{}", res.stderr);
        }
    }
    Ok(())
}

async fn cmd_workflow(action: WorkflowAction, as_json: bool) -> Result<()> {
    let store = Storage::open(&default_database_path())?;
    let mut workflows = store.list_workflows()?;
    for tpl in pyhornet_workflows::default_templates() {
        if !workflows.iter().any(|w| w.id == tpl.id) {
            workflows.push(tpl);
        }
    }

    match action {
        WorkflowAction::List => {
            if as_json {
                println!("{}", serde_json::to_string_pretty(&workflows)?);
                return Ok(());
            }
            let mut table = new_table(&["ID", "NAME", "ENABLED", "NODES", "DESCRIPTION"]);
            for wf in &workflows {
                table.add_row(vec![
                    Cell::new(&wf.id),
                    Cell::new(&wf.name),
                    Cell::new(if wf.enabled { "yes" } else { "no" }),
                    Cell::new(wf.nodes.len()),
                    Cell::new(&wf.description),
                ]);
            }
            println!("{table}");
            Ok(())
        }
        WorkflowAction::Run { target } => {
            let wf = workflows
                .into_iter()
                .find(|w| w.id == target || w.name.eq_ignore_ascii_case(&target))
                .with_context(|| format!("workflow '{target}' not found"))?;
            let record = pyhornet_workflows::execute_workflow(&wf).await?;
            store.save_workflow_run(&record)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&record)?);
                return Ok(());
            }
            println!(
                "{}",
                format!("Workflow '{}' finished: {:?}", record.workflow_name, record.status)
                    .emerald_title()
            );
            for step in &record.steps {
                println!(
                    "  [{}] {} ({} ms)",
                    step.status, step.node_label, step.duration_ms
                );
            }
            Ok(())
        }
    }
}

fn cmd_logs(limit: usize, as_json: bool) -> Result<()> {
    let store = Storage::open(&default_database_path())?;
    let events = store.list_events(limit)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&events)?);
        return Ok(());
    }
    if events.is_empty() {
        println!("No runtime events recorded yet.");
        return Ok(());
    }
    let mut table = new_table(&["TIMESTAMP", "SEVERITY", "CATEGORY", "PID", "MESSAGE"]);
    for ev in &events {
        table.add_row(vec![
            Cell::new(&ev.timestamp),
            Cell::new(format!("{:?}", ev.severity)),
            Cell::new(format!("{:?}", ev.category)),
            Cell::new(ev.pid),
            Cell::new(&ev.message),
        ]);
    }
    println!("{table}");
    Ok(())
}

fn cmd_doctor(as_json: bool) -> Result<()> {
    let report = pyhornet_installer::inspect_first_launch();
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!("{}", "PyHornet — Environment Diagnostics".emerald_title());
    println!("  OS           : {}", report.windows_version);
    println!("  Architecture : {}", report.architecture);
    println!("  WebView2     : {}", if report.webview2_detected { "detected" } else { "not found" });
    println!("  Runtimes     : {}", report.discovered_runtimes.len());
    println!("  Workspace    : {}", report.default_workspace_dir);
    Ok(())
}

fn new_table(headers: &[&str]) -> Table {
    let mut table = Table::new();
    table.set_content_arrangement(ContentArrangement::Dynamic);
    table.set_header(headers.iter().copied());
    table
}

fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const KIB: f64 = 1024.0;
    if bytes as f64 >= MIB {
        format!("{:.1} MiB", bytes as f64 / MIB)
    } else if bytes as f64 >= KIB {
        format!("{:.1} KiB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn join_or_none(items: &[String]) -> String {
    if items.is_empty() {
        "none".to_string()
    } else {
        items.join(", ")
    }
}

trait TitleStyle {
    fn emerald_title(&self) -> colored::ColoredString;
}

impl TitleStyle for str {
    fn emerald_title(&self) -> colored::ColoredString {
        self.green().bold()
    }
}
