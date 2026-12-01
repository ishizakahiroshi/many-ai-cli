use super::*;
#[derive(serde::Deserialize)]
struct Input {
    provider: String,
    cwd: String,
    lines: Vec<String>,
}
#[test]
fn pinned_go_banner_corpus() {
    let input: Vec<Input> = serde_json::from_str(include_str!("input.json")).unwrap();
    let expected: Vec<DetectedModel> = serde_json::from_str(include_str!("go.json")).unwrap();
    assert_eq!(input.len(), expected.len());
    assert_eq!(input.len(), 30);
    for (i, (input, want)) in input.iter().zip(expected).enumerate() {
        assert_eq!(
            banner(&input.provider, &input.cwd, &input.lines),
            want,
            "case {i}"
        );
    }
}
#[test]
fn change_requires_unsplit_raw_trigger_and_preserves_source_effort_case() {
    assert_eq!(
        change(
            "claude",
            b"Set model to ",
            "Set model to Opus 5 with high effort · Claude Pro"
        ),
        Some(detected("Opus 5", "high"))
    );
    assert_eq!(
        change("claude", b"model to Opus 5", "Set model to Opus 5"),
        None
    );
    assert_eq!(
        change(
            "codex",
            b"Model changed to ",
            "Model changed to gpt-5.3\rignored"
        ),
        Some(detected("gpt-5.3", ""))
    );
    assert_eq!(change("claude", b"Set model to ", "Set model to \t"), None);
    assert_eq!(change("shell", b"Set model to ", "Set model to Opus"), None);
}
/// A redraw moves the cursor instead of ending the line, so after the escape
/// sequences are removed the rest of the screen follows the model name.
#[test]
fn text_redrawn_after_the_change_line_is_not_taken_into_the_model() {
    let claude = |line: &str| change("claude", b"Set model to ", line).map(|m| (m.model, m.effort));
    let want = |model: &str, effort: &str| Some((model.to_owned(), effort.to_owned()));
    let screen = "      \u{276f} synthetic typed words      Searched for 2 patterns";
    for line in [
        "Set model to Opus 5.5 and saved as your default for new sessions",
        "Set model to Opus 5.5andsavedasyourdefaultfornewsessions",
        "Set model to Opus 5.5 andsaved as your default for new sessions",
    ] {
        assert_eq!(
            claude(&format!("{line}{screen}")),
            want("Opus 5.5", ""),
            "{line}"
        );
    }
    assert_eq!(
        claude(&format!("Set model to Opus 5.5 (default){screen}")),
        want("Opus 5.5 (default)", "")
    );
    assert_eq!(
        claude("Set model to Opus 5.5\u{276f} synthetic typed words"),
        want("Opus 5.5", "")
    );
    assert_eq!(
        claude("Set model to Sonnet 5.5\u{a0}\u{a0}synthetic typed words"),
        want("Sonnet 5.5", "")
    );
    assert_eq!(
        claude("Set model to Opus 5.5 with xhigh effort and saved as your default"),
        want("Opus 5.5", "xhigh")
    );
    assert_eq!(
        change(
            "codex",
            b"Model changed to ",
            "Model changed to gpt-6.1-sol medium      synthetic typed words"
        ),
        Some(detected("gpt-6.1-sol medium", ""))
    );
}
/// Nothing marks where the name ends: report no change rather than store
/// whatever was on the screen.
#[test]
fn a_capture_too_long_to_be_a_model_name_is_not_reported() {
    let long = "x".repeat(MODEL_MAX_CHARS + 1);
    assert_eq!(
        change("claude", b"Set model to ", &format!("Set model to {long}")),
        None
    );
    assert_eq!(
        change_with(
            r"Now using ([^\r\n]+)",
            false,
            b"Now using ",
            &format!("Now using {long}")
        ),
        None
    );
    let longest = "x".repeat(MODEL_MAX_CHARS);
    assert_eq!(
        change(
            "claude",
            b"Set model to ",
            &format!("Set model to {longest}")
        ),
        Some(detected(&longest, ""))
    );
    assert_eq!(
        banner("claude", "", &["Claude Code v9".to_owned(), long.clone()]),
        DetectedModel::default()
    );
}
#[test]
fn a_declared_change_pattern_reports_the_model_of_a_registered_provider() {
    let pattern = r"Now using ([^\r\n]+)";
    assert_eq!(
        change_with(pattern, false, b"Now using ", "Now using demo-2\r\n"),
        Some(detected("demo-2", ""))
    );
    assert_eq!(
        change_with(
            pattern,
            true,
            b"Now using ",
            "Now using demo-2 with high effort\r\n"
        ),
        Some(detected("demo-2", "high"))
    );
    // The raw bytes must hold the literal text before the capture group.
    assert_eq!(
        change_with(pattern, false, b"other", "Now using demo-2"),
        None
    );
    // A pattern that is not a regular expression never matches (it is refused
    // when a definition is accepted, so this is only a guard).
    assert_eq!(change_with("(", false, b"", "Now using demo-2"), None);
}
