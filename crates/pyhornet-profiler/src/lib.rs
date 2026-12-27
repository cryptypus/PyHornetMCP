use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use pyhornet_core::profiler::{FunctionDiff, ProfileDiff, ProfileSession};
use pyhornet_core::{hidden_command, PyHornetError, Result};

/// Launch a Python script under `pyhornet_agent --profile` and return the parsed [`ProfileSession`].
pub fn run_profile_session(
    interpreter: &Path,
    python_agent_dir: &Path,
    script_path: &Path,
    working_dir: Option<&Path>,
    env_vars: &BTreeMap<String, String>,
) -> Result<ProfileSession> {
    if !interpreter.is_file() {
        return Err(PyHornetError::NotFound(interpreter.to_path_buf()));
    }
    if !script_path.is_file() {
        return Err(PyHornetError::NotFound(script_path.to_path_buf()));
    }

    let out_file = std::env::temp_dir().join(format!(
        "pyhornet_profile_{}.json",
        uuid::Uuid::new_v4()
    ));

    let mut cmd = hidden_command(interpreter);
    cmd.args(["-u", "-m", "pyhornet_agent.runner"])
        .arg(script_path)
        .arg("--profile")
        .arg("--profile-out")
        .arg(&out_file);

    let existing_pp = std::env::var("PYTHONPATH").unwrap_or_default();
    let combined_pp = if existing_pp.is_empty() {
        python_agent_dir.to_string_lossy().into_owned()
    } else {
        format!("{};{existing_pp}", python_agent_dir.display())
    };
    cmd.env("PYTHONPATH", combined_pp);
    if let Some(dir) = working_dir {
        cmd.current_dir(dir);
    }
    for (k, v) in env_vars {
        cmd.env(k, v);
    }

    let output = cmd.output()?;
    if !output.status.success() {
        let _ = fs::remove_file(&out_file);
        return Err(PyHornetError::Profiler(format!(
            "profiling failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }

    let raw = fs::read_to_string(&out_file)?;
    let _ = fs::remove_file(&out_file);
    let session: ProfileSession = serde_json::from_str(&raw)?;
    Ok(session)
}

/// Compare two profiling sessions (`baseline` vs `candidate`) and compute function-level deltas.
pub fn compare_sessions(baseline: &ProfileSession, candidate: &ProfileSession) -> ProfileDiff {
    let base_map: HashMap<(&str, &str), (f64, u64)> = baseline
        .functions
        .iter()
        .map(|f| {
            (
                (f.module.as_str(), f.function_name.as_str()),
                (f.total_time_ms, f.call_count),
            )
        })
        .collect();

    let mut diffs = Vec::new();
    for cand in &candidate.functions {
        let (base_ms, base_calls) = base_map
            .get(&(cand.module.as_str(), cand.function_name.as_str()))
            .copied()
            .unwrap_or((0.0, 0));
        let delta_ms = cand.total_time_ms - base_ms;
        let delta_percent = if base_ms > 0.0 {
            (delta_ms / base_ms) * 100.0
        } else if cand.total_time_ms > 0.0 {
            100.0
        } else {
            0.0
        };
        diffs.push(FunctionDiff {
            function_name: cand.function_name.clone(),
            module: cand.module.clone(),
            baseline_total_ms: base_ms,
            candidate_total_ms: cand.total_time_ms,
            delta_ms,
            delta_percent,
            baseline_calls: base_calls,
            candidate_calls: cand.call_count,
        });
    }

    diffs.sort_by(|a, b| {
        b.delta_ms
            .abs()
            .partial_cmp(&a.delta_ms.abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    ProfileDiff {
        baseline_id: baseline.id.clone(),
        candidate_id: candidate.id.clone(),
        duration_delta_ms: candidate.duration_ms - baseline.duration_ms,
        memory_delta_bytes: candidate.peak_memory_bytes as i64 - baseline.peak_memory_bytes as i64,
        function_diffs: diffs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyhornet_core::profiler::FunctionStat;

    #[test]
    fn compares_two_profile_sessions_accurately() {
        let base = ProfileSession {
            id: "s1".to_string(),
            name: "before".to_string(),
            script_path: "app.py".to_string(),
            interpreter_path: "python.exe".to_string(),
            started_at: "2026-01-01T00:00:00Z".to_string(),
            duration_ms: 100.0,
            peak_memory_bytes: 2048,
            functions: vec![FunctionStat {
                function_name: "compute".to_string(),
                module: "app".to_string(),
                file: "app.py".to_string(),
                line: 10,
                call_count: 10,
                total_time_ms: 80.0,
                self_time_ms: 50.0,
                avg_time_ms: 8.0,
            }],
            modules: vec![],
            threads: vec![],
            flame_root: None,
            samples: vec![],
        };
        let mut cand = base.clone();
        cand.id = "s2".to_string();
        cand.duration_ms = 60.0;
        cand.peak_memory_bytes = 1536;
        cand.functions[0].total_time_ms = 40.0;

        let diff = compare_sessions(&base, &cand);
        assert!((diff.duration_delta_ms - (-40.0)).abs() < 1e-6);
        assert_eq!(diff.memory_delta_bytes, -512);
        assert!((diff.function_diffs[0].delta_percent - (-50.0)).abs() < 1e-6);
    }
}
