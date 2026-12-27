use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use colored::Colorize;
use comfy_table::{Cell, ContentArrangement, Table};
use pyhornet_core::config::default_database_path;
use pyhornet_injector::InjectorService;
use pyhornet_payloads::{code_may_modify_state, PayloadStore};
use pyhornet_storage::Storage;

#[derive(Debug, Subcommand)]
pub enum InjectAction {
    /// Discover running Python processes and show attachment availability
    List,
    /// Inspect detailed process info and attachment status before attaching
    Inspect {
        #[arg(long)]
        pid: u32,
    },
    /// Attach to an explicitly authorized Python process
    Attach {
        #[arg(long)]
        pid: u32,
    },
    /// Show active attachment session status
    Status {
        #[arg(long)]
        pid: Option<u32>,
    },
    /// Execute a Python file or inline code inside an authorized process
    Run {
        #[arg(long)]
        pid: u32,
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        code: Option<String>,
        #[arg(long, default_value_t = 15000)]
        timeout_ms: u64,
        /// Confirm execution of code that may modify application state
        #[arg(long)]
        yes: bool,
    },
    /// Manage and run premade & custom diagnostic payloads
    Payloads {
        #[command(subcommand)]
        action: PayloadAction,
    },
    /// View persisted runtime execution history
    History {
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// Detach cleanly from a process without terminating it
    Detach {
        #[arg(long)]
        pid: u32,
    },
    /// Start an interactive execution console attached to a Python process
    Console {
        #[arg(long)]
        pid: u32,
    },
}

#[derive(Debug, Subcommand)]
pub enum PayloadAction {
    /// List all premade and custom payloads
    List,
    /// Display metadata and Python source of a payload
    Show { id: String },
    /// Execute a premade or custom payload against an authorized PID
    Run {
        id: String,
        #[arg(long)]
        pid: u32,
        #[arg(long)]
        yes: bool,
    },
}

pub fn run_inject(action: InjectAction, as_json: bool) -> Result<()> {
    let storage = Storage::open(&default_database_path())?;
    let service = InjectorService::new(storage.clone());
    let payloads = PayloadStore::new(&storage);

    match action {
        InjectAction::List => {
            let procs = service.list_processes()?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&procs)?);
                return Ok(());
            }
            println!("{}", "PyHornet — Running Python Processes".green().bold());
            let mut table = new_table(&["PID", "BASE", "PYTHON", "ARCH", "RUNTIME", "AUTHORIZATION"]);
            for p in &procs {
                table.add_row(vec![
                    Cell::new(p.pid),
                    Cell::new(&p.base_name),
                    Cell::new(&p.python_version),
                    Cell::new(p.architecture.to_string()),
                    Cell::new(&p.runtime_type),
                    Cell::new(&p.status_detail),
                ]);
            }
            println!("{table}");
            let attachable_count = procs.iter().filter(|p| p.attachable).count();
            println!(
                "Found {} Python process(es) ({} attachable).",
                procs.len(),
                attachable_count
            );
            Ok(())
        }
        InjectAction::Inspect { pid } => {
            let proc_info = service.inspect_process(pid)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&proc_info)?);
                return Ok(());
            }
            println!(
                "{}",
                format!("Process Inspection — PID {} ({})", proc_info.pid, proc_info.base_name)
                    .green()
                    .bold()
            );
            println!("  Executable   : {}", proc_info.executable_path);
            println!("  Python       : {}", proc_info.python_version);
            println!("  Architecture : {}", proc_info.architecture);
            println!("  Script       : {}", proc_info.script.as_deref().unwrap_or("unknown"));
            println!("  Attachable   : {}", if proc_info.attachable { "Yes" } else { "No" });
            println!("  Status       : {}", proc_info.status_detail);
            Ok(())
        }
        InjectAction::Attach { pid } => {
            let session = service.attach(pid)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&session)?);
                return Ok(());
            }
            println!(
                "{}",
                format!(
                    "Attached to PID {} ({}, Python {}, 127.0.0.1:{})",
                    session.pid, session.base_name, session.python_version, session.port
                )
                .green()
                .bold()
            );
            Ok(())
        }
        InjectAction::Status { pid } => {
            let tracked = if let Some(p) = pid {
                vec![p]
            } else {
                service.cli_attached_pids()
            };
            let mut results = Vec::new();
            for p in tracked {
                match service.attach(p) {
                    Ok(info) => results.push(info),
                    Err(_) => {
                        let _ = service.detach(p);
                    }
                }
            }
            if as_json {
                println!("{}", serde_json::to_string_pretty(&results)?);
                return Ok(());
            }
            if results.is_empty() {
                println!("No active attached sessions.");
                return Ok(());
            }
            let mut table = new_table(&["PID", "BASE", "PYTHON", "PORT", "STATE", "CWD"]);
            for s in &results {
                table.add_row(vec![
                    Cell::new(s.pid),
                    Cell::new(&s.base_name),
                    Cell::new(&s.python_version),
                    Cell::new(s.port),
                    Cell::new(format!("{:?}", s.state)),
                    Cell::new(&s.cwd),
                ]);
            }
            println!("{table}");
            Ok(())
        }
        InjectAction::Run {
            pid,
            file,
            code,
            timeout_ms,
            yes,
        } => {
            let source = match (file, code) {
                (Some(path), _) => std::fs::read_to_string(&path)
                    .with_context(|| format!("failed to read '{}'", path.display()))?,
                (None, Some(c)) => c,
                (None, None) => bail!("specify either --file <script.py> or --code <python>"),
            };
            if code_may_modify_state(&source) && !yes {
                bail!(
                    "Refusing to execute code that may modify application state without explicit confirmation. Re-run with --yes after reviewing the code."
                );
            }
            let res = service.execute(pid, &source, None, Some(timeout_ms))?;
            print_execution_result(&res, as_json)?;
            if !res.ok {
                bail!(
                    "Remote execution failed: {}",
                    res.exception_message
                        .as_deref()
                        .unwrap_or("Python exception raised")
                );
            }
            Ok(())
        }
        InjectAction::Payloads { action } => match action {
            PayloadAction::List => {
                let list = payloads.list_all()?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&list)?);
                    return Ok(());
                }
                let mut table = new_table(&["ID", "CATEGORY", "NAME", "COMPAT", "SOURCE"]);
                for p in &list {
                    table.add_row(vec![
                        Cell::new(&p.id),
                        Cell::new(p.category.as_str()),
                        Cell::new(&p.name),
                        Cell::new(&p.compatibility),
                        Cell::new(if p.builtin { "builtin" } else { "custom" }),
                    ]);
                }
                println!("{table}");
                println!("{} payload(s) available.", list.len());
                Ok(())
            }
            PayloadAction::Show { id } => {
                let p = payloads
                    .get(&id)?
                    .with_context(|| format!("payload '{id}' not found"))?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&p)?);
                    return Ok(());
                }
                println!("{}", format!("{} ({})", p.name, p.id).green().bold());
                println!("  Category       : {}", p.category.as_str());
                println!("  Description    : {}", p.description);
                println!("  Compatibility  : {}", p.compatibility);
                println!("  Permissions    : {}", p.permissions.join(", "));
                println!("  Expected Output: {}", p.expected_output);
                println!("\n{}", p.code);
                Ok(())
            }
            PayloadAction::Run { id, pid, yes } => {
                let p = payloads
                    .get(&id)?
                    .with_context(|| format!("payload '{id}' not found"))?;
                if (p.modifies_state || code_may_modify_state(&p.code)) && !yes {
                    bail!(
                        "Payload '{}' may modify application state. Pass --yes to confirm execution.",
                        p.id
                    );
                }
                let res = service.execute(pid, &p.code, Some(p.id.clone()), None)?;
                print_execution_result(&res, as_json)?;
                if !res.ok {
                    bail!("Payload '{}' raised an exception", p.id);
                }
                Ok(())
            }
        },
        InjectAction::History { limit } => {
            let items = service.history(limit)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&items)?);
                return Ok(());
            }
            if items.is_empty() {
                println!("No execution history recorded yet.");
                return Ok(());
            }
            let mut table = new_table(&["TIME", "PID", "STATUS", "MS", "PAYLOAD", "PREVIEW"]);
            for h in &items {
                table.add_row(vec![
                    Cell::new(h.timestamp.chars().take(19).collect::<String>()),
                    Cell::new(h.pid),
                    Cell::new(if h.ok { "ok" } else { "error" }),
                    Cell::new(format!("{:.1}", h.duration_ms)),
                    Cell::new(h.payload_id.as_deref().unwrap_or("-")),
                    Cell::new(&h.code_preview),
                ]);
            }
            println!("{table}");
            Ok(())
        }
        InjectAction::Detach { pid } => {
            service.detach(pid)?;
            if as_json {
                println!("{}", serde_json::json!({ "pid": pid, "detached": true }));
            } else {
                println!("Detached from PID {pid} (target process remains running).");
            }
            Ok(())
        }
        InjectAction::Console { pid } => run_interactive_console(&service, pid),
    }
}

fn run_interactive_console(service: &InjectorService, pid: u32) -> Result<()> {
    let session = service.attach(pid)?;
    println!(
        "{}",
        format!(
            "PyHornet Interactive Console — Attached to PID {} ({}, Python {})",
            session.pid, session.base_name, session.python_version
        )
        .green()
        .bold()
    );
    println!("Type Python expressions/statements to execute. Commands: :status, :history, :detach, :exit");

    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    loop {
        print!("pyhornet[{pid}]> ");
        let _ = io::stdout().flush();
        let Some(Ok(line)) = lines.next() else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match trimmed {
            ":exit" | ":quit" | ":detach" => {
                let _ = service.detach(pid);
                println!("Disconnected from PID {pid}.");
                break;
            }
            ":status" => match service.session_status(Some(pid)) {
                Ok(list) if !list.is_empty() => {
                    println!("Status: {:?} (127.0.0.1:{})", list[0].state, list[0].port);
                }
                _ => println!("Status: disconnected"),
            },
            ":history" => {
                for item in service.history(10).unwrap_or_default() {
                    println!(
                        "  [{}] {:.1}ms {}",
                        if item.ok { "ok" } else { "err" },
                        item.duration_ms,
                        item.code_preview
                    );
                }
            }
            _ => match service.execute(pid, trimmed, None, None) {
                Ok(res) => {
                    let _ = print_execution_result(&res, false);
                }
                Err(err) => {
                    eprintln!("{} {err}", "error:".red().bold());
                }
            },
        }
    }
    Ok(())
}

fn print_execution_result(res: &pyhornet_injector::ExecutionResult, as_json: bool) -> Result<()> {
    if as_json {
        println!("{}", serde_json::to_string_pretty(res)?);
        return Ok(());
    }
    if !res.stdout.is_empty() {
        print!("{}", res.stdout);
        if !res.stdout.ends_with('\n') {
            println!();
        }
    }
    if let Some(ref val) = res.return_value {
        println!("{} {val}", "=>".green().bold());
    }
    if !res.stderr.is_empty() {
        eprint!("{}", res.stderr);
    }
    if let Some(ref tb) = res.traceback {
        eprintln!("{}", tb.red());
    }
    println!(
        "{}",
        format!(
            "[exec {} | PID {} | {} | {:.2} ms]",
            &res.execution_id[..8.min(res.execution_id.len())],
            res.pid,
            if res.ok { "ok" } else { "error" },
            res.duration_ms
        )
        .dimmed()
    );
    Ok(())
}

fn new_table(headers: &[&str]) -> Table {
    let mut table = Table::new();
    table.set_content_arrangement(ContentArrangement::Dynamic);
    table.set_header(headers.iter().copied());
    table
}
