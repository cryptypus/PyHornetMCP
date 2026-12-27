# PyHornet Engineering & Design Guidelines

## Visual Direction & Anti-AI Design Standards

PyHornet Studio is a native Windows developer tool inspired by Visual Studio, JetBrains IDEs, Process Explorer, and professional node-based tools — never a generic SaaS dashboard.

### Core Rules
- **Avoid unnecessary secondary labels and descriptions. Let the layout do the explaining.**
- **Never invent testimonials, logos, user counts or stats.**
- Maintain a consistent design system (deep charcoal backgrounds `#111315`/`#16191d`, graphite panels `#1c2026`/`#22272e`, crisp 1px borders `#2b313a`, emerald functional accents `#10b981`/`#22c55e`, full light-theme parity).
- Do not introduce new UI patterns without a reason.
- Do not add redundant explanatory text.
- Do not sacrifice usability for appearance.
- Inspect actual rendered interfaces before considering them complete.

### Patterns to Avoid
- Excessive cards and nested cards — prefer dense tables, split panes, compact toolbars, trees, and inspector panels.
- Decorative icons on every item — use icons only when they aid recognition or navigation.
- Oversized headings, huge empty dashboard sections, unnecessary gradients, glowing effects, excessive rounded corners, or random animations.
- Repeated identical layouts across unrelated pages — every page must have a layout tailored to its task.
- Mock/fabricated data in production views — show concise, actionable empty states until real data is loaded.

### Design Research & Review Notes
- Local `daily.dev/slop-bench.md` was unavailable in this repository; public Slop Bench findings were reviewed instead (short, direct anti-slop rules outperform bloated prompt frameworks, and eliminating filler labels and hallucinated metrics has the largest quality impact).
- Automated Design Slop Cop and daily.dev integrations are not installed in this environment; therefore, every major page must undergo manual rendered inspection across multiple window sizes, and weekly anti-slop reviews must be run manually until an integration is configured.

## Engineering Rules
- Share one underlying Rust core (`crates/pyhornet-*`) between `pyhornet.exe` CLI and PyHornet Studio.
- Never hardcode Python installation paths or assume a single Python version.
- Never silently install packages into system Python installations or modify system `PATH` without explicit user consent.
- Never silently inject into unrelated processes or bypass OS access controls.
- Redact secrets/credentials by default in snapshots, environment dumps, and exported logs.
- Keep modules cleanly separated, independently testable, and free of placeholder/dead buttons.
