//! Ollama on its own API (IF-1, CON-190): POST /api/chat, streamed as NDJSON.
//!
//! Not its OpenAI-compatible /v1: that cannot set the context, and Ollama 0.33.3 loads a model
//! there with 32768 tokens while the harness counted on more (journal#1532). Here every request
//! sends `options.num_ctx` equal to the window the harness counts with, never more than the
//! model's own. What a model can do, tools and thinking, comes from /api/show, read once.

pub mod held;
pub mod tuning;

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use harness_api::platform::{Net, NetRequest};
use harness_api::*;
use serde_json::{Value, json};

/// Ollama's usual address.
pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:11434";

/// The window a model is run with when its row names none (CON-190): enough for the harness's own
/// request and a conversation, and within what a small GPU holds.
pub const DEFAULT_CONTEXT: u64 = 65_536;

/// What /api/show says of a model.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Facts {
    pub tools: bool,
    pub thinking: bool,
    pub vision: bool,
    /// Its own context length, when known.
    pub context: Option<u64>,
}

impl Facts {
    /// From /api/show's answer.
    pub fn from_show(show: &Value) -> Facts {
        let has = |c: &str| show["capabilities"].as_array().is_some_and(|caps| caps.iter().any(|x| x == c));
        let context = show["model_info"].as_object().and_then(|info| info.iter().find(|(k, _)| k.ends_with(".context_length")).and_then(|(_, v)| v.as_u64()));
        Facts { tools: has("tools"), thinking: has("thinking"), vision: has("vision"), context }
    }
}

/// RAII guard representing an active GPU inference slot; dropping it releases the slot.
pub trait GpuSlotGuard: Send {}

/// Acquires a per-server GPU inference slot (e.g. from `multitool-daemon`'s FIFO queue) before
/// `/api/chat`. Dropping the returned guard releases the slot on completion, error, or early stop.
pub trait GpuSlotAcquirer {
    fn acquire(&self, base_url: &str, model: &str) -> PluginResult<Box<dyn GpuSlotGuard>>;
}

/// Normalizes an Ollama server URL (e.g. from `base_url` or `OLLAMA_HOST`): prepends `http://`
/// when no scheme is present, trims trailing slashes, and strips `/v1` or `/api`.
pub fn normalize_base_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DEFAULT_BASE_URL.to_string();
    }
    let with_scheme = if trimmed.contains("://") { trimmed.to_string() } else { format!("http://{trimmed}") };
    let base = with_scheme.trim_end_matches('/');
    base.strip_suffix("/v1").or_else(|| base.strip_suffix("/api")).unwrap_or(base).to_string()
}

/// Incrementally separates `<think>...</think>` blocks embedded inside `message.content` from
/// answer content, even when tags are split across arbitrary streaming chunks, while passing
/// native Ollama `message.thinking` chunks through untouched.
#[derive(Default)]
pub struct ThinkStreamParser {
    in_think: bool,
    buf: String,
}

impl ThinkStreamParser {
    const OPEN_TAG: &'static str = "<think>";
    const CLOSE_TAG: &'static str = "</think>";

    pub fn feed(&mut self, content_chunk: &str, thinking_chunk: &str) -> (String, String) {
        let mut out_content = String::new();
        let mut out_thinking = String::new();

        if !thinking_chunk.is_empty() {
            out_thinking.push_str(thinking_chunk);
        }

        if !content_chunk.is_empty() {
            self.buf.push_str(content_chunk);
            while !self.buf.is_empty() {
                if !self.in_think {
                    if let Some(idx) = self.buf.find(Self::OPEN_TAG) {
                        if idx > 0 {
                            out_content.push_str(&self.buf[..idx]);
                        }
                        self.buf.drain(..idx + Self::OPEN_TAG.len());
                        self.in_think = true;
                        continue;
                    }
                    let keep = Self::partial_suffix_len(&self.buf, Self::OPEN_TAG);
                    let emit_end = self.buf.len() - keep;
                    if emit_end > 0 {
                        out_content.push_str(&self.buf[..emit_end]);
                        self.buf.drain(..emit_end);
                    }
                    break;
                } else {
                    if let Some(idx) = self.buf.find(Self::CLOSE_TAG) {
                        if idx > 0 {
                            out_thinking.push_str(&self.buf[..idx]);
                        }
                        self.buf.drain(..idx + Self::CLOSE_TAG.len());
                        self.in_think = false;
                        continue;
                    }
                    let keep = Self::partial_suffix_len(&self.buf, Self::CLOSE_TAG);
                    let emit_end = self.buf.len() - keep;
                    if emit_end > 0 {
                        out_thinking.push_str(&self.buf[..emit_end]);
                        self.buf.drain(..emit_end);
                    }
                    break;
                }
            }
        }

        (out_content, out_thinking)
    }

    pub fn flush(&mut self) -> (String, String) {
        if self.buf.is_empty() {
            return (String::new(), String::new());
        }
        let rem = std::mem::take(&mut self.buf);
        if self.in_think { (String::new(), rem) } else { (rem, String::new()) }
    }

    fn partial_suffix_len(text: &str, tag: &str) -> usize {
        let max_len = text.len().min(tag.len() - 1);
        for len in (1..=max_len).rev() {
            if text.ends_with(&tag[..len]) {
                return len;
            }
        }
        0
    }
}

/// Hook invoked before local Ollama turns to ensure optimal server environment variables.
pub type TuningHook = Rc<dyn Fn(&str, &tuning::OllamaTuningConfig) -> tuning::TuneOutcome>;

pub struct Ollama {
    name: String,
    net: Rc<dyn Net>,
    base_url: String,
    /// Configured context window ceiling when explicitly set in settings; None uses model's own.
    context_window: Option<u64>,
    /// How long Ollama keeps the model after a request: -1 while a session holds it, unless the row
    /// gives its own, which leaves the timing to Ollama (CON-190 point 11, journal#1686).
    keep_alive: Value,
    /// No keep_alive of the row's own: the harness holds what this provider uses, and unloads a
    /// model when the last session holding it ends.
    holding: bool,
    /// The models this provider, one session's, holds.
    holds: RefCell<BTreeSet<String>>,
    /// Where its key comes from, if any: Ollama Cloud or a server behind a proxy wants one as
    /// `Authorization: Bearer` (CON-190 point 12). A local server needs none.
    auth: Option<Rc<dyn harness_api::Auth>>,
    /// Optional GPU FIFO queue acquirer (daemon-backed or in-process).
    slot_acquirer: Option<Rc<dyn GpuSlotAcquirer>>,
    /// Optional override for Ollama's `think` parameter (`[providers.ollama] think = false | true`).
    think_override: Option<bool>,
    /// Automatic local Ollama quantization & env tuning config (CON-190 amended, journal#3023).
    tuning: tuning::OllamaTuningConfig,
    /// Optional tuning hook invoked once before local `/api/show` + `/api/chat`.
    tuner: Option<TuningHook>,
    /// The server is not on this machine (CON-190 point 12).
    remote: bool,
    facts: RefCell<HashMap<String, Facts>>,
}

impl Ollama {
    /// Settings: `base_url` (or `OLLAMA_HOST`, or Ollama's usual one), `context_window` (65536), `keep_alive` (-1).
    pub fn new(name: &str, net: Rc<dyn Net>, settings: &Value) -> Self {
        let configured = settings["base_url"].as_str().map(str::trim).filter(|s| !s.is_empty());
        let env_host = configured.is_none().then(|| std::env::var("OLLAMA_HOST").ok()).flatten();
        let raw_base = configured.or(env_host.as_deref()).unwrap_or(DEFAULT_BASE_URL);
        let base = normalize_base_url(raw_base);
        let remote = !is_local(&base);
        let own_keep_alive = settings.get("keep_alive").filter(|v| !v.is_null()).cloned();
        let tuning = tuning::OllamaTuningConfig::from_settings(settings);
        let tuner: Option<TuningHook> = if cfg!(test) {
            None
        } else {
            Some(Rc::new(tuning::ensure_local_ollama_tuned))
        };
        Ollama {
            name: name.to_string(),
            net,
            base_url: base,
            context_window: settings["context_window"].as_u64(),
            // A server not on this machine may be shared: the harness neither holds nor unloads
            // there, and sends no keep_alive of its own (the owner's choice, journal#2326).
            keep_alive: own_keep_alive.clone().unwrap_or(if remote { Value::Null } else { json!(-1) }),
            holding: own_keep_alive.is_none() && !remote,
            holds: RefCell::new(BTreeSet::new()),
            auth: None,
            slot_acquirer: None,
            think_override: settings.get("think").and_then(Value::as_bool),
            tuning,
            tuner,
            remote,
            facts: RefCell::new(HashMap::new()),
        }
    }

    /// Overrides the automatic local Ollama tuning hook (used by tests).
    pub fn with_tuner(mut self, tuner: TuningHook) -> Self {
        self.tuner = Some(tuner);
        self
    }

    /// Its key from `auth` (OLLAMA_API_KEY, or the configuration's), sent with every request.
    pub fn with_auth(mut self, auth: Rc<dyn harness_api::Auth>) -> Self {
        self.auth = Some(auth);
        self
    }

    /// Attaches a per-server GPU FIFO queue acquirer (daemon-hosted or local fallback).
    pub fn with_slot_acquirer(mut self, acquirer: Rc<dyn GpuSlotAcquirer>) -> Self {
        self.slot_acquirer = Some(acquirer);
        self
    }

    /// The normalized base URL this provider talks to.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn not_running(&self, why: &str) -> PluginError {
        if self.remote {
            return PluginError::new(format!("Ollama at {} is not reachable: {why}", self.base_url));
        }
        PluginError::new(format!("Ollama is not running at {}: start it with `ollama serve`, or `systemctl start ollama` ({why})", self.base_url))
    }

    fn refused(&self, model: &str, status: u16, body: &str) -> PluginError {
        let said = serde_json::from_str::<Value>(body).ok().and_then(|v| v["error"].as_str().map(str::to_string)).unwrap_or_else(|| body.trim().to_string());
        if status == 401 || status == 403 {
            return PluginError::new(format!("Ollama at {} wants a key, or this one is wrong ({status}): Settings > Provider, k on the Server line, or OLLAMA_API_KEY", self.base_url));
        }
        if said.contains("not found") {
            return PluginError::new(format!("the model {model} is not pulled here: `ollama pull {model}`"));
        }
        PluginError::new(format!("{} answered {status}: {said}", self.name))
    }

    async fn post(&self, path: &str, body: &Value) -> PluginResult<harness_api::platform::NetResponse> {
        const MAX_ATTEMPTS: usize = 3;
        let url = format!("{}{path}", self.base_url);
        let mut headers = vec![("content-type".to_string(), "application/json".to_string())];
        if let Some(auth) = &self.auth
            && let Ok(key) = auth.credentials(&self.name).await
            && !key.expose().is_empty()
        {
            headers.push(("authorization".to_string(), format!("Bearer {}", key.expose())));
        }
        let payload = body.to_string().into_bytes();
        let mut last_err = None;
        for attempt in 0..MAX_ATTEMPTS {
            let request = NetRequest {
                method: "POST".into(),
                url: url.clone(),
                headers: headers.clone(),
                body: Some(payload.clone()),
            };
            match self.net.send(request).await {
                Ok(resp) => return Ok(resp),
                Err(e) if e.0 == TOOL_STOPPED => return Err(e),
                Err(e) => {
                    let retryable = attempt + 1 < MAX_ATTEMPTS
                        && is_transient_connect_error(&e.0)
                        && !harness_api::platform::stopping::asked();
                    if retryable {
                        #[cfg(not(test))]
                        std::thread::sleep(std::time::Duration::from_millis(250 * (attempt as u64 + 1)));
                        last_err = Some(e);
                        continue;
                    }
                    return Err(self.not_running(&e.0));
                }
            }
        }
        Err(self.not_running(&last_err.map_or_else(|| "connect failed".to_string(), |e| e.0)))
    }

    async fn read_all(response: &mut harness_api::platform::NetResponse) -> String {
        let mut text = Vec::new();
        while let Ok(Some(chunk)) = response.body.next().await {
            text.extend(chunk);
            if text.len() > 4 * 1024 * 1024 {
                break;
            }
        }
        String::from_utf8_lossy(&text).into_owned()
    }

    /// What `model` can do, from /api/show, asked once.
    async fn facts(&self, model: &str) -> PluginResult<Facts> {
        if let Some(known) = self.facts.borrow().get(model) {
            return Ok(known.clone());
        }
        let mut response = self.post("/api/show", &json!({"model": model})).await?;
        let body = Self::read_all(&mut response).await;
        if response.status != 200 {
            return Err(self.refused(model, response.status, &body));
        }
        let facts = Facts::from_show(&serde_json::from_str(&body).unwrap_or(Value::Null));
        self.facts.borrow_mut().insert(model.to_string(), facts.clone());
        Ok(facts)
    }

    /// The window a turn runs with: the model's own context_length when no explicit ceiling is
    /// configured, otherwise capped to the configured `context_window` and never above the model's own.
    pub fn num_ctx(&self, facts: &Facts) -> u64 {
        match (self.context_window, facts.context) {
            (Some(w), Some(own)) => own.min(w),
            (Some(w), None) => w,
            (None, Some(own)) => own,
            (None, None) => DEFAULT_CONTEXT,
        }
    }

    /// The /api/chat request for a turn.
    pub fn body(&self, request: &ModelRequest, facts: &Facts) -> Value {
        let mut body = json!({
            "model": request.model,
            "stream": true,
            "messages": messages(request, facts.vision),
            "options": {"num_ctx": self.num_ctx(facts), "num_predict": request.max_tokens},
        });
        // Tools only to a model that can use them; any other talks only (CON-190).
        if facts.tools && !request.tools.is_empty() {
            body["tools"] = request.tools.iter().map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.schema}})).collect();
        }
        if self.think_override.unwrap_or(facts.thinking) {
            body["think"] = json!(true);
        } else if self.think_override == Some(false) {
            body["think"] = json!(false);
        }
        if !self.keep_alive.is_null() {
            body["keep_alive"] = self.keep_alive.clone();
        }
        body
    }
}

/// Whether a transport-level error before receiving an HTTP response is likely transient
/// (e.g. macOS 15+ Sequoia first-connect `No route to host (os error 65)` / Wi-Fi LAN wake,
/// ARP resolution, or a stale pooled socket reset).
fn is_transient_connect_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("no route to host")
        || lower.contains("network is unreachable")
        || lower.contains("host is unreachable")
        || lower.contains("ehostunreach")
        || lower.contains("enetunreach")
        || lower.contains("os error 65")
        || lower.contains("os error 113")
        || lower.contains("connection reset")
        || lower.contains("broken pipe")
        || lower.contains("unexpected eof")
        || lower.contains("timeout: connect")
        || lower.contains("timed out")
}

/// Whether a server's address is this machine: a loopback host, or localhost.
pub fn is_local(base_url: &str) -> bool {
    let rest = base_url.split_once("://").map_or(base_url, |(_, r)| r);
    let authority = rest.split('/').next().unwrap_or_default();
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => authority.rsplit_once(':').map_or(authority, |(h, _)| h),
    };
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Extracts a base64 image payload from an opaque content block when present.
fn extract_opaque_image_base64(block: &Value) -> Option<String> {
    let ty = block["type"].as_str().or_else(|| block["kind"].as_str()).unwrap_or_default();
    if ty == "image" {
        if let Some(data) = block["source"]["data"].as_str().filter(|s| !s.is_empty()) {
            return Some(data.to_string());
        }
        if let Some(data) = block["data"].as_str().filter(|s| !s.is_empty()) {
            return Some(data.to_string());
        }
    }
    if ty == "image_url"
        && let Some(url) = block["image_url"]["url"].as_str().or_else(|| block["url"].as_str())
        && let Some((_, b64)) = url.split_once(";base64,")
        && !b64.is_empty()
    {
        return Some(b64.to_string());
    }
    None
}

/// Our history as Ollama's chat messages: a user message of tool results becomes one `tool`
/// message each, with the call's id and its tool's name; a call's arguments go as an object.
/// When `allow_vision` is true, opaque base64 image blocks on user messages are forwarded in `images`.
fn messages(request: &ModelRequest, allow_vision: bool) -> Vec<Value> {
    let mut names: HashMap<&str, &str> = HashMap::new();
    let mut out = Vec::new();
    if let Some(system) = &request.system {
        out.push(json!({"role": "system", "content": system}));
    }
    for m in &request.messages {
        match m.role {
            Role::User => {
                let mut text = String::new();
                let mut images: Vec<String> = Vec::new();
                for c in &m.content {
                    match c {
                        Content::Text { text: t } => {
                            if !text.is_empty() {
                                text.push_str("\n\n");
                            }
                            text.push_str(t);
                        }
                        Content::ToolResult { id, output, .. } => {
                            out.push(json!({"role": "tool", "tool_call_id": id, "tool_name": names.get(id.as_str()).copied().unwrap_or_default(), "content": output}));
                        }
                        Content::Opaque { block } if allow_vision => {
                            if let Some(b64) = extract_opaque_image_base64(block) {
                                images.push(b64);
                            }
                        }
                        _ => {}
                    }
                }
                if !text.is_empty() || !images.is_empty() {
                    let mut entry = json!({"role": "user", "content": text});
                    if !images.is_empty() {
                        entry["images"] = json!(images);
                    }
                    out.push(entry);
                }
            }
            Role::Assistant => {
                let mut text = String::new();
                let mut calls = Vec::new();
                for c in &m.content {
                    match c {
                        Content::Text { text: t } => text.push_str(t),
                        Content::ToolUse { id, name, input } => {
                            names.insert(id, name);
                            calls.push(json!({"id": id, "function": {"name": name, "arguments": input}}));
                        }
                        _ => {}
                    }
                }
                let mut message = json!({"role": "assistant", "content": text});
                if !calls.is_empty() {
                    message["tool_calls"] = json!(calls);
                }
                out.push(message);
            }
        }
    }
    out
}

/// Reads the NDJSON stream of a turn.
#[derive(Default)]
struct Reader {
    pending: Vec<u8>,
    think_parser: ThinkStreamParser,
    usage: Usage,
    done: Option<String>,
    calls: usize,
    error: Option<String>,
}

impl Reader {
    /// One chunk of bytes; false when the user stopped.
    fn feed(&mut self, chunk: &[u8], sink: &mut dyn FnMut(ModelEvent) -> bool) -> bool {
        self.pending.extend_from_slice(chunk);
        while let Some(at) = self.pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=at).collect();
            if !self.line(&String::from_utf8_lossy(&line), sink) {
                return false;
            }
        }
        true
    }

    fn line(&mut self, line: &str, sink: &mut dyn FnMut(ModelEvent) -> bool) -> bool {
        let Ok(e) = serde_json::from_str::<Value>(line.trim()) else { return true };
        if let Some(error) = e["error"].as_str() {
            self.error = Some(error.to_string());
            return true;
        }
        let message = &e["message"];
        let raw_thinking = message["thinking"].as_str().unwrap_or_default();
        let raw_content = message["content"].as_str().unwrap_or_default();
        let (content, thinking) = self.think_parser.feed(raw_content, raw_thinking);
        if !thinking.is_empty() && !sink(ModelEvent::Thinking(thinking)) {
            return false;
        }
        if !content.is_empty() && !sink(ModelEvent::Text(content)) {
            return false;
        }
        for call in message["tool_calls"].as_array().into_iter().flatten() {
            self.calls += 1;
            let function = &call["function"];
            // Arguments come as an object; a string of JSON is taken too.
            let input = match &function["arguments"] {
                Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({"_invalid_json": s})),
                Value::Null => json!({}),
                other => other.clone(),
            };
            let id = call["id"].as_str().filter(|i| !i.is_empty()).map_or_else(|| format!("ollama_call_{}", self.calls), str::to_string);
            if !sink(ModelEvent::ToolCall(ToolCall { id, name: function["name"].as_str().unwrap_or_default().to_string(), input })) {
                return false;
            }
        }
        if e["done"] == true {
            let count = |k: &str| e[k].as_u64().unwrap_or(0);
            self.usage.cache_read = count("prompt_eval_cached_count");
            self.usage.input = count("prompt_eval_count").saturating_sub(self.usage.cache_read);
            self.usage.output = count("eval_count");
            self.done = Some(e["done_reason"].as_str().unwrap_or("stop").to_string());
        }
        true
    }

    fn finish(mut self, sink: &mut dyn FnMut(ModelEvent) -> bool) -> Result<TurnEnd, String> {
        if !self.pending.is_empty() {
            let rest = String::from_utf8_lossy(&std::mem::take(&mut self.pending)).into_owned();
            self.line(&rest, sink);
        }
        let (rem_content, rem_thinking) = self.think_parser.flush();
        if !rem_thinking.is_empty() {
            let _ = sink(ModelEvent::Thinking(rem_thinking));
        }
        if !rem_content.is_empty() {
            let _ = sink(ModelEvent::Text(rem_content));
        }
        if let Some(error) = self.error {
            return Err(error);
        }
        let stop = match self.done.as_deref() {
            None => return Err("the stream ended before the turn did".to_string()),
            Some(_) if self.calls > 0 => StopReason::ToolUse,
            Some("length") => StopReason::MaxTokens,
            Some("stop") => StopReason::EndTurn,
            Some(other) => StopReason::Other(other.to_string()),
        };
        Ok(TurnEnd { stop, usage: self.usage, cost_micro_usd: Some(0) })
    }
}

impl Provider for Ollama {
    fn name(&self) -> &str {
        &self.name
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo { id: "configured".into(), context_window: self.context_window.unwrap_or(DEFAULT_CONTEXT), supports_tools: true }]
    }

    fn turn<'a>(&'a self, request: &'a ModelRequest, sink: &'a mut dyn FnMut(ModelEvent) -> bool) -> BoxFuture<'a, PluginResult<TurnEnd>> {
        Box::pin(async move {
            // Ensure local Ollama has optimal quantization & env vars (idempotent, non-blocking).
            if !self.remote
                && self.tuning.auto_tune
                && let Some(tuner) = &self.tuner
            {
                let _ = tuner(&self.base_url, &self.tuning);
            }
            let facts = self.facts(&request.model).await?;
            // From its first request on a model, this session holds it loaded (CON-190 point 11).
            if self.holding && self.holds.borrow_mut().insert(request.model.clone()) {
                held::acquire(&self.base_url, &request.model);
            }
            // Acquire a GPU slot from the daemon (or local fallback) if configured; dropping `_slot`
            // releases it on completion, error, or early Stopped return.
            let _slot = match &self.slot_acquirer {
                Some(acquirer) => Some(acquirer.acquire(&self.base_url, &request.model)?),
                None => None,
            };
            let mut response = self.post("/api/chat", &self.body(request, &facts)).await?;
            if response.status != 200 {
                let body = Self::read_all(&mut response).await;
                return Err(self.refused(&request.model, response.status, &body));
            }
            let mut reader = Reader::default();
            while let Some(chunk) = response.body.next().await? {
                if !reader.feed(&chunk, sink) {
                    // Dropping the response closes the stream, and Ollama stops generating.
                    return Ok(TurnEnd { stop: StopReason::Stopped, usage: reader.usage, cost_micro_usd: Some(0) });
                }
            }
            reader.finish(sink).map_err(|e| if e.contains("not found") { self.refused(&request.model, 404, &json!({"error": e}).to_string()) } else { PluginError::new(format!("{}: {e}", self.name)) })
        })
    }
}

/// The session that used this provider has ended: what it held is let go, and a model no other
/// session holds is unloaded now (CON-190 point 11).
impl Drop for Ollama {
    fn drop(&mut self) {
        for model in std::mem::take(&mut *self.holds.borrow_mut()) {
            if held::release(&self.base_url, &model) {
                held::unload(self.net.as_ref(), &self.base_url, &model);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::platform::{NetBody, NetResponse};
    use std::cell::Cell;

    /// The lines Ollama 0.33.3 streamed for gemma4:e2b with think and a tool (journal#1532).
    const RECORDED: &[&str] = &[
        r#"{"model":"gemma4:e2b","created_at":"t","message":{"role":"assistant","content":"","thinking":"The user wants"},"done":false}"#,
        r#"{"model":"gemma4:e2b","created_at":"t","message":{"role":"assistant","content":"","thinking":" the weather."},"done":false}"#,
        r#"{"model":"gemma4:e2b","created_at":"t","message":{"role":"assistant","content":"","tool_calls":[{"id":"call_51v5wxmk","function":{"index":0,"name":"get_weather","arguments":{"city":"Paris"}}}]},"done":false}"#,
        r#"{"model":"gemma4:e2b","created_at":"t","done":true,"done_reason":"stop","total_duration":12268620976,"load_duration":8883143834,"prompt_eval_count":68,"prompt_eval_cached_count":8,"prompt_eval_duration":218553000,"eval_count":163,"eval_duration":3159381000}"#,
    ];

    struct Chunks(Vec<Vec<u8>>);
    impl NetBody for Chunks {
        fn next(&mut self) -> BoxFuture<'_, PluginResult<Option<Vec<u8>>>> {
            let next = if self.0.is_empty() { None } else { Some(self.0.remove(0)) };
            Box::pin(std::future::ready(Ok(next)))
        }
    }

    /// A Net that answers /api/show and /api/chat as told, and keeps the bodies it was sent.
    struct Fake {
        show: (u16, String),
        chat: (u16, Vec<Vec<u8>>),
        refuse: bool,
        sent: RefCell<Vec<(String, Value)>>,
        shows: Cell<u32>,
        /// Each request's Authorization header, or None.
        bearers: RefCell<Vec<Option<String>>>,
    }
    impl Fake {
        fn new(show: Value, chat: Vec<Vec<u8>>) -> Rc<Fake> {
            Rc::new(Fake { show: (200, show.to_string()), chat: (200, chat), refuse: false, sent: RefCell::new(Vec::new()), shows: Cell::new(0), bearers: RefCell::new(Vec::new()) })
        }
    }
    impl Net for Fake {
        fn send(&self, request: NetRequest) -> BoxFuture<'_, PluginResult<NetResponse>> {
            if self.refuse {
                return Box::pin(std::future::ready(Err(PluginError::new("request to 127.0.0.1:11434: io: Connection refused"))));
            }
            let body: Value = serde_json::from_slice(request.body.as_deref().unwrap_or_default()).unwrap_or(Value::Null);
            self.bearers.borrow_mut().push(request.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("authorization")).map(|(_, v)| v.clone()));
            self.sent.borrow_mut().push((request.url.clone(), body));
            let (status, chunks) = if request.url.ends_with("/api/show") {
                self.shows.set(self.shows.get() + 1);
                (self.show.0, vec![self.show.1.clone().into_bytes()])
            } else {
                (self.chat.0, self.chat.1.clone())
            };
            Box::pin(std::future::ready(Ok(NetResponse { status, body: Box::new(Chunks(chunks)) })))
        }
    }

    fn show(caps: &[&str], context: u64) -> Value {
        json!({"capabilities": caps, "model_info": {"general.architecture": "gemma4", "gemma4.context_length": context}})
    }

    fn request() -> ModelRequest {
        ModelRequest {
            model: "gemma4:e2b".into(),
            system: Some("be brief".into()),
            messages: vec![
                Message::user("weather in Paris?"),
                Message { role: Role::Assistant, content: vec![Content::Text { text: "Asking.".into() }, Content::ToolUse { id: "c1".into(), name: "get_weather".into(), input: json!({"city": "Paris"}) }] },
                Message { role: Role::User, content: vec![Content::ToolResult { id: "c1".into(), output: "18 C".into(), is_error: false }] },
            ],
            tools: vec![ToolSpec { name: "get_weather".into(), description: "weather".into(), schema: json!({"type": "object"}) }],
            max_tokens: 1000,
        }
    }

    fn lines(ls: &[&str]) -> Vec<Vec<u8>> {
        // Split across chunks the way a socket may: mid-line.
        let all: String = ls.iter().map(|l| format!("{l}\n")).collect();
        let bytes = all.into_bytes();
        bytes.chunks(37).map(<[u8]>::to_vec).collect()
    }

    fn run(p: &Ollama, r: &ModelRequest, stop_after: Option<usize>) -> (Vec<ModelEvent>, PluginResult<TurnEnd>) {
        let mut out = Vec::new();
        let mut sink = |m: ModelEvent| {
            out.push(m);
            stop_after.is_none_or(|n| out.len() < n)
        };
        let end = pollster::block_on(p.turn(r, &mut sink));
        (out, end)
    }

    #[test]
    fn a_recorded_turn_is_read_into_thinking_a_call_and_usage() {
        let net = Fake::new(show(&["completion", "tools", "thinking"], 131_072), lines(RECORDED));
        let p = Ollama::new("ollama", net.clone(), &json!({}));
        let (out, end) = run(&p, &request(), None);
        assert_eq!(out, vec![
            ModelEvent::Thinking("The user wants".into()),
            ModelEvent::Thinking(" the weather.".into()),
            ModelEvent::ToolCall(ToolCall { id: "call_51v5wxmk".into(), name: "get_weather".into(), input: json!({"city": "Paris"}) }),
        ]);
        let end = end.unwrap();
        assert_eq!(end.stop, StopReason::ToolUse);
        assert_eq!((end.usage.input, end.usage.cache_read, end.usage.output), (60, 8, 163), "the cached part is taken out of the input");
        assert_eq!(end.cost_micro_usd, Some(0));
    }

    /// The hold count is the process's: tests that read it, or clear it all, take turns.
    static HOLDS: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn holds_turn() -> std::sync::MutexGuard<'static, ()> {
        HOLDS.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What a fake server was asked to unload: the /api/chat requests with no messages.
    fn unloads(net: &Fake) -> Vec<Value> {
        net.sent.borrow().iter().filter(|(u, b)| u.ends_with("/api/chat") && b["messages"] == json!([])).map(|(_, b)| b.clone()).collect()
    }

    /// CON-190 point 11 (journal#1686): a model is held by the sessions that used it, and unloaded
    /// when the last of them ends, not before; another server's count is its own.
    #[test]
    fn a_model_is_unloaded_when_the_last_session_using_it_ends() {
        let _turn = holds_turn();
        let url = "http://127.0.0.1:19001";
        let provider = |net: &Rc<Fake>| Ollama::new("ollama", net.clone(), &json!({"base_url": url}));
        let (net1, net2) = (Fake::new(show(&["completion"], 131_072), lines(RECORDED)), Fake::new(show(&["completion"], 131_072), lines(RECORDED)));
        let (one, two) = (provider(&net1), provider(&net2));
        run(&one, &request(), None).1.unwrap();
        run(&one, &request(), None).1.unwrap();
        run(&two, &request(), None).1.unwrap();
        assert_eq!(held::count(url, "gemma4:e2b"), 2, "one hold per session, however many requests");
        let other = Fake::new(show(&["completion"], 131_072), lines(RECORDED));
        let elsewhere = Ollama::new("ollama", other.clone(), &json!({"base_url": "http://127.0.0.1:19002"}));
        run(&elsewhere, &request(), None).1.unwrap();
        drop(one);
        assert!(unloads(&net1).is_empty(), "another session still holds it");
        assert_eq!(held::count(url, "gemma4:e2b"), 1);
        drop(two);
        assert_eq!(unloads(&net2), vec![json!({"model": "gemma4:e2b", "messages": [], "keep_alive": 0})], "the last one unloads it");
        assert_eq!(held::count(url, "gemma4:e2b"), 0);
        assert_eq!(held::count("http://127.0.0.1:19002", "gemma4:e2b"), 1, "another server counts apart");
        drop(elsewhere);
        assert_eq!(unloads(&other).len(), 1);
    }

    /// A session that sent nothing holds nothing; a row with its own keep_alive leaves the timing
    /// to Ollama and is never unloaded by the harness.
    #[test]
    fn nothing_is_held_without_a_request_or_with_the_rows_own_keep_alive() {
        let _turn = holds_turn();
        let idle_net = Fake::new(show(&["completion"], 131_072), lines(RECORDED));
        drop(Ollama::new("ollama", idle_net.clone(), &json!({"base_url": "http://127.0.0.1:19003"})));
        assert!(idle_net.sent.borrow().is_empty());
        let own = Fake::new(show(&["completion"], 131_072), lines(RECORDED));
        let timed = Ollama::new("ollama", own.clone(), &json!({"base_url": "http://127.0.0.1:19004", "keep_alive": "30m"}));
        run(&timed, &request(), None).1.unwrap();
        assert_eq!(held::count("http://127.0.0.1:19004", "gemma4:e2b"), 0);
        drop(timed);
        assert!(unloads(&own).is_empty());
    }

    /// A daemon that died left its holds in the ledger: the next one unloads them as it starts,
    /// keeps its own there, and unloads what it still holds when it stops.
    #[test]
    fn the_ledger_carries_holds_past_a_daemon_that_died() {
        let _turn = holds_turn();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ollama-held.json");
        std::fs::write(&path, json!([{"base_url": "http://127.0.0.1:19005", "model": "qwen:27b"}]).to_string()).unwrap();
        let net = Fake::new(show(&["completion"], 131_072), lines(RECORDED));
        let left = held::take_leftovers(&path, net.as_ref());
        assert_eq!(left, vec![("http://127.0.0.1:19005".to_string(), "qwen:27b".to_string())]);
        assert_eq!(unloads(&net), vec![json!({"model": "qwen:27b", "messages": [], "keep_alive": 0})]);
        let mine = Ollama::new("ollama", net.clone(), &json!({"base_url": "http://127.0.0.1:19006"}));
        run(&mine, &request(), None).1.unwrap();
        let ledger: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(ledger.as_array().unwrap().contains(&json!({"base_url": "http://127.0.0.1:19006", "model": "gemma4:e2b"})), "{ledger}");
        // The daemon stops with the session's thread not unwound: release_all unloads it.
        std::mem::forget(mine);
        held::release_all(net.as_ref());
        assert!(unloads(&net).iter().any(|b| b["model"] == "gemma4:e2b"));
        let ledger: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(!ledger.as_array().unwrap().iter().any(|e| e["base_url"] == "http://127.0.0.1:19006"), "{ledger}");
    }

    /// CON-190 point 11 (journal#1679): with no keep_alive of the row's own, the model stays loaded
    /// (-1), instead of Ollama's 5 idle minutes; a row's own value goes as it is.
    #[test]
    fn the_model_stays_loaded_unless_the_row_says_otherwise() {
        let _turn = holds_turn();
        let sent_keep_alive = |settings: Value| {
            let net = Fake::new(show(&["completion"], 131_072), lines(RECORDED));
            run(&Ollama::new("ollama", net.clone(), &settings), &request(), None).1.unwrap();
            let sent = net.sent.borrow();
            sent.iter().find(|(u, _)| u.ends_with("/api/chat")).unwrap().1["keep_alive"].clone()
        };
        assert_eq!(sent_keep_alive(json!({})), json!(-1), "kept until Ollama stops");
        assert_eq!(sent_keep_alive(json!({"keep_alive": null})), json!(-1));
        assert_eq!(sent_keep_alive(json!({"keep_alive": "30m"})), json!("30m"));
        assert_eq!(sent_keep_alive(json!({"keep_alive": 0})), json!(0), "0 unloads at once");
    }

    #[test]
    fn the_request_holds_the_window_tools_think_and_tool_results() {
        let net = Fake::new(show(&["completion", "tools", "thinking"], 131_072), lines(RECORDED));
        let p = Ollama::new("ollama", net.clone(), &json!({"context_window": 65_536, "keep_alive": "10m"}));
        run(&p, &request(), None).1.unwrap();
        let sent = net.sent.borrow();
        let (url, body) = sent.iter().find(|(u, _)| u.ends_with("/api/chat")).unwrap();
        assert_eq!(url, "http://127.0.0.1:11434/api/chat");
        assert_eq!(body["options"]["num_ctx"], 65_536);
        assert_eq!(body["options"]["num_predict"], 1000);
        assert_eq!(body["think"], true);
        assert_eq!(body["keep_alive"], "10m");
        assert_eq!(body["stream"], true);
        assert_eq!(body["tools"][0]["function"]["name"], "get_weather");
        let m = body["messages"].as_array().unwrap();
        assert_eq!(m[0], json!({"role": "system", "content": "be brief"}));
        assert_eq!(m[2]["tool_calls"][0], json!({"id": "c1", "function": {"name": "get_weather", "arguments": {"city": "Paris"}}}), "arguments go as an object");
        assert_eq!(m[3], json!({"role": "tool", "tool_call_id": "c1", "tool_name": "get_weather", "content": "18 C"}));
        // /api/show is asked once per model.
        drop(sent);
        run(&p, &request(), None).1.unwrap();
        assert_eq!(net.shows.get(), 1);
    }

    #[test]
    fn the_window_is_capped_by_the_model_and_its_capabilities_decide() {
        // A model of 8k with no tools and no thinking: talk only, at 8k.
        let net = Fake::new(show(&["completion"], 8192), lines(&[r#"{"message":{"content":"hi"},"done":false}"#, r#"{"done":true,"done_reason":"stop","prompt_eval_count":5,"eval_count":1}"#]));
        let p = Ollama::new("ollama", net.clone(), &json!({"base_url": "http://127.0.0.1:11434/v1/"}));
        let (out, end) = run(&p, &request(), None);
        assert_eq!(out, vec![ModelEvent::Text("hi".into())]);
        assert_eq!(end.unwrap().stop, StopReason::EndTurn);
        let sent = net.sent.borrow();
        let (url, body) = sent.iter().find(|(u, _)| u.ends_with("/api/chat")).unwrap();
        assert_eq!(url, "http://127.0.0.1:11434/api/chat", "a /v1 address reaches the same server");
        assert_eq!(body["options"]["num_ctx"], 8192, "never more than the model's own");
        assert!(body.get("tools").is_none() && body.get("think").is_none(), "{body}");
    }

    #[test]
    fn a_call_with_no_id_gets_one_and_string_arguments_are_read() {
        let net = Fake::new(show(&["tools"], 4096), lines(&[r#"{"message":{"tool_calls":[{"function":{"name":"read","arguments":"{\"path\":\"a\"}"}}]},"done":false}"#, r#"{"done":true,"done_reason":"stop"}"#]));
        let p = Ollama::new("ollama", net, &json!({}));
        let (out, _) = run(&p, &request(), None);
        assert_eq!(out, vec![ModelEvent::ToolCall(ToolCall { id: "ollama_call_1".into(), name: "read".into(), input: json!({"path": "a"}) })]);
    }

    #[test]
    fn a_stop_ends_the_turn_at_once() {
        let net = Fake::new(show(&["thinking"], 4096), lines(RECORDED));
        let p = Ollama::new("ollama", net, &json!({}));
        let (out, end) = run(&p, &request(), Some(1));
        assert_eq!(out.len(), 1);
        assert_eq!(end.unwrap().stop, StopReason::Stopped);
    }

    #[test]
    fn failures_say_what_to_do() {
        // Nothing listening.
        let net = Rc::new(Fake { show: (200, String::new()), chat: (200, vec![]), refuse: true, sent: RefCell::new(Vec::new()), shows: Cell::new(0), bearers: RefCell::new(Vec::new()) });
        let p = Ollama::new("ollama", net, &json!({}));
        let e = run(&p, &request(), None).1.unwrap_err().0;
        assert!(e.starts_with("Ollama is not running at http://127.0.0.1:11434: start it with `ollama serve`"), "{e}");
        // A model not pulled: /api/show says 404 not found.
        let net = Rc::new(Fake { show: (404, r#"{"error":"model 'gemma9:1b' not found"}"#.into()), chat: (200, vec![]), refuse: false, sent: RefCell::new(Vec::new()), shows: Cell::new(0), bearers: RefCell::new(Vec::new()) });
        let p = Ollama::new("ollama", net, &json!({}));
        let mut r = request();
        r.model = "gemma9:1b".into();
        let e = run(&p, &r, None).1.unwrap_err().0;
        assert_eq!(e, "the model gemma9:1b is not pulled here: `ollama pull gemma9:1b`");
        // An error in the stream.
        let net = Fake::new(show(&[], 4096), lines(&[r#"{"error":"out of memory"}"#]));
        let p = Ollama::new("ollama", net, &json!({}));
        let e = run(&p, &request(), None).1.unwrap_err().0;
        assert_eq!(e, "ollama: out of memory");
        // A stream cut short.
        let net = Fake::new(show(&[], 4096), lines(&[r#"{"message":{"content":"par"},"done":false}"#]));
        let p = Ollama::new("ollama", net, &json!({}));
        assert!(run(&p, &request(), None).1.unwrap_err().0.contains("ended before the turn did"));
    }

    /// A key from Auth, as OLLAMA_API_KEY or the configuration gives it.
    struct Key(&'static str);
    impl harness_api::Auth for Key {
        fn credentials(&self, _provider: &str) -> BoxFuture<'_, PluginResult<Secret>> {
            Box::pin(std::future::ready(Ok(Secret::new(self.0.to_string()))))
        }
    }

    /// CON-190 point 12: with a key every request carries Bearer; without one, none.
    #[test]
    fn a_key_goes_as_bearer_on_every_request() {
        let _g = holds_turn();
        let chat = lines(&[r#"{"message":{"role":"assistant","content":"hi"},"done":false}"#, r#"{"message":{"role":"assistant","content":""},"done":true,"prompt_eval_count":5,"eval_count":1}"#]);
        let net = Fake::new(show(&[], 4096), chat.clone());
        let p = Ollama::new("ollama", net.clone(), &json!({"base_url": "https://ollama.com/api"})).with_auth(Rc::new(Key("sk-test")));
        let (_, end) = run(&p, &request(), None);
        assert!(end.is_ok(), "{end:?}");
        let sent = net.sent.borrow();
        assert_eq!(sent.iter().map(|(u, _)| u.as_str()).collect::<Vec<_>>(), ["https://ollama.com/api/show", "https://ollama.com/api/chat"], "the /api of the docs is the same server");
        assert_eq!(*net.bearers.borrow(), vec![Some("Bearer sk-test".to_string()); 2]);
        drop(sent);
        let plain = Fake::new(show(&[], 4096), chat);
        let none = Ollama::new("ollama", plain.clone(), &json!({"base_url": "http://127.0.0.1:19010"})).with_auth(Rc::new(Key("")));
        let _ = run(&none, &request(), None);
        assert!(plain.bearers.borrow().iter().all(Option::is_none), "an empty key sends no header");
    }

    /// CON-190 point 12 and the owner's choice journal#2326: a server not on this machine is
    /// neither held nor unloaded, and gets no keep_alive of the harness's; a local one is as before.
    #[test]
    fn a_remote_server_is_not_held_and_gets_no_keep_alive() {
        let _g = holds_turn();
        let chat = lines(&[r#"{"message":{"role":"assistant","content":""},"done":true,"prompt_eval_count":5,"eval_count":1}"#]);
        let net = Fake::new(show(&[], 4096), chat);
        let remote = Ollama::new("ollama", net.clone(), &json!({"base_url": "http://10.1.2.3:11434"}));
        let _ = run(&remote, &request(), None);
        let chat_body = net.sent.borrow().iter().find(|(u, _)| u.ends_with("/api/chat")).unwrap().1.clone();
        assert!(chat_body.get("keep_alive").is_none(), "{chat_body}");
        assert_eq!(held::count("http://10.1.2.3:11434", "gemma4:e2b"), 0);
        drop(remote);
        assert!(unloads(&net).is_empty(), "nothing unloaded on a remote server");
        // Its own keep_alive is still sent.
        let own = Fake::new(show(&[], 4096), lines(&[r#"{"message":{"role":"assistant","content":""},"done":true}"#]));
        let timed = Ollama::new("ollama", own.clone(), &json!({"base_url": "http://10.1.2.3:11434", "keep_alive": "30m"}));
        let _ = run(&timed, &request(), None);
        assert_eq!(own.sent.borrow().iter().find(|(u, _)| u.ends_with("/api/chat")).unwrap().1["keep_alive"], json!("30m"));
        // Which hosts are this machine.
        for local in ["http://127.0.0.1:11434", "http://localhost:11434", "http://[::1]:11434", "http://127.0.1.1"] {
            assert!(is_local(local), "{local}");
        }
        for far in ["http://10.1.2.3:11434", "https://ollama.com", "http://ollama.lan:11434", "http://[2001:db8::1]:11434"] {
            assert!(!is_local(far), "{far}");
        }
    }

    /// CON-190 point 12: errors name the address; a remote one is not told to run ollama serve,
    /// and a 401 says the key is missing or wrong.
    #[test]
    fn a_remote_servers_errors_name_it() {
        let net = Rc::new(Fake { show: (200, String::new()), chat: (200, vec![]), refuse: true, sent: RefCell::new(Vec::new()), shows: Cell::new(0), bearers: RefCell::new(Vec::new()) });
        let p = Ollama::new("ollama", net, &json!({"base_url": "http://10.1.2.3:11434"}));
        let e = run(&p, &request(), None).1.unwrap_err().0;
        assert!(e.starts_with("Ollama at http://10.1.2.3:11434 is not reachable:") && !e.contains("ollama serve"), "{e}");
        let denied = Rc::new(Fake { show: (401, r#"{"error":"unauthorized"}"#.into()), chat: (200, vec![]), refuse: false, sent: RefCell::new(Vec::new()), shows: Cell::new(0), bearers: RefCell::new(Vec::new()) });
        let p = Ollama::new("ollama", denied, &json!({"base_url": "https://ollama.com"}));
        let e = run(&p, &request(), None).1.unwrap_err().0;
        assert!(e.contains("wants a key, or this one is wrong (401)") && e.contains("OLLAMA_API_KEY"), "{e}");
    }

    #[test]
    fn think_stream_parser_splits_embedded_tags_across_chunks_and_preserves_native_thinking() {
        let chat = lines(&[
            r#"{"message":{"role":"assistant","content":"<thi","thinking":"native-"},"done":false}"#,
            r#"{"message":{"role":"assistant","content":"nk>step 1 ","thinking":"thought"},"done":false}"#,
            r#"{"message":{"role":"assistant","content":"step 2</th"},"done":false}"#,
            r#"{"message":{"role":"assistant","content":"ink>Final answer."},"done":false}"#,
            r#"{"message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","prompt_eval_count":10,"eval_count":5}"#,
        ]);
        let net = Fake::new(show(&["completion", "thinking"], 8192), chat);
        let p = Ollama::new("ollama", net, &json!({}));
        let (out, end) = run(&p, &request(), None);
        assert!(end.is_ok(), "{end:?}");
        let thinking: String = out.iter().filter_map(|e| match e { ModelEvent::Thinking(t) => Some(t.as_str()), _ => None }).collect();
        let text: String = out.iter().filter_map(|e| match e { ModelEvent::Text(t) => Some(t.as_str()), _ => None }).collect();
        assert_eq!(thinking, "native-thoughtstep 1 step 2");
        assert_eq!(text, "Final answer.");
    }

    #[test]
    fn vision_models_forward_opaque_base64_images_and_non_vision_omits_them() {
        let mut r = request();
        r.messages.push(Message {
            role: Role::User,
            content: vec![
                Content::Text { text: "What is in this screenshot?".into() },
                Content::Opaque { block: json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="}}) },
                Content::Opaque { block: json!({"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,/9j/4AAQ"}}) },
            ],
        });
        let chat = lines(&[r#"{"message":{"content":"A chart."},"done":false}"#, r#"{"done":true,"done_reason":"stop"}"#]);
        let net_v = Fake::new(show(&["completion", "vision"], 8192), chat.clone());
        let p_v = Ollama::new("ollama", net_v.clone(), &json!({}));
        run(&p_v, &r, None).1.unwrap();
        let body_v = net_v.sent.borrow().iter().find(|(u, _)| u.ends_with("/api/chat")).unwrap().1.clone();
        let last_v = body_v["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(last_v["images"], json!(["iVBORw0KGgo=", "/9j/4AAQ"]));

        let net_nv = Fake::new(show(&["completion"], 8192), chat);
        let p_nv = Ollama::new("ollama", net_nv.clone(), &json!({}));
        run(&p_nv, &r, None).1.unwrap();
        let body_nv = net_nv.sent.borrow().iter().find(|(u, _)| u.ends_with("/api/chat")).unwrap().1.clone();
        let last_nv = body_nv["messages"].as_array().unwrap().last().unwrap();
        assert!(last_nv.get("images").is_none(), "non-vision model must not receive images: {last_nv}");
    }

    #[test]
    fn normalize_base_url_handles_scheme_v1_and_api_suffixes() {
        assert_eq!(normalize_base_url("192.168.0.106:11434"), "http://192.168.0.106:11434");
        assert_eq!(normalize_base_url("http://127.0.0.1:11434/v1/"), "http://127.0.0.1:11434");
        assert_eq!(normalize_base_url("https://ollama.com/api/"), "https://ollama.com");
        assert_eq!(normalize_base_url("   "), DEFAULT_BASE_URL);
    }

    #[test]
    fn slot_acquirer_releases_on_success_error_and_early_stop() {
        use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

        struct Guard(Arc<AtomicUsize>);
        impl GpuSlotGuard for Guard {}
        impl Drop for Guard {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        struct Tracker {
            active: Arc<AtomicUsize>,
            acquires: Arc<AtomicUsize>,
        }
        impl GpuSlotAcquirer for Tracker {
            fn acquire(&self, _base_url: &str, _model: &str) -> PluginResult<Box<dyn GpuSlotGuard>> {
                self.acquires.fetch_add(1, Ordering::SeqCst);
                self.active.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(Guard(self.active.clone())))
            }
        }

        let active = Arc::new(AtomicUsize::new(0));
        let acquires = Arc::new(AtomicUsize::new(0));
        let tracker = Rc::new(Tracker { active: active.clone(), acquires: acquires.clone() });

        // 1. Success
        let net_ok = Fake::new(show(&["thinking"], 8192), lines(RECORDED));
        let p_ok = Ollama::new("ollama", net_ok, &json!({})).with_slot_acquirer(tracker.clone());
        run(&p_ok, &request(), None).1.unwrap();
        assert_eq!(active.load(Ordering::SeqCst), 0);

        // 2. Early stop
        let net_stop = Fake::new(show(&["thinking"], 8192), lines(RECORDED));
        let p_stop = Ollama::new("ollama", net_stop, &json!({})).with_slot_acquirer(tracker.clone());
        assert_eq!(run(&p_stop, &request(), Some(1)).1.unwrap().stop, StopReason::Stopped);
        assert_eq!(active.load(Ordering::SeqCst), 0);

        // 3. HTTP error
        let net_err = Rc::new(Fake { show: (200, show(&[], 8192).to_string()), chat: (500, vec![b"boom".to_vec()]), refuse: false, sent: RefCell::new(Vec::new()), shows: Cell::new(0), bearers: RefCell::new(Vec::new()) });
        let p_err = Ollama::new("ollama", net_err, &json!({})).with_slot_acquirer(tracker);
        assert!(run(&p_err, &request(), None).1.is_err());
        assert_eq!(active.load(Ordering::SeqCst), 0);
        assert_eq!(acquires.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn think_override_false_disables_thinking_even_for_thinking_models() {
        let net = Fake::new(show(&["completion", "tools", "thinking"], 65_536), lines(RECORDED));
        let p = Ollama::new("ollama", net.clone(), &json!({"think": false}));
        run(&p, &request(), None).1.unwrap();
        let body = net.sent.borrow().iter().find(|(u, _)| u.ends_with("/api/chat")).unwrap().1.clone();
        assert_eq!(body["think"], json!(false), "{body}");
    }

    #[test]
    fn remote_ollama_retries_transient_no_route_to_host_and_succeeds() {
        struct FlakyNet {
            inner: Rc<Fake>,
            fail_first_error: String,
            failures_left: Cell<u32>,
            attempts: Cell<u32>,
        }
        impl Net for FlakyNet {
            fn send(&self, request: NetRequest) -> BoxFuture<'_, PluginResult<NetResponse>> {
                self.attempts.set(self.attempts.get() + 1);
                if self.failures_left.get() > 0 {
                    self.failures_left.set(self.failures_left.get() - 1);
                    return Box::pin(std::future::ready(Err(PluginError::new(self.fail_first_error.clone()))));
                }
                self.inner.send(request)
            }
        }

        let inner = Fake::new(show(&["completion", "tools", "thinking"], 131_072), lines(RECORDED));
        let flaky = Rc::new(FlakyNet {
            inner: inner.clone(),
            fail_first_error: "request to 192.168.0.102:11435: io: No route to host (os error 65)".into(),
            failures_left: Cell::new(1),
            attempts: Cell::new(0),
        });
        let p = Ollama::new("ollama", flaky.clone(), &json!({"base_url": "http://192.168.0.102:11435"}));
        let (out, end) = run(&p, &request(), None);
        assert!(end.is_ok(), "first transient EHOSTUNREACH must be retried transparently: {end:?}");
        assert!(!out.is_empty());
        // 1 failed /api/show + 1 succeeded /api/show + 1 succeeded /api/chat = 3 attempts.
        assert_eq!(flaky.attempts.get(), 3);
    }

    #[test]
    fn non_transient_connection_refused_fails_without_retry() {
        struct CountingRefuse {
            attempts: Cell<u32>,
        }
        impl Net for CountingRefuse {
            fn send(&self, _request: NetRequest) -> BoxFuture<'_, PluginResult<NetResponse>> {
                self.attempts.set(self.attempts.get() + 1);
                Box::pin(std::future::ready(Err(PluginError::new("request to 127.0.0.1:11434: io: Connection refused"))))
            }
        }

        let net = Rc::new(CountingRefuse { attempts: Cell::new(0) });
        let p = Ollama::new("ollama", net.clone(), &json!({}));
        let err = run(&p, &request(), None).1.unwrap_err().0;
        assert!(err.contains("Connection refused"), "{err}");
        assert_eq!(net.attempts.get(), 1, "Connection refused must not be retried");
    }
}
