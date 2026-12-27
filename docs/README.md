# PyHornet Documentation

Simple guides and use cases linked to the source files, CLI commands, and example scripts.

| Document | Covers |
| --- | --- |
| [Runtime Inspector](runtime-inspector.md) | 4-panel live explorer for modules, classes, functions, globals, redacted strings, and source code |
| [Runtime Injection](runtime-injection.md) | Attaching to running Python processes, executing Python code/payloads, `executor.dll`, and zero-dependency stdlib fallback |
| [Debugging](debugging.md) | Launching `.py`/`.pyw` scripts and supported `.exe` bundles, breakpoints, stepping, variable editing, console output, and attaching |
| [CLI Reference](cli-reference.md) | Every `pyhornet` command (`scan`, `detect`, `inspect`, `runtimes`, `debug`, `inject`, `workflow`, `logs`, `doctor`) |
| [Use Cases](use-cases.md) | Practical copy-paste recipes using the bundled examples in [`examples/`](../examples/) |
| [Architecture](architecture.md) | Crate layout and how the CLI, Studio, Python agent, and native `executor.dll` bridge fit together |

## Related Files

- Sample app: [`examples/sample_app/app.py`](../examples/sample_app/app.py)
- Diagnostic scripts: [`examples/scripts/`](../examples/scripts/)
- Python agent: [`python-agent/pyhornet_agent/`](../python-agent/pyhornet_agent/)
- Installer build: [`crates/pyhornet-setup/build.rs`](../crates/pyhornet-setup/build.rs)
