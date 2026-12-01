//! Check a complete v1 NDJSON stream against the run the caller expected.
//! Never forward provider text or diagnostics from an unverified stream.
use serde::Deserialize;

#[derive(Deserialize)]
struct Contract {
    protocol_version: u8,
    max_stream_bytes: usize,
    terminal_event: String,
    start_event: String,
    events: Vec<String>,
    outcomes: Vec<String>,
}

#[derive(Deserialize)]
struct Event<'a> {
    v: u8,
    seq: u64,
    run_id: &'a str,
    event: &'a str,
    outcome: Option<&'a str>,
    error: Option<&'a str>,
}

pub fn outcome<'a>(stream: &'a str, expected_id: &str) -> Result<&'a str, &'static str> {
    let spec: Contract =
        serde_json::from_str(include_str!("stream-v1.json")).map_err(|_| "invalid_contract")?;
    if stream.len() > spec.max_stream_bytes
        || expected_id.is_empty()
        || expected_id.len() > 96
        || !expected_id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return Err("invalid_request");
    }
    let mut terminal = None;
    let mut permission_blocks_success = false;
    for (i, line) in stream.lines().enumerate() {
        let row: Event = serde_json::from_str(line).map_err(|_| "invalid_output")?;
        if terminal.is_some()
            || row.v != spec.protocol_version
            || row.run_id != expected_id
            || row.seq != i as u64 + 1
            || !spec.events.iter().any(|event| event == row.event)
        {
            return Err("invalid_output");
        }
        if row.event == spec.terminal_event {
            let status = row.outcome.ok_or("invalid_output")?;
            if !spec.outcomes.iter().any(|name| name == status)
                || (status == "success" && (permission_blocks_success || row.error.is_some()))
            {
                return Err("invalid_output");
            }
            terminal = Some(status);
        } else if (i == 0) != (row.event == spec.start_event)
            || row.outcome.is_some()
            || row.error.is_some()
        {
            return Err("invalid_output");
        }
        // Protocol v1 has no event that confirms an outstanding request was granted.
        permission_blocks_success |=
            matches!(row.event, "permission_requested" | "permission_denied");
    }
    terminal.ok_or("output_lost")
}
