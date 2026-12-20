//! Verification feedback and diagnostic aggregation: turn verbose compiler/test
//! output into a small deduplicated, source-located list that workers can act on.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: String,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub code: Option<String>,
    pub message: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckDiagnosticInput {
    pub check_id: String,
    pub outcome: String,
    #[serde(default)]
    pub stdout: String,
    #[serde(default)]
    pub stderr: String,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VerificationFeedback {
    pub outcome: String,
    pub summary: String,
    pub diagnostics: Vec<Diagnostic>,
    pub failed_checks: Vec<String>,
}

impl VerificationFeedback {
    pub fn format_for_prompt(&self) -> String {
        let mut out = format!("Verification {}: {}", self.outcome, self.summary);
        if !self.diagnostics.is_empty() {
            out.push_str("\nDiagnostics (fix these instead of re-running the same probe):");
            for d in self.diagnostics.iter().take(20) {
                let location = match (&d.file, d.line) {
                    (Some(file), Some(line)) => format!("{file}:{line}"),
                    (Some(file), None) => file.clone(),
                    _ => "-".to_string(),
                };
                let code = d.code.as_deref().map(|c| format!(" {c}")).unwrap_or_default();
                out.push_str(&format!("\n- [{}{}] {}: {}", d.source, code, location, d.message));
            }
        }
        out
    }
}

pub fn aggregate_diagnostics(checks: &[CheckDiagnosticInput], outcome: &str) -> VerificationFeedback {
    let failed_checks: Vec<String> = checks
        .iter()
        .filter(|c| c.outcome != "passed")
        .map(|c| c.check_id.clone())
        .collect();
    let mut diagnostics = Vec::new();
    for check in checks {
        if check.outcome == "passed" {
            continue;
        }
        let mut pending_location: Option<(String, u32)> = None;
        let mut produced = 0usize;
        let texts = [check.stderr.as_str(), check.stdout.as_str()];
        for text in texts {
            for raw in text.lines() {
                let line = raw.trim();
                if line.is_empty() {
                    continue;
                }
                if let Some(rest) = line.strip_prefix("--> ") {
                    if let Some((file, line_no)) = parse_cargo_location(rest) {
                        if let Some(last) = diagnostics.last_mut().filter(|d: &&mut Diagnostic| d.file.is_none() && d.source == check.check_id) {
                            last.file = Some(file);
                            last.line = Some(line_no);
                            pending_location = None;
                        } else {
                            pending_location = Some((file, line_no));
                        }
                    }
                    continue;
                }
                if let Some((file, line_no, rest)) = parse_inline_location(line) {
                    if is_error_line(rest) {
                        diagnostics.push(Diagnostic {
                            severity: "error".into(),
                            file: Some(file),
                            line: Some(line_no),
                            code: extract_code(rest),
                            message: clean_message(rest),
                            source: check.check_id.clone(),
                        });
                        produced += 1;
                    }
                    continue;
                }
                if let Some((file, line_no)) = pending_location.take() {
                    if is_error_line(line) {
                        diagnostics.push(Diagnostic {
                            severity: "error".into(),
                            file: Some(file),
                            line: Some(line_no),
                            code: extract_code(line),
                            message: clean_message(line),
                            source: check.check_id.clone(),
                        });
                        produced += 1;
                        continue;
                    }
                    // put it back if the next line was not an error message
                    pending_location = Some((file, line_no));
                }
                if is_error_line(line) {
                    diagnostics.push(Diagnostic {
                        severity: if line.to_lowercase().contains("warning") { "warning".into() } else { "error".into() },
                        file: None,
                        line: None,
                        code: extract_code(line),
                        message: clean_message(line),
                        source: check.check_id.clone(),
                    });
                    produced += 1;
                }
            }
        }
        if produced == 0 {
            if let Some(error) = check.error.as_deref().filter(|e| !e.trim().is_empty()) {
                diagnostics.push(Diagnostic {
                    severity: "error".into(),
                    file: None,
                    line: None,
                    code: None,
                    message: error.trim().to_string(),
                    source: check.check_id.clone(),
                });
            } else {
                diagnostics.push(Diagnostic {
                    severity: "error".into(),
                    file: None,
                    line: None,
                    code: None,
                    message: format!("{} failed ({})", check.check_id, check.outcome),
                    source: check.check_id.clone(),
                });
            }
        }
    }

    let mut seen = std::collections::HashSet::new();
    diagnostics.retain(|d| {
        let key = format!(
            "{}|{}|{}|{}",
            d.file.as_deref().unwrap_or(""),
            d.line.map(|l| l.to_string()).unwrap_or_default(),
            d.code.as_deref().unwrap_or(""),
            normalize_message(&d.message)
        );
        seen.insert(key)
    });
    diagnostics.truncate(30);

    let summary = if failed_checks.is_empty() {
        format!("all {} check(s) passed", checks.len())
    } else {
        format!(
            "{}/{} check(s) failed ({}) with {} diagnostic(s)",
            failed_checks.len(),
            checks.len(),
            failed_checks.join(", "),
            diagnostics.len()
        )
    };
    VerificationFeedback {
        outcome: outcome.to_string(),
        summary,
        diagnostics,
        failed_checks,
    }
}

fn parse_cargo_location(rest: &str) -> Option<(String, u32)> {
    // path:line:col or path:line
    let mut parts = rest.split(':');
    let path = parts.next()?.trim();
    let line = parts.next()?.trim().parse::<u32>().ok()?;
    if path.is_empty() {
        return None;
    }
    Some((path.to_string(), line))
}

fn parse_inline_location(line: &str) -> Option<(String, u32, &str)> {
    // path:line:col: message
    {
        let mut parts = line.splitn(4, ':');
        let path = parts.next()?.trim();
        if let (Some(line_no), Some(_col), Some(rest)) = (parts.next(), parts.next(), parts.next()) {
            if let Ok(line_no) = line_no.trim().parse::<u32>() {
                if looks_like_path(path) {
                    return Some((path.to_string(), line_no, rest.trim()));
                }
            }
        }
        let _ = parts;
    }
    // path(line,col): message  (TypeScript / Swift style)
    if let Some(open) = line.find('(') {
        let path = &line[..open];
        if looks_like_path(path.trim()) {
            let after = &line[open + 1..];
            if let Some(close) = after.find(')') {
                let coords = &after[..close];
                let mut nums = coords.split(',');
                if let Some(first) = nums.next() {
                    if let Ok(line_no) = first.trim().parse::<u32>() {
                        let rest = after[close + 1..].trim_start_matches(':').trim_start();
                        return Some((path.trim().to_string(), line_no, rest));
                    }
                }
            }
        }
    }
    None
}

fn looks_like_path(candidate: &str) -> bool {
    if candidate.is_empty() || candidate.contains(' ') && !candidate.contains('/') {
        return false;
    }
    candidate.contains('/')
        || candidate.contains('.')
        || candidate.ends_with(".rs")
        || candidate.ends_with(".tsx")
        || candidate.ends_with(".ts")
        || candidate.ends_with(".swift")
        || candidate.ends_with(".ts")
}

fn is_error_line(line: &str) -> bool {
    let lower = line.to_lowercase();
    if lower.starts_with("warning:") && !lower.contains("error") {
        // warnings are not failures unless they are the only detail
        return false;
    }
    lower.starts_with("error")
        || lower.contains(": error")
        || lower.contains("error[")
        || lower.contains("error ts")
        || lower.starts_with("failed")
        || lower.starts_with("fail ")
        || lower.contains("... failed")
        || lower.contains(" test failed")
        || lower.contains("panicked at")
        || lower.contains("assertion")
        || lower.contains("assertionerror")
        || lower.starts_with("e   ")
        || lower.contains("syntaxerror")
        || lower.contains("typeerror")
        || lower.contains("referenceerror")
        || lower.contains("fatal error")
        || lower.contains("exception")
}

fn extract_code(line: &str) -> Option<String> {
    if let Some(open) = line.find('[') {
        if let Some(close) = line[open + 1..].find(']') {
            let code = &line[open + 1..open + 1 + close];
            if !code.is_empty() && code.len() <= 16 && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return Some(code.to_string());
            }
        }
    }
    if let Some(pos) = line.find("error TS") {
        let code: String = line[pos + 8..].chars().take_while(|c| c.is_ascii_digit()).collect();
        if !code.is_empty() {
            return Some(format!("TS{code}"));
        }
    }
    None
}

fn clean_message(line: &str) -> String {
    let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > 300 {
        collapsed.chars().take(300).collect::<String>() + "…"
    } else {
        collapsed
    }
}

fn normalize_message(message: &str) -> String {
    message.trim().to_lowercase().chars().take(160).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregates_cargo_like_output_with_locations_and_dedups() {
        let stderr = "error[E0425]: cannot find value `x` in this scope\n  --> src/main.rs:12:5\nerror[E0425]: cannot find value `x` in this scope\n  --> src/main.rs:12:5\nerror: aborting due to 2 previous errors\n";
        let feedback = aggregate_diagnostics(
            &[CheckDiagnosticInput {
                check_id: "check".into(),
                outcome: "failed".into(),
                stdout: String::new(),
                stderr: stderr.into(),
                error: None,
            }],
            "failed",
        );
        assert_eq!(feedback.failed_checks, vec!["check"]);
        assert!(feedback.diagnostics.iter().any(|d| d.file.as_deref() == Some("src/main.rs") && d.line == Some(12) && d.code.as_deref() == Some("E0425")));
        assert!(feedback.diagnostics.len() <= 3);
        assert!(feedback.format_for_prompt().contains("src/main.rs:12"));
        assert!(feedback.summary.contains("1/1 check(s) failed"));
    }

    #[test]
    fn aggregates_ts_and_test_failures_and_falls_back_to_error() {
        let stdout = "src/ui/App.tsx(42,7): error TS2322: Type 'string' is not assignable to type 'number'.\nFAIL src/App.test.tsx\n  ● renders home\n";
        let stderr = "thread 'tests::fails' panicked at src/lib.rs:7:9:\nassertion `left == right` failed\n";
        let feedback = aggregate_diagnostics(
            &[
                CheckDiagnosticInput { check_id: "type-check".into(), outcome: "failed".into(), stdout: stdout.into(), stderr: String::new(), error: None },
                CheckDiagnosticInput { check_id: "test".into(), outcome: "failed".into(), stdout: String::new(), stderr: stderr.into(), error: None },
            ],
            "failed",
        );
        assert!(
            feedback.diagnostics.iter().any(|d| d.code.as_deref() == Some("TS2322") && d.line == Some(42)),
            "{feedback:?}"
        );
        assert!(feedback.diagnostics.iter().any(|d| d.message.contains("panicked") || d.message.contains("assertion")));
        assert_eq!(feedback.failed_checks.len(), 2);

        let spawn = aggregate_diagnostics(
            &[CheckDiagnosticInput { check_id: "unit".into(), outcome: "failed".into(), stdout: String::new(), stderr: String::new(), error: Some("failed to start missing: not found".into()) }],
            "failed",
        );
        assert_eq!(spawn.diagnostics.len(), 1);
        assert!(spawn.diagnostics[0].message.contains("missing"));
    }

    #[test]
    fn passed_checks_produce_no_diagnostics() {
        let feedback = aggregate_diagnostics(
            &[CheckDiagnosticInput { check_id: "unit".into(), outcome: "passed".into(), stdout: "ok".into(), stderr: String::new(), error: None }],
            "passed",
        );
        assert!(feedback.diagnostics.is_empty());
        assert_eq!(feedback.summary, "all 1 check(s) passed");
    }
}
