use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use pyhornet_core::auth::DebugAuthorizationStatus;
use pyhornet_core::debugger::{
    BreakpointSpec, DebugLaunchConfig, DebugMode, DebugSessionStatus, DebugTargetKind,
    InstrumentationLevel,
};
use pyhornet_core::scanner::ConfidenceLevel;
use pyhornet_debugger::DebugService;
use pyhornet_injector::InjectorService;
use pyhornet_payloads::{PayloadCategory, PayloadDefinition, PayloadStore};
use pyhornet_storage::Storage;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn end_to_end_managed_debugger_breakpoints_variables_and_modification() {
    let runtimes = pyhornet_runtime::discover_runtimes(&[]);
    let interp = PathBuf::from(&runtimes[0].executable_path);
    let agent_dir = workspace_root().join("python-agent");
    let script = workspace_root()
        .join("examples")
        .join("sample_app")
        .join("app.py");

    let mut session = pyhornet_debugger::ManagedDebugSession::launch(
        &interp,
        &agent_dir,
        &script,
        InstrumentationLevel::Detailed,
        false,
        &BTreeMap::new(),
    )
    .expect("managed debug session should launch");

    // Set breakpoint inside `compute_batch` (line 18: `total += ...`)
    session
        .set_breakpoints(
            &script,
            &[BreakpointSpec {
                file: script.to_string_lossy().into_owned(),
                line: 18,
                condition: None,
                hit_condition: None,
                log_message: None,
                enabled: true,
            }],
        )
        .expect("setBreakpoints should succeed");

    session.configuration_done().unwrap();
    session.wait_until_stopped().expect("should hit breakpoint");

    let frames = session.stack_trace().unwrap();
    assert!(!frames.is_empty());
    assert_eq!(frames[0].name, "compute_batch");

    let vars = session.variables_for_frame(frames[0].id).unwrap();
    let total_var = vars
        .iter()
        .find(|v| v.name == "total")
        .expect("local variable 'total' should exist");
    assert!(total_var.parent_variables_reference > 0);

    // Modify primitive local variable using its parent scope reference (must NOT return Unknown variablesReference)
    let mod_res = session
        .set_variable(total_var.parent_variables_reference, "total", "123.5")
        .unwrap();
    assert!(mod_res.succeeded, "set_variable failed: {:?}", mod_res.error);
    assert_eq!(mod_res.new_value, "123.5");

    let eval_res = session.evaluate("len(ctx.items)", frames[0].id).unwrap();
    assert_eq!(eval_res.result, "499");

    session.step_over().unwrap();
    session.wait_until_stopped().unwrap();
    session.continue_execution().unwrap();
    session.stop().unwrap();
}

#[test]
fn end_to_end_profiler_and_file_scanner() {
    let runtimes = pyhornet_runtime::discover_runtimes(&[]);
    let interp = PathBuf::from(&runtimes[0].executable_path);
    let agent_dir = workspace_root().join("python-agent");
    let script = workspace_root()
        .join("examples")
        .join("sample_app")
        .join("app.py");

    let session = pyhornet_profiler::run_profile_session(
        &interp,
        &agent_dir,
        &script,
        script.parent(),
        &BTreeMap::new(),
    )
    .expect("profiler session should succeed");
    assert!(session.duration_ms > 0.0);
    assert!(session
        .functions
        .iter()
        .any(|f| f.function_name == "compute_batch"));

    let scan = pyhornet_scanner::analyze_file(&script).unwrap();
    assert_eq!(scan.confidence, ConfidenceLevel::Confirmed);
}

#[test]
fn end_to_end_debug_launch_args_cwd_auth_and_unsupported_exe_rejection() {
    let runtimes = pyhornet_runtime::discover_runtimes(&[]);
    let interp = PathBuf::from(&runtimes[0].executable_path);
    let storage = Storage::open_in_memory().unwrap();
    let service = DebugService::new(storage);

    let tmp_dir = std::env::temp_dir().join(format!("pyhornet_dbg_e2e_{}", std::process::id()));
    let work_dir = tmp_dir.join("custom_cwd");
    std::fs::create_dir_all(&work_dir).unwrap();

    let script = tmp_dir.join("echo_args.py");
    std::fs::write(
        &script,
        "import json, os, sys\nprint(json.dumps({'argv': sys.argv[1:], 'cwd': os.getcwd(), 'env': os.environ.get('PYHORNET_TEST_VAR')}), flush=True)\n",
    )
    .unwrap();

    // 1. Launch WITHOUT --debuggable now succeeds cleanly (no flag dependency!)
    let no_flag_sess = service
        .launch(DebugLaunchConfig {
            target_path: script.to_string_lossy().into_owned(),
            args: vec!["--config".to_string(), "prod.json".to_string()],
            working_dir: Some(work_dir.to_string_lossy().into_owned()),
            env_vars: BTreeMap::new(),
            interpreter_path: Some(interp.to_string_lossy().into_owned()),
            mode: DebugMode::FullDap,
            instrumentation: InstrumentationLevel::Standard,
            stop_on_entry: false,
            break_on_exceptions: false,
            use_external_console: false,
            breakpoints: Vec::new(),
        })
        .expect("launch without --debuggable should now succeed");
    let _ = service.stop_or_detach(Some(&no_flag_sess.session_id), None, true);

    // 2. Unsupported native executable MUST be rejected even with --debuggable
    let native_exe = PathBuf::from(r"C:\Windows\System32\notepad.exe");
    if native_exe.is_file() {
        let insp = service.inspect_target(&native_exe).unwrap();
        assert_eq!(insp.target_kind, DebugTargetKind::UnsupportedExecutable);
        assert!(!insp.supported);

        let bad_launch = service.launch(DebugLaunchConfig {
            target_path: native_exe.to_string_lossy().into_owned(),
            args: vec!["--debuggable".to_string()],
            working_dir: None,
            env_vars: BTreeMap::new(),
            interpreter_path: None,
            mode: DebugMode::Auto,
            instrumentation: InstrumentationLevel::Standard,
            stop_on_entry: false,
            break_on_exceptions: false,
            use_external_console: false,
            breakpoints: Vec::new(),
        });
        assert!(bad_launch.is_err(), "unsupported native .exe must not launch");
    }

    // 3. Launch Python script WITH --debuggable + custom args + working dir + env var
    let mut env_vars = BTreeMap::new();
    env_vars.insert("PYHORNET_TEST_VAR".to_string(), "hello-world".to_string());
    let sess = service
        .launch(DebugLaunchConfig {
            target_path: script.to_string_lossy().into_owned(),
            args: vec![
                "--debuggable".to_string(),
                "--config".to_string(),
                "production.json".to_string(),
            ],
            working_dir: Some(work_dir.to_string_lossy().into_owned()),
            env_vars,
            interpreter_path: Some(interp.to_string_lossy().into_owned()),
            mode: DebugMode::FullDap,
            instrumentation: InstrumentationLevel::Standard,
            stop_on_entry: false,
            break_on_exceptions: false,
            use_external_console: false,
            breakpoints: Vec::new(),
        })
        .expect("authorized debug launch should succeed");

    assert_eq!(sess.authorization, DebugAuthorizationStatus::Debuggable);
    assert_eq!(
        sess.launch_args,
        vec!["--debuggable", "--config", "production.json"]
    );

    // Wait briefly for script stdout to arrive and terminate cleanly
    let mut joined_stdout = String::new();
    for _ in 0..40 {
        let snap = service.get_snapshot(Some(&sess.session_id)).unwrap();
        joined_stdout = snap
            .output
            .iter()
            .filter(|l| l.stream == "stdout")
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if !joined_stdout.is_empty()
            && matches!(
                snap.info.status,
                DebugSessionStatus::Terminated | DebugSessionStatus::Stopped
            )
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let parsed: serde_json::Value =
        serde_json::from_str(joined_stdout.trim()).expect("script should print JSON payload");
    assert_eq!(
        parsed["argv"],
        serde_json::json!(["--debuggable", "--config", "production.json"])
    );
    assert_eq!(parsed["env"], "hello-world");
    assert!(
        parsed["cwd"]
            .as_str()
            .unwrap_or("")
            .to_ascii_lowercase()
            .ends_with("custom_cwd"),
        "expected working dir custom_cwd, got {:?}",
        parsed["cwd"]
    );

    let _ = service.stop_or_detach(Some(&sess.session_id), None, true);

    // 4. Verify non-blocking Continue on a long-running script returns immediately (no 10s freeze!)
    let long_script = tmp_dir.join("long_loop.py");
    std::fs::write(&long_script, "import time\nx = 1\ntime.sleep(10)\n").unwrap();
    let long_sess = service
        .launch(DebugLaunchConfig {
            target_path: long_script.to_string_lossy().into_owned(),
            args: vec!["--debuggable".to_string()],
            working_dir: Some(tmp_dir.to_string_lossy().into_owned()),
            env_vars: BTreeMap::new(),
            interpreter_path: Some(interp.to_string_lossy().into_owned()),
            mode: DebugMode::FullDap,
            instrumentation: InstrumentationLevel::Standard,
            stop_on_entry: true,
            break_on_exceptions: false,
            use_external_console: false,
            breakpoints: Vec::new(),
        })
        .expect("long script should pause on entry");
    assert_eq!(long_sess.status, DebugSessionStatus::Paused);

    let t0 = std::time::Instant::now();
    let after_cont = service
        .continue_execution(Some(&long_sess.session_id))
        .expect("continue should succeed without blocking");
    assert!(
        t0.elapsed() < Duration::from_millis(800),
        "continue_execution must not freeze waiting for target exit (took {:?})",
        t0.elapsed()
    );
    assert_eq!(after_cont.status, DebugSessionStatus::Running);
    let _ = service.stop_or_detach(Some(&long_sess.session_id), None, true);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn end_to_end_runtime_attachment_enforces_exact_debuggable_flag_and_handles_termination() {
    let runtimes = pyhornet_runtime::discover_runtimes(&[]);
    let interp = PathBuf::from(&runtimes[0].executable_path);
    let storage = Storage::open_in_memory().unwrap();
    let service = DebugService::new(storage);

    let sleeper = std::env::temp_dir().join(format!("pyhornet_sleeper_{}.py", std::process::id()));
    std::fs::write(&sleeper, "import time\ntime.sleep(30)\n").unwrap();

    // 1. Spawn a Python process WITHOUT --debuggable (with deceptive `--not-debuggable` flag)
    let mut unauth_child = Command::new(&interp)
        .arg(&sleeper)
        .arg("--not-debuggable")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("unauthorized Python child should spawn");
    let unauth_pid = unauth_child.id();

    // 2. Spawn a Python process WITH exact --debuggable flag
    let mut auth_child = Command::new(&interp)
        .arg(&sleeper)
        .arg("--debuggable")
        .arg("--mode")
        .arg("worker")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("authorized Python child should spawn");
    let auth_pid = auth_child.id();

    // Wait briefly for python3xx.dll to load in both child processes
    let mut found_both = false;
    for _ in 0..30 {
        let procs = service.list_processes().unwrap();
        let has_u = procs.iter().any(|p| p.pid == unauth_pid);
        let has_a = procs.iter().any(|p| p.pid == auth_pid);
        if has_u && has_a {
            found_both = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(found_both, "both running Python processes should be discovered");

    let procs = service.list_processes().unwrap();
    let u_proc = procs.iter().find(|p| p.pid == unauth_pid).unwrap();
    let a_proc = procs.iter().find(|p| p.pid == auth_pid).unwrap();

    assert_eq!(u_proc.authorization, DebugAuthorizationStatus::Debuggable);
    assert!(u_proc.is_debuggable);
    assert_eq!(a_proc.authorization, DebugAuthorizationStatus::Debuggable);
    assert!(a_proc.is_debuggable);

    // 3. Attaching to accessible Python process without --debuggable now SUCCEEDS
    let unauth_attached = service
        .attach(unauth_pid)
        .expect("attaching to any accessible Python process should succeed without --debuggable");
    assert_eq!(unauth_attached.pid, Some(unauth_pid));
    let _ = service.stop_or_detach(Some(&unauth_attached.session_id), None, false);

    // 4. Attaching to second Python process succeeds without any agent/token/file
    let attached = service
        .attach(auth_pid)
        .expect("attaching to --debuggable process must succeed");
    assert_eq!(attached.pid, Some(auth_pid));
    assert!(attached.attached);
    assert_eq!(attached.authorization, DebugAuthorizationStatus::Debuggable);

    // 4b. Execute Python code inside plain external `python.exe ... --debuggable` via native executor.dll
    if pyhornet_injector::native_bridge::locate_executor_dll().is_some() {
        assert!(attached.capabilities.expression_eval);
        let eval = service
            .evaluate(Some(&attached.session_id), "print('native-ok')\n21 * 2", 0)
            .expect("native executor.dll eval should succeed on plain --debuggable Python process");
        assert_eq!(eval.result, "42");

        let inj = InjectorService::new(Storage::open_in_memory().unwrap());
        let exec_res = inj
            .execute(
                auth_pid,
                "print('from-executor — unicode ✓ \"quotes\" \\\\ path')\n10 + 5",
                None,
                Some(10_000),
            )
            .expect("InjectorService::execute should work on plain Python process via executor.dll");
        assert!(exec_res.ok);
        assert!(exec_res.stdout.contains("from-executor — unicode ✓"));
        assert_eq!(exec_res.return_value.as_deref(), Some("15"));

        // Verify wrapper works even when json/io/ast/traceback/datetime/os/time are unavailable!
        let stripped_res = inj
            .execute(
                auth_pid,
                "import sys\n_saved = {k: sys.modules.get(k) for k in ('json','io','ast','traceback','datetime','os','time')}\nfor k in _saved: sys.modules[k] = None\nprint('no-stdlib-ok')\n6 * 7",
                None,
                Some(10_000),
            )
            .expect("wrapper must run without json/io/ast/traceback/datetime/os/time");
        // Restore modules inside target for subsequent checks
        let _ = inj.execute(
            auth_pid,
            "import sys\nfor k, v in _saved.items():\n    if v is None: sys.modules.pop(k, None)\n    else: sys.modules[k] = v\n",
            None,
            Some(10_000),
        );
        assert!(stripped_res.ok);
        assert!(stripped_res.stdout.contains("no-stdlib-ok"));
        assert_eq!(stripped_res.return_value.as_deref(), Some("42"));

        // Exceptions inside injected code must be captured cleanly without killing the target process
        let exc_res = inj.execute(auth_pid, "1 / 0", None, Some(10_000)).unwrap();
        assert!(!exc_res.ok);
        assert_eq!(exc_res.exception_type.as_deref(), Some("ZeroDivisionError"));
        assert!(auth_child.try_wait().unwrap().is_none());
    }

    // 5. Detaching must NOT kill target process
    assert!(service.stop_or_detach(Some(&attached.session_id), None, false).unwrap());
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        auth_child.try_wait().unwrap().is_none(),
        "detaching must keep target process alive"
    );

    // 6. Re-attach and terminate target during active session -> cleanly transitions to Terminated
    let reattached = service.attach(auth_pid).unwrap();
    let _ = auth_child.kill();
    let _ = auth_child.wait();
    let snap = service.get_snapshot(Some(&reattached.session_id)).unwrap();
    assert_eq!(snap.info.status, DebugSessionStatus::Terminated);

    let _ = unauth_child.kill();
    let _ = unauth_child.wait();
    let _ = std::fs::remove_file(sleeper);
}

#[test]
fn end_to_end_runtime_injection_attach_execute_payloads_detach_and_termination() {
    let runtimes = pyhornet_runtime::discover_runtimes(&[]);
    let interp = PathBuf::from(&runtimes[0].executable_path);
    let agent_dir = workspace_root().join("python-agent");

    let host_script = std::env::temp_dir().join(format!(
        "pyhornet_attach_host_{}.py",
        std::process::id()
    ));
    std::fs::write(
        &host_script,
        "import time\nHOST_VALUE = 42\nprint('HOST_UP', flush=True)\ntime.sleep(30)\n",
    )
    .unwrap();

    // Launch with exact `--debuggable` flag (sole authorization requirement) + eval bridge
    let mut child = Command::new(&interp)
        .args(["-u", "-m", "pyhornet_agent.runner"])
        .arg(&host_script)
        .arg("--attachable")
        .arg("--")
        .arg("--debuggable")
        .env("PYTHONPATH", &agent_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("debuggable host should spawn");
    let pid = child.id();

    let storage = Storage::open_in_memory().unwrap();
    let service = InjectorService::new(storage.clone());
    let payloads = PayloadStore::new(&storage);

    let mut ready = false;
    for _ in 0..40 {
        if pyhornet_injector::endpoint_file_for_pid(pid).is_file() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(ready, "eval bridge descriptor did not appear for PID {pid}");

    // 1. Discover & verify attachable flag via --debuggable
    let procs = service.list_processes().unwrap();
    let found = procs.iter().find(|p| p.pid == pid).expect("PID should be listed");
    assert!(found.attachable);
    assert_eq!(found.authorization, DebugAuthorizationStatus::Debuggable);

    // 2. Attach & execute expression returning value + stdout (no auth token required)
    let sess = service.attach(pid).unwrap();
    assert_eq!(sess.pid, pid);

    let res = service
        .execute(pid, "print('hello from runtime')\nHOST_VALUE + 8", None, None)
        .unwrap();
    assert!(res.ok);
    assert!(res.stdout.contains("hello from runtime"));
    assert_eq!(res.return_value.as_deref(), Some("50"));

    // 3. Execute code that raises an exception -> reported cleanly without killing target!
    let err_res = service.execute(pid, "1 / 0", None, None).unwrap();
    assert!(!err_res.ok);
    assert_eq!(err_res.exception_type.as_deref(), Some("ZeroDivisionError"));
    assert!(err_res
        .traceback
        .as_deref()
        .unwrap_or("")
        .contains("ZeroDivisionError"));
    assert!(
        child.try_wait().unwrap().is_none(),
        "target process must remain alive after exception"
    );

    // 4. Execute premade `runtime-info` payload & persist custom payload
    let rt_payload = payloads.get("runtime-info").unwrap().unwrap();
    let pay_res = service
        .execute(pid, &rt_payload.code, Some(rt_payload.id.clone()), None)
        .unwrap();
    assert!(pay_res.ok);
    assert!(pay_res.stdout.contains("python_version"));

    let custom = payloads
        .save_custom(PayloadDefinition {
            id: "test-custom-host".to_string(),
            name: "Read Host Value".to_string(),
            description: "Reads HOST_VALUE".to_string(),
            category: PayloadCategory::Custom,
            folder: "tests".to_string(),
            tags: vec!["test".to_string()],
            code: "HOST_VALUE * 2".to_string(),
            permissions: vec!["read-runtime".to_string()],
            expected_output: "84".to_string(),
            compatibility: "Python 3.9+".to_string(),
            modifies_state: false,
            builtin: false,
            created_at: String::new(),
            updated_at: String::new(),
        })
        .unwrap();
    let custom_res = service
        .execute(pid, &custom.code, Some(custom.id), None)
        .unwrap();
    assert_eq!(custom_res.return_value.as_deref(), Some("84"));

    // 5. Execution history recorded
    assert!(service.history(20).unwrap().len() >= 4);

    // 6. Detach cleanly WITHOUT terminating target process
    assert!(service.detach(pid).unwrap());
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        child.try_wait().unwrap().is_none(),
        "target process must survive detach"
    );

    // 7. Re-attach, terminate target process, verify graceful connection-loss error
    service.attach(pid).unwrap();
    let _ = child.kill();
    let _ = child.wait();
    assert!(service.execute(pid, "1 + 1", None, Some(2000)).is_err());

    // 8. Unauthorized non-debuggable PID (e.g. current Rust test process) is rejected
    assert!(service.attach(std::process::id()).is_err());

    let _ = std::fs::remove_file(host_script);
}
