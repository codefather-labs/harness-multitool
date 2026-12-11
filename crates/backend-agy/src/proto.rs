//! Minimal zero-dependency Protobuf wire codec for Antigravity's (`agy`) local SQLite trajectory
//! database (`conversations/<id>.db` and `conversation_summaries.db`, IF-18, ADR 0033).
//!
//! `agy` stores trajectory steps as standard Protobuf wire messages:
//! - `step_type = 14` (`USER_INPUT`, field `19`),
//! - `step_type = 15` (`PLANNER_RESPONSE`, field `20`),
//! - `step_type = 38` (`CORTEX_STEP_TYPE_MCP_TOOL`, field `47` `CortexStepMcpTool`) and
//!   `step_type = 132` (`GENERIC`, field `140`) for tool executions.

/// Appends a base-128 varint to `out`.
pub fn put_varint(out: &mut Vec<u8>, mut val: u64) {
    loop {
        let byte = (val & 0x7f) as u8;
        val >>= 7;
        if val == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

pub fn put_tag(out: &mut Vec<u8>, field: u32, wire_type: u8) {
    put_varint(out, (u64::from(field) << 3) | u64::from(wire_type));
}

pub fn put_uint64(out: &mut Vec<u8>, field: u32, val: u64) {
    if val != 0 {
        put_tag(out, field, 0);
        put_varint(out, val);
    }
}

/// Always writes a varint field even when 0 (for required non-default fields where explicit 0 helps).
pub fn put_uint64_always(out: &mut Vec<u8>, field: u32, val: u64) {
    put_tag(out, field, 0);
    put_varint(out, val);
}

pub fn put_bytes(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    put_tag(out, field, 2);
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

pub fn put_str(out: &mut Vec<u8>, field: u32, text: &str) {
    if !text.is_empty() {
        put_bytes(out, field, text.as_bytes());
    }
}

pub fn put_str_always(out: &mut Vec<u8>, field: u32, text: &str) {
    put_bytes(out, field, text.as_bytes());
}

/// Encodes `google.protobuf.Timestamp` (`{1: seconds, 2: nanos}`) from epoch milliseconds.
pub fn encode_timestamp(ms: u64) -> Vec<u8> {
    let secs = ms / 1000;
    let nanos = (ms % 1000) * 1_000_000;
    let mut ts = Vec::with_capacity(14);
    put_uint64(&mut ts, 1, secs);
    put_uint64(&mut ts, 2, nanos);
    ts
}

pub fn put_timestamp(out: &mut Vec<u8>, field: u32, ms: u64) {
    let ts = encode_timestamp(ms);
    put_bytes(out, field, &ts);
}

/// `WorkspaceInfo` message (`{1: uri, 2: uri}`).
pub fn encode_workspace_info(root_uri: &str) -> Vec<u8> {
    let mut msg = Vec::new();
    put_str(&mut msg, 1, root_uri);
    put_str(&mut msg, 2, root_uri);
    msg
}

/// `trajectory_metadata_blob` (`id = "main"`).
pub fn encode_trajectory_metadata(trajectory_id: &str, cascade_id: &str, root_uri: &str, created_ms: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let ws = encode_workspace_info(root_uri);
    put_bytes(&mut out, 1, &ws);
    put_timestamp(&mut out, 2, created_ms);
    put_str(&mut out, 3, trajectory_id);
    put_str(&mut out, 6, cascade_id);
    put_str(&mut out, 7, root_uri);
    put_str(&mut out, 18, "default-cli-project");
    put_uint64(&mut out, 25, 1);
    out
}

/// `raw_summary` blob in `conversation_summaries.db`.
#[allow(clippy::too_many_arguments)]
pub fn encode_raw_summary(
    title: &str,
    step_count: u64,
    trajectory_id: &str,
    root_uri: &str,
    created_ms: u64,
    modified_ms: u64,
    last_user_idx: i64,
    meta_blob: &[u8],
) -> Vec<u8> {
    let mut out = Vec::new();
    put_str(&mut out, 1, title);
    put_uint64(&mut out, 2, step_count);
    put_timestamp(&mut out, 3, modified_ms);
    put_str(&mut out, 4, trajectory_id);
    put_uint64(&mut out, 5, 1); // CASCADE_RUN_STATUS_IDLE
    put_timestamp(&mut out, 7, created_ms);
    let ws = encode_workspace_info(root_uri);
    put_bytes(&mut out, 9, &ws);
    put_timestamp(&mut out, 10, modified_ms);
    let mut title_msg = Vec::new();
    put_str(&mut title_msg, 1, title);
    put_bytes(&mut out, 15, &title_msg);
    if last_user_idx >= 0 {
        put_uint64(&mut out, 16, last_user_idx as u64);
    }
    put_bytes(&mut out, 17, meta_blob);
    put_uint64(&mut out, 22, 4); // trajectory_type = 4
    out
}

/// `StepRef` (`{1: trajectory_id, 2: idx, 3: 1, 4: cascade_id}`).
fn encode_step_ref(trajectory_id: &str, cascade_id: &str, idx: u64) -> Vec<u8> {
    let mut r = Vec::new();
    put_str(&mut r, 1, trajectory_id);
    put_uint64(&mut r, 2, idx);
    if idx > 0 {
        put_uint64(&mut r, 3, 1);
    }
    put_str(&mut r, 4, cascade_id);
    r
}

/// `ToolCall` (`{1: call_id, 2: name, 3: args_json}`).
pub fn encode_tool_call(call_id: &str, name: &str, args_json: &str) -> Vec<u8> {
    let mut tc = Vec::new();
    put_str(&mut tc, 1, call_id);
    put_str(&mut tc, 2, name);
    put_str_always(&mut tc, 3, args_json);
    tc
}

/// Encodes `(metadata_blob, step_payload_blob)` for `step_type = 14` (`USER_INPUT`).
pub fn encode_user_step(trajectory_id: &str, cascade_id: &str, idx: u64, turn_id: &str, step_hex: &str, at_ms: u64, text: &str) -> (Vec<u8>, Vec<u8>) {
    let mut meta = Vec::new();
    put_timestamp(&mut meta, 1, at_ms);
    put_uint64(&mut meta, 3, 4); // USER_EXPLICIT
    put_str(&mut meta, 12, turn_id);
    let step_ref = encode_step_ref(trajectory_id, cascade_id, idx);
    put_bytes(&mut meta, 20, &step_ref);
    put_str(&mut meta, 35, step_hex);

    let mut item = Vec::new();
    put_str_always(&mut item, 1, text);
    let mut user_input = Vec::new();
    put_str_always(&mut user_input, 2, text);
    put_bytes(&mut user_input, 3, &item);

    let mut payload = Vec::new();
    put_uint64_always(&mut payload, 1, 14);
    put_uint64_always(&mut payload, 4, 3); // DONE
    put_bytes(&mut payload, 5, &meta);
    put_bytes(&mut payload, 19, &user_input);
    (meta, payload)
}

/// A tool call entry `(call_id, agy_tool_name, args_json)` for `encode_planner_step`.
pub struct EncodedCall<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub args_json: &'a str,
}

/// Encodes `(metadata_blob, step_payload_blob)` for `step_type = 15` (`PLANNER_RESPONSE`).
#[allow(clippy::too_many_arguments)]
pub fn encode_planner_step(
    trajectory_id: &str,
    cascade_id: &str,
    idx: u64,
    turn_id: &str,
    step_hex: &str,
    at_ms: u64,
    text: &str,
    calls: &[EncodedCall<'_>],
) -> (Vec<u8>, Vec<u8>) {
    let mut inner_meta = Vec::new();
    put_timestamp(&mut inner_meta, 1, at_ms);
    put_uint64(&mut inner_meta, 3, 2); // MODEL
    put_timestamp(&mut inner_meta, 6, at_ms);
    put_timestamp(&mut inner_meta, 7, at_ms);
    put_timestamp(&mut inner_meta, 8, at_ms);
    put_str(&mut inner_meta, 12, turn_id);

    let mut meta = inner_meta.clone();
    let step_ref = encode_step_ref(trajectory_id, cascade_id, idx);
    put_bytes(&mut meta, 20, &step_ref);
    put_timestamp(&mut meta, 32, at_ms);
    put_str(&mut meta, 35, step_hex);

    let mut resp = Vec::new();
    if !text.is_empty() {
        put_str(&mut resp, 1, text);
    }
    put_str(&mut resp, 6, step_hex);
    for c in calls {
        let tc = encode_tool_call(c.id, c.name, c.args_json);
        put_bytes(&mut resp, 7, &tc);
    }
    if !text.is_empty() {
        put_str(&mut resp, 8, text);
    }
    put_uint64(&mut resp, 12, 2); // END_TURN

    let mut payload = Vec::new();
    put_uint64_always(&mut payload, 1, 15);
    put_uint64_always(&mut payload, 4, 3); // DONE
    put_bytes(&mut payload, 5, &inner_meta);
    put_bytes(&mut payload, 20, &resp);
    (meta, payload)
}

/// Encodes `(metadata_blob, step_payload_blob)` for `step_type = 132` (`GENERIC` tool result).
#[allow(clippy::too_many_arguments)]
pub fn encode_generic_tool_step(
    trajectory_id: &str,
    cascade_id: &str,
    idx: u64,
    turn_id: &str,
    step_hex: &str,
    at_ms: u64,
    call: &EncodedCall<'_>,
    args_kv: &[(String, String)],
    output: &str,
) -> (Vec<u8>, Vec<u8>) {
    let tc = encode_tool_call(call.id, call.name, call.args_json);
    let mut inner_meta = Vec::new();
    put_timestamp(&mut inner_meta, 1, at_ms);
    put_uint64(&mut inner_meta, 3, 2); // MODEL
    put_bytes(&mut inner_meta, 4, &tc);
    put_timestamp(&mut inner_meta, 6, at_ms);
    put_timestamp(&mut inner_meta, 7, at_ms);
    put_timestamp(&mut inner_meta, 8, at_ms);
    put_str(&mut inner_meta, 12, turn_id);

    let mut meta = inner_meta.clone();
    let step_ref = encode_step_ref(trajectory_id, cascade_id, idx);
    put_bytes(&mut meta, 20, &step_ref);
    put_timestamp(&mut meta, 32, at_ms);
    put_str(&mut meta, 35, step_hex);
    put_uint64(&mut meta, 38, 1);

    let mut generic = Vec::new();
    for (k, v) in args_kv {
        let mut entry = Vec::new();
        put_str_always(&mut entry, 1, k);
        put_str_always(&mut entry, 2, v);
        put_bytes(&mut generic, 1, &entry);
    }
    let mut result_msg = Vec::new();
    put_str_always(&mut result_msg, 1, output);
    put_bytes(&mut generic, 2, &result_msg);

    let mut payload = Vec::new();
    put_uint64_always(&mut payload, 1, 132);
    put_uint64_always(&mut payload, 4, 3); // DONE
    put_bytes(&mut payload, 5, &inner_meta);
    put_bytes(&mut payload, 140, &generic);
    (meta, payload)
}

// --- Wire reader (fallback when transcript.jsonl has not been flushed yet) -----------------------

#[derive(Debug, Clone)]
pub enum WireField<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Fixed64([u8; 8]),
    Fixed32([u8; 4]),
}

impl<'a> WireField<'a> {
    pub fn as_str(&self) -> Option<&'a str> {
        match self {
            WireField::Bytes(b) => std::str::from_utf8(b).ok(),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&'a [u8]> {
        match self {
            WireField::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            WireField::Varint(v) => Some(*v),
            _ => None,
        }
    }
}

pub fn read_varint(buf: &[u8], mut pos: usize) -> Option<(u64, usize)> {
    let mut val = 0u64;
    let mut shift = 0u32;
    loop {
        let b = *buf.get(pos)?;
        pos += 1;
        if shift >= 64 {
            return None;
        }
        val |= u64::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return Some((val, pos));
        }
        shift += 7;
    }
}

pub fn parse_fields(buf: &[u8]) -> Option<Vec<(u32, WireField<'_>)>> {
    let mut pos = 0;
    let mut out = Vec::new();
    while pos < buf.len() {
        let (tag, next) = read_varint(buf, pos)?;
        pos = next;
        let field = u32::try_from(tag >> 3).ok()?;
        if field == 0 {
            return None;
        }
        let wt = (tag & 7) as u8;
        let value = match wt {
            0 => {
                let (v, n) = read_varint(buf, pos)?;
                pos = n;
                WireField::Varint(v)
            }
            1 => {
                let slice = buf.get(pos..pos + 8)?;
                pos += 8;
                let mut arr = [0u8; 8];
                arr.copy_from_slice(slice);
                WireField::Fixed64(arr)
            }
            2 => {
                let (len, n) = read_varint(buf, pos)?;
                pos = n;
                let len = usize::try_from(len).ok()?;
                let slice = buf.get(pos..pos + len)?;
                pos += len;
                WireField::Bytes(slice)
            }
            5 => {
                let slice = buf.get(pos..pos + 4)?;
                pos += 4;
                let mut arr = [0u8; 4];
                arr.copy_from_slice(slice);
                WireField::Fixed32(arr)
            }
            _ => return None,
        };
        out.push((field, value));
    }
    Some(out)
}

pub fn decode_timestamp_ms(buf: &[u8]) -> Option<u64> {
    let fields = parse_fields(buf)?;
    let mut secs = 0u64;
    let mut nanos = 0u64;
    for (f, v) in fields {
        match f {
            1 => secs = v.as_u64()?,
            2 => nanos = v.as_u64()?,
            _ => {}
        }
    }
    Some(secs.saturating_mul(1000).saturating_add(nanos / 1_000_000))
}

#[derive(Debug, Clone, PartialEq)]
pub enum DecodedStep {
    User { at_ms: u64, text: String },
    Planner { at_ms: u64, text: String, calls: Vec<(String, String, String)> },
    ToolResult { at_ms: u64, call_id: Option<String>, output: String },
    Other,
}

/// Decodes a step row (`step_type`, `step_payload`) from `conversations/<id>.db`.
pub fn decode_step(step_type: i64, payload: &[u8]) -> Option<DecodedStep> {
    let top = parse_fields(payload)?;
    let mut at_ms = 0u64;
    let mut meta_call_id = None;
    for (f, v) in &top {
        if *f == 5
            && let Some(meta_bytes) = v.as_bytes()
            && let Some(meta_fields) = parse_fields(meta_bytes)
        {
            for (mf, mv) in meta_fields {
                if mf == 1
                    && let Some(ts_bytes) = mv.as_bytes()
                {
                    at_ms = decode_timestamp_ms(ts_bytes).unwrap_or(0);
                } else if mf == 4
                    && let Some(tc_bytes) = mv.as_bytes()
                    && let Some(tc_fields) = parse_fields(tc_bytes)
                {
                    meta_call_id = tc_fields.into_iter().find_map(|(tf, tv)| (tf == 1).then(|| tv.as_str().map(str::to_string)).flatten());
                }
            }
        }
    }
    match step_type {
        14 => {
            let user_bytes = top.iter().find_map(|(f, v)| (*f == 19).then(|| v.as_bytes()).flatten())?;
            let uf = parse_fields(user_bytes)?;
            let text = uf.into_iter().find_map(|(f, v)| (f == 2).then(|| v.as_str().map(str::to_string)).flatten()).unwrap_or_default();
            Some(DecodedStep::User { at_ms, text })
        }
        15 => {
            let resp_bytes = top.iter().find_map(|(f, v)| (*f == 20).then(|| v.as_bytes()).flatten())?;
            let rf = parse_fields(resp_bytes)?;
            let mut text = String::new();
            let mut calls = Vec::new();
            for (f, v) in rf {
                if f == 1
                    && let Some(s) = v.as_str()
                {
                    text = s.to_string();
                } else if f == 8 && text.is_empty()
                    && let Some(s) = v.as_str()
                {
                    text = s.to_string();
                } else if f == 7
                    && let Some(tc_bytes) = v.as_bytes()
                    && let Some(tcf) = parse_fields(tc_bytes)
                {
                    let (mut id, mut name, mut args) = (String::new(), String::new(), "{}".to_string());
                    for (tf, tv) in tcf {
                        match tf {
                            1 => id = tv.as_str().unwrap_or_default().to_string(),
                            2 => name = tv.as_str().unwrap_or_default().to_string(),
                            3 => args = tv.as_str().unwrap_or("{}").to_string(),
                            _ => {}
                        }
                    }
                    if !name.is_empty() {
                        calls.push((id, name, args));
                    }
                }
            }
            Some(DecodedStep::Planner { at_ms, text, calls })
        }
        132 => {
            let gen_bytes = top.iter().find_map(|(f, v)| (*f == 140).then(|| v.as_bytes()).flatten())?;
            let gf = parse_fields(gen_bytes)?;
            let mut output = String::new();
            for (f, v) in gf {
                if f == 2
                    && let Some(res_bytes) = v.as_bytes()
                    && let Some(rf) = parse_fields(res_bytes)
                {
                    for (rf_num, rv) in rf {
                        if rf_num == 1
                            && let Some(s) = rv.as_str()
                        {
                            output = s.to_string();
                        }
                    }
                }
            }
            Some(DecodedStep::ToolResult { at_ms, call_id: meta_call_id, output })
        }
        _ => {
            // `CORTEX_STEP_TYPE_MCP_TOOL` (`step_type = 38`, `CortexStep` field `47` `CortexStepMcpTool`):
            // `{1: server_name, 2: tool_call {1: id, 2: name, 3: args}, 3: result_string, 7: user_rejected, 8: result_uri}`.
            if let Some(mcp_bytes) = top.iter().find_map(|(f, v)| (*f == 47).then(|| v.as_bytes()).flatten())
                && let Some(mf) = parse_fields(mcp_bytes)
            {
                let mut call_id = meta_call_id;
                let mut result_string = None;
                let mut result_uri = None;
                let mut rejected = false;
                for (f, v) in mf {
                    match f {
                        2 if call_id.is_none() => {
                            if let Some(tc_bytes) = v.as_bytes()
                                && let Some(tcf) = parse_fields(tc_bytes)
                            {
                                call_id = tcf.into_iter().find_map(|(tf, tv)| (tf == 1).then(|| tv.as_str().map(str::to_string)).flatten());
                            }
                        }
                        3 => result_string = v.as_str().map(str::to_string),
                        7 => rejected = v.as_u64().unwrap_or(0) != 0,
                        8 => result_uri = v.as_str().map(str::to_string),
                        _ => {}
                    }
                }
                let output = if let Some(s) = result_string {
                    s
                } else if let Some(uri) = result_uri {
                    let local = uri.strip_prefix("file://").unwrap_or(&uri);
                    std::fs::read_to_string(local).unwrap_or_else(|_| format!("Output stored at {uri}"))
                } else if rejected {
                    "[error] Tool call rejected by user".to_string()
                } else {
                    String::new()
                };
                return Some(DecodedStep::ToolResult { at_ms, call_id, output });
            }
            Some(DecodedStep::Other)
        }
    }
}
