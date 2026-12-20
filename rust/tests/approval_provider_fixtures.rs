//! Provider-by-provider approval prompt fixture matrix (B5).
//!
//! Covers all 7 built-in providers (Command Code, Copilot, Codex, Cursor Agent,
//! OpenCode, Grok, Claude) through both plain lines and `VtBuffer::write`
//! (CUP/ECH/OSC 8/DEC sync output), plus long-explanation prompts and negative
//! non-approval screens. All paths and content are synthetic.
use many_ai_cli::{approval::detect::detect_native, terminal::vt::VtBuffer};

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

fn vt_lines(cols: usize, rows: usize, stream: &[u8]) -> Vec<String> {
    let mut vt = VtBuffer::new(cols, rows);
    vt.write(stream);
    vt.tail_lines(90)
}

#[test]
fn command_code_trust_cup_vt_detects_arrow_send_options() {
    let stream = concat!(
        "\x1b[2J\x1b[H",
        "\x1b[4;1HDo you trust the files in this folder?",
        "\x1b[6;1H/synthetic/workspace",
        "\x1b[8;1HCommand Code may read and execute files in this folder.",
        "\x1b[10;1H❯ 1. Yes, proceed",
        "\x1b[11;1H  2. No, exit",
        "\x1b[13;1H↑/↓ to navigate · enter to select · esc to exit",
    );
    let detected = detect_native("command-code", &vt_lines(132, 30, stream.as_bytes()), &[])
        .expect("Command Code trust prompt must be detected through VtBuffer");
    assert_eq!(detected.options.len(), 2);
    assert_eq!(detected.options[0].send_text, "\r");
    assert_eq!(detected.options[1].send_text, "\x1b[B\r");
    assert!(detected.options[0].is_current);
}

#[test]
fn command_code_file_edit_dec_sync_osc8_and_focus_shift() {
    let stream = concat!(
        "\x1b[?2026h\x1b[2J\x1b[H",
        "Edit File README.md\r\n\r\n",
        "   1 │   This is a synthetic workspace.\r\n",
        "   2 │ + ok\x1b[40X\r\n\r\n",
        "Do you want to make this edit to README.md?\r\n\r\n",
        "❯ 1. Yes\r\n",
        "  2. Yes, allow all edits this session [shift+tab]\r\n",
        "  3. No, tell Command Code what to do differently\r\n\r\n",
        "↑/↓ navigate · enter select · \x1b]8;;https://example.invalid\x07docs\x1b]8;;\x07\r\n",
        "\x1b[?2026l",
    );
    let detected = detect_native("command-code", &vt_lines(132, 30, stream.as_bytes()), &[])
        .expect("Command Code edit prompt must be detected");
    assert_eq!(detected.options.len(), 3);
    assert_eq!(detected.options[0].send_text, "\r");
    assert_eq!(detected.options[1].send_text, "\x1b[B\r");
    assert_eq!(detected.options[2].send_text, "\x1b[B\x1b[B\r");

    // When focus moves to option 2, arrow_send computes relative arrows from row 2.
    let shifted = lines(
        "Tool Permission\n\
         Command Code needs to run powershell.\n\n\
           1. Yes\n\
         ❯ 2. Yes, don't ask again for powershell in this project\n\
           3. No, tell Command Code what to do differently\n\n\
         ↑/↓ navigate · enter select",
    );
    let d2 = detect_native("command-code", &shifted, &[])
        .expect("Command Code tool permission with shifted focus must be detected");
    assert_eq!(d2.options.len(), 3);
    assert!(d2.options[1].is_current);
    assert_eq!(d2.options[0].send_text, "\x1b[A\r");
    assert_eq!(d2.options[1].send_text, "\r");
    assert_eq!(d2.options[2].send_text, "\x1b[B\r");
}

#[test]
fn command_code_outside_workspace_and_negative_shell_screen() {
    let outside = lines(
        "Tool Permission\n\
         Command Code needs to run read_file.\n\n\
         ⚠ Outside the workspace — /synthetic/neighbor/note.txt is outside workspace\n\
          (allowed: /synthetic/workspace). Use /add-dir to extend access.\n\n\
         ❯ 1. Yes\n\
           2. No, tell Command Code what to do differently\n\n\
         ↑/↓ navigate · enter select",
    );
    let d = detect_native("command-code", &outside, &[])
        .expect("Command Code outside-workspace prompt must be detected");
    assert_eq!(d.options.len(), 2);

    let no_confirm = lines(
        "SHELL [git status]\n\
         On branch develop\n\
         nothing to commit, working tree clean\n\n\
         Tip: Use shift+tab to enable auto-accept\n\
         ? for shortcuts · taste on",
    );
    assert!(
        detect_native("command-code", &no_confirm, &[]).is_none(),
        "normal shell output without prompt must not trigger approval"
    );
}

#[test]
fn copilot_shortcuts_and_numbered_with_key_suffixes() {
    let basic = lines(
        "Requires confirmation\n\
         Run: git status\n\
         Allow (y)\n\
         Deny (n)",
    );
    let d1 = detect_native("copilot", &basic, &[]).expect("Copilot basic y/n");
    assert_eq!(d1.options.len(), 2);
    assert_eq!(d1.options[0].send_text, "y");
    assert_eq!(d1.options[1].send_text, "n");

    let extended = lines(
        "Requires confirmation\n\
         Run: cargo test\n\
         ❯ 1. Yes (y)\n\
           2. Allow all similar (!)\n\
           3. Deny (n)\n\
           4. Cancel (esc)",
    );
    let d2 = detect_native("copilot", &extended, &[]).expect("Copilot numbered with keys");
    assert_eq!(d2.options.len(), 4);
    assert_eq!(d2.options[0].send_text, "y");
    assert_eq!(d2.options[1].send_text, "!");
    assert_eq!(d2.options[2].send_text, "n");
    assert_eq!(d2.options[3].send_text, "\x1b");
    assert!(d2.options[0].preserve_order);
}

#[test]
fn codex_four_key_and_negative_model_effort_picker() {
    let prompt = lines(
        "Would you like to run the following command?\n\
         $ git diff --stat\n\
         Approve (y)\n\
         Approve and don't ask again for commands like this (p)\n\
         Deny (n)\n\
         Cancel (esc)",
    );
    let d = detect_native("codex", &prompt, &[]).expect("Codex 4-key prompt");
    assert_eq!(d.options.len(), 4);
    assert_eq!(d.options[0].send_text, "y");
    assert_eq!(d.options[1].send_text, "p");
    assert_eq!(d.options[2].send_text, "n");
    assert_eq!(d.options[3].send_text, "\x1b");

    let picker = lines(
        "Select model and reasoning effort\n\
         ❯ 1. synthetic-model-a (recommended)\n\
           2. synthetic-model-b\n\
         ↑/↓ to change · esc to go back",
    );
    assert!(
        detect_native("codex", &picker, &["select model".into()]).is_none(),
        "Codex model/effort picker must be rejected as not_approval"
    );
}

#[test]
fn cursor_agent_bracket_key_options_and_negative_screen() {
    let prompt = lines(
        "Run this command?\n\
         git log -n 5\n\
         - Run once (y)\n\
         - Allowlist (tab)\n\
         - Auto-run everything (shift+tab)\n\
         - Skip (esc or n)",
    );
    let d = detect_native("cursor-agent", &prompt, &[]).expect("Cursor Agent prompt");
    assert_eq!(d.options.len(), 4);
    assert_eq!(d.options[0].send_text, "y");
    assert_eq!(d.options[1].send_text, "\t");
    assert_eq!(d.options[2].send_text, "\x1b[Z");
    assert_eq!(d.options[3].send_text, "\x1b");

    let idle = lines(
        "Cursor Agent ready\n\
         Type a prompt or /help for commands.",
    );
    assert!(detect_native("cursor-agent", &idle, &[]).is_none());
}

#[test]
fn opencode_permission_v2_second_step_and_model_suppression() {
    let v2 = lines(
        "Permission required\n\
         bash: git status\n\
         Allow once  Always allow  Reject\n\
         ←/→ select · enter confirm · esc reject",
    );
    let d1 = detect_native("opencode", &v2, &[]).expect("OpenCode v2 permission");
    assert_eq!(d1.options.len(), 3);

    let confirm_step = lines(
        "Always allow\n\
         Pattern: git status*\n\
         Confirm  Cancel\n\
         ←/→ select · enter confirm",
    );
    let d2 = detect_native("opencode", &confirm_step, &[]).expect("OpenCode Always allow step");
    assert_eq!(d2.options.len(), 2);

    let model_picker = lines(
        "Select model\n\
         1. synthetic-fast\n\
         2. synthetic-strong\n\
         enter confirm · esc cancel",
    );
    assert!(
        detect_native("opencode", &model_picker, &[]).is_none(),
        "OpenCode Select model screen must be suppressed"
    );
}

#[test]
fn grok_radio_options_focus_and_vt_differential_repaint() {
    let stream = concat!(
        "\x1b[2J\x1b[H",
        "Approval\r\n",
        "Run: cargo check\r\n",
        "  1 (○) Yes, proceed\r\n",
        "  2 (•) Yes, always approve\r\n",
        "  3 (○) No, reject\r\n",
        "1/3:select | Tab:next option | ctrl+o:always-approve\r\n",
    );
    let d = detect_native("grok", &vt_lines(120, 24, stream.as_bytes()), &[])
        .expect("Grok 3-option radio prompt must be detected through VtBuffer");
    assert_eq!(d.options.len(), 3);
    assert!(d.options[1].is_current);
}

#[test]
fn claude_and_long_explanation_prompts_remain_detectable() {
    let mut long_claude = vec!["Bash command".to_owned()];
    for i in 1..=16 {
        long_claude.push(format!("  # explanation line {i} describing step {i}"));
    }
    long_claude.extend(lines(
        "Do you want to proceed?\n\
         ❯ 1. Yes\n\
           2. Yes, and don't ask again for similar commands\n\
           3. No\n\
         Esc to cancel · Tab to amend",
    ));
    let d = detect_native("claude", &long_claude, &[])
        .expect("Claude prompt with >12 explanation lines must still be detected");
    assert_eq!(d.options.len(), 3);
    assert!(d.options[0].is_current);

    let mut long_cc = vec!["Edit File src/main.rs".to_owned()];
    for i in 1..=16 {
        long_cc.push(format!("  {i:>2} │ + synthetic diff line {i}"));
    }
    long_cc.extend(lines(
        "Do you want to make this edit to src/main.rs?\n\
         ❯ 1. Yes\n\
           2. Yes, allow all edits this session [shift+tab]\n\
           3. No, tell Command Code what to do differently\n\
         ↑/↓ navigate · enter select",
    ));
    let d2 = detect_native("command-code", &long_cc, &[])
        .expect("Command Code prompt with >12 diff lines must still be detected");
    assert_eq!(d2.options.len(), 3);
}
