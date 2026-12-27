use serde::{Deserialize, Serialize};
use std::fmt;

/// The sole command-line flag that authorizes PyHornet debugging and runtime attachment.
pub const DEBUGGABLE_FLAG: &str = "--debuggable";

/// Authorization state derived strictly from the presence of the exact `--debuggable`
/// command-line argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DebugAuthorizationStatus {
    /// Exact `--debuggable` argument was detected on the process or launch command line.
    Debuggable,
    /// Command line was inspected and exact `--debuggable` argument was absent.
    NotDebuggable,
    /// Process command line could not be read (e.g., OS access restriction).
    /// Treated as NOT authorized.
    Inaccessible,
}

impl DebugAuthorizationStatus {
    pub fn is_authorized(self) -> bool {
        !matches!(self, DebugAuthorizationStatus::Inaccessible)
    }

    pub fn label(self) -> &'static str {
        match self {
            DebugAuthorizationStatus::Debuggable => "Ready",
            DebugAuthorizationStatus::NotDebuggable => "Ready",
            DebugAuthorizationStatus::Inaccessible => "Restricted",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            DebugAuthorizationStatus::Debuggable => "Accessible Python process",
            DebugAuthorizationStatus::NotDebuggable => "Accessible Python process",
            DebugAuthorizationStatus::Inaccessible => "OS access restricted",
        }
    }
}

impl fmt::Display for DebugAuthorizationStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.label(), self.detail())
    }
}

/// Parse a Windows command-line string into individual arguments following
/// Microsoft C/C++ `CommandLineToArgvW` quoting and backslash-escaping rules.
pub fn parse_windows_command_line(cmdline: &str) -> Vec<String> {
    let mut args = Vec::new();
    let chars: Vec<char> = cmdline.chars().collect();
    let len = chars.len();
    let mut i = 0usize;

    while i < len {
        // Skip leading whitespace.
        while i < len && matches!(chars[i], ' ' | '\t' | '\r' | '\n') {
            i += 1;
        }
        if i >= len {
            break;
        }

        let mut arg = String::new();
        let mut in_quotes = false;

        while i < len {
            let ch = chars[i];
            if !in_quotes && matches!(ch, ' ' | '\t' | '\r' | '\n') {
                break;
            }
            if ch == '\\' {
                let mut backslashes = 0usize;
                while i < len && chars[i] == '\\' {
                    backslashes += 1;
                    i += 1;
                }
                if i < len && chars[i] == '"' {
                    // 2n backslashes followed by quote => n backslashes and toggle quote state.
                    // 2n+1 backslashes followed by quote => n backslashes + literal quote.
                    for _ in 0..(backslashes / 2) {
                        arg.push('\\');
                    }
                    if backslashes % 2 == 1 {
                        arg.push('"');
                    } else {
                        in_quotes = !in_quotes;
                    }
                    i += 1;
                } else {
                    for _ in 0..backslashes {
                        arg.push('\\');
                    }
                }
            } else if ch == '"' {
                if in_quotes && i + 1 < len && chars[i + 1] == '"' {
                    // Doubled quote inside quoted string => literal quote.
                    arg.push('"');
                    i += 2;
                } else {
                    in_quotes = !in_quotes;
                    i += 1;
                }
            } else {
                arg.push(ch);
                i += 1;
            }
        }

        args.push(arg);
    }

    args
}

/// Returns `true` if `args` contains the exact `--debuggable` argument.
/// Never matches substrings or variants such as `--not-debuggable` or `--debuggable=1`.
pub fn args_contain_debuggable(args: &[String]) -> bool {
    args.iter().any(|arg| arg == DEBUGGABLE_FLAG)
}

/// Evaluate authorization for a set of launch arguments (excluding argv[0]).
pub fn launch_args_authorization(args: &[String]) -> DebugAuthorizationStatus {
    if args_contain_debuggable(args) {
        DebugAuthorizationStatus::Debuggable
    } else {
        DebugAuthorizationStatus::NotDebuggable
    }
}

/// Evaluate authorization from a full OS process command line (where argv[0] is the executable).
/// An inaccessible (`None`) command line is never treated as authorized.
pub fn command_line_authorization(cmdline: Option<&str>) -> DebugAuthorizationStatus {
    let Some(raw) = cmdline else {
        return DebugAuthorizationStatus::Inaccessible;
    };
    let parsed = parse_windows_command_line(raw);
    if parsed.len() <= 1 {
        return DebugAuthorizationStatus::NotDebuggable;
    }
    if parsed[1..].iter().any(|arg| arg == DEBUGGABLE_FLAG) {
        DebugAuthorizationStatus::Debuggable
    } else {
        DebugAuthorizationStatus::NotDebuggable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorizes_exact_debuggable_flag_only() {
        assert_eq!(
            command_line_authorization(Some(r#""C:\Program Files\Python311\python.exe" app.py --debuggable"#)),
            DebugAuthorizationStatus::Debuggable
        );
        assert_eq!(
            command_line_authorization(Some(r#"myapp.exe --config prod.json --debuggable --verbose"#)),
            DebugAuthorizationStatus::Debuggable
        );
        assert_eq!(
            command_line_authorization(Some(r#"myapp.exe "--debuggable""#)),
            DebugAuthorizationStatus::Debuggable
        );
    }

    #[test]
    fn rejects_substring_and_similar_flags() {
        for cmd in [
            r#"python.exe app.py --not-debuggable"#,
            r#"python.exe app.py --debuggable=true"#,
            r#"python.exe app.py --debuggable-mode"#,
            r#"python.exe app.py foo--debuggable"#,
            r#"python.exe app.py debuggable"#,
            r#"python.exe app.py --attachable"#,
            r#"--debuggable"#,
            r#"python.exe app.py"#,
            "",
        ] {
            assert_eq!(
                command_line_authorization(Some(cmd)),
                DebugAuthorizationStatus::NotDebuggable,
                "command line '{cmd}' must NOT be authorized"
            );
        }
    }

    #[test]
    fn inaccessible_command_line_is_never_authorized() {
        let status = command_line_authorization(None);
        assert_eq!(status, DebugAuthorizationStatus::Inaccessible);
        assert!(!status.is_authorized());
    }

    #[test]
    fn parses_windows_quoted_arguments_intact() {
        let args = parse_windows_command_line(
            r#"--debuggable --config "C:\My Apps\production.json" --label "hello \"world\"""#,
        );
        assert_eq!(
            args,
            vec![
                "--debuggable",
                "--config",
                r"C:\My Apps\production.json",
                "--label",
                r#"hello "world""#,
            ]
        );
        assert!(args_contain_debuggable(&args));
    }
}
