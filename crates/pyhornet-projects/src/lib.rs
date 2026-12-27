use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use pyhornet_core::project::{
    DependencyEdge, DependencySpec, FrameworkKind, IssueKind, ProjectAnalysis, ProjectIssue,
};
use pyhornet_core::{PyHornetError, Result};
use regex::Regex;
use walkdir::WalkDir;

const MANIFEST_FILES: &[&str] = &[
    "requirements.txt",
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "Pipfile",
    "poetry.lock",
    "uv.lock",
    "environment.yml",
];

const STDLIB_MODULES: &[&str] = &[
    "abc", "argparse", "asyncio", "base64", "bdb", "bisect", "builtins", "collections",
    "concurrent", "configparser", "contextlib", "copy", "csv", "ctypes", "dataclasses",
    "datetime", "decimal", "dis", "email", "enum", "errno", "faulthandler", "fnmatch",
    "fractions", "functools", "gc", "getpass", "glob", "gzip", "hashlib", "heapq", "hmac",
    "html", "http", "importlib", "inspect", "io", "ipaddress", "itertools", "json", "linecache",
    "logging", "math", "mimetypes", "multiprocessing", "numbers", "operator", "os", "pathlib",
    "pdb", "pickle", "pkgutil", "platform", "plistlib", "pprint", "profile", "pstats", "queue",
    "random", "re", "runpy", "sched", "secrets", "select", "selectors", "shlex", "shutil",
    "signal", "site", "smtplib", "socket", "socketserver", "sqlite3", "ssl", "stat",
    "statistics", "string", "struct", "subprocess", "sys", "sysconfig", "tarfile", "tempfile",
    "textwrap", "threading", "time", "timeit", "tkinter", "token", "tokenize", "tomllib",
    "trace", "traceback", "tracemalloc", "types", "typing", "unicodedata", "unittest", "urllib",
    "uuid", "venv", "warnings", "weakref", "webbrowser", "winreg", "xml", "zipapp", "zipfile",
    "zlib", "zoneinfo", "__future__",
];

/// Perform comprehensive static project analysis on a Python project directory.
pub fn analyze_project(dir: &Path) -> Result<ProjectAnalysis> {
    if !dir.exists() {
        return Err(PyHornetError::NotFound(dir.to_path_buf()));
    }
    if !dir.is_dir() {
        return Err(PyHornetError::InvalidPath {
            path: dir.to_path_buf(),
            reason: "project path must be a directory".to_string(),
        });
    }

    let mut detected_manifests = Vec::new();
    let mut dependencies = Vec::new();
    let mut python_requires: Option<String> = None;
    let mut entry_points = BTreeSet::new();

    for &manifest in MANIFEST_FILES {
        let p = dir.join(manifest);
        if p.is_file() {
            detected_manifests.push(manifest.to_string());
            match manifest {
                "requirements.txt" => parse_requirements_txt(&p, &mut dependencies),
                "pyproject.toml" => {
                    parse_pyproject_toml(&p, &mut dependencies, &mut python_requires, &mut entry_points)
                }
                "setup.cfg" => parse_setup_cfg(&p, &mut dependencies),
                "Pipfile" => parse_pipfile(&p, &mut dependencies),
                "environment.yml" => parse_environment_yml(&p, &mut dependencies),
                _ => {}
            }
        }
    }

    // Discover virtual environments inside the project directory.
    let mut virtual_envs = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir()
                && (p.join("pyvenv.cfg").is_file()
                    || p.join("Scripts").join("python.exe").is_file())
            {
                virtual_envs.push(p.to_string_lossy().into_owned());
            }
        }
    }

    // Walk project source files (skipping venvs, caches, git, node_modules).
    let mut packages = BTreeSet::new();
    let mut local_modules = BTreeSet::new();
    let mut module_imports: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let import_re = Regex::new(r"(?m)^\s*(?:import|from)\s+([A-Za-z_][A-Za-z0-9_\.]*)").unwrap();

    for entry in WalkDir::new(dir)
        .max_depth(6)
        .into_iter()
        .filter_entry(|e| !is_ignored_dir(e.path()))
        .flatten()
    {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(ext) = p.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("py") {
            continue;
        }

        let rel = p.strip_prefix(dir).unwrap_or(p);
        let file_name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");

        if file_name == "__init__.py" {
            if let Some(parent) = rel.parent() {
                let pkg = parent.to_string_lossy().replace(['/', '\\'], ".");
                if !pkg.is_empty() {
                    packages.insert(pkg.clone());
                    if let Some(top) = pkg.split('.').next() {
                        local_modules.insert(top.to_string());
                    }
                }
            }
        } else if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
            let mod_path = rel
                .with_extension("")
                .to_string_lossy()
                .replace(['/', '\\'], ".");
            local_modules.insert(stem.to_string());
            if let Some(top) = mod_path.split('.').next() {
                local_modules.insert(top.to_string());
            }
            if matches!(file_name, "main.py" | "app.py" | "manage.py" | "__main__.py") {
                entry_points.insert(rel.to_string_lossy().into_owned());
            }
        }

        if let Ok(src) = fs::read_to_string(p) {
            let mod_id = rel
                .with_extension("")
                .to_string_lossy()
                .replace(['/', '\\'], ".");
            if src.contains("if __name__ ==") {
                entry_points.insert(rel.to_string_lossy().into_owned());
            }
            let imports = module_imports.entry(mod_id).or_default();
            for cap in import_re.captures_iter(&src) {
                if let Some(top) = cap[1].split('.').next() {
                    imports.insert(top.to_string());
                }
            }
        }
    }

    // Build dependency graph (internal module -> imported module/package).
    let mut dependency_graph = Vec::new();
    let mut all_imported_roots = BTreeSet::new();
    for (src_mod, targets) in &module_imports {
        for target in targets {
            all_imported_roots.insert(target.to_ascii_lowercase());
            let kind = if local_modules.contains(target) {
                "internal"
            } else if STDLIB_MODULES.contains(&target.as_str()) {
                "stdlib"
            } else {
                "external"
            };
            if kind != "stdlib" {
                dependency_graph.push(DependencyEdge {
                    from: src_mod.clone(),
                    to: target.clone(),
                    kind: kind.to_string(),
                });
            }
        }
    }

    let frameworks = detect_frameworks(&dependencies, &all_imported_roots);
    let mut issues = Vec::new();

    if virtual_envs.len() > 1 {
        issues.push(ProjectIssue {
            kind: IssueKind::MultipleVirtualEnvs,
            severity: "warning".to_string(),
            message: format!("Detected {} virtual environments in project root.", virtual_envs.len()),
            location: Some(dir.to_string_lossy().into_owned()),
        });
    }

    // Check conflicting dependency constraints across manifests.
    let mut dep_constraints: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for dep in &dependencies {
        let norm = normalize_pkg_name(&dep.name);
        if let Some(constraint) = &dep.version_constraint {
            dep_constraints
                .entry(norm)
                .or_default()
                .push((constraint.clone(), dep.source_file.clone()));
        }
    }
    for (pkg, specs) in &dep_constraints {
        let distinct: HashSet<&str> = specs.iter().map(|(c, _)| c.as_str()).collect();
        if distinct.len() > 1 {
            issues.push(ProjectIssue {
                kind: IssueKind::VersionConflict,
                severity: "warning".to_string(),
                message: format!(
                    "Conflicting constraints for '{pkg}': {}",
                    specs
                        .iter()
                        .map(|(c, f)| format!("{c} ({f})"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                location: None,
            });
        }
    }

    // Check missing dependencies (imported external modules not declared in manifests).
    let declared_norm: HashSet<String> = dependencies
        .iter()
        .map(|d| normalize_pkg_name(&d.name))
        .collect();
    let local_norm: HashSet<String> = local_modules
        .iter()
        .map(|m| m.to_ascii_lowercase())
        .collect();

    for imported in &all_imported_roots {
        if STDLIB_MODULES.contains(&imported.as_str()) || local_norm.contains(imported) {
            continue;
        }
        let norm = normalize_pkg_name(imported);
        if !declared_norm.contains(&norm) && !is_known_pkg_alias(&norm, &declared_norm) {
            issues.push(ProjectIssue {
                kind: IssueKind::MissingDependency,
                severity: "warning".to_string(),
                message: format!("Third-party import '{imported}' is not declared in project manifests."),
                location: None,
            });
        }
    }

    // Detect unused declared non-dev dependencies (skip common CLI/runtime tools).
    let runtime_tools = ["uvicorn", "gunicorn", "pytest", "ruff", "black", "mypy", "pip", "wheel", "setuptools"];
    for dep in &dependencies {
        if dep.is_dev {
            continue;
        }
        let norm = normalize_pkg_name(&dep.name);
        if runtime_tools.contains(&norm.as_str()) {
            continue;
        }
        let imported_match = all_imported_roots.iter().any(|imp| {
            let imp_norm = normalize_pkg_name(imp);
            imp_norm == norm || is_known_pkg_alias(&imp_norm, &HashSet::from([norm.clone()]))
        });
        if !imported_match && !module_imports.is_empty() {
            issues.push(ProjectIssue {
                kind: IssueKind::UnusedDependency,
                severity: "info".to_string(),
                message: format!("Declared dependency '{}' was not statically imported in source files.", dep.name),
                location: Some(dep.source_file.clone()),
            });
        }
    }

    // Detect circular imports among internal modules via DFS.
    detect_circular_imports(&module_imports, &mut issues);

    Ok(ProjectAnalysis {
        directory: dir.to_string_lossy().into_owned(),
        detected_manifests,
        virtual_envs,
        entry_points: entry_points.into_iter().collect(),
        packages: packages.into_iter().collect(),
        frameworks,
        python_requires,
        dependencies,
        dependency_graph,
        issues,
    })
}

fn detect_circular_imports(
    module_imports: &BTreeMap<String, BTreeSet<String>>,
    issues: &mut Vec<ProjectIssue>,
) {
    let mut visited = HashSet::new();
    let mut stack = HashSet::new();
    let mut reported = HashSet::new();

    fn dfs(
        node: &str,
        graph: &BTreeMap<String, BTreeSet<String>>,
        visited: &mut HashSet<String>,
        stack: &mut HashSet<String>,
        path: &mut Vec<String>,
        reported: &mut HashSet<String>,
        issues: &mut Vec<ProjectIssue>,
    ) {
        visited.insert(node.to_string());
        stack.insert(node.to_string());
        path.push(node.to_string());

        if let Some(neighbors) = graph.get(node) {
            for next in neighbors {
                if !graph.contains_key(next) {
                    continue;
                }
                if !visited.contains(next) {
                    dfs(next, graph, visited, stack, path, reported, issues);
                } else if stack.contains(next) {
                    let mut pair = [node.to_string(), next.clone()];
                    pair.sort();
                    let key = format!("{}<->{}", pair[0], pair[1]);
                    if reported.insert(key) {
                        issues.push(ProjectIssue {
                            kind: IssueKind::CircularImport,
                            severity: "error".to_string(),
                            message: format!("Circular import detected between '{node}' and '{next}'."),
                            location: Some(format!("{node}.py")),
                        });
                    }
                }
            }
        }

        stack.remove(node);
        path.pop();
    }

    for node in module_imports.keys() {
        if !visited.contains(node) {
            let mut path = Vec::new();
            dfs(
                node,
                module_imports,
                &mut visited,
                &mut stack,
                &mut path,
                &mut reported,
                issues,
            );
        }
    }
}

fn detect_frameworks(
    deps: &[DependencySpec],
    imports: &BTreeSet<String>,
) -> Vec<FrameworkKind> {
    let names: HashSet<String> = deps
        .iter()
        .map(|d| normalize_pkg_name(&d.name))
        .chain(imports.iter().map(|i| normalize_pkg_name(i)))
        .collect();
    let mut found = Vec::new();
    if names.contains("fastapi") {
        found.push(FrameworkKind::FastApi);
    }
    if names.contains("flask") {
        found.push(FrameworkKind::Flask);
    }
    if names.contains("django") {
        found.push(FrameworkKind::Django);
    }
    if names.contains("pyside6") || names.contains("pyside2") {
        found.push(FrameworkKind::PySide);
    }
    if names.contains("pyqt6") || names.contains("pyqt5") {
        found.push(FrameworkKind::PyQt);
    }
    if found.is_empty() {
        found.push(FrameworkKind::Standard);
    }
    found
}

fn parse_requirements_txt(path: &Path, out: &mut Vec<DependencySpec>) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };
    for line in content.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            continue;
        }
        if let Some((name, ver)) = split_requirement_spec(trimmed) {
            out.push(DependencySpec {
                name,
                version_constraint: ver,
                source_file: "requirements.txt".to_string(),
                is_dev: false,
                installed_version: None,
            });
        }
    }
}

fn parse_pyproject_toml(
    path: &Path,
    out: &mut Vec<DependencySpec>,
    python_requires: &mut Option<String>,
    entry_points: &mut BTreeSet<String>,
) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };
    let Ok(doc) = content.parse::<toml::Value>() else {
        return;
    };

    if let Some(project) = doc.get("project") {
        if let Some(req) = project.get("requires-python").and_then(|v| v.as_str()) {
            *python_requires = Some(req.to_string());
        }
        if let Some(deps) = project.get("dependencies").and_then(|v| v.as_array()) {
            for item in deps.iter().filter_map(|v| v.as_str()) {
                if let Some((name, ver)) = split_requirement_spec(item) {
                    out.push(DependencySpec {
                        name,
                        version_constraint: ver,
                        source_file: "pyproject.toml".to_string(),
                        is_dev: false,
                        installed_version: None,
                    });
                }
            }
        }
        if let Some(opt) = project.get("optional-dependencies").and_then(|v| v.as_table()) {
            for (_group, list) in opt {
                if let Some(arr) = list.as_array() {
                    for item in arr.iter().filter_map(|v| v.as_str()) {
                        if let Some((name, ver)) = split_requirement_spec(item) {
                            out.push(DependencySpec {
                                name,
                                version_constraint: ver,
                                source_file: "pyproject.toml".to_string(),
                                is_dev: true,
                                installed_version: None,
                            });
                        }
                    }
                }
            }
        }
        if let Some(scripts) = project.get("scripts").and_then(|v| v.as_table()) {
            for (k, v) in scripts {
                if let Some(target) = v.as_str() {
                    entry_points.insert(format!("{k} = {target}"));
                }
            }
        }
    }

    if let Some(poetry_deps) = doc
        .get("tool")
        .and_then(|t| t.get("poetry"))
        .and_then(|p| p.get("dependencies"))
        .and_then(|d| d.as_table())
    {
        for (name, val) in poetry_deps {
            if name == "python" {
                if let Some(s) = val.as_str() {
                    *python_requires = Some(s.to_string());
                }
                continue;
            }
            let ver = val.as_str().map(String::from);
            out.push(DependencySpec {
                name: name.clone(),
                version_constraint: ver,
                source_file: "pyproject.toml".to_string(),
                is_dev: false,
                installed_version: None,
            });
        }
    }
}

fn parse_setup_cfg(path: &Path, out: &mut Vec<DependencySpec>) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };
    let mut in_requires = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("install_requires") {
            in_requires = true;
            if let Some((_, rhs)) = trimmed.split_once('=')
                && let Some((name, ver)) = split_requirement_spec(rhs.trim())
            {
                out.push(DependencySpec {
                    name,
                    version_constraint: ver,
                    source_file: "setup.cfg".to_string(),
                    is_dev: false,
                    installed_version: None,
                });
            }
            continue;
        }
        if in_requires {
            if !line.starts_with([' ', '\t']) || trimmed.starts_with('[') {
                in_requires = false;
            } else if let Some((name, ver)) = split_requirement_spec(trimmed) {
                out.push(DependencySpec {
                    name,
                    version_constraint: ver,
                    source_file: "setup.cfg".to_string(),
                    is_dev: false,
                    installed_version: None,
                });
            }
        }
    }
}

fn parse_pipfile(path: &Path, out: &mut Vec<DependencySpec>) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };
    let Ok(doc) = content.parse::<toml::Value>() else {
        return;
    };
    for (section, is_dev) in [("packages", false), ("dev-packages", true)] {
        if let Some(tbl) = doc.get(section).and_then(|v| v.as_table()) {
            for (name, val) in tbl {
                out.push(DependencySpec {
                    name: name.clone(),
                    version_constraint: val.as_str().map(String::from),
                    source_file: "Pipfile".to_string(),
                    is_dev,
                    installed_version: None,
                });
            }
        }
    }
}

fn parse_environment_yml(path: &Path, out: &mut Vec<DependencySpec>) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("- ")
            && !rest.starts_with("pip:")
            && let Some((name, ver)) = split_requirement_spec(rest)
        {
            out.push(DependencySpec {
                name,
                version_constraint: ver,
                source_file: "environment.yml".to_string(),
                is_dev: false,
                installed_version: None,
            });
        }
    }
}

fn split_requirement_spec(raw: &str) -> Option<(String, Option<String>)> {
    let cleaned = raw.split(';').next()?.trim();
    if cleaned.is_empty() {
        return None;
    }
    let idx = cleaned.find(['=', '>', '<', '~', '!']);
    let (name_part, ver_part) = match idx {
        Some(i) => (&cleaned[..i], Some(cleaned[i..].trim().to_string())),
        None => (cleaned, None),
    };
    let name = name_part.split('[').next()?.trim().to_string();
    if name.is_empty() {
        None
    } else {
        Some((name, ver_part.filter(|v| !v.is_empty())))
    }
}

fn normalize_pkg_name(name: &str) -> String {
    name.to_ascii_lowercase().replace(['-', '.'], "_")
}

fn is_known_pkg_alias(imported_norm: &str, declared_norm: &HashSet<String>) -> bool {
    let aliases: &[(&str, &str)] = &[
        ("pil", "pillow"),
        ("cv2", "opencv_python"),
        ("yaml", "pyyaml"),
        ("sklearn", "scikit_learn"),
        ("bs4", "beautifulsoup4"),
        ("dotenv", "python_dotenv"),
    ];
    aliases
        .iter()
        .any(|(imp, pkg)| *imp == imported_norm && declared_norm.contains(*pkg))
}

fn is_ignored_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    matches!(
        name,
        ".git" | "__pycache__" | ".venv" | "venv" | "env" | "node_modules" | "target" | ".mypy_cache" | ".pytest_cache"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_project_frameworks_conflicts_and_circular_imports() {
        let dir = std::env::temp_dir().join(format!(
            "pyhornet_proj_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("pyproject.toml"),
            r#"
[project]
name = "demo"
requires-python = ">=3.11"
dependencies = ["fastapi>=0.115", "httpx>=0.27"]
"#,
        )
        .unwrap();
        fs::write(dir.join("requirements.txt"), "fastapi==0.100.0\n").unwrap();
        fs::write(dir.join("main.py"), "import fastapi\nimport a\nif __name__ == '__main__': pass\n").unwrap();
        fs::write(dir.join("a.py"), "import b\n").unwrap();
        fs::write(dir.join("b.py"), "import a\n").unwrap();

        let analysis = analyze_project(&dir).unwrap();
        assert!(analysis.frameworks.contains(&FrameworkKind::FastApi));
        assert!(analysis.issues.iter().any(|i| i.kind == IssueKind::VersionConflict));
        assert!(analysis.issues.iter().any(|i| i.kind == IssueKind::CircularImport));
        assert!(analysis.issues.iter().any(|i| i.kind == IssueKind::UnusedDependency));

        let _ = fs::remove_dir_all(&dir);
    }
}
