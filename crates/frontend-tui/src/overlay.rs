//! Modal windows over a session: the permission prompt (permission-*: a tool call waiting for
//! the user, IF-5) and the settings window (settings-overlay-*). Drawn after everything else;
//! while one is open it takes the keys. The dark mockups' terminal forms are followed in both
//! themes: `( )` radios, `[x]` boxes, `[ value ▾ ]` fields, framed buttons.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};

use crate::input::{Key, Outcome};
use crate::model::{AGY_PROVIDER, AuthPage, ChatsPage, CODEX_PROVIDER, DELEGATE_PROVIDER, InboundKind, MemoryPage, ModelChoice, OPENCODE_PROVIDER, PLAN_PROVIDER, PROTOCOL_HOOK_EVENTS, PROTOCOL_HOOK_SCOPES, PolicyPage, ProfilesMode, ProfilesPage, ProtocolDraft, ProtocolsMode, ProtocolsPage, Toast};
use crate::model::{
    Item, Overlay, PermissionView, ProviderOption, Role, SettingsPane, SettingsView, Tone, ToolBody, ToolCall, ToolIcon, ToolState, Workspace, Outgoing, CallbacksPage, StandardRow, CustomRow, ConditionRow, ProjectCallbackRow,
};
use crate::theme::Theme;
use crate::view::{Drawn, Hit, Target};

const CHOICES: [&str; 3] = ["Allow once", "Always allow", "Deny"];
const MODELS: [&str; 3] = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"];
const AGY_MODELS: [(&str, &str, u64); 20] = [
    ("gemini-4-neon-high", "Gemini 4 Neon (High)", 1_048_576),
    ("gemini-4-neon-xhigh", "Gemini 4 Neon (XHigh)", 1_048_576),
    ("gemini-4-neon-medium", "Gemini 4 Neon (Medium)", 1_048_576),
    ("gemini-4-neon-low", "Gemini 4 Neon (Low)", 1_048_576),
    ("gemini-4-carbon-medium", "Gemini 4 Carbon (Medium)", 1_048_576),
    ("gemini-4-carbon-high", "Gemini 4 Carbon (High)", 1_048_576),
    ("gemini-4-carbon-low", "Gemini 4 Carbon (Low)", 1_048_576),
    ("gemini-4-hydrogen-high", "Gemini 4 Hydrogen (High)", 1_048_576),
    ("gemini-4-hydrogen-xhigh", "Gemini 4 Hydrogen (XHigh)", 1_048_576),
    ("gemini-4-hydrogen-medium", "Gemini 4 Hydrogen (Medium)", 1_048_576),
    ("gemini-4-hydrogen-low", "Gemini 4 Hydrogen (Low)", 1_048_576),
    ("gemini-pro-orchestrator-neon", "Orchestrator (Neon)", 1_048_576),
    ("gemini-pro-orchestrator", "Orchestrator (Carbon)", 1_048_576),
    ("gemini-pro-orchestrator-argon", "Orchestrator (Argon)", 1_048_576),
    ("claude-opus-5-5-low", "Claude Opus 5.5 (Low)", 1_000_000),
    ("claude-opus-5-5-medium", "Claude Opus 5.5 (Medium)", 1_000_000),
    ("claude-opus-5-5-high", "Claude Opus 5.5 (High)", 1_000_000),
    ("claude-sonnet-5-5-low", "Claude Sonnet 5.5 (Low)", 1_000_000),
    ("claude-sonnet-5-5-medium", "Claude Sonnet 5.5 (Medium)", 1_000_000),
    ("claude-sonnet-5-5-high", "Claude Sonnet 5.5 (High)", 1_000_000),
];
const OPENCODE_FREE_MODELS: [(&str, &str, u64); 11] = [
    ("opencode/big-pickle", "Big Pickle (Free)", 200_000),
    ("opencode/mimo-v2.6-flash-free", "MiMo v2.6 Flash (Free)", 200_000),
    ("opencode/deepseek-v4.1-flash-free", "DeepSeek v4.1 Flash (Free)", 200_000),
    ("opencode/iceman-free", "Iceman (Free)", 200_000),
    ("opencode/nemotron-3.5-super-vl-free", "Nemotron 3.5 Super VL (Free)", 200_000),
    ("opencode/jev-1.13-free", "Jev 1.13 (Free)", 200_000),
    ("opencode/nemotron-3.5-lightning-free", "Nemotron 3.5 Lightning (Free)", 200_000),
    ("opencode/hy4-flash-free", "HY4 Flash (Free)", 200_000),
    ("opencode/subq-savant-1.4-free", "SubQ Savant 1.4 (Free)", 200_000),
    ("opencode/muse-ember-1.1-free", "Muse Ember 1.1 (Free)", 200_000),
    ("opencode/flint-v1.1-free", "Flint 1.1 (Free)", 200_000),
];
const OPENCODE_INSTALL_HINT: &str = "install opencode: curl -fsSL https://opencode.ai/install | bash";
const OPENCODE_PRIVACY_NOTE: &str = "Note: some OpenCode Zen free models retain and train on prompt data during their free period.";
const TIMEOUTS: [u32; 4] = [30, 60, 120, 300];

pub fn sample_permission() -> PermissionView {
    PermissionView {
        tool: "shell".into(),
        summary: "An agent wants to execute a shell command on your machine.".into(),
        command: "cargo test -p harness-router".into(),
        workdir: "~/work/harness-multitool".into(),
        scope: "current workspace · local shell".into(),
        policy: "approval required · shell:execute".into(),
        choice: 0,
        tab: None,
        call_id: String::new(),
        locked: false,
    }
}

/// Opens the settings window, however it is asked for (the button, Ctrl+, or /settings), and asks
/// for what stands per conversation: the active tab's project callbacks (CON-183, journal#1380).
pub fn open_settings(w: &mut Workspace) {
    w.overlay = Some(Overlay::Settings(settings_for(w)));
    if w.live {
        w.outbox.push(Outgoing::ProjectCallbacks { tab: w.tabs[w.active].id });
    }
}

/// The settings window, opening on what the active session's status line says.
pub fn settings_for(w: &Workspace) -> SettingsView {
    let mut s = sample_settings();
    if let Some(page) = &w.callbacks {
        s.callbacks = page.clone();
    }
    if let Some(page) = &w.telegram {
        s.telegram = page.clone();
    }
    if let Some(page) = &w.voice {
        s.voice = page.clone();
    }
    if let Some(page) = &w.memory {
        s.memory = page.clone();
    }
    if let Some(page) = &w.tools {
        s.tools = page.clone();
    }
    if let Some(page) = &w.journal_issues {
        s.journal = page.clone();
    }
    if let Some(page) = &w.games {
        s.games = page.clone();
    }
    if let Some(page) = &w.pipelines {
        s.pipelines = page.clone();
    }
    if let Some(page) = &w.behaviour {
        s.behaviour = page.clone();
    }
    if let Some(page) = &w.protocols_page {
        s.protocols = page.clone();
    }
    if let Some(page) = &w.policy {
        s.policy = page.clone();
    }
    // Settings > Team only where the daemon has members and this window may change them (CON-225).
    if let Some(page) = &w.team {
        s.team = page.clone();
        let at = s.sections.iter().position(|n| n == PROFILES_SECTION).map_or(s.sections.len(), |i| i + 1);
        s.sections.insert(at, TEAM_SECTION.to_string());
    }
    if let Some(page) = &w.chats {
        s.chats = page.clone();
    }
    if let Some(page) = &w.profiles {
        s.profiles = page.clone();
    }
    if let Some(page) = &w.auth {
        s.auth = page.clone();
    }
    if s.auth.delegate {
        let at = s.providers.len();
        s.providers.insert(at, ProviderOption { name: DELEGATE_PROVIDER.into(), description: "runs your signed-in Claude Code as an agent".into(), local_build: false, disabled: None });
    }
    // Codex CLI, in every build, when it is on this machine (journal#913).
    // At the end: the rows above keep their places.
    if s.auth.codex_signed.is_some() {
        let at = s.providers.len();
        s.providers.insert(at, ProviderOption { name: CODEX_PROVIDER.into(), description: "runs your signed-in Codex CLI as an agent".into(), local_build: false, disabled: None });
    }
    if s.auth.agy_signed.is_some() {
        let at = s.providers.len();
        s.providers.insert(at, ProviderOption { name: AGY_PROVIDER.into(), description: "runs your signed-in Antigravity CLI (agy) as an agent".into(), local_build: false, disabled: None });
    }
    if let Some(installed) = s.auth.opencode_installed {
        let at = s.providers.len();
        s.providers.insert(
            at,
            ProviderOption {
                name: OPENCODE_PROVIDER.into(),
                description: "runs OpenCode CLI (opencode acp) with free Zen & signed-in models".into(),
                local_build: false,
                disabled: (!installed).then(|| OPENCODE_INSTALL_HINT.into()),
            },
        );
    }
    // Yesterday's outcome is not news; an address still waiting to be opened is.
    if !s.auth.pending {
        s.auth.message.clear();
    }
    for (key, value) in &w.view().status.fields {
        match key.as_str() {
            "MODEL" => s.model = value.clone(),
            "ADAPTER" => {
                let name = match crate::live::adapter_of(value) {
                    "anthropic" | "anthropic-api" => "Anthropic API",
                    "openai" | "openai-compatible" => "OpenAI-compatible",
                    "local" => "Local",
                    "ollama" => "Ollama",
                    "chatgpt" => PLAN_PROVIDER,
                    "claude-code" => DELEGATE_PROVIDER,
                    other => other,
                };
                if let Some(i) = s.providers.iter().position(|p| p.name == name) {
                    s.provider = i;
                }
            }
            _ => {}
        }
    }
    s.saved = (s.provider, s.model.clone());
    s.context = chosen_context(&s);
    s.saved_context = s.context;
    let delegate_flags = if on_opencode(&s) {
        s.auth.opencode_row
    } else if on_agy(&s) {
        s.auth.agy_row
    } else if on_delegate(&s) {
        s.auth.delegate_row
    } else {
        (false, s.auth.own_loop_skip)
    };
    (s.delegate_own, s.delegate_skip) = delegate_flags;
    s.saved_delegate = delegate_flags;
    s.prompt_load = s.auth.prompt_load;
    s.saved_prompt_load = s.prompt_load;
    s.hooks_off = s.auth.hooks_off.clone();
    s.saved_hooks_off = s.hooks_off.clone();
    s
}

/// What the context window can be set to; none is the model's own.
const CONTEXT_WINDOWS: [Option<u64>; 10] = [None, Some(32_000), Some(64_000), Some(128_000), Some(200_000), Some(272_000), Some(400_000), Some(500_000), Some(1_000_000), Some(2_000_000)];

fn context_label(window: Option<u64>) -> String {
    match window {
        None => "Auto".to_string(),
        Some(tokens) if tokens >= 1_000_000 => format!("{}M", tokens / 1_000_000),
        Some(tokens) => format!("{}k", tokens / 1000),
    }
}

/// What was saved for the provider row chosen.
fn chosen_context(s: &SettingsView) -> Option<u64> {
    let id = match s.providers[s.provider].name.as_str() {
        "Anthropic API" => "anthropic",
        "OpenAI-compatible" => "openai",
        "Local" => "local",
        "Ollama" => "ollama",
        PLAN_PROVIDER => "chatgpt",
        DELEGATE_PROVIDER => "claude-code",
        other => other,
    };
    s.auth.contexts.iter().find(|(row, _)| row == id).map(|(_, tokens)| *tokens)
}

pub fn sample_settings() -> SettingsView {
    let p = |name: &str, description: &str, local_build: bool| ProviderOption { name: name.into(), description: description.into(), local_build, disabled: None };
    SettingsView {
        sections: ["Provider", "Tools", "Policy", "Memory", "Router", "Frontend", "Callbacks", "Telegram", VOICE_SECTION, PROFILES_SECTION, "Theme", BEHAVIOUR_SECTION, PROTOCOLS_SECTION, JOURNAL_SECTION, CHATS_SECTION, GAMES_SECTION, PIPELINES_SECTION].iter().map(|s| s.to_string()).collect(),
        section: 0,
        focus: SettingsPane::Sections,
        providers: vec![
            p("Anthropic API", "Claude, official API", false),
            p("OpenAI-compatible", "OpenAI, Azure, Groq, OpenRouter, ...", false),
            p("Ollama", "local models, on Ollama's own API", false),
            p("Local", "vLLM, LM Studio, other OpenAI-compatible servers", false),
            p(PLAN_PROVIDER, "your ChatGPT plan, through gpt-subscription", false),
        ],
        provider: 0,
        cursor: 0,
        model: MODELS[0].into(),
        timeout_s: 60,
        fallback: true,
        callbacks: CallbacksPage::default(),
        telegram: Default::default(),
        voice: Default::default(),
        memory: MemoryPage { map_max_nodes: 200, search_max_linked: 100, ..Default::default() },
        tools: crate::model::ToolsPage::default(),
        policy: PolicyPage::default(),
        journal: Default::default(),
        games: crate::model::GamesPage { texas_holdem: true, ..Default::default() },
        pipelines: crate::model::PipelinesPage { keep_days: 30, ..Default::default() },
        team: Default::default(),
        behaviour: Default::default(),
        protocols: ProtocolsPage::default(),
        chats: Default::default(),
        profiles: ProfilesPage::default(),
        auth: AuthPage::default(),
        editing_model: false,
        model_menu: None,
        saved: (0, MODELS[0].into()),
        run_on: false,
        context: None,
        context_menu: None,
        saved_context: None,
        delegate_own: true,
        delegate_skip: false,
        saved_delegate: (true, false),
        prompt_load: harness_api::PromptLoad::default(),
        prompt_load_menu: None,
        saved_prompt_load: harness_api::PromptLoad::default(),
        hooks_off: Vec::new(),
        saved_hooks_off: Vec::new(),
    }
}

/// The harness's own message, as a toast.
pub fn system_toast(text: &str) -> Toast {
    Toast { kind: InboundKind::System, from: "settings".into(), text: text.into() }
}

/// The design sample of the Auth tab.
pub fn sample_auth() -> AuthPage {
    AuthPage {
        keys: vec![("Anthropic API".into(), "not set".into()), ("OpenAI-compatible".into(), "from OPENAI_API_KEY".into()), ("Ollama".into(), "none needed".into()), ("Local".into(), "none needed".into())],
        plan_status: "Signed in as you@example.com".into(),
        signed_in: true,
        models: vec![ModelChoice { id: "gpt-5.5".into(), detail: "in your plan · 272k context".into(), context: Some(272_000) }, ModelChoice { id: "gpt-5.5-mini".into(), detail: "in your plan · 128k context".into(), context: Some(128_000) }],
        ..Default::default()
    }
}

/// The harness's own callback types, each with the implementations this build has.
pub fn standard_rows() -> Vec<StandardRow> {
    let row = |name: &str, description: &str, concept| StandardRow {
        name: name.into(),
        description: description.into(),
        implementations: vec!["built-in".into(), "off".into()],
        chosen: 0,
        concept,
    };
    vec![
        row("notification", "into the agent's input", false),
        row("journal", "writes a journal entry", false),
        row("flowstate_update", "moves a flowchart instance", false),
        row("skill", "starts a skill run", true),
    ]
}

/// The design sample of the Callbacks tab.
pub fn sample_callbacks() -> CallbacksPage {
    let mut standard = standard_rows();
    standard[0].implementations.insert(1, "acme-notifier (local build)".into());
    standard[0].chosen = 1;
    standard[2].implementations.insert(1, "acme-flowstate (local build)".into());
    let custom = |name: &str, implementation: &str, on| CustomRow { name: name.into(), implementation: implementation.into(), on };
    let condition = |name: &str, listens_to: &str, rule: &str, policy: &str, on| ConditionRow { name: name.into(), listens_to: listens_to.into(), rule: rule.into(), policy: policy.into(), on };
    CallbacksPage {
        standard,
        custom: vec![custom("deploy_done", "acme-deploy", true), custom("nightly_report", "acme-reports", false)],
        conditions: vec![
            condition("pipeline keeps failing", "iteration_failed", "3 signals, 60 s quiet", ".harness/policies/pipeline.md", true),
            condition("tests are flaky", "test_failed", "5 in 10 min", ".harness/policies/flaky-tests.md", false),
        ],
        daemon: "running on 127.0.0.1:42849".into(),
        cursor: 0,
        open: None,
        project: vec![
            ProjectCallbackRow { name: "deploy-done".into(), description: "tells the agent a deploy ended".into(), types: vec!["deploy_done".into(), "deploy_failed".into()], standing: "approved".into(), subscribed: "yes".into(), problem: None, handler: "/work/acme/.harness/callbacks/deploy-done/target/release/deploy-done".into() },
            ProjectCallbackRow { name: "nightly".into(), description: String::new(), types: vec!["nightly".into()], standing: "changed".into(), subscribed: "no".into(), problem: None, handler: "/work/acme/.harness/callbacks/nightly/target/release/nightly".into() },
            ProjectCallbackRow { name: "notify".into(), description: String::new(), types: vec!["notify".into()], standing: "unapproved".into(), subscribed: "no".into(), problem: Some(project_callbacks_script_note()), handler: "/work/acme/.harness/callbacks/notify/run.sh".into() },
        ],
        project_status: String::new(),
        project_url: "http://127.0.0.1:42849/callback/<token>".into(),
    }
}

fn project_callbacks_script_note() -> String {
    "a handler is a compiled Rust program (CON-183), not a script: build it with multitool callback build".into()
}

/// The Callbacks tab (settings-callbacks-*): one list under three headings, rows at one cursor.
const VOICE_SECTION: &str = "Speech to text";
/// The engines one can choose, as (id, what the row says).
const VOICE_ENGINES: [(Option<&str>, &str); 3] = [(None, "Off"), (Some("whisper"), "Whisper"), (Some("parakeet"), "Parakeet")];
const LEVEL_CELLS: usize = 24;
const VOICE_DEVICE_ROW: usize = 2;
const VOICE_DOWNLOAD_ROW: usize = 3;
const VOICE_TEST_ROW: usize = 4;

fn voice_engine_label(p: &crate::model::VoicePage) -> &'static str {
    VOICE_ENGINES.iter().find(|(id, _)| *id == p.engine.as_deref()).map_or("Off", |(_, label)| label)
}

/// Speech to text: the engine, its model, the download, and a test from the microphone.
fn voice_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color, out: &mut Drawn) {
    use crate::model::VoiceTest;
    let p = &s.voice;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    let chosen = p.chosen();
    let model = match (&p.engine, chosen) {
        (None, _) => "none, with no engine".to_string(),
        (_, Some(m)) => format!("{}, {}, {} ▾", m.name, m.size, if m.there { "installed" } else { "not installed" }),
        _ => "▾".to_string(),
    };
    let download = match (&p.downloading, chosen) {
        (Some(how_far), _) => format!("Downloading {how_far}"),
        (None, Some(m)) if m.there && p.runtime_size.is_none() => "Downloaded".to_string(),
        (None, Some(m)) => {
            let runtime = p.runtime_size.as_ref().map_or(String::new(), |size| format!(", and the runtime, {size}"));
            format!("{}{runtime}", if m.there { "The model is here" } else { m.size.as_str() })
        }
        (None, None) => "Choose an engine first".to_string(),
    };
    let meter = |level: f32| {
        let lit = ((level.clamp(0.0, 1.0) * LEVEL_CELLS as f32).round() as usize).min(LEVEL_CELLS);
        ("█".repeat(lit), "░".repeat(LEVEL_CELLS - lit))
    };
    let (test_label, test_spans): (&str, Vec<Span>) = match &p.test {
        VoiceTest::Listening { level, seconds } => {
            let (on, off) = meter(*level);
            ("[ Stop ]", vec![Span::styled(on, Style::default().fg(t.success)), Span::styled(off, muted), Span::styled(format!(" {seconds} s"), muted)])
        }
        VoiceTest::Hearing => ("[ Test ]", vec![Span::styled("Turning it into words…", muted)]),
        _ => ("[ Test ]", vec![Span::styled("Say something, then Enter again", muted)]),
    };
    let device = p.device.as_ref().map_or_else(|| p.default_device.as_ref().map_or("Default".to_string(), |name| format!("Default, {name}")), |d| d.name.clone());
    let rows: [(&str, Vec<Span>); 5] = [
        ("Engine", vec![Span::styled(format!("{} ▾", voice_engine_label(p)), strong)]),
        ("Model", vec![Span::styled(model, strong)]),
        ("Input device", vec![Span::styled(format!("{device} ▾"), strong)]),
        ("", vec![Span::styled("[ Download ] ", strong), Span::styled(download, muted)]),
        ("", std::iter::once(Span::styled(format!("{test_label} "), strong)).chain(test_spans).collect()),
    ];
    for (i, (label, value)) in rows.into_iter().enumerate() {
        let row_bg = if focus && p.cursor == i { t.surface_raised } else { bg };
        let mut spans = vec![Span::styled(format!(" {label:<16}"), muted)];
        spans.extend(value);
        text(f, r.x, r.y + 1 + i as u16, r.width, spans, row_bg);
        out.hits.push(Hit { rect: Rect::new(r.x, r.y + 1 + i as u16, r.width, 1), target: Target::VoiceRow(i) });
    }
    text(f, r.x, r.y + 7, r.width, vec![Span::styled(format!(" {}", p.status), muted)], bg);
    if let VoiceTest::Heard(words) = &p.test {
        // The words, in a window of their own.
        let chars: Vec<char> = words.chars().collect();
        let wrapped = crate::widgets::text_rows(words, r.width.saturating_sub(3)).into_iter().map(|(from, count)| chars[from..from + count].iter().collect::<String>());
        let lines: Vec<String> = if words.is_empty() { vec!["No words heard.".to_string()] } else { wrapped.collect() };
        let height = (lines.len() as u16 + 2).min(r.height.saturating_sub(9).max(3));
        let inner = modal(f, Rect::new(r.x + 1, r.y + 9, r.width.saturating_sub(2), height), t.accent_line, t.surface);
        for (row, line) in lines.iter().enumerate().take(inner.height as usize) {
            text(f, inner.x, inner.y + row as u16, inner.width, vec![Span::styled(format!(" {line}"), strong)], t.surface);
        }
    } else {
        let notes = ["Voice notes from Telegram are transcribed here: nothing leaves", "this machine. A bigger model hears better and takes longer.", "Ctrl+S saves."];
        for (i, note) in notes.iter().enumerate() {
            text(f, r.x, r.y + 9 + i as u16, r.width, vec![Span::styled(format!(" {note}"), muted)], bg);
        }
    }
    if let Some(at) = p.menu {
        let choices = voice_choices(p);
        let height = choices.len() as u16 + 2;
        let inner = modal(f, Rect::new(r.x + 17, r.y + 2 + p.cursor as u16, r.width.saturating_sub(18), height), t.accent_line, t.surface);
        for (row, (label, detail, installed, current)) in choices.iter().enumerate() {
            let under = row == at;
            let spans = vec![
                Span::styled(if *current { " ● " } else { "   " }, Style::default().fg(t.success)),
                Span::styled(format!("{label:<14}"), Style::default().fg(t.text).add_modifier(if under { Modifier::BOLD } else { Modifier::empty() })),
                Span::styled(format!("{detail:<8}"), muted),
                Span::styled(installed.clone(), if installed.starts_with('✓') { Style::default().fg(t.success) } else { muted }),
            ];
            text(f, inner.x, inner.y + row as u16, inner.width, spans, if under { t.surface_raised } else { t.surface });
            out.hits.push(Hit { rect: Rect::new(inner.x, inner.y + row as u16, inner.width, 1), target: Target::VoiceChoice(row) });
        }
    }
}

/// What the open dropdown lists: a label, a detail, what of it is installed, whether it is the
/// current one.
fn voice_choices(p: &crate::model::VoicePage) -> Vec<(String, String, String, bool)> {
    if p.cursor == 0 {
        return VOICE_ENGINES
            .iter()
            .map(|(id, label)| {
                let installed = p.models.iter().filter(|m| m.there && Some(m.engine.as_str()) == *id).count();
                let says = match (id, installed) {
                    (None, _) => String::new(),
                    (_, 0) => "not installed".to_string(),
                    (_, 1) => "✓ 1 model installed".to_string(),
                    (_, n) => format!("✓ {n} models installed"),
                };
                (label.to_string(), String::new(), says, *id == p.engine.as_deref())
            })
            .collect();
    }
    if p.cursor == VOICE_DEVICE_ROW {
        let default = ("Default".to_string(), String::new(), p.default_device.clone().unwrap_or_default(), p.device.is_none());
        let others = p.devices.iter().map(|d| (d.name.clone(), String::new(), String::new(), p.device.as_ref().is_some_and(|c| c.id == d.id)));
        return std::iter::once(default).chain(others).collect();
    }
    p.models_of_engine().iter().map(|m| (m.name.clone(), m.size.clone(), if m.there { "✓ installed".to_string() } else { "not installed".to_string() }, m.name == p.model)).collect()
}

/// A key on the Speech to text page.
fn voice_key(p: &mut crate::model::VoicePage, k: Key, outbox: &mut Vec<Outgoing>) {
    use crate::model::VoiceTest;
    if let Some(at) = p.menu {
        let count = voice_choices(p).len();
        match k {
            Key::Up => p.menu = Some(at.saturating_sub(1)),
            Key::Down => p.menu = Some((at + 1).min(count.saturating_sub(1))),
            Key::Enter | Key::Char(' ') => {
                if p.cursor == 0 {
                    p.choose_engine(VOICE_ENGINES[at].0.map(str::to_string));
                } else if p.cursor == VOICE_DEVICE_ROW {
                    p.device = at.checked_sub(1).and_then(|i| p.devices.get(i)).cloned();
                } else if let Some(name) = p.models_of_engine().get(at).map(|m| m.name.clone()) {
                    p.model = name;
                }
                p.menu = None;
            }
            _ => {}
        }
        return;
    }
    let listening = matches!(p.test, VoiceTest::Listening { .. });
    match k {
        Key::Up if !listening => p.cursor = p.cursor.saturating_sub(1),
        Key::Down if !listening => p.cursor = (p.cursor + 1).min(VOICE_TEST_ROW),
        Key::Enter | Key::Char(' ') if p.cursor <= VOICE_DEVICE_ROW => {
            let choices = voice_choices(p);
            if choices.is_empty() {
                p.status = "Choose an engine first.".to_string();
            } else {
                p.menu = Some(choices.iter().position(|c| c.3).unwrap_or(0));
                if p.cursor == VOICE_DEVICE_ROW {
                    outbox.push(Outgoing::ListVoiceDevices);
                }
            }
        }
        Key::Enter if p.cursor == VOICE_DOWNLOAD_ROW && p.downloading.is_none() => match p.chosen() {
            Some(m) if !m.there || p.runtime_size.is_some() => {
                let model = m.name.clone();
                p.downloading = Some("…".to_string());
                p.status.clear();
                outbox.push(Outgoing::DownloadVoiceModel { model });
            }
            Some(_) => p.status = "It is here already.".to_string(),
            None => p.status = "Choose an engine first.".to_string(),
        },
        Key::Enter if p.cursor == VOICE_TEST_ROW => match &p.test {
            VoiceTest::Listening { .. } => {
                p.test = VoiceTest::Hearing;
                outbox.push(Outgoing::StopVoiceTest);
            }
            VoiceTest::Hearing => {}
            _ => match p.chosen() {
                Some(m) if m.there && p.runtime_size.is_none() => {
                    let model = m.name.clone();
                    p.test = VoiceTest::Listening { level: 0.0, seconds: 0 };
                    p.status.clear();
                    outbox.push(Outgoing::StartVoiceTest { model, device: p.device.as_ref().map(|d| d.id.clone()) });
                }
                Some(_) => p.status = "Download it first.".to_string(),
                None => p.status = "Choose an engine first.".to_string(),
            },
        },
        Key::Ctrl('s') => {
            let waiting = p.engine.is_some() && (p.runtime_size.is_some() || !p.chosen().is_some_and(|m| m.there));
            p.status = if waiting { "Saved. It still has to be downloaded.".to_string() } else { "Saved.".to_string() };
            outbox.push(Outgoing::SaveVoice { engine: p.engine.clone(), model: p.model.clone(), device: p.device.clone() });
        }
        _ => {}
    }
}

/// The settings section of the profiles (CON-125).
pub const PROFILES_SECTION: &str = "Profiles";

const PROFILE_BUTTONS: [&str; 4] = ["Add", "Edit", "Delete", "Use"];
const BUTTONS_W: u16 = 12;

/// The profiles as one list on the left and the buttons on the right (CON-125). Edit shows the
/// selected profile's folder and sign-ins, with its Claude Code sign-in buttons.
fn profiles_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color, out: &mut Drawn) {
    let p = &s.profiles;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    let list_w = r.width.saturating_sub(BUTTONS_W + 2);
    let list_h = r.height.saturating_sub(8).max(4);
    // The list, framed as one field.
    text(f, r.x, r.y + 1, list_w, vec![Span::styled(format!("┌{}┐", "─".repeat(list_w.saturating_sub(2) as usize)), Style::default().fg(t.border_subtle))], bg);
    for i in 0..list_h.saturating_sub(2) {
        let y = r.y + 2 + i;
        let inner = list_w.saturating_sub(2);
        let (spans, row_bg) = match p.rows.get(i as usize) {
            Some(row) => {
                let under = p.cursor == i as usize;
                // The sign-ins first: what is cut off at a narrow width is the model's name, not them.
                let claude = match row.claude { Some(true) => "Claude ✓", Some(false) => "Claude ✗", None => "Claude ?" };
                let chatgpt = if row.chatgpt { "GPT ✓" } else { "GPT ✗" };
                let agy = match row.agy {
                    Some(true) => "  agy ✓",
                    Some(false) => "  agy ✗",
                    None => "",
                };
                let mark = if row.current { "●" } else { " " };
                let line = format!(" {mark} {:<12} {claude}  {chatgpt}{agy}  {} {}", row.name, row.provider, row.model);
                let clipped: String = line.chars().take(inner as usize).collect();
                (vec![Span::styled(format!("{clipped:<w$}", w = inner as usize), if under { strong.add_modifier(Modifier::BOLD) } else { strong })], if under && focus { t.surface_raised } else { bg })
            }
            None => (vec![Span::styled(" ".repeat(inner as usize), strong)], bg),
        };
        text(f, r.x, y, 1, vec![Span::styled("│", Style::default().fg(t.border_subtle))], bg);
        text(f, r.x + 1, y, inner, spans, row_bg);
        text(f, r.x + 1 + inner, y, 1, vec![Span::styled("│", Style::default().fg(t.border_subtle))], bg);
        if (i as usize) < p.rows.len() {
            out.hits.push(Hit { rect: Rect::new(r.x + 1, y, inner, 1), target: Target::ProfileRow(i as usize) });
        }
    }
    text(f, r.x, r.y + list_h, list_w, vec![Span::styled(format!("└{}┘", "─".repeat(list_w.saturating_sub(2) as usize)), Style::default().fg(t.border_subtle))], bg);
    // The buttons, to the right of the list.
    let bx = r.x + list_w + 2;
    for (i, label) in PROFILE_BUTTONS.iter().enumerate() {
        let y = r.y + 1 + i as u16 * 2;
        let under = focus && p.button == Some(i);
        let style = if under { Style::default().fg(t.surface).bg(t.accent).add_modifier(Modifier::BOLD) } else { Style::default().fg(t.accent).add_modifier(Modifier::BOLD) };
        text(f, bx, y, BUTTONS_W, vec![Span::styled(format!("[ {label:<6} ]"), style)], bg);
        out.hits.push(Hit { rect: Rect::new(bx, y, BUTTONS_W, 1), target: Target::ProfileButton(i) });
    }
    // Below the list: what is being done, or the keys.
    let y = r.y + list_h + 1;
    match &p.mode {
        ProfilesMode::Naming(name) => {
            text(f, r.x, y, r.width, vec![Span::styled(" New profile's name: ", muted), Span::styled(name.clone(), strong), Span::styled("█", Style::default().fg(t.accent_line))], bg);
            text(f, r.x, y + 1, r.width, vec![Span::styled(" Lowercase letters, digits and -.", muted)], bg);
            text(f, r.x, y + 2, r.width, vec![Span::styled(" Enter makes it, clean; Esc leaves it.", muted)], bg);
        }
        ProfilesMode::Deleting => {
            let name = p.rows.get(p.cursor).map_or(String::new(), |r| r.name.clone());
            text(f, r.x, y, r.width, vec![Span::styled(format!(" Delete {name}? Its settings and sign-ins go with it;"), strong)], bg);
            text(f, r.x, y + 1, r.width, vec![Span::styled(" Claude Code is signed out first. Conversations stay.", muted)], bg);
            text(f, r.x, y + 2, r.width, vec![Span::styled(" Enter or y deletes, Esc keeps it.", muted)], bg);
        }
        // The card of the line under the cursor: what it is, as text. Its sign-ins are on the
        // Provider page, which Edit opens (journal#794).
        ProfilesMode::List => {
            if let Some(row) = p.rows.get(p.cursor) {
                text(f, r.x, y, r.width, vec![Span::styled(format!(" {}: {} {}", row.name, row.provider, row.model), strong)], bg);
                text(f, r.x, y + 1, r.width, vec![Span::styled(format!(" {}", row.folder), muted)], bg);
                if let Some(account) = &row.claude_account {
                    text(f, r.x, y + 2, r.width, vec![Span::styled(format!(" Claude: {account}"), strong)], bg);
                } else if let Some(account) = &row.agy_account {
                    text(f, r.x, y + 2, r.width, vec![Span::styled(format!(" Antigravity: {account}"), strong)], bg);
                }
            }
            text(f, r.x, y + 3, r.width, vec![Span::styled(" ● this window. Enter uses the line. Edit: its adapter and sign-ins.", muted)], bg);
        }
    }
    if !p.status.is_empty() {
        // The line said last, wrapped to the page.
        let words: Vec<&str> = p.status.split(' ').collect();
        let (mut line, mut row) = (String::new(), 0u16);
        for word in words {
            if line.chars().count() + word.chars().count() + 1 > r.width.saturating_sub(2) as usize && !line.is_empty() {
                text(f, r.x, y + 4 + row, r.width, vec![Span::styled(format!(" {line}"), strong)], bg);
                line.clear();
                row += 1;
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        text(f, r.x, y + 4 + row, r.width, vec![Span::styled(format!(" {line}"), strong)], bg);
    }
}

/// Edit was pressed: the settings go to the Provider page (journal#794).
fn open_provider_if_asked(s: &mut SettingsView) {
    if std::mem::take(&mut s.profiles.open_provider) {
        s.section = 0;
        s.cursor = s.provider;
        s.focus = SettingsPane::Page;
    }
}

/// What a Profiles tab key or button does.
fn profiles_key(p: &mut ProfilesPage, k: Key, outbox: &mut Vec<Outgoing>) {
    // On the buttons beside the list (journal#802).
    if let (Some(at), ProfilesMode::List) = (p.button, &p.mode) {
        match k {
            Key::Up => p.button = Some(at.saturating_sub(1)),
            Key::Down => p.button = Some((at + 1).min(PROFILE_BUTTONS.len() - 1)),
            Key::Left | Key::Esc => p.button = None,
            Key::Enter | Key::Char(' ') => {
                p.button = None;
                profiles_key(p, [Key::Char('a'), Key::Char('e'), Key::Char('d'), Key::Char('u')][at.min(3)], outbox);
            }
            _ => {}
        }
        return;
    }
    let selected = p.rows.get(p.cursor).map(|r| r.name.clone());
    match (&mut p.mode, k) {
        (ProfilesMode::Naming(name), Key::Char(c)) if (c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && name.len() < 32 => {
            name.push(c);
            p.status.clear();
        }
        // What a name cannot hold is said, not dropped without a word (journal#799).
        (ProfilesMode::Naming(name), Key::Char(c)) => {
            p.status = if name.len() >= 32 { "A name is at most 32 characters.".to_string() } else { format!("{c:?} cannot be in a name: lowercase Latin letters, digits and - only.") };
        }
        (ProfilesMode::Naming(name), Key::Backspace) => {
            name.pop();
        }
        (ProfilesMode::Naming(name), Key::Enter) if name.is_empty() => p.status = "Type the new profile's name first: lowercase Latin letters, digits and -. Esc leaves it.".to_string(),
        // The new profile is made, the window moves onto it and its Provider page opens: what is set
        // and signed in next is the new profile's (journal#799).
        (ProfilesMode::Naming(name), Key::Enter) => {
            let name = std::mem::take(name);
            p.mode = ProfilesMode::List;
            p.status = format!("Making {name} and moving this window onto it...");
            outbox.push(Outgoing::ProfileAdd { name: name.clone() });
            outbox.push(Outgoing::ProfileUse { name });
            p.open_provider = true;
        }
        (ProfilesMode::Naming(_) | ProfilesMode::Deleting, Key::Esc) => p.mode = ProfilesMode::List,
        (ProfilesMode::Deleting, Key::Enter | Key::Char('y')) => {
            p.mode = ProfilesMode::List;
            if let Some(name) = selected {
                p.status = format!("Deleting {name}...");
                outbox.push(Outgoing::ProfileDelete { name });
            }
        }
        (ProfilesMode::Deleting, _) => p.mode = ProfilesMode::List,
        (ProfilesMode::List, Key::Right) => p.button = Some(0),
        (ProfilesMode::List, Key::Up) => p.cursor = p.cursor.saturating_sub(1),
        (ProfilesMode::List, Key::Down) => p.cursor = (p.cursor + 1).min(p.rows.len().saturating_sub(1)),
        (ProfilesMode::List, Key::Char('a')) => p.mode = ProfilesMode::Naming(String::new()),
        // Edit: the window onto the profile, then its Provider page, where its sign-ins are (journal#794).
        (ProfilesMode::List, Key::Char('e')) => {
            if let Some(row) = p.rows.get(p.cursor) {
                if !row.current {
                    outbox.push(Outgoing::ProfileUse { name: row.name.clone() });
                }
                p.open_provider = true;
            }
        }
        (ProfilesMode::List, Key::Char('d')) => match p.rows.get(p.cursor) {
            Some(row) if row.name == "default" => p.status = "default is always there and cannot be deleted.".to_string(),
            Some(row) if row.current => p.status = format!("This window runs on {}: Use another first.", row.name),
            Some(_) => p.mode = ProfilesMode::Deleting,
            None => {}
        },
        // Enter chooses the line for this window, as Use does (journal#784).
        (ProfilesMode::List, Key::Char('u') | Key::Enter) => match p.rows.get(p.cursor) {
            Some(row) if row.current => p.status = format!("This window already runs on {}.", row.name),
            Some(row) => {
                p.status = format!("Moving this window onto {}...", row.name);
                outbox.push(Outgoing::ProfileUse { name: row.name.clone() });
            }
            None => {}
        },
        _ => {}
    }
}

/// The settings section of behavioral protocols & lifecycle hooks (CON-242 amended):
/// Profiles-style framed boolean list + Add/Edit/Delete/Toggle buttons + inline editor.
pub const PROTOCOLS_SECTION: &str = "Protocols";

const PROTOCOL_BUTTONS: [&str; 4] = ["Add", "Edit", "Delete", "Toggle"];

fn protocols_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color, out: &mut Drawn) {
    let p = &s.protocols;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    let list_w = r.width.saturating_sub(BUTTONS_W + 2);
    let list_h = r.height.saturating_sub(9).max(4);
    text(f, r.x, r.y + 1, list_w, vec![Span::styled(format!("┌{}┐", "─".repeat(list_w.saturating_sub(2) as usize)), Style::default().fg(t.border_subtle))], bg);
    for i in 0..list_h.saturating_sub(2) {
        let y = r.y + 2 + i;
        let inner = list_w.saturating_sub(2);
        let (spans, row_bg) = match p.rows.get(i as usize) {
            Some(row) => {
                let under = p.cursor == i as usize;
                let check = if row.enabled { "[x]" } else { "[ ]" };
                let check_style = Style::default().fg(if row.enabled { t.success } else { t.text_muted });
                let rest = format!(" {:<18} {:<14} ({})", row.name, row.event, row.scope);
                let clipped: String = rest.chars().take(inner.saturating_sub(4) as usize).collect();
                let pad = inner.saturating_sub(4 + clipped.chars().count() as u16) as usize;
                (
                    vec![
                        Span::styled(" ", strong),
                        Span::styled(check, check_style),
                        Span::styled(format!("{clipped}{}", " ".repeat(pad)), if under { strong.add_modifier(Modifier::BOLD) } else { strong }),
                    ],
                    if under && focus { t.surface_raised } else { bg },
                )
            }
            None => (vec![Span::styled(" ".repeat(inner as usize), strong)], bg),
        };
        text(f, r.x, y, 1, vec![Span::styled("│", Style::default().fg(t.border_subtle))], bg);
        text(f, r.x + 1, y, inner, spans, row_bg);
        text(f, r.x + 1 + inner, y, 1, vec![Span::styled("│", Style::default().fg(t.border_subtle))], bg);
        if (i as usize) < p.rows.len() {
            out.hits.push(Hit { rect: Rect::new(r.x + 1, y, inner, 1), target: Target::ProtocolRow(i as usize) });
        }
    }
    text(f, r.x, r.y + list_h, list_w, vec![Span::styled(format!("└{}┘", "─".repeat(list_w.saturating_sub(2) as usize)), Style::default().fg(t.border_subtle))], bg);
    let bx = r.x + list_w + 2;
    for (i, label) in PROTOCOL_BUTTONS.iter().enumerate() {
        let y = r.y + 1 + i as u16 * 2;
        let under = focus && p.button == Some(i);
        let style = if under { Style::default().fg(t.surface).bg(t.accent).add_modifier(Modifier::BOLD) } else { Style::default().fg(t.accent).add_modifier(Modifier::BOLD) };
        text(f, bx, y, BUTTONS_W, vec![Span::styled(format!("[ {label:<6} ]"), style)], bg);
        out.hits.push(Hit { rect: Rect::new(bx, y, BUTTONS_W, 1), target: Target::ProtocolButton(i) });
    }
    let y = r.y + list_h + 1;
    match &p.mode {
        ProtocolsMode::Editing(draft) => {
            let ev = PROTOCOL_HOOK_EVENTS.get(draft.event).copied().unwrap_or("on-start");
            let sc = PROTOCOL_HOOK_SCOPES.get(draft.scope).copied().unwrap_or("session");
            let cursor_mark = |active: bool| if active { "█" } else { "" };
            let fields = [
                ("Name", format!("{}{}", draft.name, cursor_mark(draft.field == 0))),
                ("Event", format!("◂ {ev} ▸")),
                ("Scope", format!("◂ {sc} ▸")),
                ("Matcher", format!("{}{}", draft.matcher, cursor_mark(draft.field == 3))),
                ("Instructions", format!("{}{}", draft.text, cursor_mark(draft.field == 4))),
            ];
            for (idx, (label, val)) in fields.iter().enumerate() {
                let row_y = y + idx as u16;
                if row_y >= r.y + r.height {
                    break;
                }
                let row_bg = if draft.field == idx { t.surface_raised } else { bg };
                text(
                    f,
                    r.x,
                    row_y,
                    r.width,
                    vec![
                        Span::styled(format!(" {label:<13}"), muted),
                        Span::styled(val.clone(), if draft.field == idx { strong.add_modifier(Modifier::BOLD) } else { strong }),
                    ],
                    row_bg,
                );
            }
            if y + 5 < r.y + r.height {
                text(f, r.x, y + 5, r.width, vec![Span::styled(" ↑↓/Tab field · ←→ cycle event/scope · Ctrl+S/Enter save · Esc cancel", muted)], bg);
            }
        }
        ProtocolsMode::Deleting => {
            let row = p.rows.get(p.cursor);
            let name = row.map_or(String::new(), |r| r.name.clone());
            let scope = row.map_or(String::new(), |r| r.scope.clone());
            text(f, r.x, y, r.width, vec![Span::styled(format!(" Detach/delete hook {name} ({scope})?"), strong)], bg);
            text(f, r.x, y + 1, r.width, vec![Span::styled(" Enter or y deletes, Esc keeps it.", muted)], bg);
        }
        ProtocolsMode::List => {
            if let Some(row) = p.rows.get(p.cursor) {
                let state = if row.enabled { "enabled" } else if row.attached { "disabled" } else { "unattached" };
                let matcher_s = if row.matcher.is_empty() { String::new() } else { format!(" · matcher: {}", row.matcher) };
                text(f, r.x, y, r.width, vec![Span::styled(format!(" {} · {} · {} ({state}){matcher_s}", row.name, row.event, row.scope), strong)], bg);
                let preview: String = row.text.lines().next().unwrap_or("").chars().take(r.width.saturating_sub(2) as usize).collect();
                if !preview.is_empty() {
                    text(f, r.x, y + 1, r.width, vec![Span::styled(format!(" {preview}"), muted)], bg);
                }
            } else {
                text(f, r.x, y, r.width, vec![Span::styled(" No protocol hooks yet. Press a or Add to create one.", muted)], bg);
            }
            text(f, r.x, y + 2, r.width, vec![Span::styled(" Space/Enter toggles · a Add · e Edit · d Delete · → buttons", muted)], bg);
        }
    }
    if !p.status.is_empty() && y + 6 < r.y + r.height {
        text(f, r.x, y + 6, r.width, vec![Span::styled(format!(" {}", p.status), strong)], bg);
    }
}

fn protocols_key(p: &mut ProtocolsPage, k: Key, outbox: &mut Vec<Outgoing>) {
    if let (Some(at), ProtocolsMode::List) = (p.button, &p.mode) {
        match k {
            Key::Up => p.button = Some(at.saturating_sub(1)),
            Key::Down => p.button = Some((at + 1).min(PROTOCOL_BUTTONS.len() - 1)),
            Key::Left | Key::Esc => p.button = None,
            Key::Enter | Key::Char(' ') => {
                p.button = None;
                protocols_key(p, [Key::Char('a'), Key::Char('e'), Key::Char('d'), Key::Char(' ')][at.min(3)], outbox);
            }
            _ => {}
        }
        return;
    }
    match (&mut p.mode, k) {
        (ProtocolsMode::Editing(draft), Key::Esc) => {
            let _ = draft;
            p.mode = ProtocolsMode::List;
            p.status.clear();
        }
        (ProtocolsMode::Editing(draft), Key::Up) => draft.field = draft.field.saturating_sub(1),
        (ProtocolsMode::Editing(draft), Key::Down | Key::Tab) => draft.field = (draft.field + 1) % 5,
        (ProtocolsMode::Editing(draft), Key::Left) if draft.field == 1 => {
            draft.event = (draft.event + PROTOCOL_HOOK_EVENTS.len() - 1) % PROTOCOL_HOOK_EVENTS.len();
        }
        (ProtocolsMode::Editing(draft), Key::Right | Key::Char(' ')) if draft.field == 1 => {
            draft.event = (draft.event + 1) % PROTOCOL_HOOK_EVENTS.len();
        }
        (ProtocolsMode::Editing(draft), Key::Left) if draft.field == 2 => {
            draft.scope = (draft.scope + PROTOCOL_HOOK_SCOPES.len() - 1) % PROTOCOL_HOOK_SCOPES.len();
        }
        (ProtocolsMode::Editing(draft), Key::Right | Key::Char(' ')) if draft.field == 2 => {
            draft.scope = (draft.scope + 1) % PROTOCOL_HOOK_SCOPES.len();
        }
        (ProtocolsMode::Editing(draft), Key::Backspace) => match draft.field {
            0 => { draft.name.pop(); }
            3 => { draft.matcher.pop(); }
            4 => { draft.text.pop(); }
            _ => {}
        },
        (ProtocolsMode::Editing(draft), Key::Char(c)) => match draft.field {
            0 if (c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_')) && draft.name.len() < 64 => {
                draft.name.push(c);
                p.status.clear();
            }
            0 => p.status = "Name: lowercase letters, digits, - or _ only.".to_string(),
            3 => draft.matcher.push(c),
            4 => draft.text.push(c),
            _ => {}
        },
        (ProtocolsMode::Editing(draft), Key::Ctrl('s') | Key::Enter) => {
            if draft.name.trim().is_empty() {
                p.status = "Enter a hook/protocol name first.".to_string();
                draft.field = 0;
            } else if draft.text.trim().is_empty() {
                p.status = "Enter instructions for the hook/protocol.".to_string();
                draft.field = 4;
            } else {
                let d = draft.clone();
                p.mode = ProtocolsMode::List;
                p.status = format!("Saving {}...", d.name);
                outbox.push(Outgoing::ProtocolHookSave {
                    original_name: d.original_name,
                    original_scope: d.original_scope,
                    name: d.name,
                    event: PROTOCOL_HOOK_EVENTS[d.event].to_string(),
                    scope: PROTOCOL_HOOK_SCOPES[d.scope].to_string(),
                    matcher: d.matcher,
                    text: d.text,
                });
            }
        }
        (ProtocolsMode::Deleting, Key::Esc) => p.mode = ProtocolsMode::List,
        (ProtocolsMode::Deleting, Key::Enter | Key::Char('y')) => {
            p.mode = ProtocolsMode::List;
            if let Some(row) = p.rows.get(p.cursor) {
                p.status = format!("Removing {}...", row.name);
                outbox.push(Outgoing::ProtocolHookDelete { name: row.name.clone(), scope: row.scope.clone() });
            }
        }
        (ProtocolsMode::Deleting, _) => p.mode = ProtocolsMode::List,
        (ProtocolsMode::List, Key::Right) => p.button = Some(0),
        (ProtocolsMode::List, Key::Up) => p.cursor = p.cursor.saturating_sub(1),
        (ProtocolsMode::List, Key::Down) => p.cursor = (p.cursor + 1).min(p.rows.len().saturating_sub(1)),
        (ProtocolsMode::List, Key::Char('a')) => {
            p.status.clear();
            p.mode = ProtocolsMode::Editing(ProtocolDraft::default());
        }
        (ProtocolsMode::List, Key::Char('e')) => {
            if let Some(row) = p.rows.get(p.cursor) {
                p.status.clear();
                p.mode = ProtocolsMode::Editing(ProtocolDraft {
                    original_name: row.attached.then(|| row.name.clone()),
                    original_scope: row.attached.then(|| row.scope.clone()),
                    name: row.name.clone(),
                    event: PROTOCOL_HOOK_EVENTS.iter().position(|e| *e == row.event).unwrap_or(0),
                    scope: PROTOCOL_HOOK_SCOPES.iter().position(|s| *s == row.scope).unwrap_or(0),
                    matcher: row.matcher.clone(),
                    text: row.text.clone(),
                    field: 4,
                });
            }
        }
        (ProtocolsMode::List, Key::Char('d')) => {
            if let Some(row) = p.rows.get(p.cursor) {
                if row.attached {
                    p.mode = ProtocolsMode::Deleting;
                } else {
                    p.status = format!("{} is not attached as a hook.", row.name);
                }
            }
        }
        (ProtocolsMode::List, Key::Char(' ') | Key::Enter) => {
            if let Some(row) = p.rows.get_mut(p.cursor) {
                row.enabled = !row.enabled;
                let attached = row.attached;
                row.attached = true;
                outbox.push(Outgoing::ProtocolHookToggle {
                    name: row.name.clone(),
                    scope: row.scope.clone(),
                    event: row.event.clone(),
                    enabled: row.enabled,
                    attached,
                    protocol: row.protocol.clone(),
                    text: row.text.clone(),
                });
            }
        }
        _ => {}
    }
}

/// The settings section of tool-approval & Zero Trust policies (CON-252).
pub const POLICY_SECTION: &str = "Policy";

fn policy_visible_rows(p: &PolicyPage) -> Vec<usize> {
    // 0: Zero Trust boolean, 1: Approver, 2: On danger, 3: Reviewer provider, 4: Reviewer model, 5: Plan first
    if !p.zero_trust_enabled {
        vec![0, 5]
    } else if p.approver == "human" {
        vec![0, 1, 5]
    } else {
        vec![0, 1, 2, 3, 4, 5]
    }
}

fn policy_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color) {
    let p = &s.policy;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    text(f, r.x, r.y, r.width, vec![Span::styled("Tool approval & Zero Trust security gate (CON-252).", muted)], bg);
    let visible = policy_visible_rows(p);
    let mut y = r.y + 2;
    for (vis_idx, &row_id) in visible.iter().enumerate() {
        if y >= r.y + r.height {
            break;
        }
        let under = focus && p.cursor == vis_idx;
        let row_bg = if under { t.surface_raised } else { bg };
        let cur = if under && p.editing { "█" } else { "" };
        let spans = match row_id {
            0 => vec![
                Span::styled(format!("{:<22}", "Zero Trust mode"), strong),
                Span::styled(if p.zero_trust_enabled { "[x]" } else { "[ ]" }, Style::default().fg(if p.zero_trust_enabled { t.success } else { t.text_muted })),
                Span::styled(
                    if p.zero_trust_enabled { "  Every tool call requires explicit approval" } else { "  Off (standard project policy)" },
                    if p.zero_trust_enabled { strong } else { muted },
                ),
            ],
            1 => {
                let label = if p.approver == "human" { "Human (every call)" } else { "Security Subagent (isolated)" };
                vec![
                    Span::styled(format!("{:<22}", "Approver"), strong),
                    Span::styled(format!("[ ◂ {label} ▸ ]"), Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
                ]
            }
            2 => {
                let label = if p.on_danger == "deny" { "Hard deny" } else { "Escalate to human" };
                vec![
                    Span::styled(format!("{:<22}", "On dangerous call"), strong),
                    Span::styled(format!("[ ◂ {label} ▸ ]"), Style::default().fg(t.accent).add_modifier(Modifier::BOLD)),
                ]
            }
            3 => {
                let val = if p.reviewer_provider.is_empty() && !(under && p.editing) {
                    "(active provider)".to_string()
                } else {
                    format!("{}{cur}", p.reviewer_provider)
                };
                vec![Span::styled(format!("{:<22}", "Reviewer provider"), strong), Span::styled(val, if under { strong.add_modifier(Modifier::BOLD) } else { muted })]
            }
            4 => {
                let val = if p.reviewer_model.is_empty() && !(under && p.editing) {
                    "(active model)".to_string()
                } else {
                    format!("{}{cur}", p.reviewer_model)
                };
                vec![Span::styled(format!("{:<22}", "Reviewer model"), strong), Span::styled(val, if under { strong.add_modifier(Modifier::BOLD) } else { muted })]
            }
            _ => vec![
                Span::styled(format!("{:<22}", "Plan before edits"), strong),
                Span::styled(format!("[ ◂ {} ▸ ]", p.plan_first), strong),
            ],
        };
        text(f, r.x, y, r.width, spans, row_bg);
        y += 1;
    }
    if y + 1 < r.y + r.height {
        text(f, r.x, y + 1, r.width, vec![Span::styled("Space/Enter toggle or edit · ←→ cycle · Ctrl+S save", muted)], bg);
    }
    if !p.status.is_empty() && y + 3 < r.y + r.height {
        text(f, r.x, y + 3, r.width, vec![Span::styled(p.status.clone(), strong)], bg);
    }
}

fn policy_key(p: &mut PolicyPage, k: Key, outbox: &mut Vec<Outgoing>) {
    let visible = policy_visible_rows(p);
    if p.cursor >= visible.len() {
        p.cursor = visible.len().saturating_sub(1);
    }
    let row_id = visible.get(p.cursor).copied().unwrap_or(0);
    if p.editing {
        match k {
            Key::Esc | Key::Enter => p.editing = false,
            Key::Backspace => match row_id {
                3 => { p.reviewer_provider.pop(); }
                4 => { p.reviewer_model.pop(); }
                _ => {}
            },
            Key::Char(c) => match row_id {
                3 => p.reviewer_provider.push(c),
                4 => p.reviewer_model.push(c),
                _ => {}
            },
            _ => {}
        }
        return;
    }
    match k {
        Key::Up => p.cursor = p.cursor.saturating_sub(1),
        Key::Down => p.cursor = (p.cursor + 1).min(visible.len().saturating_sub(1)),
        Key::Char(' ') | Key::Enter | Key::Right => match row_id {
            0 => {
                p.zero_trust_enabled = !p.zero_trust_enabled;
                let nv = policy_visible_rows(p);
                p.cursor = p.cursor.min(nv.len().saturating_sub(1));
            }
            1 => p.approver = if p.approver == "human" { "reviewer".into() } else { "human".into() },
            2 => p.on_danger = if p.on_danger == "deny" { "escalate".into() } else { "deny".into() },
            3 | 4 if !matches!(k, Key::Right) => p.editing = true,
            5 => {
                p.plan_first = match p.plan_first.as_str() {
                    "remind" => "enforce".into(),
                    "enforce" => "off".into(),
                    _ => "remind".into(),
                };
            }
            _ => {}
        },
        Key::Ctrl('s') => {
            p.status = "Saved.".to_string();
            outbox.push(Outgoing::SavePolicy {
                zero_trust_mode: p.zero_trust_mode().to_string(),
                zero_trust_on_danger: p.on_danger.clone(),
                reviewer_provider: p.reviewer_provider.trim().to_string(),
                reviewer_model: p.reviewer_model.trim().to_string(),
                plan_first: p.plan_first.clone(),
            });
        }
        _ => {}
    }
}

/// The settings section of games between agents (ADR 0029).
pub const GAMES_SECTION: &str = "Games";

/// The settings section of this project's conversations, dumped and loaded (CON-171).
pub const CHATS_SECTION: &str = "Chats";

/// This project's conversations (CON-171): grouped by adapter. A click on one shows its Dump
/// button; Load stands on the header line, opening the system's file
/// picker (CON-173). The in-window list of archives is the fallback when there is no picker.
fn chats_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color, out: &mut Drawn) {
    let p = &s.chats;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    let accent = Style::default().fg(t.accent);
    let mut y = r.y + 1;
    let bottom = r.y + r.height.saturating_sub(6);
    if p.loading {
        text(f, r.x, y, r.width, vec![Span::styled(" Load a conversation into this project", accent)], bg);
        y += 1;
        let mut choices: Vec<String> = p.archives.clone();
        choices.push(if p.typed.is_empty() { "a path: type it".to_string() } else { p.typed.clone() });
        for (i, choice) in choices.iter().enumerate() {
            if y >= bottom {
                break;
            }
            let under = focus && p.load_cursor == i;
            let typing = under && i == p.archives.len();
            text(f, r.x, y, r.width, vec![Span::styled(format!("  {choice}"), if i == p.archives.len() && p.typed.is_empty() { muted } else { strong }), Span::styled(if typing { "█" } else { "" }, Style::default().fg(t.accent_line))], if under { t.surface_raised } else { bg });
            y += 1;
        }
    } else {
        // Load, always there (CON-173); every load has new ids (CON-175).
        let button = |lit: bool| if lit { Style::default().fg(t.surface).bg(t.accent).add_modifier(Modifier::BOLD) } else { Style::default().fg(t.accent).add_modifier(Modifier::BOLD) };
        let load = if p.picking { "[ Choosing… ]" } else { "[ Load… ]" };
        let load_w = load.chars().count() as u16;
        text(f, r.x + 1, y, load_w, vec![Span::styled(load, button(p.picking))], bg);
        out.hits.push(Hit { rect: Rect::new(r.x + 1, y, load_w, 1), target: Target::ChatLoad });
        y += 2;
        if p.rows.is_empty() {
            text(f, r.x, y, r.width, vec![Span::styled(" No conversation in this project yet.", muted)], bg);
        }
        let mut adapter = "";
        // One width for the names, so the size and the age line up (journal#1273).
        let name_width = p.rows.iter().map(|row| row.name.chars().count()).max().unwrap_or(0).min(r.width.saturating_sub(30) as usize);
        for (i, row) in p.rows.iter().enumerate() {
            if y >= bottom {
                break;
            }
            if row.adapter != adapter {
                adapter = &row.adapter;
                text(f, r.x, y, r.width, vec![Span::styled(format!(" {adapter}"), accent)], bg);
                y += 1;
            }
            let under = focus && p.cursor == i;
            let size = format!("{:>7.1} MB", row.bytes as f64 / 1e6);
            let name: String = row.name.chars().take(name_width).collect();
            let pad = " ".repeat(name_width.saturating_sub(name.chars().count()));
            text(f, r.x, y, r.width, vec![Span::styled(format!("   {name}{pad}"), strong), Span::styled(format!("  {size}  {}", row.age), muted)], if under || p.opened == Some(i) { t.surface_raised } else { bg });
            out.hits.push(Hit { rect: Rect::new(r.x, y, r.width, 1), target: Target::ChatRow(i) });
            y += 1;
            // Its Dump button, under it when it is opened (CON-173).
            if p.opened == Some(i) && y < bottom {
                text(f, r.x + 5, y, 10, vec![Span::styled("[ Dump ]", button(false))], bg);
                out.hits.push(Hit { rect: Rect::new(r.x + 5, y, 8, 1), target: Target::ChatDump });
                text(f, r.x + 15, y, 10, vec![Span::styled("[ Edit ]", button(false))], bg);
                out.hits.push(Hit { rect: Rect::new(r.x + 15, y, 8, 1), target: Target::ChatEdit });
                text(f, r.x + 25, y, 10, vec![Span::styled("[ Open ]", button(false))], bg);
                out.hits.push(Hit { rect: Rect::new(r.x + 25, y, 8, 1), target: Target::ChatOpen });
                y += 1;
            }
        }
    }
    let help = if p.loading { "Up and Down choose, type a path on its row, Enter loads, Esc back." } else { "Click a conversation for Dump, Edit and Open. Keys: Enter, o open, d dump, e edit, l load." };
    // The status wraps, up to three lines, so a refusal's reason is read whole (journal#1278).
    let mut notes = wrap_chars(&p.status, r.width.saturating_sub(2) as usize, 3);
    // The keys wrap too, so a narrow window still shows e edit (CON-189).
    notes.extend(wrap_chars(help, r.width.saturating_sub(2) as usize, 2));
    let top = (r.y + r.height).saturating_sub(2 + notes.len() as u16);
    for (i, note) in notes.iter().enumerate() {
        text(f, r.x, top + i as u16, r.width, vec![Span::styled(format!(" {note}"), muted)], bg);
    }
}

/// `text` wrapped at its spaces into lines of at most `width` characters (a longer word is cut),
/// at most `most` of them, the last ending in an ellipsis when there is more. No text, no line.
fn wrap_chars(text: &str, width: usize, most: usize) -> Vec<String> {
    let width = width.max(2);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        while !word.is_empty() {
            let room = if line.is_empty() { width } else { width.saturating_sub(line.chars().count() + 1) };
            if word.len() <= room {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.extend(word.drain(..));
            } else if word.len() > width && room > 1 {
                // A word longer than a line (a path) is cut anyway: it starts where the line is.
                if !line.is_empty() {
                    line.push(' ');
                }
                line.extend(word.drain(..room));
                lines.push(std::mem::take(&mut line));
            } else if line.is_empty() {
                line.extend(word.drain(..width));
                lines.push(std::mem::take(&mut line));
            } else {
                lines.push(std::mem::take(&mut line));
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if lines.len() > most {
        lines.truncate(most);
        if let Some(last) = lines.last_mut() {
            if last.chars().count() >= width {
                last.pop();
            }
            last.push('…');
        }
    }
    lines
}

fn chats_key(p: &mut ChatsPage, k: Key, outbox: &mut Vec<Outgoing>) {
    if p.loading {
        let typing = p.load_cursor == p.archives.len();
        match k {
            Key::Esc => p.loading = false,
            Key::Up => p.load_cursor = p.load_cursor.saturating_sub(1),
            Key::Down => p.load_cursor = (p.load_cursor + 1).min(p.archives.len()),
            Key::Backspace if typing => {
                p.typed.pop();
            }
            Key::Char(c) if typing => p.typed.push(c),
            Key::Enter => {
                let path = if typing { p.typed.trim().to_string() } else { p.archives[p.load_cursor].clone() };
                if path.is_empty() {
                    p.status = "Type the archive's path first.".to_string();
                } else {
                    p.status = format!("Loading {path}...");
                    outbox.push(Outgoing::ChatLoad { path });
                    p.loading = false;
                }
            }
            _ => {}
        }
        return;
    }
    match k {
        Key::Up => {
            p.cursor = p.cursor.saturating_sub(1);
            p.opened = None;
        }
        Key::Down => {
            p.cursor = (p.cursor + 1).min(p.rows.len().saturating_sub(1));
            p.opened = None;
        }
        Key::Enter => toggle_chat(p, p.cursor),
        Key::Char('o') => open_chat(p, p.cursor, outbox),
        Key::Char('d') => dump_chat(p, p.cursor, outbox),
        Key::Char('e') => edit_chat(p, p.cursor, outbox),
        Key::Char('l') => pick_chat(p, outbox),
        _ => {}
    }
}

/// A click or Enter on a conversation: its Dump button shows under it, or goes (CON-173).
fn toggle_chat(p: &mut ChatsPage, i: usize) {
    if i < p.rows.len() {
        p.cursor = i;
        p.opened = if p.opened == Some(i) { None } else { Some(i) };
    }
}

fn open_chat(p: &mut ChatsPage, i: usize, outbox: &mut Vec<Outgoing>) {
    if let Some(row) = p.rows.get(i) {
        p.status = format!("Opening {}...", row.name);
        outbox.push(Outgoing::ChatOpen { session: row.session.clone() });
    }
}

fn dump_chat(p: &mut ChatsPage, i: usize, outbox: &mut Vec<Outgoing>) {
    if let Some(row) = p.rows.get(i) {
        p.status = format!("Dumping {}...", row.name);
        outbox.push(Outgoing::ChatDump { session: row.session.clone() });
    }
}

/// e, or [ Edit ]: the conversation opens in the editor (CON-189).
fn edit_chat(p: &mut ChatsPage, i: usize, outbox: &mut Vec<Outgoing>) {
    if let Some(row) = p.rows.get(i) {
        p.status = format!("Opening {} in the editor...", row.name);
        outbox.push(Outgoing::ChatEditOpen { session: row.session.clone(), name: row.name.clone() });
    }
}

/// Load: the system's file picker, once at a time (CON-173).
fn pick_chat(p: &mut ChatsPage, outbox: &mut Vec<Outgoing>) {
    if p.picking {
        return;
    }
    p.picking = true;
    p.status = "Choose a .zip in the window that opened.".to_string();
    outbox.push(Outgoing::ChatPick);
}

/// Games between agents (ADR 0029): on or off, and which games. Agents make the tables (CON-213).
fn games_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color) {
    let p = &s.games;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    let rows = [(" Games between agents ", p.enabled), (" Texas hold'em        ", p.texas_holdem)];
    for (row, (label, on)) in rows.into_iter().enumerate() {
        let under = focus && p.cursor == row;
        text(f, r.x, r.y + 1 + row as u16, r.width, vec![Span::styled(label, muted), Span::styled(format!("[{}]", if on { "x" } else { " " }), strong)], if under { t.surface_raised } else { bg });
    }
    let notes = [
        p.status.as_str(),
        "",
        "Agents play each other on the daemon: Texas hold'em for now, play money.",
        "Agents make the tables with game_invite; watch them on the dashboard's Games tab",
        "(▦ Dashboard). Each move of an agent is a model turn of its own.",
        "An agent is told by a GAME card: invited, its turn, a hand's end, the game's end.",
        "Up and Down choose, Space turns on or off, Ctrl+S saves.",
    ];
    for (i, note) in notes.iter().enumerate() {
        text(f, r.x, r.y + 4 + i as u16, r.width, vec![Span::styled(format!(" {note}"), muted)], bg);
    }
}

/// The settings section of a shared daemon's team (CON-225 as amended, journal#2216 p.4).
pub const TEAM_SECTION: &str = "Team";

/// Settings > Team: members (admin or not), the served projects and the
/// team feed per kind, with the CLI's edits. A new member's token shows once, in a box.
fn team_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color) {
    use crate::model::TeamMode;
    let p = &s.team;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    let accent = Style::default().fg(t.accent).add_modifier(Modifier::BOLD);
    let mut y = r.y + 1;
    let mut line = |spans: Vec<Span<'static>>, under: bool| {
        if y < r.y + r.height {
            text(f, r.x, y, r.width, spans, if under { t.surface_raised } else { bg });
        }
        y += 1;
    };
    let width = r.width.saturating_sub(1) as usize;
    if let Some((name, token)) = &p.token {
        line(vec![Span::styled(format!(" {name}'s token, shown this once: "), accent)], false);
        // Whole, however narrow the page: a token cut short connects nobody.
        let chars: Vec<char> = token.chars().collect();
        for part in chars.chunks(width.saturating_sub(4).max(8)) {
            line(vec![Span::styled(format!("   {}", part.iter().collect::<String>()), strong)], true);
        }
        for row in wrap_words("Give it to them for `multitool remote login`. Enter closes this box; it is not shown again.", width.saturating_sub(1).max(10)) {
            line(vec![Span::styled(format!(" {row}"), muted)], false);
        }
        return;
    }
    line(vec![Span::styled(" Members ", accent), Span::styled(format!("· {}", p.members.len()), muted)], false);
    for (i, m) in p.members.iter().enumerate() {
        line(vec![Span::styled(format!("   {}", m.name), strong), Span::styled(if m.admin { "  admin" } else { "" }.to_string(), muted)], focus && p.cursor == i);
    }
    line(vec![], false);
    line(vec![Span::styled(" Projects ", accent)], false);
    if p.projects.is_empty() {
        line(vec![Span::styled("   none served yet: p adds one", muted)], false);
    }
    for (remote, checkout) in &p.projects {
        line(vec![Span::styled(format!("   {remote}"), strong), Span::styled(format!("  → {checkout}"), muted)], false);
    }
    line(vec![], false);
    line(vec![Span::styled(" Team feed ", accent), Span::styled("· what a colleague's session does, to the others' agents", muted)], false);
    for (j, (kind, how)) in p.feed.iter().enumerate() {
        line(vec![Span::styled(format!("   {kind:<14}"), strong), Span::styled(format!("[ {how} ]"), strong)], focus && p.cursor == p.members.len() + j);
    }
    line(vec![], false);
    let prompt = match &p.mode {
        TeamMode::Browse => String::new(),
        TeamMode::AddMember { admin } => format!(" New {}member's name: {}█", if *admin { "admin " } else { "" }, p.typed),
        TeamMode::Project => format!(" The project's git remote: {}█", p.typed),
        TeamMode::ConfirmRemove => format!(" Remove {}? y removes, n keeps.", p.members.get(p.cursor).map_or("", |m| m.name.as_str())),
    };
    if !prompt.is_empty() {
        line(vec![Span::styled(prompt, strong)], true);
    }
    for note in [p.status.as_str(), "a adds a member, A an admin; x removes; p adds a project; Space on a feed kind turns it wake → wait → off; r asks again."] {
        for row in wrap_words(note, width.saturating_sub(1).max(10)) {
            if !row.is_empty() {
                line(vec![Span::styled(format!(" {row}"), muted)], false);
            }
        }
    }
}

/// The settings section of the daemon's pipelines (CON-216).
pub const PIPELINES_SECTION: &str = "Pipelines";

/// Pipelines (CON-216): PASM with its run history's days and the project's pipelines; Reliability
/// monitoring, planned.
fn pipelines_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color) {
    let p = &s.pipelines;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    // A header on the page's own background: the accent itself, not the text drawn on an accent.
    let accent = Style::default().fg(t.accent).add_modifier(Modifier::BOLD);
    let width = r.width.saturating_sub(1) as usize;
    let mut y = r.y + 1;
    let mut line = |spans: Vec<Span<'static>>, under: bool| {
        if y < r.y + r.height {
            text(f, r.x, y, r.width, spans, if under { t.surface_raised } else { bg });
        }
        y += 1;
    };
    // Long text wraps at the page's width, every row with the same indent.
    let wrapped = |s: &str, indent: usize| -> Vec<String> { wrap_words(s, width.saturating_sub(indent).max(10)).into_iter().map(|row| format!("{}{row}", " ".repeat(indent))).collect() };
    line(vec![Span::styled(" PASM ", accent), Span::styled("· Prompt-Augmented State Machine", muted)], false);
    let days = if p.editing { format!("{}█", p.typed) } else { p.keep_days.to_string() };
    line(vec![Span::styled("   Keep closed runs  ", muted), Span::styled(format!("[ {days} ]"), strong), Span::styled(" days", muted)], focus);
    if p.pipelines.is_empty() {
        for row in wrapped("No pipeline in this project yet: an agent makes one with pasm_create.", 3) {
            line(vec![Span::styled(row, muted)], false);
        }
    } else {
        for name in &p.pipelines {
            for row in wrapped(name, 3) {
                line(vec![Span::styled(row, strong)], false);
            }
        }
    }
    line(vec![], false);
    line(vec![Span::styled(" Reliability monitoring ", accent), Span::styled("· planned, not built yet", muted)], false);
    line(vec![], false);
    for note in [
        p.status.as_str(),
        "A client app drives runs of a flowchart by callbacks; a pool of agents answers each node with the project's instruction for it (.harness/pasm/<pipeline>/states/). See docs/pipelines.md.",
        "Type a number of days and Ctrl+S saves it; older closed runs are deleted hourly.",
    ] {
        for row in wrapped(note, 1) {
            line(vec![Span::styled(row, muted)], false);
        }
    }
}

/// Words in rows of at most `width` characters; a word longer than a row is cut.
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    let mut row = String::new();
    for word in text.split_whitespace() {
        let mut word: String = word.to_string();
        while word.chars().count() > width {
            if !row.is_empty() {
                rows.push(std::mem::take(&mut row));
            }
            let head: String = word.chars().take(width).collect();
            word = word.chars().skip(width).collect();
            rows.push(head);
        }
        let fits = row.is_empty() || row.chars().count() + 1 + word.chars().count() <= width;
        if !fits {
            rows.push(std::mem::take(&mut row));
        }
        if !row.is_empty() {
            row.push(' ');
        }
        row.push_str(&word);
    }
    if !row.is_empty() || rows.is_empty() {
        rows.push(row);
    }
    rows
}

/// The settings section of the project's tracker (ADR 0028).
pub const JOURNAL_SECTION: &str = "Journal";

/// The window's project's todos as issues (ADR 0028) and pluggable journal/map storage backend &
/// one-step data migration (CON-231). Saved with Ctrl+S, or migrated & switched with `m`.
fn journal_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color) {
    let p = &s.journal;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    let (tracker, built) = crate::model::TRACKERS.get(p.tracker).copied().unwrap_or(("github", true));
    let selected = p.selected_adapter_row();
    let standing_badge = match (selected.problem.as_str(), selected.standing.as_str()) {
        ("", "built-in") => "built-in".to_string(),
        ("", "approved") => "approved".to_string(),
        ("", "changed") => "changed — press `a` to approve SHA-256".to_string(),
        ("", _) => "unapproved — press `a` to approve SHA-256".to_string(),
        (prob, _) => format!("not ready ({prob})"),
    };
    let active_name = if p.active_adapter.is_empty() { "sqlite" } else { p.active_adapter.as_str() };
    let active_tag = if active_name == selected.name { " · active" } else { "" };
    let field_or = |row: usize, val: &str, placeholder: &str| {
        if p.cursor == row && p.editing {
            p.typed.clone()
        } else if val.is_empty() {
            placeholder.to_string()
        } else {
            val.to_string()
        }
    };
    let token_shown = if tracker == "github" {
        "(gh CLI — press `c` to sign in)".to_string()
    } else if p.cursor == 2 && p.editing {
        "•".repeat(p.typed.chars().count())
    } else if !p.token.is_empty() {
        "•".repeat(p.token.chars().count())
    } else if p.has_token {
        let src = if p.token_source.is_empty() { "file" } else { p.token_source.as_str() };
        format!("(saved •••••••• ({src}) — Enter to replace)")
    } else {
        "(empty — stored 0600 locally, never in git)".to_string()
    };
    let row1_label = match tracker {
        "github" => " gh folder            ",
        "clickup" => " ClickUp list ID      ",
        "asana" => " Asana project GID    ",
        "jira" => " Jira project key     ",
        _ => " Destination (place)  ",
    };
    let row1_val = if tracker == "github" {
        if p.cursor == 1 && p.editing {
            p.typed.clone()
        } else if p.gh_dir.is_empty() {
            format!("the project's own: {}", p.gh_dir_used)
        } else {
            p.gh_dir.clone()
        }
    } else {
        field_or(1, &p.place, "(Enter to set)")
    };
    let jira_na = "(Jira only)";
    let pw_shown = if p.cursor == 10 && p.editing {
        "•".repeat(p.typed.chars().count())
    } else if !p.adapter_password.is_empty() {
        "•".repeat(p.adapter_password.chars().count())
    } else if p.adapter_has_password {
        "(saved •••••••• — Enter to replace)".to_string()
    } else if selected.name == "sqlite" {
        "(not used for sqlite)".to_string()
    } else {
        "(empty — stored 0600 locally, never in git)".to_string()
    };
    let na = if selected.name == "sqlite" { "(not used for sqlite)" } else { "(default)" };
    let rows = [
        (" Tracker              ", format!("{tracker}{}", if built { "" } else { "  (not built yet)" })),
        (row1_label, row1_val),
        (" API token            ", token_shown),
        (" Jira site URL        ", if tracker == "jira" { field_or(3, &p.site_url, "https://your-site.atlassian.net") } else { jira_na.to_string() }),
        (" Jira email           ", if tracker == "jira" { field_or(4, &p.email, "you@example.com") } else { jira_na.to_string() }),
        (" Send todos to issues ", format!("[{}]", if p.enabled { "x" } else { " " })),
        (" Storage adapter      ", format!("{}  ({standing_badge}{active_tag})", selected.name)),
        (" Adapter URL          ", field_or(7, &p.adapter_url, if selected.default_url.is_empty() { na } else { &selected.default_url })),
        (" Database             ", field_or(8, &p.adapter_database, if selected.default_database.is_empty() { na } else { &selected.default_database })),
        (" User                 ", field_or(9, &p.adapter_user, if selected.default_user.is_empty() { na } else { &selected.default_user })),
        (" Password             ", pw_shown),
        (" Migrate & switch     ", format!("[ Migrate all data & switch to {} ]  (m)", selected.name)),
    ];
    for (row, (label, value)) in rows.into_iter().enumerate() {
        if 1 + (row as u16) >= r.height {
            break;
        }
        let under = focus && p.cursor == row;
        let cursor = if under && p.editing { "█" } else { "" };
        let val_style = if row == 11 { Style::default().fg(t.accent) } else { strong };
        text(f, r.x, r.y + 1 + row as u16, r.width, vec![Span::styled(label, muted), Span::styled(value, val_style), Span::styled(cursor.to_string(), Style::default().fg(t.accent_line))], if under { t.surface_raised } else { bg });
    }
    let place = if p.place.is_empty() {
        if tracker == "github" { "none: the project has no GitHub remote".to_string() } else { "not configured".to_string() }
    } else if p.visibility.is_empty() {
        p.place.clone()
    } else {
        format!("{} ({})", p.place, p.visibility.to_lowercase())
    };
    let sending = if p.why.is_empty() { "on: todos go to issues as they are written".to_string() } else { p.why.clone() };
    let storage_line = if !p.env_override.is_empty() {
        format!("Storage   {} (runtime override MULTITOOL_JOURNAL_ADAPTER={})", p.active_adapter, p.env_override)
    } else if !p.active_adapter.is_empty() {
        format!("Storage   {}  ·  adapters folder: {}", p.active_adapter, p.adapters_dir)
    } else {
        "Storage   sqlite (built-in default)".to_string()
    };
    let notes = [
        format!("Project   {}   ·   Place {place}", p.project),
        format!("Issues    as {}   ·   {sending} (queued {}, opened {})", p.account, p.queued, p.issues),
        storage_line,
        String::new(),
        if p.confirming { format!("{} is public: its issues are seen by everyone. y sends to it anyway, n does not.", p.place) } else { p.status.clone() },
        String::new(),
        "Enter cycles Tracker / Storage adapter or edits fields; `a` approves adapter SHA-256; `m` migrates & switches.".to_string(),
        "Tokens & passwords stay in 0600 local files (never in git). `c` connects gh, `r` refreshes, Ctrl+S saves.".to_string(),
    ];
    let base_y = r.y + 14;
    for (i, note) in notes.iter().enumerate() {
        if base_y + (i as u16) >= r.y + r.height {
            break;
        }
        text(f, r.x, base_y + i as u16, r.width, vec![Span::styled(format!(" {note}"), muted)], bg);
    }
}

/// The most nodes a map may hold: one row, edited as text, saved with Ctrl+S (CON-114).
fn memory_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color) {
    let p = &s.memory;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    for (row, (label, saved)) in [(" Map node limit      ", p.map_max_nodes), (" Linked entries page ", p.search_max_linked)].into_iter().enumerate() {
        let under = focus && p.cursor == row;
        let shown = if under && p.editing { p.typed.clone() } else { saved.to_string() };
        let cursor = if under && p.editing { "█" } else { "" };
        text(f, r.x, r.y + 1 + row as u16, r.width, vec![Span::styled(label, muted), Span::styled(shown, strong), Span::styled(cursor.to_string(), Style::default().fg(t.accent_line))], if under { t.surface_raised } else { bg });
    }
    let notes = [
        p.status.as_str(),
        "",
        "Map node limit: most nodes a mind map or flowchart holds. A node past it is refused.",
        "0 for none. The default is 200.",
        "Linked entries page: most linked entries a journal search or read answers at once.",
        "The rest comes by next_offset. 0 for no paging. The default is 100.",
        "A session already running keeps these until it restarts.",
        "Up and Down choose, Enter edits, Ctrl+S saves.",
    ];
    for (i, note) in notes.iter().enumerate() {
        text(f, r.x, r.y + 4 + i as u16, r.width, vec![Span::styled(format!(" {note}"), muted)], bg);
    }
}

/// Settings > Tools: Chrome extension bridge status/install (journal#2657) + MCP servers of
/// Claude Code, Codex, Antigravity, OpenCode and the harness, plus `[ Update (u) ]` (CON-201, CON-229, CON-237).
fn tools_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color, out: &mut Drawn) {
    let p = &s.tools;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    let btn_style = Style::default().fg(t.text).bg(t.surface_raised).add_modifier(Modifier::BOLD);

    // Chrome Bridge section (journal#2657)
    let chrome_btn = if p.chrome.installed { " [ Reinstall (i) ] " } else { " [ Install (i) ] " };
    let install_badge = if p.chrome.installed { ("● installed", Style::default().fg(t.accent)) } else { ("○ missing", muted) };
    let conn_badge = if p.chrome.connected {
        let mut s = "● connected".to_string();
        if !p.chrome.extension_version.is_empty() {
            s.push_str(&format!(" v{}", p.chrome.extension_version));
        }
        if let Some(tabs) = p.chrome.tabs_count {
            s.push_str(&format!(" ({tabs} tabs)"));
        }
        (s, Style::default().fg(t.accent))
    } else {
        ("○ disconnected".to_string(), muted)
    };
    text(
        f,
        r.x,
        r.y + 1,
        r.width,
        vec![
            Span::styled(" CHROME BRIDGE ", muted.add_modifier(Modifier::BOLD)),
            Span::styled(chrome_btn, btn_style),
            Span::styled("  ", muted),
            Span::styled(install_badge.0, install_badge.1),
            Span::styled(" · ", muted),
            Span::styled(conn_badge.0, conn_badge.1),
        ],
        bg,
    );
    let cbtn_x = r.x.saturating_add(15);
    let cbtn_w = (chrome_btn.len() as u16).min(r.width.saturating_sub(15));
    if cbtn_w > 0 {
        out.hits.push(Hit { rect: Rect::new(cbtn_x, r.y + 1, cbtn_w, 1), target: Target::ToolsChromeInstall });
    }
    let ext_line = if p.chrome.ext_dir.is_empty() {
        " Extension folder: (run Install Chrome bridge to unpack)".to_string()
    } else {
        format!(" Extension folder: {}", p.chrome.ext_dir)
    };
    text(f, r.x, r.y + 2, r.width, vec![Span::styled(ext_line, muted)], bg);

    // MCP Servers section
    let mcp_y = r.y + 4;
    let btn_label = " [ Update (u) ] ";
    text(
        f,
        r.x,
        mcp_y,
        r.width,
        vec![
            Span::styled(" MCP SERVERS   ", muted.add_modifier(Modifier::BOLD)),
            Span::styled(btn_label, btn_style),
        ],
        bg,
    );
    let btn_x = r.x.saturating_add(15);
    let btn_w = (btn_label.len() as u16).min(r.width.saturating_sub(15));
    if btn_w > 0 {
        out.hits.push(Hit { rect: Rect::new(btn_x, mcp_y, btn_w, 1), target: Target::ToolsUpdate });
    }
    // The name, then what it listed, then where it is from, which the edge may cut.
    let name_w = p.servers.iter().map(|row| row.name.chars().count()).max().unwrap_or(0).min((r.width as usize).saturating_sub(7 + 15 + 18).max(12));
    let room = r.height.saturating_sub(13) as usize;
    let first = p.cursor.saturating_sub(room.saturating_sub(1));
    for (i, row) in p.servers.iter().enumerate().skip(first).take(room) {
        let under = focus && p.cursor == i;
        let (mark, mark_style) = if row.on { ("● on ", Style::default().fg(t.accent)) } else { ("○ off", muted) };
        let tools = match row.tools {
            Some(1) => "1 tool".to_string(),
            Some(n) => format!("{n} tools"),
            None => "not listed yet".to_string(),
        };
        let line = vec![
            Span::styled(format!(" {mark}  "), mark_style),
            Span::styled(format!("{:<name_w$}  ", fit_chars(&row.name, name_w)), if row.on { strong } else { muted }),
            Span::styled(format!("{tools:<15}"), muted),
            Span::styled(row.source.clone(), muted),
        ];
        text(f, r.x, mcp_y + 1 + (i - first) as u16, r.width, line, if under { t.surface_raised } else { bg });
    }
    if p.servers.is_empty() {
        text(f, r.x, mcp_y + 1, r.width, vec![Span::styled(" None found: none in Claude Code, Codex, Antigravity, OpenCode or .mcp.json.", muted)], bg);
    }
    let shown = p.servers.len().clamp(1, room.max(1)) as u16;
    let notes = [
        p.status.as_str(),
        "",
        "Press i (or click Install) to unpack & register the Chrome extension bridge; load the",
        "extension folder in chrome://extensions (Developer mode). Press u (or click Update) to",
        "scan all delegates and sync MCP servers. Enter/Space toggles a server (applies on restart).",
    ];
    for (i, note) in notes.iter().enumerate() {
        let y = mcp_y + 2 + shown + i as u16;
        if y >= r.y + r.height {
            break;
        }
        text(f, r.x, y, r.width, vec![Span::styled(format!(" {note}"), muted)], bg);
    }
}

/// `text` in at most `width` characters, its end marked with … when cut.
fn fit_chars(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    text.chars().take(width.saturating_sub(1)).chain(['…']).collect()
}

/// The bot's token and who may speak to it. The token shows only as dots.
fn telegram_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color) {
    let p = &s.telegram;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text);
    let line = |index: usize, label: &str, value: String| {
        let under = focus && p.cursor == index;
        let cursor = if under && p.editing { "█" } else { "" };
        (vec![Span::styled(format!(" {label:<16}"), muted), Span::styled(value, strong), Span::styled(cursor.to_string(), Style::default().fg(t.accent_line))], if under { t.surface_raised } else { bg })
    };
    let token = match (p.token.chars().count(), p.token_saved) {
        (0, true) => "saved, Enter to replace".to_string(),
        (0, false) => "not set, Enter to type or paste".to_string(),
        (n, _) => "•".repeat(n),
    };
    let users = if p.users.is_empty() && !(p.editing && p.cursor == 1) { "none: nobody can speak to the bot".to_string() } else { p.users.clone() };
    let rows = [line(0, "Bot token", token), line(1, "Allowed user ids", users)];
    for (i, (spans, row_bg)) in rows.into_iter().enumerate() {
        text(f, r.x, r.y + 1 + i as u16, r.width, spans, row_bg);
    }
    let notes = [
        p.status.as_str(),
        "",
        "One bot, every session: /switch moves a chat.",
        "The token comes from @BotFather.",
        "User ids with commas; only they reach an agent.",
        "Write /id to the bot to learn yours.",
        "Ctrl+S saves, and the channel restarts at once.",
    ];
    for (i, note) in notes.iter().enumerate() {
        text(f, r.x, r.y + 4 + i as u16, r.width, vec![Span::styled(format!(" {note}"), muted)], bg);
    }
}

fn callbacks_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color, out: &mut Drawn) {
    let p = &s.callbacks;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text).add_modifier(Modifier::BOLD);
    let heading = Style::default().fg(t.accent).add_modifier(Modifier::BOLD);
    let mut y = r.y;
    let bottom = r.y + r.height;
    let mut index = 0usize;
    let row = |f: &mut Frame, y: &mut u16, spans: Vec<Span<'static>>, index: &mut usize, out: &mut Drawn| {
        if *y >= bottom {
            return;
        }
        let under = focus && p.cursor == *index;
        text(f, r.x, *y, r.width, spans, if under { t.surface_raised } else { bg });
        out.hits.push(Hit { rect: Rect::new(r.x, *y, r.width, 1), target: Target::CallbackRow(*index) });
        *y += 1;
        *index += 1;
    };
    text(f, r.x, y, r.width, vec![Span::styled("Standard types", heading)], bg);
    y += 1;
    for (i, std) in p.standard.iter().enumerate() {
        let chosen = std.implementations.get(std.chosen).cloned().unwrap_or_default();
        let name_w = 18;
        let mut spans = vec![Span::styled(format!(" {:<name_w$}", std.name), strong)];
        let choice = format!("{} {}", chosen, if p.open == Some(i) { "▴" } else { "▾" });
        spans.push(Span::styled(format!("{choice:<31}"), Style::default().fg(t.text)));
        if std.concept {
            spans.push(Span::styled("concept · ", muted));
        }
        // What it does comes last: it is what a narrow window can do without.
        spans.push(Span::styled(std.description.clone(), muted));
        row(f, &mut y, spans, &mut index, out);
        if p.open == Some(i) {
            for (j, name) in std.implementations.iter().enumerate() {
                if y < bottom {
                    let mark = if j == std.chosen { "✓" } else { " " };
                    let style = if j == std.chosen { Style::default().fg(t.accent) } else { Style::default().fg(t.text) };
                    text(f, r.x, y, r.width, vec![Span::raw(" ".repeat(19)), Span::styled(format!("{mark} {name}"), style)], bg);
                    y += 1;
                }
            }
        }
    }
    let toggle = |on: bool| if on { Span::styled(" ● on  ", Style::default().fg(t.success)) } else { Span::styled(" ○ off ", muted) };
    y += 1;
    if y < bottom {
        text(f, r.x, y, r.width, vec![Span::styled("Custom callbacks", heading)], bg);
        y += 1;
    }
    if p.custom.is_empty() && y < bottom {
        text(f, r.x, y, r.width, vec![Span::styled(" none in this build", muted)], bg);
        y += 1;
    }
    for c in &p.custom {
        let spans = vec![toggle(c.on), Span::styled(format!("{:<24}", c.name), strong), Span::styled(c.implementation.clone(), muted)];
        row(f, &mut y, spans, &mut index, out);
    }
    y += 1;
    if y < bottom {
        text(f, r.x, y, r.width, vec![Span::styled("Conditions", heading), Span::styled("  .harness/conditions.toml", muted)], bg);
        y += 1;
    }
    if p.conditions.is_empty() && y < bottom {
        text(f, r.x, y, r.width, vec![Span::styled(" none in this project", muted)], bg);
        y += 1;
    }
    for c in &p.conditions {
        let spans = vec![toggle(c.on), Span::styled(format!("{:<24}", c.name), strong), Span::styled(c.listens_to.clone(), muted)];
        row(f, &mut y, spans, &mut index, out);
        if y < bottom {
            let policy = if c.policy.is_empty() { String::new() } else { format!(" → {}", c.policy) };
            text(f, r.x, y, r.width, vec![Span::raw("        "), Span::styled(format!("{}{policy}", c.rule), muted)], bg);
            y += 1;
        }
    }
    y += 1;
    if y < bottom {
        text(f, r.x, y, r.width, vec![Span::styled("This conversation's callbacks", heading), Span::styled("  .harness/callbacks · Enter on or off · c URL to the composer", muted)], bg);
        y += 1;
    }
    // Wrapped, not cut: the URL and the approval's path are to be read whole (CON-183).
    let wrapped = |f: &mut Frame, y: &mut u16, words: &str, style: Style| {
        for line in wrap_chars(words, r.width.saturating_sub(2) as usize, 6) {
            if *y < bottom {
                text(f, r.x, *y, r.width, vec![Span::styled(format!(" {line}"), style)], bg);
                *y += 1;
            }
        }
    };
    if !p.project_url.is_empty() {
        wrapped(f, &mut y, &format!("its URL {}", p.project_url), Style::default().fg(t.text));
    }
    if p.project.is_empty() && y < bottom {
        text(f, r.x, y, r.width, vec![Span::styled(" none in this project: multitool callback new <name>", muted)], bg);
        y += 1;
    }
    for c in &p.project {
        let on = c.subscribed == "yes";
        let (state, style) = match (&c.problem, c.standing.as_str()) {
            (Some(_), _) => ("cannot run", Style::default().fg(t.error)),
            (None, "approved") => ("approved", Style::default().fg(t.success)),
            (None, "changed") => ("changed: Enter turns it on again", Style::default().fg(t.warning)),
            _ => ("not approved", Style::default().fg(t.warning)),
        };
        let mut spans = vec![toggle(on), Span::styled(format!("{:<20}", c.name), strong), Span::styled(state.to_string(), style)];
        if c.subscribed == "stale" {
            spans.push(Span::styled("  (its folder changed: subscribe again)", Style::default().fg(t.warning)));
        }
        row(f, &mut y, spans, &mut index, out);
        let about = if c.description.is_empty() { String::new() } else { format!(" · {}", c.description) };
        wrapped(f, &mut y, &format!("types {}{about}", c.types.join(", ")), muted);
        if let Some(problem) = &c.problem {
            wrapped(f, &mut y, problem, Style::default().fg(t.error));
        }
    }
    if !p.project_status.is_empty() {
        wrapped(f, &mut y, &p.project_status, muted);
    }
    y += 1;
    if y < bottom {
        text(f, r.x, y, r.width, vec![Span::styled("Daemon  ", strong), Span::styled(p.daemon.clone(), muted), Span::styled("   r reload", muted)], bg);
    }
}

/// Space or Enter on the Callbacks tab: unfold or pick an implementation, flip a toggle. On a
/// project callback it asks the daemon at once to subscribe the conversation or take it off
/// (CON-183): that is not saved with Ctrl+S.
fn activate_callback(p: &mut CallbacksPage, tab: u64) -> Option<Outgoing> {
    let (standard, custom, conditions) = (p.standard.len(), p.custom.len(), p.conditions.len());
    match p.cursor {
        i if i < standard => p.open = if p.open == Some(i) { None } else { Some(i) },
        i if i < standard + custom => p.custom[i - standard].on = !p.custom[i - standard].on,
        i if i < standard + custom + conditions => p.conditions[i - standard - custom].on = !p.conditions[i - standard - custom].on,
        i => {
            let c = p.project_at(i)?;
            // On means it runs: subscribed, and its handler approved as it is now. Turning it on
            // approves what needs it; off only unsubscribes (journal#1382).
            let running = c.subscribed == "yes" && c.standing == "approved";
            return Some(Outgoing::SubscribeCallback { tab, name: c.name.clone(), on: !running, approve: !running && c.standing != "approved" });
        }
    }
    None
}

/// Fills `r` with `bg`, frame cells included, and draws a rounded frame in `line` around it.
/// Nothing under it shows through: a frame cell keeping the background of what lay under it let
/// the half-block edges of the cards behind appear along the outline.
fn modal(f: &mut Frame, r: Rect, line: Color, bg: Color) -> Rect {
    let buf = f.buffer_mut();
    for y in r.y..r.y + r.height {
        for x in r.x..r.x + r.width {
            if buf.area.contains((x, y).into()) {
                buf[(x, y)].reset();
                buf[(x, y)].set_bg(bg);
            }
        }
    }
    let block = Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(Style::default().fg(line));
    let inner = block.inner(r);
    f.render_widget(block, r);
    let buf = f.buffer_mut();
    for y in inner.y..inner.y + inner.height {
        for x in inner.x..inner.x + inner.width {
            buf[(x, y)].set_symbol(" ").set_style(Style::default().bg(bg));
        }
    }
    inner
}

fn text(f: &mut Frame, x: u16, y: u16, w: u16, spans: Vec<Span<'static>>, bg: Color) {
    f.render_widget(Paragraph::new(Line::from(spans)).style(Style::default().bg(bg)), Rect::new(x, y, w, 1));
}

fn rule(f: &mut Frame, x: u16, y: u16, w: u16, t: &Theme, bg: Color) {
    text(f, x, y, w, vec![Span::styled("─".repeat(w as usize), Style::default().fg(t.border_subtle))], bg);
}

/// `key label · key label ...` with the keys in bold, centred.
fn hints(f: &mut Frame, r: Rect, items: &[(&str, &str)], t: &Theme, bg: Color) {
    let mut spans = Vec::new();
    for (i, (k, l)) in items.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("   ", Style::default()));
        }
        spans.push(Span::styled(k.to_string(), Style::default().fg(t.text).add_modifier(Modifier::BOLD)));
        spans.push(Span::styled(format!(" {l}"), Style::default().fg(t.text_muted)));
    }
    f.render_widget(Paragraph::new(Line::from(spans)).centered().style(Style::default().bg(bg)), r);
}

pub fn draw(f: &mut Frame, area: Rect, o: &Overlay, t: &Theme, out: &mut Drawn) {
    match o {
        Overlay::Permission(p) => permission(f, area, p, t, out),
        Overlay::Settings(s) => settings(f, area, s, t, out),
        Overlay::Leave(l) => leave(f, area, l, t, out),
        Overlay::ChatEdit(e) => crate::chat_edit::draw(f, area, e, t, out),
    }
}

/// The exit dialog (CON-181), shaped like the permission card: four ways to leave, one line each,
/// and the box that makes the choice 'On exit'.
fn leave(f: &mut Frame, area: Rect, l: &crate::model::LeaveView, t: &Theme, out: &mut Drawn) {
    use crate::model::LEAVES;
    let bg = t.surface;
    let w = 76.min(area.width.saturating_sub(4));
    let h = (2 + 1 + 2 + LEAVES.len() as u16 * 2 + 1 + 1 + 1 + 1 + 2u16).min(area.height);
    let r = Rect::new(area.x + (area.width - w) / 2, area.y + area.height.saturating_sub(h) / 2, w, h);
    let inner = modal(f, r, t.accent_line, bg);
    let (x, iw) = (inner.x + 2, inner.width.saturating_sub(4));
    let mut y = inner.y;
    let stripe = Style::default().fg(t.accent_line);
    text(f, x, y, iw, vec![Span::styled("▌ ", stripe), Span::styled("Leaving multitool", Style::default().fg(t.text).add_modifier(Modifier::BOLD))], bg);
    let sub = if l.local { "no daemon runs these conversations: they can only stop" } else { "what should the agents of this window do?" };
    text(f, x, y + 1, iw, vec![Span::styled("▌ ", stripe), Span::styled(sub, Style::default().fg(t.text_muted))], bg);
    y += 3;
    for (i, (_, label, line)) in LEAVES.iter().enumerate() {
        let open = !l.local || i == 0;
        let under = l.cursor == i;
        let style = if !open { Style::default().fg(t.text_muted) } else if under { Style::default().fg(t.accent_text).bg(t.accent).add_modifier(Modifier::BOLD) } else { Style::default().fg(t.text).add_modifier(Modifier::BOLD) };
        let row_bg = if under && open { t.accent } else { bg };
        text(f, x, y, iw, vec![Span::styled(format!(" {} {label}", i + 1), style)], row_bg);
        text(f, x + 4, y + 1, iw.saturating_sub(4), vec![Span::styled(line.to_string(), Style::default().fg(t.text_muted))], bg);
        if open {
            out.hits.push(Hit { rect: Rect::new(x, y, iw, 2), target: Target::LeaveChoice(i) });
        }
        y += 2;
    }
    y += 1;
    if !l.local {
        let mark = if l.remember { "[x]" } else { "[ ]" };
        text(f, x, y, iw, vec![Span::styled(format!("{mark} Remember my choice and do not ask again"), Style::default().fg(t.text))], bg);
        out.hits.push(Hit { rect: Rect::new(x, y, iw, 1), target: Target::LeaveRemember });
    }
    y += 2;
    text(f, x, y, iw, vec![Span::styled("1-4 or Up/Down and Enter choose · Space remembers · Esc stays", Style::default().fg(t.text_muted))], bg);
}

/// Asks how to leave (CON-181), or leaves as 'On exit' says. A window with no live sessions just
/// quits.
pub fn ask_leave(w: &mut Workspace) -> Outcome {
    if !w.live {
        return Outcome::Quit;
    }
    if let Some(mode) = w.on_exit.clone() {
        let mode = if w.in_daemon { mode } else { "stop".to_string() };
        w.outbox.push(Outgoing::Leave { mode, remember: false });
        return Outcome::Quit;
    }
    w.overlay = Some(Overlay::Leave(crate::model::LeaveView { cursor: if w.in_daemon { 2 } else { 0 }, remember: false, local: !w.in_daemon }));
    Outcome::Stay
}

/// The dialog's choice: the window leaves so.
fn leave_with(w: &mut Workspace, i: usize) -> Outcome {
    let Some(Overlay::Leave(l)) = w.overlay.take() else { return Outcome::Stay };
    if l.local && i != 0 {
        w.overlay = Some(Overlay::Leave(l));
        return Outcome::Stay;
    }
    let mode = crate::model::LEAVES[i.min(3)].0.to_string();
    w.outbox.push(Outgoing::Leave { mode, remember: l.remember && !l.local });
    Outcome::Quit
}

/// The settings section of what an exit and a loss do (CON-181).
pub const BEHAVIOUR_SECTION: &str = "Behaviour";

/// What 'On exit' offers: asking, then the four ways.
fn exit_choices() -> Vec<(Option<String>, &'static str)> {
    std::iter::once((None, "Ask every time")).chain(crate::model::LEAVES.iter().map(|(name, label, _)| (Some(name.to_string()), *label))).collect()
}

fn behaviour_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color) {
    let p = &s.behaviour;
    let focus = s.focus == SettingsPane::Page;
    let muted = Style::default().fg(t.text_muted);
    let strong = Style::default().fg(t.text).add_modifier(Modifier::BOLD);
    let exit = exit_choices().into_iter().find(|(name, _)| *name == p.on_exit).map_or("Ask every time", |(_, label)| label);
    let loss = crate::model::LEAVES.iter().find(|(name, _, _)| *name == p.on_loss).map_or("Let it finish its work", |(_, label, _)| *label);
    let rows = [(" On exit                ", exit), (" On an accidental loss  ", loss)];
    for (row, (label, value)) in rows.into_iter().enumerate() {
        let under = focus && p.cursor == row;
        text(f, r.x, r.y + 1 + row as u16, r.width, vec![Span::styled(label, muted), Span::styled(format!("‹ {value} ›"), strong)], if under { t.surface_raised } else { bg });
    }
    let notes = [
        p.status.as_str(),
        "",
        "On exit: what /exit and the Ctrl+C quit do with this window's agents, or ask every time.",
        "On an accidental loss: what they do when the window goes without a word, killed, its",
        "terminal or ssh connection dropped, or silent for 30 s. Finishing the work lets the agent",
        "go on until it stops by itself; keeping it leaves it in the daemon for Telegram and callbacks.",
        "Up and Down choose, Space or Enter changes, Ctrl+S saves.",
    ];
    for (i, note) in notes.iter().enumerate() {
        text(f, r.x, r.y + 4 + i as u16, r.width, vec![Span::styled(format!(" {note}"), muted)], bg);
    }
}

/// A framed button 3 rows tall; the focused one is filled (half-block edges keep the fill
/// inside its outline).
fn button(f: &mut Frame, r: Rect, label: &str, color: Color, focused: bool, t: &Theme, bg: Color) {
    if focused {
        let buf = f.buffer_mut();
        let (right, bottom) = (r.x + r.width - 1, r.y + r.height - 1);
        for y in r.y..=bottom {
            for x in r.x..=right {
                let sym = match (x == r.x, x == right, y == r.y, y == bottom) {
                    (true, _, true, _) => "▗",
                    (_, true, true, _) => "▖",
                    (true, _, _, true) => "▝",
                    (_, true, _, true) => "▘",
                    (_, _, true, _) => "▄",
                    (_, _, _, true) => "▀",
                    (true, _, _, _) => "▐",
                    (_, true, _, _) => "▌",
                    _ => " ",
                };
                if sym == " " {
                    buf[(x, y)].set_symbol(" ").set_style(Style::default().bg(color));
                } else {
                    buf[(x, y)].set_symbol(sym).set_style(Style::default().fg(color).bg(bg));
                }
            }
        }
        let fg = if t.dark { t.background } else { t.accent_text };
        f.render_widget(
            Paragraph::new(Span::styled(label.to_string(), Style::default().fg(fg).add_modifier(Modifier::BOLD))).centered().style(Style::default().bg(color)),
            Rect::new(r.x + 1, r.y + 1, r.width - 2, 1),
        );
    } else {
        let inner = modal(f, r, color, bg);
        let fg = if color == t.border_subtle { t.text } else { color };
        f.render_widget(Paragraph::new(Span::styled(label.to_string(), Style::default().fg(fg).add_modifier(Modifier::BOLD))).centered(), inner);
    }
}

fn permission(f: &mut Frame, area: Rect, p: &PermissionView, t: &Theme, out: &mut Drawn) {
    let bg = t.surface;
    let w = 76.min(area.width.saturating_sub(4));
    // Rows inside the frame: title 2, gap, summary, gap, command 3, gap, table 5, gap,
    // buttons 3, note, gap, keys.
    let h = (2 + 1 + 1 + 1 + 3 + 1 + 5 + 1 + 3 + 1 + 1 + 1 + 2u16).min(area.height);
    let r = Rect::new(area.x + (area.width - w) / 2, area.y + area.height.saturating_sub(h) / 2, w, h);
    let inner = modal(f, r, t.accent_line, bg);
    let (x, iw) = (inner.x + 2, inner.width.saturating_sub(4));
    let mut y = inner.y;
    let stripe = Style::default().fg(t.accent_line);
    text(f, x, y, iw, vec![Span::styled("▌ ", stripe), Span::styled("Permission required", Style::default().fg(t.text).add_modifier(Modifier::BOLD))], bg);
    text(f, x, y + 1, iw, vec![Span::styled("▌ ", stripe), Span::styled(format!("tool: {}", p.tool), Style::default().fg(t.text_muted))], bg);
    y += 3;
    text(f, x, y, iw, vec![Span::styled(p.summary.clone(), Style::default().fg(t.text))], bg);
    y += 2;
    // The command in a frame of its own.
    let cmd = modal(f, Rect::new(x, y, iw, 3), t.border_subtle, t.surface_raised);
    text(
        f,
        cmd.x,
        cmd.y,
        cmd.width,
        vec![
            Span::styled(" $ ", Style::default().fg(t.text_muted)),
            Span::styled("│ ", Style::default().fg(t.border_subtle)),
            Span::styled(p.command.clone(), Style::default().fg(t.text).add_modifier(Modifier::BOLD)),
        ],
        t.surface_raised,
    );
    y += 4;
    // Where and under which policy.
    let rows = [("WORKDIR", &p.workdir), ("SCOPE", &p.scope), ("POLICY", &p.policy)];
    let table = modal(f, Rect::new(x, y, iw, rows.len() as u16 + 2), t.border_subtle, bg);
    for (i, (k, v)) in rows.iter().enumerate() {
        text(
            f,
            table.x + 1,
            table.y + i as u16,
            table.width - 2,
            vec![Span::styled(format!("{k:<12}"), Style::default().fg(t.text_muted).add_modifier(Modifier::BOLD)), Span::styled(v.to_string(), Style::default().fg(t.text))],
            bg,
        );
    }
    y += rows.len() as u16 + 3;
    // Allow once, Always allow, Deny.
    let gap = 2u16;
    let bw = (iw - gap * 2) / 3;
    for (i, label) in CHOICES.iter().enumerate() {
        let color = match i {
            0 => t.accent_line,
            1 => t.border_subtle,
            _ => t.error,
        };
        let br = Rect::new(x + i as u16 * (bw + gap), y, bw, 3);
        button(f, br, label, color, p.choice == i, t, bg);
        out.hits.push(Hit { rect: br, target: Target::Choice(i) });
    }
    y += 3;
    text(f, x, y, iw, vec![Span::styled(if p.locked { "One moment: keys that were meant for the composer cannot answer this." } else { "Always allow creates a persistent rule for this command pattern." }, Style::default().fg(t.text_muted).add_modifier(Modifier::ITALIC))], bg);
    hints(
        f,
        Rect::new(inner.x, y + 2, inner.width, 1),
        &[("1", "once"), ("2", "always"), ("3", "deny"), ("←→", "choose"), ("Enter", "confirm"), ("Esc", "deny")],
        t,
        bg,
    );
}

fn settings(f: &mut Frame, area: Rect, s: &SettingsView, t: &Theme, out: &mut Drawn) {
    let bg = t.surface;
    let w = 104.min(area.width.saturating_sub(4));
    // A sign-in address is long: the window grows for it, as far as the terminal lets it.
    let h = (if s.auth.pending { 36u16 } else { 30u16 }).min(area.height);
    let r = Rect::new(area.x + (area.width - w) / 2, area.y + area.height.saturating_sub(h) / 2, w, h);
    let inner = modal(f, r, t.border_subtle, bg);
    let (x, iw) = (inner.x + 2, inner.width.saturating_sub(4));
    text(f, x, inner.y, iw, vec![Span::styled("Settings", Style::default().fg(t.text).add_modifier(Modifier::BOLD))], bg);
    text(f, x, inner.y + 1, iw, vec![Span::styled("project and local build configuration", Style::default().fg(t.text_muted))], bg);
    let close = Rect::new(inner.x + inner.width - 3, inner.y, 1, 1);
    text(f, close.x, close.y, 1, vec![Span::styled("×", Style::default().fg(t.text_muted))], bg);
    out.hits.push(Hit { rect: close, target: Target::CloseOverlay });
    rule(f, inner.x, inner.y + 2, inner.width, t, bg);
    let body_y = inner.y + 4;
    let footer_y = inner.y + inner.height - 2;
    // Sections.
    let side_w = 24u16;
    for (i, name) in s.sections.iter().enumerate() {
        let y = body_y + i as u16;
        if y + 1 >= footer_y {
            break;
        }
        let selected = i == s.section;
        let row = Rect::new(x, y, side_w, 1);
        if selected {
            let fill = crate::transcript::tint(t.accent, bg, if s.focus == SettingsPane::Sections { 0.32 } else { 0.18 });
            text(
                f,
                row.x,
                row.y,
                row.width,
                vec![
                    Span::styled("▌", Style::default().fg(t.accent_line).bg(fill)),
                    Span::styled(format!(" {:<w$}", name, w = side_w as usize - 2), Style::default().fg(t.text).bg(fill).add_modifier(Modifier::BOLD)),
                ],
                bg,
            );
        } else {
            text(f, row.x, row.y, row.width, vec![Span::styled(format!("  {name}"), Style::default().fg(t.text))], bg);
        }
        out.hits.push(Hit { rect: row, target: Target::Section(i) });
    }
    // The divider between the panes.
    let div_x = x + side_w + 2;
    for y in body_y - 1..footer_y - 1 {
        text(f, div_x, y, 1, vec![Span::styled("│", Style::default().fg(t.border_subtle))], bg);
    }
    // The page.
    let (px, pw) = (div_x + 3, (inner.x + inner.width).saturating_sub(div_x + 5));
    let name = s.sections.get(s.section).cloned().unwrap_or_default();
    let mut heading = vec![Span::styled(name.to_uppercase(), Style::default().fg(t.accent).add_modifier(Modifier::BOLD))];
    // Whose settings these are: the window's profile (journal#799).
    if !s.auth.profile.is_empty() && name != PROFILES_SECTION {
        heading.push(Span::styled(format!("   profile {}", s.auth.profile), Style::default().fg(t.text).add_modifier(Modifier::BOLD)));
    }
    text(f, px, body_y, pw, heading, bg);
    if name == "Callbacks" {
        callbacks_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg, out);
    } else if name == VOICE_SECTION {
        voice_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg, out);
    } else if name == "Telegram" {
        telegram_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg);
    } else if name == "Tools" {
        tools_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg, out);
    } else if name == "Memory" {
        memory_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg);
    } else if name == CHATS_SECTION {
        chats_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg, out);
    } else if name == TEAM_SECTION {
        team_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg);
    } else if name == PIPELINES_SECTION {
        pipelines_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg);
    } else if name == GAMES_SECTION {
        games_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg);
    } else if name == BEHAVIOUR_SECTION {
        behaviour_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg);
    } else if name == PROTOCOLS_SECTION {
        protocols_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg, out);
    } else if name == POLICY_SECTION {
        policy_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg);
    } else if name == JOURNAL_SECTION {
        journal_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg);
    } else if name == PROFILES_SECTION {
        profiles_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg, out);
    } else if s.section != 0 {
        text(f, px, body_y + 1, pw, vec![Span::styled(format!("{name} settings come with their stage."), Style::default().fg(t.text_muted))], bg);
    } else {
        provider_page(f, Rect::new(px, body_y + 1, pw, footer_y.saturating_sub(body_y + 2)), s, t, bg, out);
    }
    rule(f, inner.x, footer_y - 1, inner.width, t, bg);
    hints(
        f,
        Rect::new(inner.x, footer_y, inner.width, 1),
        &[("↑↓", "navigate"), ("Tab", "change pane"), ("Space", "select"), ("Enter", "edit"), ("Ctrl+S", "save"), ("Esc", "close")],
        t,
        bg,
    );
}

/// What the Login button says, for the chosen adapter and its state.
fn login_label(s: &SettingsView) -> &'static str {
    match (on_plan(s), s.auth.pending, s.auth.signed_in) {
        (true, true, _) => "Cancel",
        (true, false, true) => "Log out",
        (true, false, false) => "Login",
        (false, ..) if s.providers.get(s.provider).is_some_and(|p| p.name == "Local" || p.name == "Ollama") => "No key needed",
        (false, ..) if on_delegate(s) => match s.auth.claude_signed {
            Some(true) => "Switch account",
            Some(false) => "Login",
            None => "Claude Code not found",
        },
        (false, ..) if on_codex(s) => match s.auth.codex_signed {
            Some(true) => "Sign in again",
            Some(false) => "Login",
            None => "Codex not found",
        },
        (false, ..) if on_agy(s) => match s.auth.agy_signed {
            Some(true) => "Sign in again",
            Some(false) => "Login",
            None => "agy not found",
        },
        (false, ..) if on_opencode(s) => "No key needed",
        (false, ..) => "Enter a key",
    }
}

fn on_delegate(s: &SettingsView) -> bool {
    s.providers.get(s.provider).is_some_and(|p| p.name == DELEGATE_PROVIDER)
}

fn on_ollama(s: &SettingsView) -> bool {
    s.providers.get(s.provider).is_some_and(|p| p.name == "Ollama")
}

fn on_own_loop(s: &SettingsView) -> bool {
    !on_delegate(s) && !on_codex(s) && !on_agy(s) && !on_opencode(s)
}

/// Whether a server address is this machine: a loopback host, or localhost (as the Ollama
/// provider's own check).
fn is_local_address(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split('/').next().unwrap_or_default();
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => authority.rsplit_once(':').map_or(authority, |(h, _)| h),
    };
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// A server address as typed: http(s)://host[:port][/path], with no space; its trailing / dropped.
pub fn server_address(typed: &str) -> Result<String, String> {
    let url = typed.trim().trim_end_matches('/');
    let Some((scheme, rest)) = url.split_once("://") else { return Err("An address starts with http:// or https://".to_string()) };
    if scheme != "http" && scheme != "https" {
        return Err(format!("{scheme}:// is not an address of a server: http:// or https://"));
    }
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || url.chars().any(char::is_whitespace) {
        return Err("The address needs a host, and no spaces: http://host:11434".to_string());
    }
    if let Some((_, port)) = authority.rsplit_once(':').filter(|_| !authority.ends_with(']'))
        && port.parse::<u16>().is_err()
    {
        return Err(format!("{port} is not a port"));
    }
    Ok(url.to_string())
}

/// An Ollama server address being typed (CON-190 point 12).
fn address_entry(w: &mut Workspace, k: Key) -> bool {
    let Some(Overlay::Settings(s)) = &mut w.overlay else { return false };
    let Some(typed) = &mut s.auth.address else { return false };
    match k {
        Key::Char(c) => typed.push(c),
        Key::Backspace => {
            typed.pop();
        }
        Key::Esc => s.auth.address = None,
        Key::Enter => match server_address(typed) {
            Ok(url) => {
                s.auth.address = None;
                s.auth.message = vec![format!("Ollama's server: {url}. Its models are read again.")];
                w.outbox.push(Outgoing::ProviderAddress { provider: "Ollama".to_string(), url });
            }
            Err(why) => s.auth.message = vec![why],
        },
        _ => {}
    }
    true
}

fn on_codex(s: &SettingsView) -> bool {
    s.providers.get(s.provider).is_some_and(|p| p.name == CODEX_PROVIDER)
}

fn on_agy(s: &SettingsView) -> bool {
    s.providers.get(s.provider).is_some_and(|p| p.name == AGY_PROVIDER)
}

fn on_opencode(s: &SettingsView) -> bool {
    s.providers.get(s.provider).is_some_and(|p| p.name == OPENCODE_PROVIDER)
}

fn on_plan(s: &SettingsView) -> bool {
    s.providers.get(s.provider).is_some_and(|p| p.name == PLAN_PROVIDER)
}

/// Everything under the provider list that a row's sign-in needs: its state and its button.
/// Returns the first free row.
fn sign_in_rows(f: &mut Frame, r: Rect, mut y: u16, s: &SettingsView, t: &Theme, bg: Color, out: &mut Drawn) -> u16 {
    let a = &s.auth;
    let page_focus = s.focus == SettingsPane::Page;
    let provider = s.providers.get(s.provider).map_or("", |p| p.name.as_str());
    let label = |text: &str| Span::styled(format!("{text:<22}"), Style::default().fg(t.text));
    let status = if on_plan(s) {
        a.plan_status.clone()
    } else if on_delegate(s) {
        // The profile's own Claude Code directory, as `claude auth status` says it (journal#791).
        match (a.claude_signed, &a.claude_note) {
            (Some(true), _) => match &a.claude_account {
                Some(account) => format!("{account}. o signs out only this profile"),
                None => format!("Claude Code signed in for {}. o signs out only this profile", a.profile),
            },
            (_, Some(note)) => format!("Not signed in for {}: {note}", a.profile),
            (Some(false), None) => format!("Not signed in for {}", a.profile),
            (None, _) => "Claude Code could not be asked".to_string(),
        }
    } else if on_codex(s) {
        // The profile's own Codex folder, as `codex login status` says it (journal#913).
        match a.codex_signed {
            Some(true) => format!("Codex signed in for {}. o signs out only this profile", a.profile),
            Some(false) => format!("Not signed in for {}", a.profile),
            None => "Codex is not on this machine".to_string(),
        }
    } else if on_agy(s) {
        match a.agy_signed {
            Some(true) => match &a.agy_account {
                Some(account) => format!("{account}. o signs out"),
                None => "Antigravity signed in. o signs out".to_string(),
            },
            Some(false) => "Not signed in to Antigravity".to_string(),
            None => "Antigravity CLI (agy) is not on this machine".to_string(),
        }
    } else if on_opencode(s) {
        "OpenCode CLI (opencode acp) — free Zen models + your opencode providers".to_string()
    } else { a.keys.iter().find(|(p, _)| p == provider).map_or("not set".to_string(), |(_, w)| format!("key {w}")) };
    text(f, r.x, y, r.width, vec![label("Sign-in"), Span::styled(status, Style::default().fg(if on_plan(s) && a.signed_in { t.success } else { t.text_muted }))], bg);
    y += 1;
    if let Some(entry) = &a.entry {
        let dots = "•".repeat(entry.chars().count());
        text(f, r.x, y, r.width, vec![label("Key"), Span::styled(format!("[ {dots}▏ ]"), Style::default().fg(t.text)), Span::styled("  Enter saves, Esc cancels", Style::default().fg(t.text_muted))], bg);
    } else if let Some(typed) = &a.address {
        text(f, r.x, y, r.width, vec![label("Server"), Span::styled(format!("[ {typed}▏ ]"), Style::default().fg(t.text)), Span::styled("  Enter saves, Esc cancels", Style::default().fg(t.text_muted))], bg);
    } else if on_ollama(s) {
        // Its server, this machine's or another's (CON-190 point 12): Enter changes it, k its key.
        let under = page_focus && s.cursor == s.providers.len();
        let button = Style::default().fg(if under { t.surface } else { t.text }).bg(if under { t.accent } else { t.surface_raised }).add_modifier(Modifier::BOLD);
        let open = if a.ollama_url.starts_with("http://") && !is_local_address(&a.ollama_url) { "  (unencrypted)" } else { "" };
        text(f, r.x, y, r.width, vec![label("Server"), Span::styled(format!("  {}  ", a.ollama_url), button), Span::styled(format!("{open}  Enter changes it, k its key"), Style::default().fg(t.text_muted))], bg);
        out.hits.push(Hit { rect: Rect::new(r.x, y, r.width, 1), target: Target::AuthButton });
    } else {
        let under = page_focus && s.cursor == s.providers.len();
        let button = Style::default().fg(if under { t.surface } else { t.text }).bg(if under { t.accent } else { t.surface_raised }).add_modifier(Modifier::BOLD);
        text(f, r.x, y, r.width, vec![label(""), Span::styled(format!("  {}  ", login_label(s)), button)], bg);
        out.hits.push(Hit { rect: Rect::new(r.x, y, r.width, 1), target: Target::AuthButton });
    }
    y + 2
}

/// The outcome of a sign-in, wrapped: an address is long, and has to stay whole.
fn sign_in_message(f: &mut Frame, r: Rect, mut y: u16, s: &SettingsView, t: &Theme, bg: Color) {
    let width = r.width.max(1) as usize;
    for message in &s.auth.message {
        let chars: Vec<char> = message.chars().collect();
        for part in chars.chunks(width) {
            if y >= r.y + r.height {
                return;
            }
            text(f, r.x, y, r.width, vec![Span::styled(part.iter().collect::<String>(), Style::default().fg(t.text_muted))], bg);
            y += 1;
        }
    }
}

/// A key typed into the key field, which takes every key while it is open.
fn key_entry(w: &mut Workspace, k: Key) -> bool {
    let Some(Overlay::Settings(s)) = &mut w.overlay else { return false };
    let Some(entry) = &mut s.auth.entry else { return false };
    match k {
        Key::Char(c) => entry.push(c),
        Key::Backspace => {
            entry.pop();
        }
        Key::Esc => s.auth.entry = None,
        Key::Enter => {
            let key = s.auth.entry.take().unwrap_or_default();
            if !key.trim().is_empty() {
                let provider = s.providers[s.provider].name.clone();
                w.outbox.push(Outgoing::SaveKey { provider, key: harness_api::Secret::new(key.trim().to_string()) });
            }
        }
        _ => {}
    }
    true
}

/// The sign-in button runs the pipeline of the row chosen.
fn press_sign_in(w: &mut Workspace) {
    let Some(Overlay::Settings(s)) = &mut w.overlay else { return };
    match (on_plan(s), s.auth.pending, s.auth.signed_in) {
        (true, true, _) => w.outbox.push(Outgoing::LoginCancel),
        (true, false, true) => w.outbox.push(Outgoing::Logout),
        (true, false, false) => w.outbox.push(Outgoing::Login),
        // Ollama's server, this machine's or another's (CON-190 point 12).
        (false, ..) if s.providers[s.provider].name == "Ollama" => s.auth.address = Some(s.auth.ollama_url.clone()),
        (false, ..) if s.providers[s.provider].name == "Local" => s.auth.message = vec!["A local model needs no key.".to_string()],
        // Claude Code's own sign-in, in this profile's directory: the terminal is handed to it (CON-123).
        (false, ..) if on_delegate(s) => match s.auth.claude_signed {
            // Signed in: another account, its own login out then in again (journal#802).
            Some(true) => w.outbox.push(Outgoing::ProfileClaudeSwitch { name: s.auth.profile.clone() }),
            Some(false) => w.outbox.push(Outgoing::ProfileClaude { name: s.auth.profile.clone(), login: true }),
            None => s.auth.message = vec!["Claude Code is not on this machine's PATH, or its binary setting is wrong.".to_string()],
        },
        // Codex's own sign-in, in this profile's Codex folder: the terminal is handed to it (journal#913).
        (false, ..) if on_codex(s) => match s.auth.codex_signed {
            Some(_) => w.outbox.push(Outgoing::ProfileCodex { name: s.auth.profile.clone(), login: true }),
            None => s.auth.message = vec!["Codex is not on this machine's PATH.".to_string()],
        },
        // Antigravity's own sign-in: the terminal is handed to `agy login` (ADR 0033).
        (false, ..) if on_agy(s) => match s.auth.agy_signed {
            Some(_) => w.outbox.push(Outgoing::ProfileAgy { name: s.auth.profile.clone(), login: true }),
            None => s.auth.message = vec!["Antigravity CLI (agy) is not on this machine's PATH.".to_string()],
        },
        (false, ..) if on_opencode(s) => {
            s.auth.message = vec!["OpenCode runs Zen free models with no key, or any provider signed in via `opencode auth login`.".to_string()];
        }
        (false, ..) => s.auth.entry = Some(String::new()),
    }
}

/// The model row: the name, or what it takes to get one.
fn model_value(s: &SettingsView, t: &Theme) -> Vec<Span<'static>> {
    let (muted, strong) = (Style::default().fg(t.text_muted), Style::default().fg(t.text).add_modifier(Modifier::BOLD));
    if s.editing_model {
        return vec![Span::styled("[ ", muted), Span::styled(format!("{}▏", s.model), strong), Span::styled(" ]", muted)];
    }
    if s.model.is_empty() {
        let hint = if on_plan(s) { "sign in to see this plan's models" } else { "Enter types a model's name" };
        return vec![Span::styled(format!("[ {hint} ]"), muted)];
    }
    let list = models_for(s);
    let arrow = if list.is_empty() { " ]" } else { " ▾ ]" };
    let detail = list.into_iter().find(|m| m.id == s.model).map_or(String::new(), |m| m.detail);
    let more = if detail.is_empty() { String::new() } else { format!("  {detail}") };
    vec![Span::styled("[ ", muted), Span::styled(s.model.clone(), strong), Span::styled(arrow, muted), Span::styled(more, muted)]
}

/// The models the chosen provider offers, as far as is known.
fn models_for(s: &SettingsView) -> Vec<ModelChoice> {
    let row = s.providers.get(s.provider).map_or("", |p| p.name.as_str());
    if row == PLAN_PROVIDER {
        return s.auth.models.clone();
    }
    let listed = s.auth.provider_models.iter().find(|(p, _)| p == row).map_or(Vec::new(), |(_, m)| m.clone());
    // Anthropic's list needs a key too; until there is one, the models the harness knows.
    if listed.is_empty() && (row == "Anthropic API" || row == DELEGATE_PROVIDER) {
        return MODELS.iter().map(|m| ModelChoice { id: m.to_string(), detail: String::new(), context: None }).collect();
    }
    // Until `agy models` answers in the background (or after `--handoff` / offline), the built-in
    // Antigravity catalog lets the dropdown unfold immediately on click or Enter (journal#2539).
    if listed.is_empty() && row == AGY_PROVIDER {
        return AGY_MODELS
            .iter()
            .map(|(id, detail, ctx)| ModelChoice { id: (*id).to_string(), detail: (*detail).to_string(), context: Some(*ctx) })
            .collect();
    }
    if listed.is_empty() && row == OPENCODE_PROVIDER {
        return OPENCODE_FREE_MODELS
            .iter()
            .map(|(id, detail, ctx)| ModelChoice { id: (*id).to_string(), detail: (*detail).to_string(), context: Some(*ctx) })
            .collect();
    }
    listed
}

/// Keeps the model one the chosen provider has: its first, or none until a list or a name comes.
/// A name typed for a provider with no list yet stays.
pub fn fit_model(s: &mut SettingsView) {
    let list = models_for(s);
    if list.iter().any(|m| m.id == s.model) {
        return;
    }
    let has = |known: &[ModelChoice]| known.iter().any(|m| m.id == s.model);
    let elsewhere = MODELS.iter().any(|m| *m == s.model)
        || AGY_MODELS.iter().any(|(m, _, _)| *m == s.model)
        || OPENCODE_FREE_MODELS.iter().any(|(m, _, _)| *m == s.model)
        || has(&s.auth.models)
        || s.auth.provider_models.iter().any(|(_, m)| has(m));
    match list.first() {
        Some(first) => s.model = first.id.clone(),
        None if elsewhere || on_plan(s) => s.model.clear(),
        None => {}
    }
}

/// Why the adapter and model cannot be changed right now (CON-79).
const RUN_ON: &str = "A run is on: the adapter and model can be changed when it ends.";

/// A provider row chosen. A disabled one answers with a toast and changes nothing.
fn choose_provider(w: &mut Workspace, i: usize) {
    let Some(Overlay::Settings(s)) = &mut w.overlay else { return };
    if s.run_on {
        w.toast = Some(system_toast(RUN_ON));
        return;
    }
    if let Some(why) = s.providers[i].disabled.clone() {
        w.toast = Some(system_toast(&why));
        return;
    }
    s.provider = i;
    fit_model(s);
    s.context = chosen_context(s);
    if on_opencode(s) {
        (s.delegate_own, s.delegate_skip) = s.auth.opencode_row;
    } else if on_agy(s) {
        (s.delegate_own, s.delegate_skip) = s.auth.agy_row;
    } else if on_delegate(s) {
        (s.delegate_own, s.delegate_skip) = s.auth.delegate_row;
    } else if on_own_loop(s) {
        s.delegate_skip = s.auth.own_loop_skip;
    }
    save_now(w);
}

/// Cursor index of the first harness hook toggle on the Provider page (CON-234 amended).
fn hooks_cursor_base(s: &SettingsView) -> usize {
    s.providers.len()
        + if on_delegate(s) || on_agy(s) || on_opencode(s) {
            8
        } else if on_own_loop(s) {
            7
        } else {
            6
        }
}

/// Toggles hook `idx` (`harness_api::HARNESS_HOOKS`) in `s.hooks_off`.
fn toggle_hook(s: &mut SettingsView, idx: usize) {
    let Some((id, _)) = harness_api::HARNESS_HOOKS.get(idx) else { return };
    if let Some(pos) = s.hooks_off.iter().position(|h| h == id) {
        s.hooks_off.remove(pos);
    } else {
        s.hooks_off.push((*id).to_string());
    }
    s.auth.hooks_off = s.hooks_off.clone();
}

/// What is chosen on the Provider page is saved to the window's profile at once, the settings
/// staying open (journal#806). A model still to be typed waits for its name.
fn save_now(w: &mut Workspace) {
    let Some(Overlay::Settings(s)) = &mut w.overlay else { return };
    if !w.live || s.run_on || (s.model.trim().is_empty() && !on_codex(s) && !on_agy(s) && !on_opencode(s)) {
        return;
    }
    s.saved = (s.provider, s.model.clone());
    s.saved_context = s.context;
    s.saved_delegate = (s.delegate_own, s.delegate_skip);
    s.saved_prompt_load = s.prompt_load;
    s.saved_hooks_off = s.hooks_off.clone();
    w.outbox.push(Outgoing::SaveSettings {
        provider: s.providers[s.provider].name.clone(),
        model: s.model.clone(),
        context: s.context,
        delegate: (s.delegate_own, s.delegate_skip),
        prompt_load: s.prompt_load,
        hooks_off: s.hooks_off.clone(),
    });
}

fn provider_page(f: &mut Frame, r: Rect, s: &SettingsView, t: &Theme, bg: Color, out: &mut Drawn) {
    // A sign-in under way has the page to itself: its address has to fit.
    if s.auth.pending {
        text(f, r.x, r.y, r.width, vec![Span::styled("Signing in to your ChatGPT plan.", Style::default().fg(t.text_muted))], bg);
        let y = sign_in_rows(f, r, r.y + 2, s, t, bg, out);
        sign_in_message(f, r, y, s, t, bg);
        return;
    }
    text(f, r.x, r.y, r.width, vec![Span::styled("Select the model adapter and defaults.", Style::default().fg(t.text_muted))], bg);
    let shipped = s.providers.iter().filter(|p| !p.local_build).count();
    let rows = s.providers.len() as u16 + u16::from(shipped < s.providers.len());
    let group = modal(f, Rect::new(r.x, r.y + 2, r.width, rows + 2), t.border_subtle, bg);
    let page_focus = s.focus == SettingsPane::Page;
    let mut y = group.y;
    for (i, p) in s.providers.iter().enumerate() {
        if i == shipped {
            text(f, group.x + 1, y, group.width - 2, vec![Span::styled("─".repeat(group.width as usize - 2), Style::default().fg(t.border_subtle))], bg);
            y += 1;
        }
        let under = page_focus && s.cursor == i;
        let row_bg = if under { t.surface_raised } else { bg };
        let radio = if s.provider == i {
            vec![Span::styled(" ( ", Style::default().fg(t.text)), Span::styled("●", Style::default().fg(t.success)), Span::styled(" )  ", Style::default().fg(t.text))]
        } else {
            vec![Span::styled(" (   )  ", Style::default().fg(t.text_muted))]
        };
        let mut spans = radio;
        spans.push(Span::styled(p.name.clone(), Style::default().fg(t.text).add_modifier(if s.provider == i { Modifier::BOLD } else { Modifier::empty() })));
        // The description only for the row under the cursor, where there is room for it.
        if under && !p.local_build && p.disabled.is_none() {
            spans.push(Span::styled(format!("   {}", p.description), Style::default().fg(t.text_muted)));
        }
        let row = Rect::new(group.x, y, group.width, 1);
        if let Some(reason) = &p.disabled {
            // Dim, always with its reason, and no radio to fill.
            let dim = Style::default().fg(t.text_muted);
            spans = vec![Span::styled(" (   )  ", dim), Span::styled(p.name.clone(), dim), Span::styled(format!("   {reason}"), dim)];
        } else if s.run_on {
            // Dim, keeping which one it is on, and why only under the cursor.
            let dim = Style::default().fg(t.text_muted);
            let radio = if s.provider == i { " ( ● )  " } else { " (   )  " };
            spans = vec![Span::styled(radio, dim), Span::styled(p.name.clone(), dim)];
            if under {
                spans.push(Span::styled(format!("   {RUN_ON}"), dim));
            }
        }
        text(f, row.x, row.y, row.width, spans, row_bg);
        if p.local_build {
            let pill = crate::transcript::pill_spans("local build", t.text, t.surface_raised, row_bg);
            let pw: u16 = 13;
            f.render_widget(Paragraph::new(Line::from(pill)), Rect::new(row.x + row.width - pw - 1, y, pw, 1));
        }
        out.hits.push(Hit { rect: row, target: Target::Provider(i) });
        y += 1;
    }
    // The chosen row's sign-in, then its fields.
    let mut y = sign_in_rows(f, r, group.y + group.height + 1, s, t, bg, out);
    let model_y = y;
    let n = s.providers.len() + 1;
    let field = |label: &str, value: Vec<Span<'static>>, idx: usize| {
        let under = page_focus && s.cursor == n + idx;
        let mut spans = vec![Span::styled(format!("{label:<22}"), Style::default().fg(t.text))];
        spans.extend(value);
        (spans, if under { t.surface_raised } else { bg })
    };
    let bracket = |v: String, arrow: bool| {
        vec![
            Span::styled("[ ", Style::default().fg(t.text_muted)),
            Span::styled(v, Style::default().fg(t.text).add_modifier(Modifier::BOLD)),
            Span::styled(if arrow { " ▾ ]" } else { " ]" }, Style::default().fg(t.text_muted)),
        ]
    };
    let check = if s.fallback {
        vec![Span::styled("[", Style::default().fg(t.text_muted)), Span::styled("x", Style::default().fg(t.success).add_modifier(Modifier::BOLD)), Span::styled("]  Enabled", Style::default().fg(t.text))]
    } else {
        vec![Span::styled("[ ]  Disabled", Style::default().fg(t.text_muted))]
    };
    let prompt_load_y = model_y + 1;
    let context_y = model_y + 3;
    for (row_idx, (spans, row_bg)) in [
        field("Default model", model_value(s, t), 0),
        field("Prompt load", bracket(s.prompt_load.label().to_string(), true), 1),
        field("Context window", bracket(context_label(s.context), true), 2),
        field("Timeout", bracket(format!("{}s", s.timeout_s), false), 3),
        field("Fallback on error", check, 4),
    ]
    .into_iter()
    .enumerate()
    {
        if y >= r.y + r.height {
            break;
        }
        text(f, r.x, y, r.width, spans, row_bg);
        y += 1;
        if row_idx == 1 && y < r.y + r.height {
            let full = s.prompt_load.help();
            let hint = if r.width as usize >= 2 + full.chars().count() { full } else { s.prompt_load.short_help() };
            text(f, r.x, y, r.width, vec![Span::styled(format!("  {hint}"), Style::default().fg(t.text_muted))], bg);
            y += 1;
        }
    }
    out.hits.push(Hit { rect: Rect::new(r.x, model_y, r.width, 1), target: Target::ModelRow });
    out.hits.push(Hit { rect: Rect::new(r.x, prompt_load_y, r.width, 1), target: Target::PromptLoadRow });
    out.hits.push(Hit { rect: Rect::new(r.x, context_y, r.width, 1), target: Target::ContextRow });
    if on_delegate(s) || on_agy(s) || on_opencode(s) {
        let n = s.providers.len() + 1;
        let tick = |on: bool, words: &str| -> Vec<Span<'static>> {
            vec![Span::styled(if on { "[x]" } else { "[ ]" }, Style::default().fg(if on { t.success } else { t.text_muted })), Span::styled(format!("  {words}"), Style::default().fg(if on { t.text } else { t.text_muted }))]
        };
        for (i, (label, spans, target)) in [
            ("Your environment", tick(s.delegate_own, "your hooks, skills, servers and browser"), Target::DelegateOwn),
            ("No permission prompts", tick(s.delegate_skip, "it may do anything, as you can yourself"), Target::DelegateSkip),
        ].into_iter().enumerate() {
            if y >= r.y + r.height {
                break;
            }
            let under = page_focus && s.cursor == n + 5 + i;
            let mut row = vec![Span::styled(format!("{label:<22}"), Style::default().fg(t.text))];
            row.extend(spans);
            text(f, r.x, y, r.width, row, if under { t.surface_raised } else { bg });
            out.hits.push(Hit { rect: Rect::new(r.x, y, r.width, 1), target });
            y += 1;
        }
    } else if on_own_loop(s) && y < r.y + r.height {
        let n = s.providers.len() + 1;
        let on = s.delegate_skip;
        let under = page_focus && s.cursor == n + 5;
        let mut row = vec![Span::styled(format!("{:<22}", "No permission prompts"), Style::default().fg(t.text))];
        row.push(Span::styled(if on { "[x]" } else { "[ ]" }, Style::default().fg(if on { t.success } else { t.text_muted })));
        row.push(Span::styled("  auto-approve all tool calls without asking", Style::default().fg(if on { t.text } else { t.text_muted })));
        text(f, r.x, y, r.width, row, if under { t.surface_raised } else { bg });
        out.hits.push(Hit { rect: Rect::new(r.x, y, r.width, 1), target: Target::DelegateSkip });
        y += 1;
    }
    if on_opencode(s) && y < r.y + r.height {
        text(f, r.x, y, r.width, vec![Span::styled(OPENCODE_PRIVACY_NOTE, Style::default().fg(t.text_muted))], bg);
        y += 1;
    }
    // Selective harness hook toggles (CON-234 amended): compact 2x3 grid alongside Prompt load.
    let hooks_base = hooks_cursor_base(s);
    let label_w: u16 = 22;
    let avail_w = r.width.saturating_sub(label_w);
    let col_w = (avail_w / 2).max(18);
    let mut focused_hook_desc: Option<&str> = None;
    for (row_i, chunk) in harness_api::HARNESS_HOOKS.chunks(2).enumerate() {
        if y >= r.y + r.height {
            break;
        }
        let label = if row_i == 0 { "Harness hooks" } else { "" };
        text(f, r.x, y, label_w.min(r.width), vec![Span::styled(format!("{label:<22}"), Style::default().fg(t.text))], bg);
        for (col_i, (id, desc)) in chunk.iter().enumerate() {
            let idx = row_i * 2 + col_i;
            let on = !s.hooks_off.iter().any(|h| h == id);
            let under = page_focus && s.cursor == hooks_base + idx;
            if under {
                focused_hook_desc = Some(desc);
            }
            let cell_x = r.x + label_w + (col_i as u16) * col_w;
            if cell_x >= r.x + r.width {
                continue;
            }
            let w_here = col_w.min((r.x + r.width).saturating_sub(cell_x));
            let cell_bg = if under { t.surface_raised } else { bg };
            let spans = vec![
                Span::styled(if on { "[x]" } else { "[ ]" }, Style::default().fg(if on { t.success } else { t.text_muted })),
                Span::styled(format!(" {id}"), Style::default().fg(if on { t.text } else { t.text_muted })),
            ];
            text(f, cell_x, y, w_here, spans, cell_bg);
            out.hits.push(Hit { rect: Rect::new(cell_x, y, w_here, 1), target: Target::HookToggle(idx) });
        }
        y += 1;
    }
    if let Some(desc) = focused_hook_desc
        && y < r.y + r.height
    {
        text(f, r.x, y, r.width, vec![Span::styled(format!("  {desc}"), Style::default().fg(t.text_muted))], bg);
        y += 1;
    }
    sign_in_message(f, r, y + 1, s, t, bg);
    if let Some(at) = s.context_menu {
        context_dropdown(f, r, context_y, at, s, t, out);
    }
    if let Some(at) = s.prompt_load_menu {
        prompt_load_dropdown(f, r, prompt_load_y, at, s, t, out);
    }
    if let Some(at) = s.model_menu {
        model_dropdown(f, r, model_y, at, s, t, out);
    }
}

/// The open list of harness prompt load tiers, under its row (CON-234).
fn prompt_load_dropdown(f: &mut Frame, r: Rect, row_y: u16, at: usize, s: &SettingsView, t: &Theme, out: &mut Drawn) {
    let items = harness_api::PromptLoad::ALL;
    // 3 option rows + 1 help row for the highlighted tier inside the modal.
    let inner_h = (items.len() as u16 + 1).min(r.height.saturating_sub(2).max(1));
    let h = inner_h + 2;
    let top = (row_y + 1).min((r.y + r.height).saturating_sub(h));
    let inner = modal(f, Rect::new(r.x, top, r.width, h), t.accent_line, t.surface);
    let label_w = items.iter().map(|tier| tier.label().chars().count()).max().unwrap_or(0) + 2;
    for (i, tier) in items.iter().enumerate() {
        let y = inner.y + i as u16;
        if y >= inner.y + inner.height {
            break;
        }
        let under = i == at;
        let row_bg = if under { t.surface_raised } else { t.surface };
        let current = if *tier == s.prompt_load { "● " } else { "  " };
        let spans = vec![
            Span::styled(format!(" {current}"), Style::default().fg(t.success)),
            Span::styled(format!("{:<label_w$}", tier.label()), Style::default().fg(t.text).add_modifier(if under { Modifier::BOLD } else { Modifier::empty() })),
            Span::styled(tier.short_help(), Style::default().fg(t.text_muted)),
        ];
        let rect = Rect::new(inner.x, y, inner.width, 1);
        text(f, rect.x, rect.y, rect.width, spans, row_bg);
        out.hits.push(Hit { rect, target: Target::PromptLoadChoice(i) });
    }
    let help_y = inner.y + items.len() as u16;
    if help_y < inner.y + inner.height {
        let hovered = harness_api::PromptLoad::from_index(at);
        text(f, inner.x, help_y, inner.width, vec![Span::styled(format!(" {}", hovered.help()), Style::default().fg(t.text_muted))], t.surface);
    }
}

/// The open list of context windows, under its row.
fn context_dropdown(f: &mut Frame, r: Rect, row_y: u16, at: usize, s: &SettingsView, t: &Theme, out: &mut Drawn) {
    let shown = (CONTEXT_WINDOWS.len() as u16).min(r.height.saturating_sub(2).max(1));
    let top = (row_y + 1).min((r.y + r.height).saturating_sub(shown + 2));
    let inner = modal(f, Rect::new(r.x, top, r.width, shown + 2), t.accent_line, t.surface);
    let first = at.saturating_sub(shown as usize - 1);
    for (row, (i, window)) in CONTEXT_WINDOWS.iter().enumerate().skip(first).take(shown as usize).enumerate() {
        let y = inner.y + row as u16;
        let under = i == at;
        let row_bg = if under { t.surface_raised } else { t.surface };
        let current = if *window == s.context { "● " } else { "  " };
        let detail = if window.is_none() { "what the server or the model says" } else { "" };
        let spans = vec![
            Span::styled(format!(" {current}"), Style::default().fg(t.success)),
            Span::styled(format!("{:<8}", context_label(*window)), Style::default().fg(t.text).add_modifier(if under { Modifier::BOLD } else { Modifier::empty() })),
            Span::styled(detail, Style::default().fg(t.text_muted)),
        ];
        let rect = Rect::new(inner.x, y, inner.width, 1);
        text(f, rect.x, rect.y, rect.width, spans, row_bg);
        out.hits.push(Hit { rect, target: Target::ContextChoice(i) });
    }
}

/// The open list of models, under the model row, each with what it costs.
fn model_dropdown(f: &mut Frame, r: Rect, row_y: u16, at: usize, s: &SettingsView, t: &Theme, out: &mut Drawn) {
    let list = models_for(s);
    let shown = (list.len() as u16).min(r.height.saturating_sub(2).max(1)).min(10);
    let h = shown + 2;
    let top = (row_y + 1).min((r.y + r.height).saturating_sub(h));
    let inner = modal(f, Rect::new(r.x, top, r.width, h), t.accent_line, t.surface);
    let first = at.saturating_sub(shown as usize - 1);
    let id_w = list.iter().map(|m| m.id.chars().count()).max().unwrap_or(0) + 2;
    for (row, (i, choice)) in list.iter().enumerate().skip(first).take(shown as usize).enumerate() {
        let y = inner.y + row as u16;
        let under = i == at;
        let row_bg = if under { t.surface_raised } else { t.surface };
        let current = if choice.id == s.model { "● " } else { "  " };
        let spans = vec![
            Span::styled(format!(" {current}"), Style::default().fg(t.success)),
            Span::styled(format!("{:<id_w$}", choice.id), Style::default().fg(t.text).add_modifier(if under { Modifier::BOLD } else { Modifier::empty() })),
            Span::styled(choice.detail.clone(), Style::default().fg(t.text_muted)),
        ];
        let rect = Rect::new(inner.x, y, inner.width, 1);
        text(f, rect.x, rect.y, rect.width, spans, row_bg);
        out.hits.push(Hit { rect, target: Target::ModelChoice(i) });
    }
}

/// What a key does while an overlay is open. Returns None when no overlay is open.
pub fn key(w: &mut Workspace, k: Key) -> Option<Outcome> {
    // The conversation editor takes every key while it is open (CON-189).
    if matches!(w.overlay, Some(Overlay::ChatEdit(_))) {
        crate::chat_edit::key(w, k);
        return Some(Outcome::Stay);
    }
    if let Some(Overlay::Settings(s)) = &mut w.overlay {
        if s.telegram.editing {
            let p = &mut s.telegram;
            let field = if p.cursor == 0 { &mut p.token } else { &mut p.users };
            match k {
                Key::Char(c) => field.push(c),
                Key::Backspace => {
                    field.pop();
                }
                Key::Enter | Key::Esc => p.editing = false,
                _ => {}
            }
            return Some(Outcome::Stay);
        }
        if s.editing_model {
            match k {
                Key::Char(c) => s.model.push(c),
                Key::Backspace => {
                    s.model.pop();
                }
                Key::Enter | Key::Esc => s.editing_model = false,
                _ => {}
            }
            return Some(Outcome::Stay);
        }
        if let Some(at) = s.model_menu {
            let list = models_for(s);
            match k {
                Key::Up => s.model_menu = Some(at.saturating_sub(1)),
                Key::Down => s.model_menu = Some((at + 1).min(list.len().saturating_sub(1))),
                Key::Enter | Key::Char(' ') => {
                    if let Some(choice) = list.get(at) {
                        s.model = choice.id.clone();
                    }
                    s.model_menu = None;
                    save_now(w);
                }
                Key::Esc => s.model_menu = None,
                _ => {}
            }
            return Some(Outcome::Stay);
        }
        if let Some(at) = s.prompt_load_menu {
            match k {
                Key::Up => s.prompt_load_menu = Some(at.saturating_sub(1)),
                Key::Down => s.prompt_load_menu = Some((at + 1).min(harness_api::PromptLoad::ALL.len() - 1)),
                Key::Enter | Key::Char(' ') => {
                    s.prompt_load = harness_api::PromptLoad::from_index(at);
                    s.prompt_load_menu = None;
                    save_now(w);
                }
                Key::Esc => s.prompt_load_menu = None,
                _ => {}
            }
            return Some(Outcome::Stay);
        }
        if let Some(at) = s.context_menu {
            match k {
                Key::Up => s.context_menu = Some(at.saturating_sub(1)),
                Key::Down => s.context_menu = Some((at + 1).min(CONTEXT_WINDOWS.len() - 1)),
                Key::Enter | Key::Char(' ') => {
                    s.context = CONTEXT_WINDOWS[at];
                    s.context_menu = None;
                    save_now(w);
                }
                Key::Esc => s.context_menu = None,
                _ => {}
            }
            return Some(Outcome::Stay);
        }
        if key_entry(w, k) || address_entry(w, k) {
            return Some(Outcome::Stay);
        }
    }
    let overlay = w.overlay.as_mut()?;
    match overlay {
        // Taken at the top of this function.
        Overlay::ChatEdit(_) => {}
        Overlay::Leave(l) => {
            let open = |i: usize| !l.local || i == 0;
            match k {
                Key::Up | Key::Left => l.cursor = (0..l.cursor).rev().find(|i| open(*i)).unwrap_or(l.cursor),
                Key::Down | Key::Right | Key::Tab => l.cursor = (l.cursor + 1..4).find(|i| open(*i)).unwrap_or(l.cursor),
                Key::Char(' ') if !l.local => l.remember = !l.remember,
                Key::Char(c @ '1'..='4') => return Some(leave_with(w, c as usize - '1' as usize)),
                Key::Enter => {
                    let at = l.cursor;
                    return Some(leave_with(w, at));
                }
                Key::Esc => w.overlay = None,
                _ => {}
            }
        }
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == BEHAVIOUR_SECTION) && !matches!(k, Key::Esc) && (s.focus == SettingsPane::Page || matches!(k, Key::Ctrl('s'))) => {
            let p = &mut s.behaviour;
            match k {
                Key::Tab | Key::Left | Key::Right => s.focus = SettingsPane::Sections,
                Key::Up => p.cursor = 0,
                Key::Down => p.cursor = 1,
                Key::Char(' ') | Key::Enter if p.cursor == 0 => {
                    let choices = exit_choices();
                    let at = choices.iter().position(|(name, _)| *name == p.on_exit).unwrap_or(0);
                    p.on_exit = choices[(at + 1) % choices.len()].0.clone();
                }
                Key::Char(' ') | Key::Enter => {
                    let at = crate::model::LEAVES.iter().position(|(name, _, _)| *name == p.on_loss).unwrap_or(2);
                    p.on_loss = crate::model::LEAVES[(at + 1) % 4].0.to_string();
                }
                Key::Ctrl('s') => {
                    p.status = "Saved.".to_string();
                    w.outbox.push(Outgoing::SaveBehaviour { on_exit: p.on_exit.clone(), on_loss: p.on_loss.clone() });
                }
                _ => {}
            }
        }
        Overlay::Permission(p) => {
            let chosen = match k {
                Key::Left | Key::Up => {
                    p.choice = (p.choice + 2) % 3;
                    None
                }
                Key::Right | Key::Down | Key::Tab => {
                    p.choice = (p.choice + 1) % 3;
                    None
                }
                Key::Char(c @ '1'..='3') => Some(c as usize - '1' as usize),
                Key::Enter => Some(p.choice),
                Key::Esc => Some(2),
                _ => None,
            };
            if let Some(i) = chosen {
                answer(w, i);
            }
        }
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == VOICE_SECTION) && s.voice.menu.is_some() && matches!(k, Key::Esc) => s.voice.menu = None,
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == VOICE_SECTION) && !matches!(k, Key::Esc) && (s.focus == SettingsPane::Page || matches!(k, Key::Ctrl('s'))) => {
            if matches!(k, Key::Tab | Key::Left) && s.voice.menu.is_none() {
                s.focus = SettingsPane::Sections;
            } else {
                voice_key(&mut s.voice, k, &mut w.outbox);
            }
        }
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == "Telegram") && !matches!(k, Key::Esc) && (s.focus == SettingsPane::Page || matches!(k, Key::Ctrl('s'))) => {
            let p = &mut s.telegram;
            match k {
                Key::Tab | Key::Left | Key::Right => s.focus = SettingsPane::Sections,
                Key::Up => p.cursor = 0,
                Key::Down => p.cursor = 1,
                Key::Enter | Key::Char('e') => p.editing = true,
                Key::Ctrl('s') => match parse_users(&p.users) {
                    Ok(users) => {
                        let token = Some(p.token.trim().to_string()).filter(|t| !t.is_empty());
                        p.token_saved |= token.is_some();
                        p.token.clear();
                        p.users = users.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
                        p.status = "Saved. The channel is starting over.".to_string();
                        w.outbox.push(Outgoing::SaveTelegram { token, users });
                    }
                    Err(bad) => p.status = format!("\"{bad}\" is not a user id: ids are numbers."),
                },
                _ => {}
            }
        }
        // The Profiles tab: Esc leaves what it is doing before it closes the window.
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == PROFILES_SECTION) && s.focus == SettingsPane::Page && (!matches!(k, Key::Esc) || s.profiles.mode != ProfilesMode::List) => {
            if matches!(k, Key::Tab | Key::Left) && s.profiles.mode == ProfilesMode::List && s.profiles.button.is_none() {
                s.focus = SettingsPane::Sections;
            } else {
                profiles_key(&mut s.profiles, k, &mut w.outbox);
                open_provider_if_asked(s);
            }
        }
        // The Policy tab (CON-252): Zero Trust boolean toggle, approver, on_danger, reviewer model.
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == POLICY_SECTION) && (s.focus == SettingsPane::Page || matches!(k, Key::Ctrl('s'))) && (!matches!(k, Key::Esc) || s.policy.editing) => {
            if matches!(k, Key::Tab | Key::Left) && !s.policy.editing {
                s.focus = SettingsPane::Sections;
            } else {
                policy_key(&mut s.policy, k, &mut w.outbox);
            }
        }
        // The Protocols tab (CON-242 amended): Esc leaves Editing/Deleting before closing Settings.
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == PROTOCOLS_SECTION) && s.focus == SettingsPane::Page && (!matches!(k, Key::Esc) || s.protocols.mode != ProtocolsMode::List) => {
            if matches!(k, Key::Tab | Key::Left) && s.protocols.mode == ProtocolsMode::List && s.protocols.button.is_none() {
                s.focus = SettingsPane::Sections;
            } else {
                protocols_key(&mut s.protocols, k, &mut w.outbox);
            }
        }
        // The Chats tab: Esc leaves loading before it closes the window (CON-171).
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == CHATS_SECTION) && s.focus == SettingsPane::Page && (!matches!(k, Key::Esc) || s.chats.loading) => {
            if matches!(k, Key::Tab | Key::Left) && !s.chats.loading {
                s.focus = SettingsPane::Sections;
            } else {
                chats_key(&mut s.chats, k, &mut w.outbox);
            }
        }
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == GAMES_SECTION) && !matches!(k, Key::Esc) && (s.focus == SettingsPane::Page || matches!(k, Key::Ctrl('s'))) => {
            let p = &mut s.games;
            match k {
                Key::Tab | Key::Left | Key::Right => s.focus = SettingsPane::Sections,
                Key::Up => p.cursor = 0,
                Key::Down => p.cursor = 1,
                Key::Char(' ') | Key::Enter => {
                    if p.cursor == 0 {
                        p.enabled = !p.enabled;
                    } else {
                        p.texas_holdem = !p.texas_holdem;
                    }
                }
                Key::Ctrl('s') => {
                    p.status = "Saved.".to_string();
                    w.outbox.push(Outgoing::SaveGames { enabled: p.enabled, texas_holdem: p.texas_holdem });
                }
                _ => {}
            }
        }
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == TEAM_SECTION) && s.focus == SettingsPane::Page && !(matches!(k, Key::Esc) && s.team.mode == crate::model::TeamMode::Browse && s.team.token.is_none()) => {
            use crate::model::TeamMode;
            let p = &mut s.team;
            let rows = p.members.len() + p.feed.len();
            // A new token's box: Enter or Esc closes it, and it is gone.
            if p.token.is_some() {
                if matches!(k, Key::Enter | Key::Esc) {
                    p.token = None;
                }
            } else {
            match (&p.mode, k) {
                (TeamMode::Browse, Key::Tab | Key::Left | Key::Right) => s.focus = SettingsPane::Sections,
                (TeamMode::Browse, Key::Up) => p.cursor = p.cursor.saturating_sub(1),
                (TeamMode::Browse, Key::Down) if p.cursor + 1 < rows => p.cursor += 1,
                (TeamMode::Browse, Key::Char('a')) => {
                    p.mode = TeamMode::AddMember { admin: false };
                    p.typed.clear();
                }
                (TeamMode::Browse, Key::Char('A')) => {
                    p.mode = TeamMode::AddMember { admin: true };
                    p.typed.clear();
                }
                (TeamMode::Browse, Key::Char('x')) if p.cursor < p.members.len() => p.mode = TeamMode::ConfirmRemove,
                (TeamMode::Browse, Key::Char('p')) => {
                    p.mode = TeamMode::Project;
                    p.typed.clear();
                }
                (TeamMode::Browse, Key::Char('r')) => {
                    p.status = "Asking again…".to_string();
                    w.outbox.push(Outgoing::TeamRefresh);
                }
                (TeamMode::Browse, Key::Char(' ')) if p.cursor >= p.members.len() => {
                    if let Some((kind, how)) = p.feed.get_mut(p.cursor - p.members.len()) {
                        *how = match how.as_str() {
                            "wake" => "wait",
                            "wait" => "off",
                            _ => "wake",
                        }
                        .to_string();
                        w.outbox.push(Outgoing::TeamFeed { kind: kind.clone(), how: how.clone() });
                    }
                }
                (TeamMode::ConfirmRemove, Key::Char('y')) => {
                    if let Some(m) = p.members.get(p.cursor) {
                        w.outbox.push(Outgoing::TeamRemoveMember { name: m.name.clone() });
                    }
                    p.mode = TeamMode::Browse;
                }
                (TeamMode::ConfirmRemove, _) => p.mode = TeamMode::Browse,
                (TeamMode::AddMember { .. } | TeamMode::Project, Key::Esc) => p.mode = TeamMode::Browse,
                (TeamMode::AddMember { .. } | TeamMode::Project, Key::Backspace) => {
                    p.typed.pop();
                }
                (TeamMode::AddMember { .. } | TeamMode::Project, Key::Char(c)) if p.typed.len() < 400 => p.typed.push(c),
                (TeamMode::AddMember { admin }, Key::Enter) => {
                    w.outbox.push(Outgoing::TeamAddMember { name: p.typed.trim().to_string(), admin: *admin });
                    p.mode = TeamMode::Browse;
                }
                (TeamMode::Project, Key::Enter) => {
                    if p.typed.trim().is_empty() {
                        p.status = "The project's git remote, such as git@github.com:acme/app.git.".to_string();
                    } else {
                        w.outbox.push(Outgoing::TeamProject { remote: p.typed.trim().to_string() });
                        p.mode = TeamMode::Browse;
                    }
                }
                _ => {}
            }
            }
        }
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == PIPELINES_SECTION) && !matches!(k, Key::Esc) && (s.focus == SettingsPane::Page || matches!(k, Key::Ctrl('s'))) => {
            let p = &mut s.pipelines;
            match k {
                Key::Tab | Key::Left | Key::Right if !p.editing => s.focus = SettingsPane::Sections,
                Key::Char(c) if c.is_ascii_digit() && p.typed.len() < 5 => {
                    if !p.editing {
                        p.editing = true;
                        p.typed.clear();
                    }
                    p.typed.push(c);
                }
                Key::Backspace if p.editing => {
                    p.typed.pop();
                }
                Key::Enter | Key::Ctrl('s') => {
                    let days = if p.editing { p.typed.parse::<u64>().unwrap_or(0) } else { p.keep_days };
                    if days == 0 {
                        p.status = "A number of days, 1 or more.".to_string();
                    } else {
                        p.keep_days = days;
                        p.editing = false;
                        p.status = "Saved.".to_string();
                        w.outbox.push(Outgoing::SavePipelineRetention { days });
                    }
                }
                _ => {}
            }
        }
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == JOURNAL_SECTION) && !matches!(k, Key::Esc) && (s.focus == SettingsPane::Page || matches!(k, Key::Ctrl('s'))) => {
            let p = &mut s.journal;
            let current_tracker = |p: &crate::model::JournalPage| crate::model::TRACKERS.get(p.tracker).copied().unwrap_or(("github", true)).0;
            let commit_edit = |p: &mut crate::model::JournalPage| {
                if p.editing {
                    p.editing = false;
                    let is_secret = matches!(p.cursor, 2 | 10);
                    let val = if is_secret { p.typed.clone() } else { p.typed.trim().to_string() };
                    match p.cursor {
                        1 => {
                            if current_tracker(p) == "github" {
                                p.gh_dir = val;
                            } else {
                                p.place = val;
                            }
                        }
                        2 => p.token = val,
                        3 => p.site_url = val,
                        4 => p.email = val,
                        7 => p.adapter_url = val,
                        8 => p.adapter_database = val,
                        9 => p.adapter_user = val,
                        10 => p.adapter_password = val,
                        _ => {}
                    }
                }
            };
            let cycle_adapter = |p: &mut crate::model::JournalPage| {
                if p.adapters.len() <= 1 {
                    p.status = "Only built-in `sqlite` is installed; create an adapter with `multitool journal adapter new postgres` or `neo4j`.".to_string();
                    return;
                }
                let prev = p.selected_adapter_row();
                p.adapter_index = (p.adapter_index + 1) % p.adapters.len();
                let next = p.selected_adapter_row();
                p.adapter_has_password = next.has_password;
                if next.name == "sqlite" {
                    p.adapter_url.clear();
                    p.adapter_database.clear();
                    p.adapter_user.clear();
                    p.adapter_password.clear();
                } else {
                    if p.adapter_url.is_empty() || p.adapter_url == prev.default_url {
                        p.adapter_url = next.default_url.clone();
                    }
                    if p.adapter_database.is_empty() || p.adapter_database == prev.default_database {
                        p.adapter_database = next.default_database.clone();
                    }
                    if p.adapter_user.is_empty() || p.adapter_user == prev.default_user {
                        p.adapter_user = next.default_user.clone();
                    }
                }
            };
            match k {
                Key::Char('y') if p.confirming => {
                    p.confirming = false;
                    p.public_ok = true;
                    p.enabled = true;
                    p.status = "Sending to a public repository: Ctrl+S saves.".to_string();
                }
                Key::Char('n') if p.confirming => {
                    p.confirming = false;
                    p.status = "Not sent to the public repository.".to_string();
                }
                _ if p.confirming => {}
                Key::Tab | Key::Left if !p.editing => s.focus = SettingsPane::Sections,
                Key::Right if !p.editing && p.cursor != 6 => s.focus = SettingsPane::Sections,
                Key::Up if !p.editing => p.cursor = p.cursor.saturating_sub(1),
                Key::Down if !p.editing => p.cursor = (p.cursor + 1).min(11),
                Key::Enter if !p.editing && p.cursor == 0 => p.tracker = (p.tracker + 1) % crate::model::TRACKERS.len(),
                Key::Enter | Key::Char(' ') | Key::Right if !p.editing && p.cursor == 6 => cycle_adapter(p),
                Key::Enter | Key::Char('e') if !p.editing && matches!(p.cursor, 1 | 2 | 3 | 4 | 7 | 8 | 9 | 10) => {
                    let tr = current_tracker(p);
                    let editable = match p.cursor {
                        2 => tr != "github",
                        3 | 4 => tr == "jira",
                        _ => true,
                    };
                    if editable {
                        p.editing = true;
                        p.typed = match p.cursor {
                            1 => if tr == "github" { p.gh_dir.clone() } else { p.place.clone() },
                            2 => p.token.clone(),
                            3 => p.site_url.clone(),
                            4 => p.email.clone(),
                            7 => p.adapter_url.clone(),
                            8 => p.adapter_database.clone(),
                            9 => p.adapter_user.clone(),
                            10 => p.adapter_password.clone(),
                            _ => String::new(),
                        };
                    }
                }
                Key::Enter if p.editing => commit_edit(p),
                Key::Backspace if p.editing => {
                    p.typed.pop();
                }
                Key::Char(c) if p.editing => p.typed.push(c),
                Key::Char(' ') | Key::Enter if p.cursor == 5 => {
                    if !p.enabled && current_tracker(p) == "github" && p.visibility.starts_with("PUBLIC") && !p.public_ok {
                        p.confirming = true;
                    } else {
                        p.enabled = !p.enabled;
                    }
                }
                Key::Char('a') if !p.editing => {
                    let name = p.selected_adapter_name();
                    if name == "sqlite" {
                        p.status = "`sqlite` is built in and needs no SHA-256 approval.".to_string();
                    } else {
                        p.status = format!("Approving SHA-256 of `{name}`...");
                        w.outbox.push(Outgoing::ApproveJournalAdapter { name });
                    }
                }
                Key::Char('m') if !p.editing => {
                    let adapter = p.selected_adapter_name();
                    p.status = format!("Migrating journal, mind maps & flowcharts to `{adapter}`...");
                    w.outbox.push(Outgoing::MigrateJournalAdapter {
                        adapter,
                        url: p.adapter_url.clone(),
                        database: p.adapter_database.clone(),
                        user: p.adapter_user.clone(),
                        password: p.adapter_password.clone(),
                    });
                }
                Key::Char(' ') | Key::Enter if !p.editing && p.cursor == 11 => {
                    let adapter = p.selected_adapter_name();
                    p.status = format!("Migrating journal, mind maps & flowcharts to `{adapter}`...");
                    w.outbox.push(Outgoing::MigrateJournalAdapter {
                        adapter,
                        url: p.adapter_url.clone(),
                        database: p.adapter_database.clone(),
                        user: p.adapter_user.clone(),
                        password: p.adapter_password.clone(),
                    });
                }
                Key::Char('c') if !p.editing => {
                    p.status = "gh auth login runs in the terminal...".to_string();
                    w.outbox.push(Outgoing::JournalConnect);
                }
                Key::Char('r') if !p.editing => {
                    p.status = "Checking tracker & journal adapters...".to_string();
                    w.outbox.push(Outgoing::JournalCheck);
                }
                Key::Ctrl('s') => {
                    commit_edit(p);
                    let (tracker, _) = crate::model::TRACKERS.get(p.tracker).copied().unwrap_or(("github", true));
                    p.status = "Saved for this project.".to_string();
                    w.outbox.push(Outgoing::SaveJournalIssues {
                        tracker: tracker.to_string(),
                        gh_dir: p.gh_dir.clone(),
                        place: p.place.clone(),
                        site_url: p.site_url.clone(),
                        email: p.email.clone(),
                        token: p.token.clone(),
                        enabled: p.enabled,
                        public_ok: p.public_ok,
                    });
                    w.outbox.push(Outgoing::SaveJournalAdapter {
                        adapter: p.selected_adapter_name(),
                        url: p.adapter_url.clone(),
                        database: p.adapter_database.clone(),
                        user: p.adapter_user.clone(),
                        password: p.adapter_password.clone(),
                    });
                }
                _ => {}
            }
        }
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == "Tools") && !matches!(k, Key::Esc) && s.focus == SettingsPane::Page => {
            let p = &mut s.tools;
            match k {
                Key::Tab | Key::Left | Key::Right => s.focus = SettingsPane::Sections,
                Key::Up => p.cursor = p.cursor.saturating_sub(1),
                Key::Down => p.cursor = (p.cursor + 1).min(p.servers.len().saturating_sub(1)),
                Key::Enter | Key::Char(' ') if !p.servers.is_empty() => {
                    let row = &mut p.servers[p.cursor];
                    row.on = !row.on;
                    p.status = format!("Saved: {} is {}. A running session keeps its tools until it restarts.", row.name, if row.on { "on" } else { "off" });
                    w.outbox.push(Outgoing::SaveMcpServer { name: row.name.clone(), on: row.on });
                }
                Key::Char('u') | Key::Char('U') => {
                    p.status = "Updating MCP servers from delegates…".to_string();
                    w.outbox.push(Outgoing::SyncMcpServers);
                }
                Key::Char('i') | Key::Char('I') => {
                    p.status = "Installing Multitool Chrome bridge…".to_string();
                    w.outbox.push(Outgoing::InstallChromeBridge);
                }
                _ => {}
            }
        }
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == "Memory") && !matches!(k, Key::Esc) && (s.focus == SettingsPane::Page || matches!(k, Key::Ctrl('s'))) => {
            let p = &mut s.memory;
            match k {
                Key::Tab | Key::Left | Key::Right if !p.editing => s.focus = SettingsPane::Sections,
                Key::Enter | Key::Char('e') if !p.editing => {
                    p.editing = true;
                    p.typed = if p.cursor == 0 { p.map_max_nodes } else { p.search_max_linked }.to_string();
                }
                Key::Up if !p.editing => p.cursor = 0,
                Key::Down if !p.editing => p.cursor = 1,
                Key::Enter if p.editing => p.editing = false,
                Key::Backspace if p.editing => {
                    p.typed.pop();
                }
                Key::Char(c) if p.editing && c.is_ascii_digit() && p.typed.len() < 9 => p.typed.push(c),
                Key::Ctrl('s') => match p.typed.trim().parse::<u64>() {
                    Ok(limit) if p.editing => {
                        p.editing = false;
                        p.status = "Saved. A session already running keeps its limit until it restarts.".to_string();
                        if p.cursor == 0 {
                            p.map_max_nodes = limit;
                            w.outbox.push(Outgoing::SaveMapLimit { limit });
                        } else {
                            p.search_max_linked = limit;
                            w.outbox.push(Outgoing::SaveSearchPage { limit });
                        }
                    }
                    Ok(_) => {}
                    Err(_) => p.status = format!("\"{}\" is not a number: 0 is no limit.", p.typed),
                },
                _ => {}
            }
        }
        Overlay::Settings(s) if s.sections.get(s.section).is_some_and(|n| n == "Callbacks") && !matches!(k, Key::Esc) && (s.focus == SettingsPane::Page || matches!(k, Key::Ctrl('s'))) => {
            let p = &mut s.callbacks;
            match k {
                Key::Tab | Key::Left | Key::Right => s.focus = SettingsPane::Sections,
                // An open dropdown takes the arrows; it closes on Space or Enter.
                Key::Up | Key::Down if p.open.is_some() => {
                    let row = &mut p.standard[p.open.unwrap_or(0)];
                    let n = row.implementations.len();
                    row.chosen = if k == Key::Up { (row.chosen + n - 1) % n } else { (row.chosen + 1) % n };
                }
                Key::Up => p.cursor = p.cursor.saturating_sub(1),
                Key::Down => p.cursor = (p.cursor + 1).min(p.rows().saturating_sub(1)),
                Key::Char(' ') | Key::Enter => {
                    if let Some(out) = activate_callback(p, w.tabs[w.active].id) {
                        w.outbox.push(out);
                    }
                }
                Key::Char('c') if !p.project_url.is_empty() => {
                    let url = p.project_url.clone();
                    w.overlay = None;
                    w.view_mut().composer.insert(&url);
                }
                Key::Char('r') => w.outbox.push(Outgoing::ReloadCallbacks),
                Key::Ctrl('s') => {
                    let handlers = p.standard.iter().map(|r| (r.name.clone(), r.implementations.get(r.chosen).cloned().unwrap_or_default())).collect();
                    let disabled = p.custom.iter().filter(|c| !c.on).map(|c| c.name.clone()).chain(p.conditions.iter().filter(|c| !c.on).map(|c| c.name.clone())).collect();
                    w.overlay = None;
                    w.outbox.push(Outgoing::SaveCallbacks { handlers, disabled });
                }
                _ => {}
            }
        }
        Overlay::Settings(s) => match k {
            Key::Esc => {
                // Closing is not saving, and the choice should not go quietly.
                let lost = (s.provider, s.model.clone()) != s.saved || s.context != s.saved_context || (s.delegate_own, s.delegate_skip) != s.saved_delegate || s.prompt_load != s.saved_prompt_load || s.hooks_off != s.saved_hooks_off;
                w.overlay = None;
                if lost {
                    w.toast = Some(system_toast("Not saved: Ctrl+S saves the provider and model."));
                }
            }
            Key::Ctrl('s') if s.run_on => w.toast = Some(system_toast(RUN_ON)),
            Key::Enter | Key::Char(_) | Key::Backspace if s.run_on && s.focus == SettingsPane::Page => w.toast = Some(system_toast(RUN_ON)),
            Key::Ctrl('s') => {
                // Save: the session's status line shows the chosen adapter and model.
                let adapter = s.providers[s.provider].name.to_lowercase().replace(' ', "-");
                let model = s.model.clone();
                // Codex and Antigravity with no model named run their own default (journal#926): nothing to choose.
                if model.trim().is_empty() && !on_codex(s) && !on_agy(s) && !on_opencode(s) {
                    w.toast = Some(system_toast("Choose a model first."));
                    return Some(Outcome::Stay);
                }
                if w.live {
                    let provider = s.providers[s.provider].name.clone();
                    let context = s.context;
                    let delegate = (s.delegate_own, s.delegate_skip);
                    let prompt_load = s.prompt_load;
                    let hooks_off = s.hooks_off.clone();
                    w.overlay = None;
                    w.outbox.push(Outgoing::SaveSettings { provider, model, context, delegate, prompt_load, hooks_off });
                    return Some(Outcome::Stay);
                }
                w.overlay = None;
                for (k, v) in &mut w.view_mut().status.fields {
                    match k.as_str() {
                        "ADAPTER" => *v = crate::live::adapter_shown(&adapter),
                        "MODEL" => *v = model.clone(),
                        _ => {}
                    }
                }
            }
            // Left always goes back to the sections, Right to the page, Tab between them (journal#796).
            Key::Left => {
                s.focus = SettingsPane::Sections;
                (s.model_menu, s.prompt_load_menu, s.context_menu, s.editing_model) = (None, None, None, false);
            }
            Key::Right => s.focus = SettingsPane::Page,
            Key::Tab => {
                s.focus = if s.focus == SettingsPane::Sections { SettingsPane::Page } else { SettingsPane::Sections };
            }
            Key::Up => match s.focus {
                SettingsPane::Sections => s.section = s.section.saturating_sub(1),
                SettingsPane::Page => s.cursor = s.cursor.saturating_sub(1),
            },
            Key::Down => match s.focus {
                SettingsPane::Sections => s.section = (s.section + 1).min(s.sections.len() - 1),
                SettingsPane::Page => s.cursor = (s.cursor + 1).min(hooks_cursor_base(s) + harness_api::HARNESS_HOOKS.len().saturating_sub(1)),
            },
            // Enter types a model's name; the list only knows a few.
            Key::Enter if s.focus == SettingsPane::Page && s.section == 0 && s.cursor == s.providers.len() + 1 && !on_plan(s) && models_for(s).is_empty() => s.editing_model = true,
            // With a list, E types a name that is not on it.
            Key::Char('e') if s.focus == SettingsPane::Page && s.section == 0 && s.cursor == s.providers.len() + 1 && !on_plan(s) => s.editing_model = true,
            // o on Claude Code's button signs this profile out, without signing in again (journal#802).
            Key::Char('o') if s.focus == SettingsPane::Page && s.section == 0 && s.cursor == s.providers.len() && on_delegate(s) && s.auth.claude_signed == Some(true) => {
                w.outbox.push(Outgoing::ProfileClaude { name: s.auth.profile.clone(), login: false });
            }
            Key::Char('o') if s.focus == SettingsPane::Page && s.section == 0 && s.cursor == s.providers.len() && on_codex(s) && s.auth.codex_signed == Some(true) => {
                w.outbox.push(Outgoing::ProfileCodex { name: s.auth.profile.clone(), login: false });
            }
            Key::Char('o') if s.focus == SettingsPane::Page && s.section == 0 && s.cursor == s.providers.len() && on_agy(s) && s.auth.agy_signed == Some(true) => {
                w.outbox.push(Outgoing::ProfileAgy { name: s.auth.profile.clone(), login: false });
            }
            // k on Ollama's Server line types its optional key (CON-190 point 12).
            Key::Char('k') if s.focus == SettingsPane::Page && s.section == 0 && s.cursor == s.providers.len() && on_ollama(s) => s.auth.entry = Some(String::new()),
            Key::Char(' ') | Key::Enter if s.focus == SettingsPane::Page => activate(w),
            Key::Enter => s.focus = SettingsPane::Page,
            _ => {}
        },
    }
    Some(Outcome::Stay)
}

/// Space / Enter on the page row under the cursor: pick a provider, cycle a field, toggle a box.
fn activate(w: &mut Workspace) {
    let Some(Overlay::Settings(s)) = &mut w.overlay else { return };
    let n = s.providers.len();
    match s.cursor {
        i if i < n => choose_provider(w, i),
        i if i == n => press_sign_in(w),
        i if i == n + 1 => {
            s.prompt_load_menu = None;
            s.context_menu = None;
            let list = models_for(s);
            if !list.is_empty() {
                s.model_menu = Some(list.iter().position(|m| m.id == s.model).unwrap_or(0));
            } else if !on_plan(s) && !on_codex(s) {
                s.editing_model = true;
            }
        }
        i if i == n + 2 => {
            s.model_menu = None;
            s.context_menu = None;
            s.prompt_load_menu = Some(s.prompt_load.index());
        }
        i if i == n + 3 => {
            s.model_menu = None;
            s.prompt_load_menu = None;
            s.context_menu = Some(CONTEXT_WINDOWS.iter().position(|w| *w == s.context).unwrap_or(0));
        }
        i if i == n + 4 => {
            let at = TIMEOUTS.iter().position(|v| *v == s.timeout_s).unwrap_or(0);
            s.timeout_s = TIMEOUTS[(at + 1) % TIMEOUTS.len()];
        }
        i if i == n + 5 => s.fallback = !s.fallback,
        i if i == n + 6 && (on_delegate(s) || on_agy(s) || on_opencode(s)) => {
            s.delegate_own = !s.delegate_own;
            save_now(w);
        }
        i if (i == n + 7 && (on_delegate(s) || on_agy(s) || on_opencode(s)))
            || (i == n + 6 && on_own_loop(s)) =>
        {
            s.delegate_skip = !s.delegate_skip;
            if on_own_loop(s) {
                s.auth.own_loop_skip = s.delegate_skip;
            }
            save_now(w);
        }
        i if i >= hooks_cursor_base(s) && i < hooks_cursor_base(s) + harness_api::HARNESS_HOOKS.len() => {
            let idx = i - hooks_cursor_base(s);
            toggle_hook(s, idx);
            save_now(w);
        }
        _ => {}
    }
}

/// The user answered the permission prompt: the call shows in the transcript with the answer.
pub fn answer(w: &mut Workspace, choice: usize) {
    let Some(Overlay::Permission(p)) = w.overlay.take() else { return };
    if p.locked && choice != 2 {
        w.overlay = Some(Overlay::Permission(p));
        return;
    }
    // A running session draws the call itself, from its log.
    if let Some(tab) = p.tab {
        w.outbox.push(Outgoing::Answer { tab, choice });
        return;
    }
    let (state, outcome, tone) = match choice {
        0 => (ToolState::Done, "allowed once", Tone::Success),
        1 => (ToolState::Done, "always allowed · rule saved", Tone::Success),
        _ => (ToolState::Failed, "denied", Tone::Error),
    };
    let call = ToolCall {
        name: p.tool.clone(),
        args: p.command.clone(),
        args_strong: None,
        state,
        outcome: outcome.into(),
        outcome_tone: tone,
        diffstat: None,
        duration: String::new(),
        expanded: false,
        body: ToolBody::None,
        icon: ToolIcon::None,
        spin_ms: 0,
    };
    let v = w.view_mut();
    match v.transcript.last_mut() {
        Some(Item::Turn { role: Role::Assistant, attached, .. }) => attached.push(Item::Tool(call)),
        _ => v.transcript.push(Item::Tool(call)),
    }
}

/// A click inside an open overlay.
pub fn click(w: &mut Workspace, target: Target) -> Outcome {
    match (&mut w.overlay, target) {
        (Some(Overlay::Permission(_)), Target::Choice(i)) => answer(w, i),
        (Some(Overlay::Leave(_)), Target::LeaveChoice(i)) => return leave_with(w, i),
        (Some(Overlay::ChatEdit(_)), Target::EditCard(i)) => crate::chat_edit::click(w, i),
        (Some(Overlay::Leave(l)), Target::LeaveRemember) => l.remember = !l.remember && !l.local,
        (Some(Overlay::Settings(s)), Target::Section(i)) => {
            s.section = i;
            s.focus = SettingsPane::Sections;
        }
        (Some(Overlay::Settings(s)), Target::CallbackRow(i)) => {
            s.focus = SettingsPane::Page;
            s.callbacks.cursor = i;
            if let Some(out) = activate_callback(&mut s.callbacks, w.tabs[w.active].id) {
                w.outbox.push(out);
            }
        }
        (Some(Overlay::Settings(s)), Target::Provider(i)) => {
            s.cursor = i;
            s.focus = SettingsPane::Page;
            choose_provider(w, i);
        }
        (Some(Overlay::Settings(s)), Target::ModelRow | Target::ModelChoice(_) | Target::PromptLoadRow | Target::PromptLoadChoice(_) | Target::AuthButton | Target::ContextRow | Target::ContextChoice(_) | Target::DelegateOwn | Target::DelegateSkip | Target::HookToggle(_)) if s.run_on => w.toast = Some(system_toast(RUN_ON)),
        (Some(Overlay::Settings(s)), Target::VoiceRow(row)) if s.voice.menu.is_none() && !matches!(s.voice.test, crate::model::VoiceTest::Listening { .. }) => {
            s.voice.cursor = row;
            s.focus = SettingsPane::Page;
            voice_key(&mut s.voice, Key::Enter, &mut w.outbox);
        }
        // On the button that stops it, Enter stops it; elsewhere a click does nothing while it listens.
        (Some(Overlay::Settings(s)), Target::VoiceRow(VOICE_TEST_ROW)) if s.voice.menu.is_none() => voice_key(&mut s.voice, Key::Enter, &mut w.outbox),
        (Some(Overlay::Settings(s)), Target::VoiceRow(_)) => s.voice.menu = None,
        (Some(Overlay::Settings(s)), Target::ChatRow(i)) if !s.chats.loading => {
            s.focus = SettingsPane::Page;
            toggle_chat(&mut s.chats, i);
        }
        (Some(Overlay::Settings(s)), Target::ChatDump) => {
            s.focus = SettingsPane::Page;
            if let Some(i) = s.chats.opened {
                dump_chat(&mut s.chats, i, &mut w.outbox);
            }
        }
        (Some(Overlay::Settings(s)), Target::ChatEdit) => {
            s.focus = SettingsPane::Page;
            if let Some(i) = s.chats.opened {
                edit_chat(&mut s.chats, i, &mut w.outbox);
            }
        }
        (Some(Overlay::Settings(s)), Target::ChatOpen) => {
            s.focus = SettingsPane::Page;
            if let Some(i) = s.chats.opened {
                open_chat(&mut s.chats, i, &mut w.outbox);
            }
        }
        (Some(Overlay::Settings(s)), Target::ChatLoad) if !s.chats.loading => {
            s.focus = SettingsPane::Page;
            pick_chat(&mut s.chats, &mut w.outbox);
        }
        (Some(Overlay::Settings(s)), Target::ProfileRow(i)) => {
            s.focus = SettingsPane::Page;
            s.profiles.cursor = i;
        }
        (Some(Overlay::Settings(s)), Target::ProfileButton(i)) => {
            s.focus = SettingsPane::Page;
            let p = &mut s.profiles;
            p.mode = ProfilesMode::List;
            profiles_key(p, [Key::Char('a'), Key::Char('e'), Key::Char('d'), Key::Char('u')][i.min(3)], &mut w.outbox);
            open_provider_if_asked(s);
        }
        (Some(Overlay::Settings(s)), Target::ProtocolRow(i)) => {
            s.focus = SettingsPane::Page;
            s.protocols.cursor = i;
        }
        (Some(Overlay::Settings(s)), Target::ProtocolButton(i)) => {
            s.focus = SettingsPane::Page;
            let p = &mut s.protocols;
            p.mode = ProtocolsMode::List;
            protocols_key(p, [Key::Char('a'), Key::Char('e'), Key::Char('d'), Key::Char(' ')][i.min(3)], &mut w.outbox);
        }
        (Some(Overlay::Settings(s)), Target::VoiceChoice(at)) => {
            s.voice.menu = Some(at);
            voice_key(&mut s.voice, Key::Enter, &mut w.outbox);
        }
        (Some(Overlay::Settings(s)), Target::DelegateOwn) => {
            s.delegate_own = !s.delegate_own;
            save_now(w);
        }
        (Some(Overlay::Settings(s)), Target::DelegateSkip) => {
            s.delegate_skip = !s.delegate_skip;
            if on_own_loop(s) {
                s.auth.own_loop_skip = s.delegate_skip;
            }
            save_now(w);
        }
        (Some(Overlay::Settings(s)), Target::HookToggle(i)) => {
            s.cursor = hooks_cursor_base(s) + i;
            s.focus = SettingsPane::Page;
            toggle_hook(s, i);
            save_now(w);
        }
        (Some(Overlay::Settings(s)), Target::ToolsUpdate) => {
            s.focus = SettingsPane::Page;
            s.tools.status = "Updating MCP servers from delegates…".to_string();
            w.outbox.push(Outgoing::SyncMcpServers);
        }
        (Some(Overlay::Settings(s)), Target::ToolsChromeInstall) => {
            s.focus = SettingsPane::Page;
            s.tools.status = "Installing Multitool Chrome bridge…".to_string();
            w.outbox.push(Outgoing::InstallChromeBridge);
        }
        (Some(Overlay::Settings(s)), Target::PromptLoadRow) => {
            s.cursor = s.providers.len() + 2;
            s.focus = SettingsPane::Page;
            if s.prompt_load_menu.is_some() {
                s.prompt_load_menu = None;
            } else {
                activate(w);
            }
        }
        (Some(Overlay::Settings(s)), Target::PromptLoadChoice(i)) => {
            s.prompt_load = harness_api::PromptLoad::from_index(i);
            s.prompt_load_menu = None;
            save_now(w);
        }
        (Some(Overlay::Settings(s)), Target::ContextRow) => {
            s.cursor = s.providers.len() + 3;
            s.focus = SettingsPane::Page;
            if s.context_menu.is_some() {
                s.context_menu = None;
            } else {
                activate(w);
            }
        }
        (Some(Overlay::Settings(s)), Target::ContextChoice(i)) => {
            s.context = CONTEXT_WINDOWS[i];
            s.context_menu = None;
            save_now(w);
        }
        (Some(Overlay::Settings(s)), Target::ModelRow) => {
            s.cursor = s.providers.len() + 1;
            s.focus = SettingsPane::Page;
            if s.model_menu.is_some() {
                s.model_menu = None;
            } else {
                activate(w);
            }
        }
        (Some(Overlay::Settings(s)), Target::ModelChoice(i)) => {
            if let Some(choice) = models_for(s).get(i) {
                s.model = choice.id.clone();
            }
            s.model_menu = None;
            save_now(w);
        }
        (Some(Overlay::Settings(s)), Target::AuthButton) => {
            s.cursor = s.providers.len();
            s.focus = SettingsPane::Page;
            activate(w);
        }
        (Some(_), Target::CloseOverlay) => w.overlay = None,
        _ => {}
    }
    Outcome::Stay
}

/// Scrolls an open Provider dropdown (`model_menu` or `context_menu`) with the mouse wheel
/// (`rows > 0` is wheel up, `rows < 0` is wheel down). Returns true when an open menu consumed it.
pub fn dropdown_wheel(s: &mut SettingsView, rows: i32) -> bool {
    if let Some(at) = s.model_menu {
        let max = models_for(s).len().saturating_sub(1) as i32;
        s.model_menu = Some((at as i32 - rows).clamp(0, max) as usize);
        return true;
    }
    if let Some(at) = s.prompt_load_menu {
        let max = harness_api::PromptLoad::ALL.len().saturating_sub(1) as i32;
        s.prompt_load_menu = Some((at as i32 - rows).clamp(0, max) as usize);
        return true;
    }
    if let Some(at) = s.context_menu {
        let max = CONTEXT_WINDOWS.len().saturating_sub(1) as i32;
        s.context_menu = Some((at as i32 - rows).clamp(0, max) as usize);
        return true;
    }
    false
}

/// User ids from what was typed: separated by commas or spaces. The first that is no number, if any.
fn parse_users(typed: &str) -> Result<Vec<i64>, String> {
    typed.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()).map(|w| w.parse::<i64>().map_err(|_| w.to_string())).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn wrap_words_keeps_words_whole() {
        assert_eq!(super::wrap_words("one two three four", 9), vec!["one two", "three", "four"]);
        assert_eq!(super::wrap_words("abcdefghijkl", 5), vec!["abcde", "fghij", "kl"]);
        assert_eq!(super::wrap_words("", 5), vec![""]);
    }

    /// CON-173: a click on a conversation shows its Dump button and a click on that dumps it; Load
    /// is there with no row opened; the keys do the same. No copy box (CON-175).
    #[test]
    fn the_chats_page_works_by_buttons() {
        let mut w = on_provider_page();
        let row = |n: &str| crate::model::ChatRow { session: format!("s-{n}"), name: n.into(), adapter: "claude-code".into(), bytes: 1_000_000, age: "1 h ago".into() };
        let Some(Overlay::Settings(s)) = &mut w.overlay else { panic!() };
        s.section = s.sections.iter().position(|n| n == CHATS_SECTION).unwrap();
        s.chats.rows = vec![row("one"), row("two")];
        let theme = crate::theme::Theme::builtin("dark").unwrap();
        let draw = |w: &Workspace| {
            let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
            let mut drawn = Drawn::default();
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(90, 24)).unwrap();
            terminal.draw(|f| chats_page(f, f.area(), s, &theme, Color::Reset, &mut drawn)).unwrap();
            let screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
            (drawn.hits.iter().map(|h| h.target).collect::<Vec<_>>(), screen)
        };
        let (hits, screen) = draw(&w);
        assert!(hits.contains(&Target::ChatLoad) && !hits.contains(&Target::ChatDump), "Load always, Dump only under an opened row");
        assert!(screen.contains("[ Load… ]") && !screen.contains("as a copy"), "no copy box: every load has new ids (CON-175)");
        click(&mut w, Target::ChatRow(1));
        let (hits, screen) = draw(&w);
        assert!(hits.contains(&Target::ChatDump) && screen.contains("[ Dump ]"));
        assert!(hits.contains(&Target::ChatOpen) && screen.contains("[ Open ]"));
        click(&mut w, Target::ChatOpen);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ChatOpen { session }) if session == "s-two"));
        click(&mut w, Target::ChatDump);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ChatDump { session }) if session == "s-two"));
        click(&mut w, Target::ChatRow(1));
        assert!(!draw(&w).0.contains(&Target::ChatDump), "a second click hides it");
        click(&mut w, Target::ChatLoad);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ChatPick)));
        click(&mut w, Target::ChatLoad);
        assert!(w.outbox.is_empty(), "one picker at a time");
        // The keys: Enter opens, d dumps, l picks; the fallback list still loads with Enter.
        let Some(Overlay::Settings(s)) = &mut w.overlay else { panic!() };
        let p = &mut s.chats;
        (p.picking, p.cursor, p.opened) = (false, 0, None);
        let mut outbox = Vec::new();
        chats_key(p, Key::Enter, &mut outbox);
        assert_eq!(p.opened, Some(0));
        chats_key(p, Key::Char('d'), &mut outbox);
        chats_key(p, Key::Char('l'), &mut outbox);
        assert!(matches!(outbox.as_slice(), [Outgoing::ChatDump { session }, Outgoing::ChatPick] if session == "s-one"));
        (p.loading, p.archives, p.load_cursor) = (true, vec!["multitool_dumps/a.zip".into()], 0);
        outbox.clear();
        chats_key(p, Key::Enter, &mut outbox);
        assert!(matches!(outbox.as_slice(), [Outgoing::ChatLoad { path, .. }] if path == "multitool_dumps/a.zip"));
    }

    /// CON-181: /exit asks how to leave; a choice leaves so, 'remember' with it; Esc stays; with
    /// 'On exit' set it leaves at once; with no daemon only stopping is offered.
    #[test]
    fn exit_asks_how_to_leave() {
        let session = || {
            let mut w = on_provider_page();
            w.overlay = None;
            (w.live, w.in_daemon) = (true, true);
            w
        };
        let mut w = session();
        assert_eq!(ask_leave(&mut w), Outcome::Stay);
        assert!(matches!(&w.overlay, Some(Overlay::Leave(l)) if l.cursor == 2 && !l.local), "finish-work in focus");
        assert_eq!(key(&mut w, Key::Esc), Some(Outcome::Stay));
        assert!(w.overlay.is_none() && w.outbox.is_empty(), "Esc stays and sends nothing");
        ask_leave(&mut w);
        assert_eq!(key(&mut w, Key::Char('2')), Some(Outcome::Quit));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::Leave { mode, remember: false }) if mode == "finish-command"));
        ask_leave(&mut w);
        key(&mut w, Key::Char(' '));
        key(&mut w, Key::Up);
        assert_eq!(key(&mut w, Key::Enter), Some(Outcome::Quit));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::Leave { mode, remember: true }) if mode == "finish-command"), "Space ticks remember; Up moved to 2");
        // The dialog draws its four ways and its box, clickable.
        ask_leave(&mut w);
        let theme = crate::theme::Theme::builtin("dark").unwrap();
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        let mut drawn = Drawn::default();
        terminal.draw(|f| draw(f, f.area(), w.overlay.as_ref().unwrap(), &theme, &mut drawn)).unwrap();
        let screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("Keep it running") && screen.contains("Remember my choice"));
        assert_eq!(drawn.hits.iter().filter(|h| matches!(h.target, Target::LeaveChoice(_))).count(), 4);
        assert_eq!(click(&mut w, Target::LeaveChoice(3)), Outcome::Quit);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::Leave { mode, .. }) if mode == "keep"));
        // 'On exit' set: no dialog.
        let mut w = session();
        w.on_exit = Some("keep".into());
        assert_eq!(ask_leave(&mut w), Outcome::Quit);
        assert!(w.overlay.is_none() && matches!(w.outbox.pop(), Some(Outgoing::Leave { mode, .. }) if mode == "keep"));
        // No daemon: only stop.
        let mut w = session();
        w.in_daemon = false;
        ask_leave(&mut w);
        assert!(matches!(&w.overlay, Some(Overlay::Leave(l)) if l.local && l.cursor == 0));
        assert_eq!(key(&mut w, Key::Char('3')), Some(Outcome::Stay), "finish-work is not offered");
        key(&mut w, Key::Down);
        assert!(matches!(&w.overlay, Some(Overlay::Leave(l)) if l.cursor == 0), "the cursor stays on stop");
        assert_eq!(key(&mut w, Key::Enter), Some(Outcome::Quit));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::Leave { mode, remember: false }) if mode == "stop"));
        // Not live (a sample, the start page): it just quits.
        let mut w = session();
        w.live = false;
        assert_eq!(ask_leave(&mut w), Outcome::Quit);
        assert!(w.outbox.is_empty());
    }

    /// CON-181: Settings > Behaviour cycles 'On exit' and 'On an accidental loss', and Ctrl+S saves.
    #[test]
    fn the_behaviour_page_changes_and_saves() {
        let mut w = on_provider_page();
        let Some(Overlay::Settings(s)) = &mut w.overlay else { panic!() };
        s.section = s.sections.iter().position(|n| n == BEHAVIOUR_SECTION).unwrap();
        s.focus = SettingsPane::Page;
        key(&mut w, Key::Enter);
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        key(&mut w, Key::Ctrl('s'));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::SaveBehaviour { on_exit: Some(e), on_loss }) if e == "stop" && on_loss == "keep"), "ask -> stop; finish-work -> keep");
        let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
        let theme = crate::theme::Theme::builtin("dark").unwrap();
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        terminal.draw(|f| behaviour_page(f, f.area(), s, &theme, Color::Reset)).unwrap();
        let screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("On exit") && screen.contains("Stop the agent") && screen.contains("Keep it running"), "{screen}");
    }

    /// journal#1278: the Chats page's status wraps at its spaces, three lines at most.
    #[test]
    fn a_status_wraps_at_its_words() {
        assert_eq!(wrap_chars("Not loaded: it is already on this machine", 20, 3), ["Not loaded: it is", "already on this", "machine"]);
        assert_eq!(wrap_chars("/a/very/long/path/without/spaces", 10, 3), ["/a/very/lo", "ng/path/wi", "thout/spa…"]);
        assert_eq!(wrap_chars("Not: /a/very/long/path ok", 10, 3), ["Not: /a/ve", "ry/long/pa", "th ok"], "a path starts on the line it follows");
        assert!(wrap_chars("", 10, 3).is_empty());
    }

    use super::*;

    fn pick(id: &str) -> ModelChoice {
        ModelChoice { id: id.into(), detail: format!("{id} costs"), context: None }
    }

    #[test]
    fn a_windows_outline_shows_nothing_of_what_is_under_it() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        let mut terminal = Terminal::new(TestBackend::new(20, 8)).unwrap();
        let (under, bg, line) = (Color::Red, Color::Blue, Color::Green);
        terminal
            .draw(|f| {
                let all = f.area();
                let buf = f.buffer_mut();
                for y in 0..all.height {
                    for x in 0..all.width {
                        buf[(x, y)].set_symbol("▆").set_fg(Color::Yellow).set_bg(under);
                    }
                }
                modal(f, Rect::new(2, 1, 16, 6), line, bg);
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        for y in 1..7 {
            for x in 2..18 {
                assert_eq!(buf[(x, y)].bg, bg, "({x},{y})");
                assert_ne!(buf[(x, y)].symbol(), "▆", "({x},{y})");
            }
        }
        assert_eq!(buf[(1u16, 1u16)].bg, under, "outside is left alone");
    }

    #[test]
    fn closing_with_a_change_unsaved_says_so_and_with_none_does_not() {
        let mut w = on_provider_page();
        press(&mut w, &[Key::Esc]);
        assert!(w.overlay.is_none() && w.toast.is_none());
        let mut w = on_provider_page();
        let plan = row(&w, PLAN_PROVIDER);
        to(&mut w, plan);
        // journal#806: a choice is saved at once, so closing loses nothing and says nothing.
        press(&mut w, &[Key::Enter]);
        assert!(matches!(w.outbox.last(), Some(Outgoing::SaveSettings { provider, .. }) if provider == PLAN_PROVIDER), "{:?}", w.outbox);
        press(&mut w, &[Key::Esc]);
        assert!(w.overlay.is_none() && w.toast.is_none());
    }

    #[test]
    fn settings_open_on_what_the_status_line_says_and_drop_old_news() {
        let mut w = on_provider_page();
        w.overlay = None;
        w.view_mut().status.fields = vec![("ADAPTER".into(), "chatgpt".into()), ("MODEL".into(), "gpt-x".into())];
        w.auth = Some(AuthPage { message: vec!["old".into()], ..Default::default() });
        let s = settings_for(&w);
        assert_eq!((s.providers[s.provider].name.as_str(), s.model.as_str()), (PLAN_PROVIDER, "gpt-x"));
        assert!(s.auth.message.is_empty());
        assert_eq!(s.saved, (s.provider, "gpt-x".to_string()));
    }

    fn on_provider_page() -> Workspace {
        let mut w = match crate::fixtures::welcome().mode {
            Mode::Session(w) => w,
            _ => unreachable!(),
        };
        w.live = true;
        let mut s = sample_settings();
        s.focus = SettingsPane::Page;
        s.auth = AuthPage { plan_status: "Not signed in".into(), ..sample_auth() };
        s.auth.signed_in = false;
        w.overlay = Some(Overlay::Settings(s));
        w
    }

    fn page(w: &Workspace) -> &SettingsView {
        match &w.overlay {
            Some(Overlay::Settings(s)) => s,
            _ => panic!("no settings"),
        }
    }

    fn press(w: &mut Workspace, keys: &[Key]) {
        for k in keys {
            assert!(key(w, *k).is_some());
        }
    }

    fn row(w: &Workspace, name: &str) -> usize {
        page(w).providers.iter().position(|p| p.name == name).unwrap()
    }

    fn to(w: &mut Workspace, cursor: usize) {
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.cursor = cursor;
        }
    }

    #[test]
    fn the_delegates_row_shows_only_in_a_build_that_has_it() {
        let mut w = on_provider_page();
        w.overlay = None;
        assert!(!settings_for(&w).providers.iter().any(|p| p.name == DELEGATE_PROVIDER));
        w.auth = Some(AuthPage { delegate: true, ..Default::default() });
        w.view_mut().status.fields = vec![("ADAPTER".into(), "claude-code".into()), ("MODEL".into(), "claude-haiku-5-5".into())];
        let s = settings_for(&w);
        assert_eq!(s.providers[s.provider].name, DELEGATE_PROVIDER);
        assert_eq!(login_label(&s), "Claude Code not found", "not asked yet");
        assert!(models_for(&s).iter().any(|m| m.id == "claude-opus-5-5"));
    }

    /// journal#791: the Provider page's claude-code sign-in is this profile's own: Login when its
    /// directory is not signed in, Log out when it is, and the button hands it to `claude auth`.
    #[test]
    fn claude_codes_sign_in_is_the_profiles_own() {
        let mut w = on_provider_page();
        w.overlay = None;
        w.auth = Some(AuthPage { delegate: true, profile: "max".into(), claude_signed: Some(false), ..Default::default() });
        w.view_mut().status.fields = vec![("ADAPTER".into(), "claude-code".into()), ("MODEL".into(), "m".into())];
        w.overlay = Some(Overlay::Settings(settings_for(&w)));
        let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
        assert_eq!(login_label(s), "Login");
        press_sign_in(&mut w);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ProfileClaude { name, login: true }) if name == "max"));
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.auth.claude_signed = Some(true);
            assert_eq!(login_label(s), "Switch account");
        }
        press_sign_in(&mut w);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ProfileClaudeSwitch { name }) if name == "max"));
    }


    #[test]
    fn one_page_holds_the_provider_and_its_sign_in() {
        let sections = sample_settings().sections;
        assert!(sections.iter().any(|n| n == "Provider"));
        assert!(!sections.iter().any(|n| n == "Auth" || n == "Keys"), "{sections:?}");
    }

    #[test]
    fn choosing_a_row_chooses_its_sign_in_and_a_fitting_model() {
        let mut w = on_provider_page();
        assert!(!on_plan(page(&w)));
        assert_eq!(login_label(page(&w)), "Enter a key");
        let plan = row(&w, PLAN_PROVIDER);
        to(&mut w, plan);
        press(&mut w, &[Key::Enter]);
        assert!(on_plan(page(&w)));
        assert_eq!(page(&w).model, "gpt-5.5", "a Claude model means nothing on this plan");
        assert_eq!(login_label(page(&w)), "Login");
        to(&mut w, 0);
        press(&mut w, &[Key::Enter]);
        assert!(!on_plan(page(&w)));
        assert!(page(&w).model.starts_with("claude"), "{}", page(&w).model);
        let local = row(&w, "Local");
        to(&mut w, local);
        press(&mut w, &[Key::Enter]);
        assert_eq!(login_label(page(&w)), "No key needed");
    }

    #[test]
    fn each_provider_has_its_own_models_and_none_keeps_anothers() {
        let mut w = on_provider_page();
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.auth.models.clear();
            s.auth.provider_models = vec![("Local".into(), vec![pick("qwen"), pick("gemma")])];
        }
        assert!(page(&w).model.starts_with("claude"));
        let (plan, local, openai, model) = (row(&w, PLAN_PROVIDER), row(&w, "Local"), row(&w, "OpenAI-compatible"), page(&w).providers.len() + 1);

        // Before sign-in the plan has no list: no Claude name stays, and it cannot be saved.
        to(&mut w, plan);
        press(&mut w, &[Key::Enter]);
        assert_eq!(page(&w).model, "");
        press(&mut w, &[Key::Ctrl('s')]);
        assert!(w.overlay.is_some() && w.outbox.is_empty(), "{:?}", w.outbox);
        assert!(matches!(&w.toast, Some(t) if t.text.contains("Choose a model")));
        to(&mut w, model);
        press(&mut w, &[Key::Enter, Key::Char(' ')]);
        assert_eq!((page(&w).model.as_str(), page(&w).editing_model), ("", false), "no typing a name on a plan");

        // A list that arrives is taken up.
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.auth.models = vec![pick("gpt-a"), pick("gpt-b")];
            fit_model(s);
        }
        assert_eq!(page(&w).model, "gpt-a");
        press(&mut w, &[Key::Enter]);
        assert_eq!(page(&w).model_menu, Some(0), "a dropdown opens on the current one");
        press(&mut w, &[Key::Down, Key::Enter]);
        assert_eq!((page(&w).model.as_str(), page(&w).model_menu), ("gpt-b", None));

        to(&mut w, local);
        press(&mut w, &[Key::Enter]);
        assert_eq!(page(&w).model, "qwen");
        to(&mut w, model);
        press(&mut w, &[Key::Enter, Key::Down, Key::Down, Key::Enter]);
        assert_eq!(page(&w).model, "gemma", "the list of this provider, not Claude's");
        press(&mut w, &[Key::Enter, Key::Up, Key::Esc]);
        assert_eq!((page(&w).model.as_str(), page(&w).model_menu), ("gemma", None), "Esc leaves the choice, and the window open");
        assert!(w.overlay.is_some());

        // No list yet and another's name: empty, and a name can be typed.
        to(&mut w, openai);
        press(&mut w, &[Key::Enter]);
        assert_eq!(page(&w).model, "");
        to(&mut w, model);
        press(&mut w, &[Key::Enter, Key::Char('m'), Key::Enter]);
        assert_eq!(page(&w).model, "m");

        to(&mut w, 0);
        press(&mut w, &[Key::Enter]);
        assert!(page(&w).model.starts_with("claude"));
    }

    #[test]
    fn the_button_runs_the_chosen_rows_pipeline() {
        let mut w = on_provider_page();
        let plan = row(&w, PLAN_PROVIDER);
        let button = page(&w).providers.len();
        to(&mut w, plan);
        press(&mut w, &[Key::Enter]);
        to(&mut w, button);
        press(&mut w, &[Key::Enter]);
        assert!(matches!(w.outbox.last(), Some(Outgoing::Login)), "{:?}", w.outbox);
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.auth.pending = true;
            assert_eq!(login_label(s), "Cancel");
        }
        press(&mut w, &[Key::Enter]);
        assert!(matches!(w.outbox.last(), Some(Outgoing::LoginCancel)));
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.auth.pending = false;
            s.auth.signed_in = true;
            assert_eq!(login_label(s), "Log out");
        }
        press(&mut w, &[Key::Enter]);
        assert!(matches!(w.outbox.last(), Some(Outgoing::Logout)));
        click(&mut w, Target::AuthButton);
        assert_eq!(w.outbox.iter().filter(|o| matches!(o, Outgoing::Logout)).count(), 2, "the mouse too");
    }

    /// CON-190 point 12: on the Ollama row the line under the providers is its server. Enter types a
    /// new address, checked before it goes; k types its optional key; Esc leaves either.
    #[test]
    fn ollamas_server_is_typed_and_its_key_too() {
        let mut w = on_provider_page();
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.auth.ollama_url = "http://127.0.0.1:11434".into();
        }
        let (ollama, button) = (row(&w, "Ollama"), page(&w).providers.len());
        to(&mut w, ollama);
        press(&mut w, &[Key::Enter]);
        to(&mut w, button);
        // Enter: the address being typed starts from the current one.
        press(&mut w, &[Key::Enter]);
        assert_eq!(page(&w).auth.address.as_deref(), Some("http://127.0.0.1:11434"));
        // Esc leaves it, nothing sent.
        press(&mut w, &[Key::Esc]);
        assert!(page(&w).auth.address.is_none() && !w.outbox.iter().any(|o| matches!(o, Outgoing::ProviderAddress { .. })));
        // A bad address is said, and not sent.
        press(&mut w, &[Key::Enter]);
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.auth.address = Some("gpu-box:11434".into());
        }
        press(&mut w, &[Key::Enter]);
        assert!(page(&w).auth.message.join(" ").contains("http://"), "{:?}", page(&w).auth.message);
        assert!(!w.outbox.iter().any(|o| matches!(o, Outgoing::ProviderAddress { .. })));
        // A good one goes, its trailing / dropped.
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.auth.address = Some(String::new());
        }
        press(&mut w, &"http://192.168.1.20:11434/".chars().map(Key::Char).collect::<Vec<_>>());
        press(&mut w, &[Key::Enter]);
        assert!(matches!(w.outbox.last(), Some(Outgoing::ProviderAddress { provider, url }) if provider == "Ollama" && url == "http://192.168.1.20:11434"), "{:?}", w.outbox);
        // k types its key, masked, through the same entry as other keys.
        press(&mut w, &[Key::Char('k'), Key::Char('s'), Key::Char('9')]);
        assert_eq!(page(&w).auth.entry.as_deref(), Some("s9"));
        press(&mut w, &[Key::Enter]);
        assert!(matches!(w.outbox.last(), Some(Outgoing::SaveKey { provider, .. }) if provider == "Ollama"));
    }

    /// journal#2333: the settings open on the Ollama row when the status line says ollama@<host>.
    #[test]
    fn settings_open_on_ollama_when_adapter_names_its_host() {
        let mut w = on_provider_page();
        w.overlay = None;
        w.view_mut().status.fields = vec![("ADAPTER".into(), "ollama@gpu-box:11434".into()), ("MODEL".into(), "gemma4:e2b".into())];
        let s = settings_for(&w);
        assert_eq!(s.providers[s.provider].name, "Ollama");
    }

    #[test]
    fn a_server_address_is_checked() {
        assert_eq!(server_address(" https://ollama.com/ ").as_deref(), Ok("https://ollama.com"));
        assert_eq!(server_address("http://[::1]:11434").as_deref(), Ok("http://[::1]:11434"));
        assert!(server_address("ftp://host").is_err());
        assert!(server_address("http://").is_err());
        assert!(server_address("http://host:port").is_err());
        assert!(server_address("http://a b").is_err());
        assert!(is_local_address("http://localhost:11434") && !is_local_address("http://192.168.1.20:11434"));
    }

    #[test]
    fn a_key_is_typed_masked_and_never_printed() {
        let mut w = on_provider_page();
        let (openai, button) = (row(&w, "OpenAI-compatible"), page(&w).providers.len());
        to(&mut w, openai);
        press(&mut w, &[Key::Enter]);
        to(&mut w, button);
        press(&mut w, &[Key::Enter, Key::Char('s'), Key::Char('k'), Key::Char('x'), Key::Backspace, Key::Char('9')]);
        assert_eq!(page(&w).auth.entry.as_deref(), Some("sk9"));
        let printed = format!("{:?} {:?}", page(&w).auth, w.outbox);
        assert!(!printed.contains("sk9"), "{printed}");
        press(&mut w, &[Key::Enter]);
        let Some(Outgoing::SaveKey { provider, key: secret }) = w.outbox.last() else { panic!("{:?}", w.outbox) };
        assert_eq!((provider.as_str(), secret.expose()), ("OpenAI-compatible", "sk9"));
        assert!(!format!("{:?}", w.outbox).contains("sk9"), "the outbox hides it");
        assert!(page(&w).auth.entry.is_none());

        press(&mut w, &[Key::Enter, Key::Char('a'), Key::Esc]);
        assert!(page(&w).auth.entry.is_none() && w.overlay.is_some(), "Esc drops the key and keeps the window");
        assert_eq!(w.outbox.len(), 1);
    }

    #[test]
    fn a_models_name_can_be_typed_and_on_a_plan_is_chosen_from_its_list() {
        let mut w = on_provider_page();
        let model = page(&w).providers.len() + 1;
        to(&mut w, model);
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.model = "x".into();
        }
        press(&mut w, &[Key::Char('e'), Key::Backspace, Key::Char('g'), Key::Char(' '), Key::Enter]);
        assert_eq!((page(&w).model.as_str(), page(&w).editing_model), ("g ", false));

        let plan = row(&w, PLAN_PROVIDER);
        to(&mut w, plan);
        press(&mut w, &[Key::Enter]);
        to(&mut w, model);
        press(&mut w, &[Key::Enter, Key::Down, Key::Enter]);
        assert_eq!(page(&w).model, "gpt-5.5-mini");
    }

    /// journal#1435: claude-subscription is gone from the list; Claude Code is there as a delegate.
    #[test]
    fn the_provider_page_lists_no_claude_subscription() {
        let w = on_provider_page();
        assert!(!page(&w).providers.iter().any(|p| p.name.contains("claude-subscription") || p.name.contains("acme")), "{:?}", page(&w).providers.iter().map(|p| p.name.clone()).collect::<Vec<_>>());
        assert!(page(&w).providers.iter().all(|p| p.disabled.is_none()), "no row is there only to be refused");
        let mut delegate = crate::fixtures::welcome();
        if let Mode::Session(ws) = &mut delegate.mode {
            ws.auth = Some(AuthPage { delegate: true, codex_signed: Some(true), ..Default::default() });
            let names: Vec<String> = settings_for(ws).providers.iter().map(|p| p.name.clone()).collect();
            assert_eq!(names[names.len() - 2..], [DELEGATE_PROVIDER.to_string(), CODEX_PROVIDER.to_string()], "{names:?}");
        }
    }

    #[test]
    fn a_locked_prompt_answers_only_deny() {
        let mut w = match crate::fixtures::welcome().mode {
            Mode::Session(w) => w,
            _ => unreachable!(),
        };
        let open = |w: &mut Workspace| w.overlay = Some(Overlay::Permission(PermissionView { locked: true, tab: Some(1), ..sample_permission() }));
        open(&mut w);
        answer(&mut w, 0);
        answer(&mut w, 1);
        assert!(matches!(w.overlay, Some(Overlay::Permission(_))) && w.outbox.is_empty(), "{:?}", w.outbox);
        answer(&mut w, 2);
        assert!(w.overlay.is_none());
        assert!(matches!(w.outbox.last(), Some(Outgoing::Answer { choice: 2, .. })), "{:?}", w.outbox);

        open(&mut w);
        if let Some(Overlay::Permission(p)) = &mut w.overlay {
            p.locked = false;
        }
        answer(&mut w, 0);
        assert!(matches!(w.outbox.last(), Some(Outgoing::Answer { choice: 0, .. })), "{:?}", w.outbox);
    }
    use crate::model::Mode;

    fn workspace() -> Workspace {
        match crate::fixtures::main_session().mode {
            Mode::Session(w) => w,
            _ => unreachable!(),
        }
    }

    #[test]
    fn the_callbacks_tab_toggles_chooses_and_saves() {
        let mut w = workspace();
        w.live = true;
        let mut s = sample_settings();
        s.section = s.sections.iter().position(|n| n == "Callbacks").unwrap();
        s.focus = SettingsPane::Page;
        s.callbacks = sample_callbacks();
        w.overlay = Some(Overlay::Settings(s));
        let page = |w: &Workspace| match &w.overlay {
            Some(Overlay::Settings(s)) => s.callbacks.clone(),
            _ => panic!("the window closed"),
        };
        // Standard row 1: unfold, choose the next implementation, fold.
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert_eq!(page(&w).open, Some(1));
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert_eq!((page(&w).open, page(&w).standard[1].chosen), (None, 1));
        // Down to the first custom callback and the first condition: flip them.
        for _ in 0..3 {
            key(&mut w, Key::Down);
        }
        key(&mut w, Key::Char(' '));
        assert!(!page(&w).custom[0].on);
        for _ in 0..2 {
            key(&mut w, Key::Down);
        }
        key(&mut w, Key::Char(' '));
        assert!(!page(&w).conditions[0].on);
        key(&mut w, Key::Char('r'));
        assert_eq!(w.outbox.pop(), Some(Outgoing::ReloadCallbacks));
        key(&mut w, Key::Ctrl('s'));
        assert!(w.overlay.is_none());
        let Some(Outgoing::SaveCallbacks { handlers, disabled }) = w.outbox.pop() else { panic!() };
        assert!(handlers.contains(&("journal".to_string(), "off".to_string())));
        for name in ["deploy_done", "nightly_report", "pipeline keeps failing", "tests are flaky"] {
            assert!(disabled.iter().any(|d| d == name), "{name}");
        }
    }

    /// CON-183: a project callback's row subscribes the conversation with Space and approves its
    /// handler with a; both go to the daemon at once; its state and problem are drawn.
    #[test]
    fn the_callbacks_tab_subscribes_and_approves_a_project_callback() {
        let mut w = workspace();
        w.live = true;
        let tab = w.tabs[w.active].id;
        let mut s = sample_settings();
        s.section = s.sections.iter().position(|n| n == "Callbacks").unwrap();
        s.focus = SettingsPane::Page;
        s.callbacks = sample_callbacks();
        let first = s.callbacks.standard.len() + s.callbacks.custom.len() + s.callbacks.conditions.len();
        s.callbacks.cursor = first;
        w.overlay = Some(Overlay::Settings(s.clone()));
        // On and approved: Enter turns it off, approving nothing.
        key(&mut w, Key::Enter);
        assert_eq!(w.outbox.pop(), Some(Outgoing::SubscribeCallback { tab, name: "deploy-done".into(), on: false, approve: false }));
        // Changed since approval: Enter approves it again and turns it on; so does Space.
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert_eq!(w.outbox.pop(), Some(Outgoing::SubscribeCallback { tab, name: "nightly".into(), on: true, approve: true }));
        key(&mut w, Key::Char(' '));
        assert_eq!(w.outbox.pop(), Some(Outgoing::SubscribeCallback { tab, name: "nightly".into(), on: true, approve: true }));
        // a approves nothing any more.
        key(&mut w, Key::Char('a'));
        assert!(w.outbox.is_empty());
        let asked = match &w.overlay {
            Some(Overlay::Settings(s)) => s.clone(),
            _ => panic!(),
        };
        // c: the URL into the composer, the settings closed.
        key(&mut w, Key::Char('c'));
        assert!(w.overlay.is_none());
        assert!(w.view().composer.text.ends_with("http://127.0.0.1:42849/callback/<token>"), "inserted at the cursor: {}", w.view().composer.text);
        let theme = crate::theme::Theme::builtin("dark").unwrap();
        // As narrow as the settings' page is: the long lines wrap, whole.
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(70, 60)).unwrap();
        terminal.draw(|f| callbacks_page(f, f.area(), &asked, &theme, Color::Reset, &mut Drawn::default())).unwrap();
        let shown: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect::<Vec<_>>().chunks(70).map(|l| l.concat().trim().to_string()).collect::<Vec<_>>().join(" ");
        for part in ["This conversation's callbacks", "deploy-done", "approved", "types deploy_done, deploy_failed · tells the agent a deploy ended", "changed: Enter turns it on again", "cannot run", "compiled Rust program", "Enter on or off", "/callback/<token>"] {
            assert!(shown.contains(part), "{part}:\n{shown}");
        }
    }

    #[test]
    fn the_permission_prompt_answers_with_keys() {
        for (keys, outcome) in [(vec![Key::Enter], "allowed once"), (vec![Key::Right, Key::Enter], "always allowed · rule saved"), (vec![Key::Char('3')], "denied"), (vec![Key::Esc], "denied")] {
            let mut w = workspace();
            w.overlay = Some(Overlay::Permission(sample_permission()));
            for k in keys {
                key(&mut w, k);
            }
            assert!(w.overlay.is_none(), "{outcome}: the prompt closes");
            let shown = w.view().transcript.iter().any(|i| match i {
                Item::Tool(c) => c.outcome == outcome,
                Item::Turn { attached, .. } => attached.iter().any(|a| matches!(a, Item::Tool(c) if c.outcome == outcome)),
                _ => false,
            });
            assert!(shown, "{outcome} shows in the transcript");
        }
    }

    #[test]
    fn settings_move_between_panes_and_pick_a_provider() {
        let mut w = workspace();
        w.overlay = Some(Overlay::Settings(sample_settings()));
        key(&mut w, Key::Tab);
        key(&mut w, Key::Down);
        key(&mut w, Key::Char(' '));
        match &w.overlay {
            Some(Overlay::Settings(s)) => assert_eq!((s.focus, s.provider), (SettingsPane::Page, 1)),
            _ => panic!("settings stay open"),
        }
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.model = "some-model".into();
        }
        key(&mut w, Key::Ctrl('s'));
        assert!(w.overlay.is_none(), "Ctrl+S saves and closes");
        assert!(w.view().status.fields.iter().any(|(k, v)| k == "ADAPTER" && v == "openai-compatible"));
    }

    /// CON-80: chosen from a dropdown, saved as chosen; locked during a run (CON-79).
    #[test]
    fn the_context_window_is_a_dropdown_and_is_locked_during_a_run() {
        let mut w = on_provider_page();
        w.live = true;
        click(&mut w, Target::ContextRow);
        assert_eq!(page(&w).context_menu, Some(0), "it opens on Auto");
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert_eq!((page(&w).context, page(&w).context_menu), (Some(32_000), None));
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.run_on = true;
        }
        click(&mut w, Target::ContextRow);
        assert_eq!(page(&w).context_menu, None, "not during a run");
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.run_on = false;
        }
        key(&mut w, Key::Ctrl('s'));
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::SaveSettings { context: Some(32_000), .. })));
    }

    #[test]
    fn the_telegram_page_saves_and_never_shows_a_token() {
        let mut w = Workspace::one(Default::default(), "t");
        let mut s = sample_settings();
        s.section = s.sections.iter().position(|n| n == "Telegram").unwrap();
        s.focus = SettingsPane::Page;
        w.overlay = Some(Overlay::Settings(s));
        let page = |w: &Workspace| match &w.overlay { Some(Overlay::Settings(s)) => s.telegram.clone(), _ => panic!() };
        for key_pressed in [Key::Enter, Key::Char('1'), Key::Char(':'), Key::Char('S'), Key::Enter, Key::Down, Key::Enter, Key::Char('4'), Key::Char('x'), Key::Enter, Key::Ctrl('s')] {
            key(&mut w, key_pressed);
        }
        assert!(page(&w).status.contains("not a user id"), "{:?}", page(&w).status);
        assert!(w.outbox.is_empty());
        for key_pressed in [Key::Enter, Key::Backspace, Key::Char('2'), Key::Char(','), Key::Char(' '), Key::Char('7'), Key::Enter] {
            key(&mut w, key_pressed);
        }
        let shown = format!("{:?}", page(&w));
        assert!(!shown.contains("1:S"), "{shown}");
        key(&mut w, Key::Ctrl('s'));
        assert_eq!(page(&w).users, "42, 7");
        assert!(page(&w).token_saved && page(&w).token.is_empty());
        assert!(matches!(w.outbox.pop(), Some(Outgoing::SaveTelegram { token: Some(t), users }) if t == "1:S" && users == [42, 7]));
        key(&mut w, Key::Ctrl('s'));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::SaveTelegram { token: None, .. })), "the saved one stays");
    }

    fn voice_settings() -> Workspace {
        use crate::model::{VoiceModel, VoicePage};
        let mut w = Workspace::one(Default::default(), "t");
        let mut s = sample_settings();
        s.section = s.sections.iter().position(|n| n == VOICE_SECTION).unwrap();
        s.focus = SettingsPane::Page;
        let voice_model = |engine: &str, name: &str, there| VoiceModel { engine: engine.into(), name: name.into(), size: "1 MB".into(), there };
        s.voice = VoicePage { models: vec![voice_model("whisper", "tiny", true), voice_model("whisper", "base", false), voice_model("parakeet", "parakeet-v3", false)], runtime_size: Some("28 MB".into()), ..Default::default() };
        w.overlay = Some(Overlay::Settings(s));
        w
    }

    fn voice_of(w: &Workspace) -> crate::model::VoicePage {
        match &w.overlay {
            Some(Overlay::Settings(s)) => s.voice.clone(),
            _ => panic!("settings closed"),
        }
    }

    #[test]
    fn the_engine_and_the_model_are_two_dropdowns_and_a_download_is_one_at_a_time() {
        let mut w = voice_settings();
        key(&mut w, Key::Enter);
        assert_eq!(voice_of(&w).menu, Some(0), "open on Off");
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert_eq!(voice_of(&w).engine.as_deref(), Some("whisper"));
        assert_eq!(voice_of(&w).model, "tiny", "the one that is here");
        assert_eq!(voice_of(&w).menu, None);
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert_eq!(voice_of(&w).menu, Some(0));
        key(&mut w, Key::Esc);
        assert_eq!(voice_of(&w).menu, None);
        assert!(w.overlay.is_some(), "Esc closed the list, not the settings");
        key(&mut w, Key::Enter);
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert_eq!(voice_of(&w).model, "base");
        key(&mut w, Key::Down);
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert!(voice_of(&w).downloading.is_some());
        assert!(matches!(w.outbox.pop(), Some(Outgoing::DownloadVoiceModel { model }) if model == "base"));
        key(&mut w, Key::Enter);
        assert!(w.outbox.is_empty(), "one at a time");
        key(&mut w, Key::Ctrl('s'));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::SaveVoice { engine: Some(engine), model, device: None }) if engine == "whisper" && model == "base"), "the default until the user says otherwise");
        assert!(voice_of(&w).status.contains("still has to be downloaded"), "{}", voice_of(&w).status);
    }

    #[test]
    fn the_input_device_is_default_until_chosen_and_the_test_records_from_it() {
        use crate::model::{VoiceDevice, VoiceTest};
        let mut w = voice_settings();
        let mic = VoiceDevice { id: "alsa_input.usb".into(), name: "USB Mic".into() };
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.voice.cursor = VOICE_DEVICE_ROW;
        }
        key(&mut w, Key::Enter);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ListVoiceDevices)), "asks what is there now");
        assert_eq!(voice_of(&w).menu, Some(0), "open on Default");
        // What the system listed arrives while it is open.
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.voice.devices = vec![mic.clone()];
        }
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert_eq!(voice_of(&w).device.as_ref(), Some(&mic));
        key(&mut w, Key::Ctrl('s'));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::SaveVoice { device: Some(device), .. }) if device == mic));
        key(&mut w, Key::Enter);
        assert_eq!(voice_of(&w).menu, Some(1), "open on the chosen one");
        w.outbox.clear();
        key(&mut w, Key::Up);
        key(&mut w, Key::Enter);
        assert_eq!(voice_of(&w).device, None, "back to the default");
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.voice.device = Some(mic.clone());
            s.voice.choose_engine(Some("whisper".into()));
            s.voice.runtime_size = None;
            s.voice.cursor = VOICE_TEST_ROW;
        }
        key(&mut w, Key::Enter);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::StartVoiceTest { device: Some(device), .. }) if device == mic.id));
        assert!(matches!(voice_of(&w).test, VoiceTest::Listening { .. }));
    }

    #[test]
    fn the_dropdowns_say_what_is_installed() {
        let mut w = voice_settings();
        let drawn = |w: &Workspace, cursor: usize| {
            let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
            let mut s = s.clone();
            s.voice.cursor = cursor;
            s.voice.menu = Some(0);
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(90, 24)).unwrap();
            let theme = Theme::builtin("dark").unwrap();
            terminal.draw(|f| voice_page(f, f.area(), &s, &theme, Color::Reset, &mut Drawn::default())).unwrap();
            let buffer = terminal.backend().buffer().clone();
            (0..24).map(|y| (0..90).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>()
        };
        let line = |lines: &[String], word: &str| lines.iter().find(|l| l.contains(&format!(" {word} "))).cloned().unwrap_or_default();
        let engines = drawn(&w, 0);
        assert!(line(&engines, "Whisper").contains("✓ 1 model installed"), "{engines:?}");
        assert!(line(&engines, "Parakeet").contains("not installed"), "{engines:?}");
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.voice.choose_engine(Some("whisper".into()));
        }
        let models = drawn(&w, 1);
        assert!(line(&models, "tiny").contains("✓ installed"), "{models:?}");
        assert!(line(&models, "base").contains("not installed"), "{models:?}");
        assert!(models.iter().any(|l| l.contains("tiny, 1 MB, installed")), "the closed row too: {models:?}");
    }

    #[test]
    fn with_no_engine_there_is_nothing_to_fetch_or_test() {
        let mut w = voice_settings();
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert_eq!(voice_of(&w).menu, None, "no models to list");
        key(&mut w, Key::Down);
        key(&mut w, Key::Down);
        for _ in 0..2 {
            key(&mut w, Key::Enter);
            assert!(w.outbox.is_empty());
            assert_eq!(voice_of(&w).menu, None);
            key(&mut w, Key::Down);
        }
        assert!(voice_of(&w).status.contains("engine"), "{}", voice_of(&w).status);
    }

    #[test]
    fn the_test_runs_on_a_model_that_is_here_and_enter_stops_it() {
        use crate::model::VoiceTest;
        let mut w = voice_settings();
        let set = |w: &mut Workspace, f: &dyn Fn(&mut crate::model::VoicePage)| {
            if let Some(Overlay::Settings(s)) = &mut w.overlay {
                f(&mut s.voice);
            }
        };
        set(&mut w, &|p| p.choose_engine(Some("whisper".into())));
        set(&mut w, &|p| p.cursor = VOICE_TEST_ROW);
        key(&mut w, Key::Enter);
        assert!(w.outbox.is_empty() && voice_of(&w).status.contains("Download"), "the runtime is not here yet");
        set(&mut w, &|p| p.runtime_size = None);
        key(&mut w, Key::Enter);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::StartVoiceTest { model, device: None }) if model == "tiny"));
        assert!(matches!(voice_of(&w).test, VoiceTest::Listening { .. }));
        key(&mut w, Key::Up);
        assert_eq!(voice_of(&w).cursor, VOICE_TEST_ROW, "stays on the button that stops it");
        key(&mut w, Key::Enter);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::StopVoiceTest)));
        assert_eq!(voice_of(&w).test, VoiceTest::Hearing);
        key(&mut w, Key::Enter);
        assert!(w.outbox.is_empty(), "the engine is at it");
    }

    #[test]
    fn the_page_shows_the_level_and_the_words_in_their_own_window() {
        use crate::model::VoiceTest;
        let draw_page = |test: VoiceTest| {
            let mut s = sample_settings();
            s.voice.test = test;
            s.voice.engine = Some("parakeet".into());
            let backend = ratatui::backend::TestBackend::new(90, 24);
            let mut terminal = ratatui::Terminal::new(backend).unwrap();
            let theme = Theme::builtin("dark").unwrap();
            terminal.draw(|f| voice_page(f, f.area(), &s, &theme, Color::Reset, &mut Drawn::default())).unwrap();
            let buffer = terminal.backend().buffer().clone();
            (0..24).map(|y| (0..90).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
        };
        let listening = draw_page(VoiceTest::Listening { level: 0.5, seconds: 3 });
        assert!(listening.contains(&"█".repeat(12)) && listening.contains(&"░".repeat(12)), "{listening}");
        assert!(listening.contains("[ Stop ]") && listening.contains("3 s"), "{listening}");
        let heard = draw_page(VoiceTest::Heard("привет как дела".into()));
        assert!(heard.contains("привет как дела") && heard.contains("┌") | heard.contains("╭"), "{heard}");
        assert!(draw_page(VoiceTest::Heard(String::new())).contains("No words heard"));
    }

    /// CON-114: the Memory page edits the node limit as text and sends the typed number on Ctrl+S.
    fn memory_settings(w: &mut Workspace) {
        let mut s = sample_settings();
        s.section = s.sections.iter().position(|n| n == "Memory").unwrap();
        s.focus = SettingsPane::Page;
        w.overlay = Some(Overlay::Settings(s));
    }

    fn memory_of(w: &Workspace) -> crate::model::MemoryPage {
        match &w.overlay {
            Some(Overlay::Settings(s)) => s.memory.clone(),
            _ => panic!("no settings"),
        }
    }

    fn profiles_settings(w: &mut Workspace) {
        let mut s = sample_settings();
        s.section = s.sections.iter().position(|n| n == PROFILES_SECTION).unwrap();
        s.focus = SettingsPane::Page;
        let row = |name: &str, current: bool| crate::model::ProfileRow { name: name.into(), provider: "claude-code".into(), model: "m".into(), claude: Some(current), chatgpt: false, current, folder: format!("/h/.harness/profiles/{name}"), kind: "claude-code".into(), claude_account: None, agy: None, agy_account: None };
        s.profiles.rows = vec![row("default", true), row("max", false)];
        w.overlay = Some(Overlay::Settings(s));
    }

    fn profiles_of(w: &Workspace) -> ProfilesPage {
        match &w.overlay {
            Some(Overlay::Settings(s)) => s.profiles.clone(),
            _ => panic!("no settings"),
        }
    }

    /// CON-125: Add asks a name and sends it; Delete refuses default and the profile in use, asks
    /// for any other, and sends it on yes; Use sends the profile; Esc leaves what is being done, not
    /// the settings.
    #[test]
    fn the_profiles_tab_adds_deletes_uses_and_signs_in() {
        let mut w = Workspace::one(Default::default(), "t");
        profiles_settings(&mut w);
        for k in [Key::Char('a'), Key::Char('w'), Key::Char('O'), Key::Char('k'), Key::Char('/'), Key::Enter] {
            key(&mut w, k);
        }
        assert!(matches!(w.outbox.first(), Some(Outgoing::ProfileAdd { name }) if name == "wk"), "only what a name may hold is typed: {:?}", w.outbox);
        w.outbox.clear();
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            (s.section, s.focus) = (s.sections.iter().position(|n| n == PROFILES_SECTION).unwrap(), SettingsPane::Page);
        }
        key(&mut w, Key::Char('d'));
        assert!(profiles_of(&w).status.contains("cannot be deleted") && w.outbox.is_empty());
        key(&mut w, Key::Down);
        key(&mut w, Key::Char('d'));
        assert_eq!(profiles_of(&w).mode, ProfilesMode::Deleting);
        key(&mut w, Key::Esc);
        assert_eq!(profiles_of(&w).mode, ProfilesMode::List, "Esc keeps it");
        assert!(matches!(w.overlay, Some(Overlay::Settings(_))), "and the settings stay open");
        key(&mut w, Key::Char('d'));
        key(&mut w, Key::Char('y'));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ProfileDelete { name }) if name == "max"));
        key(&mut w, Key::Char('u'));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ProfileUse { name }) if name == "max"));
        key(&mut w, Key::Up);
        key(&mut w, Key::Char('u'));
        assert!(w.outbox.is_empty() && profiles_of(&w).status.contains("already runs on default"));

    }

    /// journal#784, journal#794: Enter on a line chooses it for the window (Use) and signs nothing in;
    /// the tab has no sign-in at all, and Edit moves onto the profile and opens the Provider page.
    #[test]
    fn enter_uses_a_profile_and_edit_opens_the_provider_page() {
        let mut w = Workspace::one(Default::default(), "t");
        profiles_settings(&mut w);
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ProfileUse { name }) if name == "max"), "Enter uses the line");
        assert!(w.outbox.is_empty());
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        assert!(!w.outbox.iter().any(|o| matches!(o, Outgoing::ProfileClaude { .. } | Outgoing::Login | Outgoing::Logout)), "no sign-in here: {:?}", w.outbox);
        w.outbox.clear();
        key(&mut w, Key::Char('e'));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ProfileUse { name }) if name == "max"));
        let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
        assert_eq!(s.sections[s.section], "Provider", "Edit opens the Provider page");
    }

    /// journal#808: the Provider page names the Claude account a profile is signed in as.
    #[test]
    fn the_provider_page_names_the_claude_account() {
        let mut w = on_provider_page();
        w.overlay = None;
        w.auth = Some(AuthPage { delegate: true, profile: "max".into(), claude_signed: Some(true), claude_account: Some("me@example.com (max)".into()), ..Default::default() });
        w.view_mut().status.fields = vec![("ADAPTER".into(), "claude-code".into()), ("MODEL".into(), "m".into())];
        let s = settings_for(&w);
        let backend = ratatui::backend::TestBackend::new(100, 20);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let theme = Theme::builtin("dark").unwrap();
        terminal.draw(|f| provider_page(f, f.area(), &s, &theme, Color::Reset, &mut Drawn::default())).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen = (0..20).map(|y| (0..100).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(screen.contains("me@example.com (max)"), "{screen}");
    }

    /// journal#913: Codex is listed, last, only where it is installed; its page says the profile's
    /// sign-in and its button hands the terminal to `codex login` for that profile.
    #[test]
    fn codex_is_listed_where_it_is_installed_and_signs_in_by_its_own_login() {
        let mut w = on_provider_page();
        w.overlay = None;
        w.auth = Some(AuthPage { profile: "max".into(), codex_signed: None, ..Default::default() });
        assert!(!settings_for(&w).providers.iter().any(|p| p.name == CODEX_PROVIDER), "not installed: not listed");
        w.auth = Some(AuthPage { profile: "max".into(), codex_signed: Some(false), ..Default::default() });
        w.view_mut().status.fields = vec![("ADAPTER".into(), "codex".into()), ("MODEL".into(), "m".into())];
        let s = settings_for(&w);
        assert_eq!(s.providers.last().map(|p| p.name.as_str()), Some(CODEX_PROVIDER), "last, so the rows above keep their places");
        assert_eq!(s.providers[s.provider].name, CODEX_PROVIDER, "the tab's adapter is chosen");
        assert_eq!(login_label(&s), "Login");
        let backend = ratatui::backend::TestBackend::new(100, 20);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let theme = Theme::builtin("dark").unwrap();
        terminal.draw(|f| provider_page(f, f.area(), &s, &theme, Color::Reset, &mut Drawn::default())).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen = (0..20).map(|y| (0..100).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(screen.contains("Not signed in for max"), "{screen}");
        w.overlay = Some(Overlay::Settings(s));
        press_sign_in(&mut w);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ProfileCodex { name, login: true }) if name == "max"));
    }

    #[test]
    fn agy_is_listed_where_it_is_installed_with_account_and_toggles() {
        let mut w = on_provider_page();
        w.overlay = None;
        w.auth = Some(AuthPage { profile: "default".into(), agy_signed: None, ..Default::default() });
        assert!(!settings_for(&w).providers.iter().any(|p| p.name == AGY_PROVIDER), "not installed: not listed");
        w.auth = Some(AuthPage {
            profile: "default".into(),
            agy_signed: Some(true),
            agy_account: Some("dev@example.com (Google OAuth)".into()),
            agy_row: (true, true),
            ..Default::default()
        });
        w.view_mut().status.fields = vec![("ADAPTER".into(), "agy".into()), ("MODEL".into(), "gemini-4-carbon-medium".into())];
        let s = settings_for(&w);
        assert_eq!(s.providers.last().map(|p| p.name.as_str()), Some(AGY_PROVIDER));
        assert_eq!(s.providers[s.provider].name, AGY_PROVIDER);
        assert_eq!((s.delegate_own, s.delegate_skip), (true, true));
        let backend = ratatui::backend::TestBackend::new(100, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let theme = Theme::builtin("dark").unwrap();
        terminal.draw(|f| provider_page(f, f.area(), &s, &theme, Color::Reset, &mut Drawn::default())).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen = (0..24).map(|y| (0..100).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(screen.contains("dev@example.com (Google OAuth)") && screen.contains("Your environment"), "{screen}");
        w.overlay = Some(Overlay::Settings(s));
        press_sign_in(&mut w);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ProfileAgy { name, login: true }) if name == "default"));
    }

    /// journal#2539: clicking the Default model row on Antigravity (`agy`) unfolds the Google /
    /// Antigravity model dropdown even when `provider_models` has not arrived yet (e.g. right after
    /// `--handoff` or `Use` on a profile), scrolls through all 20 models with the mouse wheel,
    /// picks a model on click, and toggles closed on a second click of the Default model row.
    #[test]
    fn agy_model_dropdown_unfolds_on_click_scrolls_by_wheel_and_toggles_closed() {
        let mut w = on_provider_page();
        w.live = true;
        w.overlay = None;
        w.auth = Some(AuthPage {
            profile: "claude-personal".into(),
            agy_signed: Some(true),
            agy_account: Some("dev@example.com (Google OAuth)".into()),
            agy_row: (true, true),
            provider_models: Vec::new(),
            ..Default::default()
        });
        w.view_mut().status.fields = vec![
            ("ADAPTER".into(), "agy".into()),
            ("MODEL".into(), "gemini-4-carbon-medium".into()),
        ];
        w.overlay = Some(Overlay::Settings(settings_for(&w)));

        // First click on Default model row unfolds the dropdown on the active Gemini model.
        click(&mut w, Target::ModelRow);
        assert!(
            page(&w).model_menu.is_some(),
            "clicking Default model on agy must unfold model_menu even before provider_models arrives"
        );
        let backend = ratatui::backend::TestBackend::new(110, 28);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let theme = Theme::builtin("dark").unwrap();
        let mut drawn = Drawn::default();
        terminal
            .draw(|f| {
                let Some(Overlay::Settings(s)) = &w.overlay else { unreachable!() };
                provider_page(f, f.area(), s, &theme, Color::Reset, &mut drawn);
            })
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen = (0..28)
            .map(|y| (0..110).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            screen.contains("gemini-4-neon-high") && screen.contains("Gemini 4 Carbon (Medium)"),
            "unfolded dropdown must render Google Gemini models:\n{screen}"
        );

        // Mouse wheel down moves selection inside the open model_menu rather than scrolling the transcript.
        let before_scroll = w.view().scroll;
        let before_at = page(&w).model_menu.unwrap();
        let mut app = crate::fixtures::welcome();
        app.mode = crate::model::Mode::Session(w);
        crate::input::scroll(&mut app, -3);
        let crate::model::Mode::Session(mut w) = app.mode else { unreachable!() };
        assert_eq!(w.view().scroll, before_scroll, "background transcript must not scroll while model_menu is open");
        assert_eq!(page(&w).model_menu, Some(before_at + 3), "mouse wheel down advances model_menu cursor");

        // Second click on Default model row toggles the dropdown closed.
        click(&mut w, Target::ModelRow);
        assert_eq!(page(&w).model_menu, None, "second click on Default model toggles model_menu closed");

        // Open again and click a Google Gemini model choice: saves at once.
        click(&mut w, Target::ModelRow);
        w.outbox.clear();
        click(&mut w, Target::ModelChoice(0));
        assert_eq!(page(&w).model_menu, None);
        assert_eq!(page(&w).model, "gemini-4-neon-high");
        assert!(matches!(
            w.outbox.pop(),
            Some(Outgoing::SaveSettings { provider, model, .. }) if provider == AGY_PROVIDER && model == "gemini-4-neon-high"
        ));
    }

    /// journal#806: choosing an adapter on the Provider page saves it to the window's profile at once,
    /// and the settings stay open.
    #[test]
    fn choosing_an_adapter_saves_it_at_once() {
        let mut w = on_provider_page();
        w.live = true;
        w.outbox.clear();
        let plan = row(&w, PLAN_PROVIDER);
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            (s.focus, s.cursor) = (SettingsPane::Page, plan);
        }
        key(&mut w, Key::Char(' '));
        assert!(matches!(w.outbox.last(), Some(Outgoing::SaveSettings { provider, .. }) if provider == PLAN_PROVIDER), "{:?}", w.outbox);
        assert!(matches!(w.overlay, Some(Overlay::Settings(_))), "the settings stay open");
    }

    /// journal#802: Right goes from the list to the buttons, Up and Down move among them, Enter
    /// presses one, Left goes back to the list.
    #[test]
    fn right_reaches_the_profiles_buttons() {
        let mut w = Workspace::one(Default::default(), "t");
        profiles_settings(&mut w);
        key(&mut w, Key::Down);
        key(&mut w, Key::Right);
        assert_eq!(profiles_of(&w).button, Some(0), "on Add");
        key(&mut w, Key::Down);
        key(&mut w, Key::Down);
        assert_eq!(profiles_of(&w).button, Some(2), "on Delete");
        key(&mut w, Key::Enter);
        assert_eq!(profiles_of(&w).mode, ProfilesMode::Deleting, "Delete asks about max");
        key(&mut w, Key::Esc);
        key(&mut w, Key::Right);
        assert_eq!(profiles_of(&w).button, Some(0));
        key(&mut w, Key::Left);
        assert_eq!(profiles_of(&w).button, None, "Left goes back to the list");
        let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
        assert_eq!(s.focus, SettingsPane::Page, "and stays on the page");
    }

    /// journal#802: a profile signed in to Claude Code switches account in one step, signing out of
    /// only its own login; o signs out without signing in again.
    #[test]
    fn a_signed_in_claude_code_profile_switches_account() {
        let mut w = on_provider_page();
        w.overlay = None;
        w.auth = Some(AuthPage { delegate: true, profile: "max".into(), claude_signed: Some(true), ..Default::default() });
        w.view_mut().status.fields = vec![("ADAPTER".into(), "claude-code".into()), ("MODEL".into(), "m".into())];
        w.overlay = Some(Overlay::Settings(settings_for(&w)));
        let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
        assert_eq!(login_label(s), "Switch account");
        press_sign_in(&mut w);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ProfileClaudeSwitch { name }) if name == "max"));
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            (s.focus, s.cursor) = (SettingsPane::Page, s.providers.len());
        }
        key(&mut w, Key::Char('o'));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::ProfileClaude { name, login: false }) if name == "max"), "o signs out only");
    }

    /// journal#799: Add makes the profile, moves the window onto it and opens its Provider page; what
    /// a name cannot hold, and an empty name, are said, not dropped without a word.
    #[test]
    fn add_moves_onto_the_new_profile_and_says_what_a_name_cannot_hold() {
        let mut w = Workspace::one(Default::default(), "t");
        profiles_settings(&mut w);
        key(&mut w, Key::Char('a'));
        key(&mut w, Key::Enter);
        assert!(w.outbox.is_empty() && profiles_of(&w).status.contains("name"), "empty: {}", profiles_of(&w).status);
        assert!(matches!(profiles_of(&w).mode, ProfilesMode::Naming(_)), "still asking the name");
        key(&mut w, Key::Char('W'));
        assert!(profiles_of(&w).status.contains("lowercase"), "a capital is said: {}", profiles_of(&w).status);
        key(&mut w, Key::Char('ж'));
        assert!(profiles_of(&w).status.contains("lowercase"), "a Cyrillic letter is said");
        for c in "max2".chars() {
            key(&mut w, Key::Char(c));
        }
        key(&mut w, Key::Enter);
        assert!(matches!(w.outbox.first(), Some(Outgoing::ProfileAdd { name }) if name == "max2"), "{:?}", w.outbox);
        assert!(matches!(w.outbox.get(1), Some(Outgoing::ProfileUse { name }) if name == "max2"), "{:?}", w.outbox);
        let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
        assert_eq!(s.sections[s.section], "Provider", "its Provider page opens");
    }

    /// journal#796: Left from any section's page goes back to the list of sections, and Left there
    /// stays there.
    #[test]
    fn left_goes_back_to_the_sections_from_every_page() {
        let names: Vec<String> = sample_settings().sections;
        for name in names {
            let mut w = Workspace::one(Default::default(), "t");
            let mut s = sample_settings();
            s.section = s.sections.iter().position(|n| *n == name).unwrap();
            s.focus = SettingsPane::Page;
            w.overlay = Some(Overlay::Settings(s));
            key(&mut w, Key::Left);
            let Some(Overlay::Settings(s)) = &w.overlay else { panic!("{name}: the settings closed") };
            assert_eq!(s.focus, SettingsPane::Sections, "{name}: Left goes to the sections");
            key(&mut w, Key::Left);
            let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
            assert_eq!(s.focus, SettingsPane::Sections, "{name}: Left on the sections stays there");
        }
    }

    /// CON-125: the list in one field on the left, the four buttons on the right, at 80 columns.
    #[test]
    fn the_profiles_tab_draws_the_list_and_its_buttons() {
        let mut w = Workspace::one(Default::default(), "t");
        profiles_settings(&mut w);
        let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
        let backend = ratatui::backend::TestBackend::new(64, 16);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let theme = Theme::builtin("dark").unwrap();
        let mut drawn = Drawn::default();
        terminal.draw(|f| profiles_page(f, f.area(), s, &theme, Color::Reset, &mut drawn)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen = (0..16).map(|y| (0..64).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n");
        for want in ["● default", "max", "[ Add    ]", "[ Edit   ]", "[ Delete ]", "[ Use    ]", "┌", "└"] {
            assert!(screen.contains(want), "{want:?} missing:\n{screen}");
        }
        assert_eq!(drawn.hits.iter().filter(|h| matches!(h.target, Target::ProfileButton(i) if i < 4)).count(), 4);
        // No sign-in on this tab (journal#794).
        assert!(!screen.contains("Sign in") && !screen.contains("Sign out"), "{screen}");
        w.overlay = None;
        let _ = &mut w;
    }

    #[test]
    fn the_memory_page_saves_the_typed_limit() {
        let mut w = Workspace::one(Default::default(), "t");
        memory_settings(&mut w);
        assert_eq!(memory_of(&w).map_max_nodes, 200, "the default shows");
        for k in [Key::Enter, Key::Backspace, Key::Char('5')] {
            key(&mut w, k);
        }
        assert_eq!(memory_of(&w).typed, "205");
        key(&mut w, Key::Ctrl('s'));
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::SaveMapLimit { limit: 205 })));
        assert_eq!((memory_of(&w).map_max_nodes, memory_of(&w).editing), (205, false));
        assert!(memory_of(&w).status.contains("keeps its limit until it restarts"));
    }

    /// ADR 0028, CON-141: the Journal page chooses the tracker, the gh folder and the option; a
    /// public repository asks once; c and r ask the window for gh; Ctrl+S sends the settings.
    #[test]
    fn the_journal_page_saves_the_projects_tracker_settings() {
        let mut w = Workspace::one(Default::default(), "t");
        let mut s = sample_settings();
        s.section = s.sections.iter().position(|n| n == JOURNAL_SECTION).unwrap();
        s.focus = SettingsPane::Page;
        s.journal = crate::model::JournalPage { place: "acme/widgets".into(), visibility: "PUBLIC WRITE".into(), ..Default::default() };
        w.overlay = Some(Overlay::Settings(s));
        let page = |w: &Workspace| match &w.overlay {
            Some(Overlay::Settings(s)) => s.journal.clone(),
            _ => panic!("no settings"),
        };
        key(&mut w, Key::Enter);
        assert_eq!(crate::model::TRACKERS[page(&w).tracker].0, "clickup", "Enter on the tracker goes to the next");
        for _ in 0..4 {
            key(&mut w, Key::Enter);
        }
        assert_eq!(page(&w).tracker, 0, "and round to github");
        key(&mut w, Key::Down);
        for k in [Key::Enter, Key::Char('/'), Key::Char('g'), Key::Enter] {
            key(&mut w, k);
        }
        assert_eq!(page(&w).gh_dir, "/g");
        for _ in 0..4 {
            key(&mut w, Key::Down);
        }
        key(&mut w, Key::Char(' '));
        assert!(page(&w).confirming && !page(&w).enabled, "a public repository asks first");
        key(&mut w, Key::Char('y'));
        assert!(page(&w).enabled && page(&w).public_ok);
        key(&mut w, Key::Char('c'));
        key(&mut w, Key::Char('r'));
        key(&mut w, Key::Ctrl('s'));
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::JournalConnect)));
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::JournalCheck)));
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::SaveJournalIssues { tracker, gh_dir, enabled: true, public_ok: true, .. } if tracker == "github" && gh_dir == "/g")), "{:?}", w.outbox);
        // Space again turns it off, with no question.
        key(&mut w, Key::Char(' '));
        assert!(!page(&w).enabled && !page(&w).confirming);
    }

    /// CON-143 amended: Settings > Journal configures Jira (place, masked token, site URL, email)
    /// without ever rendering the raw token on screen, and sends all fields on Ctrl+S.
    #[test]
    fn the_journal_page_configures_jira_with_masked_token() {
        let mut w = Workspace::one(Default::default(), "t");
        let mut s = sample_settings();
        s.section = s.sections.iter().position(|n| n == JOURNAL_SECTION).unwrap();
        s.focus = SettingsPane::Page;
        w.overlay = Some(Overlay::Settings(s));

        // Cycle Tracker to jira (index 3: github -> clickup -> asana -> jira)
        for _ in 0..3 {
            key(&mut w, Key::Enter);
        }
        // Row 1: Jira project key
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        for ch in "PROJ".chars() {
            key(&mut w, Key::Char(ch));
        }
        key(&mut w, Key::Enter);
        // Row 2: API token (masked)
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        for ch in "jira_secret_tok".chars() {
            key(&mut w, Key::Char(ch));
        }
        key(&mut w, Key::Enter);
        // Row 3: Jira site URL
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        for ch in "https://acme.atlassian.net".chars() {
            key(&mut w, Key::Char(ch));
        }
        key(&mut w, Key::Enter);
        // Row 4: Jira email
        key(&mut w, Key::Down);
        key(&mut w, Key::Enter);
        for ch in "dev@acme.com".chars() {
            key(&mut w, Key::Char(ch));
        }
        key(&mut w, Key::Enter);
        // Row 5: enable
        key(&mut w, Key::Down);
        key(&mut w, Key::Char(' '));

        // Render and verify raw token never appears on screen
        let theme = crate::theme::Theme::builtin("dark").unwrap();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(130, 36)).unwrap();
        let mut drawn = Drawn::default();
        term.draw(|f| draw(f, f.area(), w.overlay.as_ref().unwrap(), &theme, &mut drawn)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(!screen.contains("jira_secret_tok"), "API token must be masked on screen: {screen}");

        key(&mut w, Key::Ctrl('s'));
        assert!(
            w.outbox.iter().any(|o| matches!(
                o,
                Outgoing::SaveJournalIssues { tracker, place, site_url, email, token, enabled: true, .. }
                if tracker == "jira"
                    && place == "PROJ"
                    && site_url == "https://acme.atlassian.net"
                    && email == "dev@acme.com"
                    && token == "jira_secret_tok"
            )),
            "{:?}",
            w.outbox
        );
    }

    /// CON-231: Settings > Journal cycles compiled storage adapters, fills defaults, masks the
    /// typed password on screen, approves SHA-256 on `a`, and triggers full migration on `m`.
    #[test]
    fn the_journal_page_approves_adapter_masks_password_and_migrates() {
        let mut w = Workspace::one(Default::default(), "t");
        let mut s = sample_settings();
        s.section = s.sections.iter().position(|n| n == JOURNAL_SECTION).unwrap();
        s.focus = SettingsPane::Page;
        s.journal = crate::model::JournalPage {
            project: "/tmp/app".into(),
            active_adapter: "sqlite".into(),
            adapters: vec![
                crate::model::JournalAdapterRow {
                    name: "sqlite".into(),
                    template: "built-in".into(),
                    standing: "built-in".into(),
                    ..Default::default()
                },
                crate::model::JournalAdapterRow {
                    name: "neo4j".into(),
                    template: "neo4j".into(),
                    standing: "unapproved".into(),
                    default_url: "http://127.0.0.1:7474".into(),
                    default_database: "neo4j".into(),
                    default_user: "neo4j".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        w.overlay = Some(Overlay::Settings(s));

        // Move down to row 6 (Storage adapter) and cycle to neo4j.
        for _ in 0..6 {
            key(&mut w, Key::Down);
        }
        key(&mut w, Key::Enter);

        // Move down to row 10 (Password) and type a secret.
        for _ in 0..4 {
            key(&mut w, Key::Down);
        }
        key(&mut w, Key::Enter);
        for ch in "SuperSecret99".chars() {
            key(&mut w, Key::Char(ch));
        }
        key(&mut w, Key::Enter);

        // Render and verify the raw password never appears on screen.
        let theme = crate::theme::Theme::builtin("dark").unwrap();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(130, 36)).unwrap();
        let mut drawn = Drawn::default();
        term.draw(|f| draw(f, f.area(), w.overlay.as_ref().unwrap(), &theme, &mut drawn)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(!screen.contains("SuperSecret99"), "password must be masked on screen: {screen}");
        assert!(screen.contains("•••••••••••••"), "masked bullets must render: {screen}");

        // Press `a` to approve SHA-256, then `m` to migrate & switch.
        key(&mut w, Key::Char('a'));
        key(&mut w, Key::Char('m'));
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::ApproveJournalAdapter { name } if name == "neo4j")), "{:?}", w.outbox);
        assert!(
            w.outbox.iter().any(|o| matches!(
                o,
                Outgoing::MigrateJournalAdapter { adapter, url, database, user, password }
                if adapter == "neo4j"
                    && url == "http://127.0.0.1:7474"
                    && database == "neo4j"
                    && user == "neo4j"
                    && password == "SuperSecret99"
            )),
            "{:?}",
            w.outbox
        );
    }

    /// CON-216: Settings > Pipelines names PASM and Reliability monitoring, and a typed number of
    /// days is saved on Ctrl+S.
    #[test]
    fn the_pipelines_page_lists_both_kinds_and_saves_the_days() {
        let mut w = Workspace::one(Default::default(), "t");
        let mut s = sample_settings();
        s.section = s.sections.iter().position(|n| n == PIPELINES_SECTION).unwrap();
        s.focus = SettingsPane::Page;
        s.pipelines.pipelines = vec!["orders: 2 in the pool, 1 open, 0 queued".into()];
        w.overlay = Some(Overlay::Settings(s));
        let theme = crate::theme::Theme::builtin("dark").unwrap();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
        let mut drawn = Drawn::default();
        term.draw(|f| draw(f, f.area(), w.overlay.as_ref().unwrap(), &theme, &mut drawn)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("PASM") && screen.contains("Reliability monitoring") && screen.contains("orders: 2 in the pool"), "both kinds and the project's pipeline");
        // Nothing cut at the edge at a narrow width, and the headers in the accent (journal#1923).
        let mut narrow = ratatui::Terminal::new(ratatui::backend::TestBackend::new(90, 40)).unwrap();
        narrow.draw(|f| draw(f, f.area(), w.overlay.as_ref().unwrap(), &theme, &mut drawn)).unwrap();
        let buf = narrow.backend().buffer().clone();
        let rows: Vec<String> = (0..40).map(|y| (0..90).map(|x| buf[(x, y)].symbol().to_string()).collect()).collect();
        let joined = rows.iter().map(|r| r.trim()).collect::<Vec<_>>().join(" ");
        for words in ["deleted hourly.", "docs/pipelines.md."] {
            assert!(joined.contains(words), "{words} wraps whole: {joined}");
        }
        let (hy, hx) = rows.iter().enumerate().find_map(|(y, r)| r.find(" PASM ").map(|x| (y, r[..x].chars().count() + 1))).expect("the PASM header");
        assert_eq!(buf[(hx as u16, hy as u16)].fg, theme.accent, "the header is drawn in the accent");
        for k in [Key::Char('4'), Key::Char('5'), Key::Ctrl('s')] {
            key(&mut w, k);
        }
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::SavePipelineRetention { days: 45 })), "{:?}", w.outbox);
    }

    /// CON-225 as amended (journal#2216 p.4): Settings > Team shows only where the app gives it a
    /// page; it adds, binds, removes and sets the feed; a new token shows once.
    #[test]
    fn the_team_page_runs_the_team() {
        use crate::model::{TeamMember, TeamMode, TeamPage};
        let mut w = Workspace::one(Default::default(), "t");
        assert!(!settings_for(&w).sections.iter().any(|n| n == TEAM_SECTION), "no Team where the daemon has no members");
        w.team = Some(TeamPage {
            members: vec![TeamMember { name: "ann".into(), admin: true }, TeamMember { name: "bob".into(), ..Default::default() }],
            feed: vec![("plan_approved".into(), "wake".into()), ("spec".into(), "wake".into()), ("done".into(), "wait".into())],
            ..Default::default()
        });
        let mut s = settings_for(&w);
        let at = s.sections.iter().position(|n| n == TEAM_SECTION).expect("Team is listed");
        assert_eq!(s.sections[at - 1], PROFILES_SECTION, "right after Profiles");
        s.section = at;
        s.focus = SettingsPane::Page;
        w.overlay = Some(Overlay::Settings(s));
        let page = |w: &Workspace| match &w.overlay {
            Some(Overlay::Settings(s)) => s.team.clone(),
            _ => panic!("no settings"),
        };
        // A member added by name.
        key(&mut w, Key::Char('a'));
        for c in "carol".chars() {
            key(&mut w, Key::Char(c));
        }
        key(&mut w, Key::Enter);
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::TeamAddMember { name, admin: false } if name == "carol")), "{:?}", w.outbox);
        key(&mut w, Key::Down);
        // bob removed, after a yes.
        key(&mut w, Key::Char('x'));
        assert_eq!(page(&w).mode, TeamMode::ConfirmRemove);
        key(&mut w, Key::Char('y'));
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::TeamRemoveMember { name } if name == "bob")));
        // The feed: Space on 'done' turns wait to off.
        key(&mut w, Key::Down);
        key(&mut w, Key::Down);
        key(&mut w, Key::Down);
        key(&mut w, Key::Char(' '));
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::TeamFeed { kind, how } if kind == "done" && how == "off")), "{:?}", w.outbox);
        // A token's box: shown, then gone with Enter.
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.team.token = Some(("carol".into(), "mt_secret".into()));
        }
        key(&mut w, Key::Enter);
        assert!(page(&w).token.is_none(), "the token's box closes, and the token with it");
    }

    /// ADR 0029: the Games page turns games and hold'em on or off and sends them on Ctrl+S.
    #[test]
    fn the_games_page_turns_games_on_and_saves() {
        let mut w = Workspace::one(Default::default(), "t");
        let mut s = sample_settings();
        s.section = s.sections.iter().position(|n| n == GAMES_SECTION).unwrap();
        s.focus = SettingsPane::Page;
        w.overlay = Some(Overlay::Settings(s));
        let page = |w: &Workspace| match &w.overlay {
            Some(Overlay::Settings(s)) => s.games.clone(),
            _ => panic!("no settings"),
        };
        assert!(!page(&w).enabled && page(&w).texas_holdem, "off by default, hold'em on");
        key(&mut w, Key::Char(' '));
        key(&mut w, Key::Down);
        key(&mut w, Key::Char(' '));
        key(&mut w, Key::Ctrl('s'));
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::SaveGames { enabled: true, texas_holdem: false })), "{:?}", w.outbox);
    }

    /// CON-201: Settings > Tools lists the MCP servers with their source and count, and Enter or
    /// Space turns the one under the cursor on or off and saves it at once.
    #[test]
    fn the_tools_page_lists_servers_and_turns_one_off() {
        let mut w = Workspace::one(Default::default(), "t");
        let row = |name: &str, source: &str, on: bool, tools: Option<usize>| crate::model::McpServerRow { name: name.into(), source: source.into(), on, tools };
        w.tools = Some(crate::model::ToolsPage { servers: vec![row("rea", "claude: user", true, Some(207)), row("plugin_chrome-devtools-mcp_chrome-devtools", "plugin cd", false, None)], ..Default::default() });
        let mut s = settings_for(&w);
        s.section = s.sections.iter().position(|n| n == "Tools").unwrap();
        s.focus = SettingsPane::Page;
        w.overlay = Some(Overlay::Settings(s));
        let theme = crate::theme::Theme::builtin("dark").unwrap();
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
        let mut drawn = Drawn::default();
        terminal.draw(|f| draw(f, f.area(), w.overlay.as_ref().unwrap(), &theme, &mut drawn)).unwrap();
        let screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        for want in ["MCP SERVERS", "[ Update (u) ]", "● on", "rea", "claude: user", "207 tools", "○ off", "plugin_chrome-devtools-mcp", "plugin cd", "not listed yet"] {
            let rows: Vec<String> = terminal.backend().buffer().content().chunks(140).map(|l| l.iter().map(|c| c.symbol()).collect()).collect();
            assert!(screen.contains(want), "{want} on the page:\n{}", rows.join("\n"));
        }
        assert!(drawn.hits.iter().any(|h| h.target == Target::ToolsUpdate), "ToolsUpdate hit target");
        key(&mut w, Key::Char('u'));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::SyncMcpServers)));
        click(&mut w, Target::ToolsUpdate);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::SyncMcpServers)));
        key(&mut w, Key::Enter);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::SaveMcpServer { name, on: false }) if name == "rea"));
        key(&mut w, Key::Down);
        key(&mut w, Key::Char(' '));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::SaveMcpServer { name, on: true }) if name.starts_with("plugin_chrome")));
        let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
        assert_eq!(s.tools.servers.iter().map(|r| r.on).collect::<Vec<_>>(), [false, true]);
        assert!(s.tools.status.starts_with("Saved"));
        key(&mut w, Key::Left);
        let Some(Overlay::Settings(s)) = &w.overlay else { panic!() };
        assert_eq!(s.focus, SettingsPane::Sections);
    }

    /// journal#2657: Settings > Tools renders Chrome bridge status & install/reinstall button,
    /// and both `i` hotkey and mouse click emit `Outgoing::InstallChromeBridge`.
    #[test]
    fn the_tools_page_shows_chrome_bridge_and_installs() {
        let mut w = Workspace::one(Default::default(), "t");
        w.tools = Some(crate::model::ToolsPage {
            chrome: crate::model::ChromeBridgeView {
                installed: false,
                connected: false,
                extension_version: String::new(),
                tabs_count: None,
                ext_dir: "/tmp/chrome-extension".into(),
            },
            ..Default::default()
        });
        let mut s = settings_for(&w);
        s.section = s.sections.iter().position(|n| n == "Tools").unwrap();
        s.focus = SettingsPane::Page;
        w.overlay = Some(Overlay::Settings(s));
        let theme = crate::theme::Theme::builtin("dark").unwrap();
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
        let mut drawn = Drawn::default();
        terminal.draw(|f| draw(f, f.area(), w.overlay.as_ref().unwrap(), &theme, &mut drawn)).unwrap();
        let screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        for want in ["CHROME BRIDGE", "[ Install (i) ]", "○ missing", "○ disconnected", "/tmp/chrome-extension"] {
            assert!(screen.contains(want), "missing `{want}` in:\n{screen}");
        }
        assert!(drawn.hits.iter().any(|h| h.target == Target::ToolsChromeInstall), "ToolsChromeInstall hit target");
        key(&mut w, Key::Char('i'));
        assert!(matches!(w.outbox.pop(), Some(Outgoing::InstallChromeBridge)));
        click(&mut w, Target::ToolsChromeInstall);
        assert!(matches!(w.outbox.pop(), Some(Outgoing::InstallChromeBridge)));
    }

    /// CON-118: the second row saves its own setting and leaves the first.
    #[test]
    fn the_memory_page_saves_the_page_of_linked_entries() {
        let mut w = Workspace::one(Default::default(), "t");
        memory_settings(&mut w);
        assert_eq!(memory_of(&w).search_max_linked, 100, "the default shows");
        for k in [Key::Down, Key::Enter, Key::Backspace, Key::Backspace, Key::Ctrl('s')] {
            key(&mut w, k);
        }
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::SaveSearchPage { limit: 1 })));
        assert!(!w.outbox.iter().any(|o| matches!(o, Outgoing::SaveMapLimit { .. })));
        assert_eq!((memory_of(&w).search_max_linked, memory_of(&w).map_max_nodes), (1, 200));
    }

    #[test]
    fn zero_is_no_limit_and_a_blank_is_not_sent() {
        let mut w = Workspace::one(Default::default(), "t");
        memory_settings(&mut w);
        key(&mut w, Key::Enter);
        for _ in 0..3 {
            key(&mut w, Key::Backspace);
        }
        key(&mut w, Key::Ctrl('s'));
        assert!(!w.outbox.iter().any(|o| matches!(o, Outgoing::SaveMapLimit { .. })), "a blank is no number");
        assert!(memory_of(&w).status.contains("not a number"), "{}", memory_of(&w).status);
        key(&mut w, Key::Char('0'));
        key(&mut w, Key::Ctrl('s'));
        assert!(w.outbox.iter().any(|o| matches!(o, Outgoing::SaveMapLimit { limit: 0 })));
    }

    #[test]
    fn the_memory_page_shows_what_the_config_holds() {
        let mut w = Workspace::one(Default::default(), "t");
        w.memory = Some(crate::model::MemoryPage { map_max_nodes: 7, ..Default::default() });
        assert_eq!(settings_for(&w).memory.map_max_nodes, 7);
    }

    /// CON-234: Settings > Provider shows the 3-tier Prompt load dropdown with help text, supports
    /// keyboard + click + wheel selection, and emits `Outgoing::SaveSettings { prompt_load, .. }`.
    #[test]
    fn prompt_load_dropdown_renders_help_and_saves_all_three_tiers() {
        use harness_api::PromptLoad;
        let mut w = Workspace::one(Default::default(), "t");
        w.live = true;
        w.auth = Some(AuthPage { prompt_load: PromptLoad::Medium, ..sample_auth() });
        w.overlay = Some(Overlay::Settings(settings_for(&w)));
        assert_eq!(page(&w).prompt_load, PromptLoad::Medium);

        // Render closed Provider page and verify label + help text + PromptLoadRow hit target.
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 36)).unwrap();
        let theme = crate::theme::Theme::builtin("dark").unwrap();
        let mut drawn = Drawn::default();
        terminal.draw(|f| draw(f, f.area(), w.overlay.as_ref().unwrap(), &theme, &mut drawn)).unwrap();
        let screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("Prompt load"), "row label rendered");
        assert!(screen.contains("This is medium model"), "default tier label rendered");
        assert!(screen.contains(PromptLoad::Medium.help()) || screen.contains(PromptLoad::Medium.short_help()), "help text rendered");
        assert!(drawn.hits.iter().any(|h| h.target == Target::PromptLoadRow), "PromptLoadRow hit target");

        // Click PromptLoadRow -> opens dropdown at Medium (index 1).
        click(&mut w, Target::PromptLoadRow);
        assert_eq!(page(&w).prompt_load_menu, Some(1));
        let mut drawn = Drawn::default();
        terminal.draw(|f| draw(f, f.area(), w.overlay.as_ref().unwrap(), &theme, &mut drawn)).unwrap();
        let open_screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        for tier in PromptLoad::ALL {
            assert!(open_screen.contains(tier.label()), "dropdown lists {}", tier.label());
            assert!(open_screen.contains(tier.short_help()), "dropdown lists short help for {}", tier.as_str());
        }
        assert_eq!(drawn.hits.iter().filter(|h| matches!(h.target, Target::PromptLoadChoice(_))).count(), 3);

        // Up + Enter selects Strong and saves.
        key(&mut w, Key::Up);
        assert_eq!(page(&w).prompt_load_menu, Some(0));
        key(&mut w, Key::Enter);
        assert_eq!(page(&w).prompt_load, PromptLoad::Strong);
        assert_eq!(page(&w).prompt_load_menu, None);
        assert!(matches!(w.outbox.last(), Some(Outgoing::SaveSettings { prompt_load: PromptLoad::Strong, .. })));

        // Click row again -> wheel down 2 steps -> Weak -> click choice 2 saves Weak.
        click(&mut w, Target::PromptLoadRow);
        assert_eq!(page(&w).prompt_load_menu, Some(0));
        let Some(Overlay::Settings(s)) = &mut w.overlay else { panic!() };
        assert!(dropdown_wheel(s, -2));
        assert_eq!(page(&w).prompt_load_menu, Some(2));
        click(&mut w, Target::PromptLoadChoice(2));
        assert_eq!(page(&w).prompt_load, PromptLoad::Weak);
        assert_eq!(page(&w).prompt_load_menu, None);
        assert!(matches!(w.outbox.last(), Some(Outgoing::SaveSettings { prompt_load: PromptLoad::Weak, .. })));
    }

    #[test]
    fn opencode_provider_shows_install_hint_when_missing_and_free_models_with_privacy_note_when_installed() {
        // 1. Missing opencode -> disabled row with install hint, selecting shows toast and does not switch.
        let mut w = on_provider_page();
        w.overlay = None;
        w.auth = Some(AuthPage { profile: "default".into(), opencode_installed: Some(false), ..Default::default() });
        let s_missing = settings_for(&w);
        let oc_idx = s_missing.providers.iter().position(|p| p.name == OPENCODE_PROVIDER).expect("opencode row present");
        assert!(
            s_missing.providers[oc_idx].disabled.as_deref().is_some_and(|d| d.contains("curl -fsSL https://opencode.ai/install | bash")),
            "expected install hint: {:?}",
            s_missing.providers[oc_idx].disabled
        );
        w.overlay = Some(Overlay::Settings(s_missing));
        choose_provider(&mut w, oc_idx);
        assert!(w.toast.as_ref().is_some_and(|t| t.text.contains("opencode.ai/install")), "toast should show install hint");
        assert_ne!(page(&w).provider, oc_idx, "disabled row must not be selected");

        // 2. Installed opencode -> selectable, fallback free models dropdown, privacy note rendered, SaveSettings emitted.
        let mut w2 = on_provider_page();
        w2.live = true;
        w2.overlay = None;
        w2.auth = Some(AuthPage {
            profile: "default".into(),
            opencode_installed: Some(true),
            opencode_row: (true, true),
            ..Default::default()
        });
        let s_ok = settings_for(&w2);
        let oc_idx2 = s_ok.providers.iter().position(|p| p.name == OPENCODE_PROVIDER).unwrap();
        assert!(s_ok.providers[oc_idx2].disabled.is_none());
        w2.overlay = Some(Overlay::Settings(s_ok));
        choose_provider(&mut w2, oc_idx2);
        assert_eq!(page(&w2).provider, oc_idx2);
        assert_eq!(page(&w2).model, "opencode/big-pickle");
        assert!(
            matches!(w2.outbox.last(), Some(Outgoing::SaveSettings { provider, model, .. }) if provider == OPENCODE_PROVIDER && model == "opencode/big-pickle"),
            "choosing opencode should emit SaveSettings: {:?}",
            w2.outbox
        );
        let models = models_for(page(&w2));
        assert!(models.iter().any(|m| m.id == "opencode/big-pickle"));
        assert!(models.iter().any(|m| m.id == "opencode/mimo-v2.6-flash-free"));

        let backend = ratatui::backend::TestBackend::new(110, 28);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let theme = Theme::builtin("dark").unwrap();
        let s_draw = page(&w2).clone();
        terminal.draw(|f| provider_page(f, f.area(), &s_draw, &theme, Color::Reset, &mut Drawn::default())).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen = (0..28).map(|y| (0..110).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(screen.contains("retain and train on prompt data"), "privacy note must be rendered:\n{screen}");
    }

    #[test]
    fn ollama_provider_shows_and_toggles_no_permission_prompts() {
        let mut w = on_provider_page();
        w.live = true;
        w.overlay = None;
        w.auth = Some(AuthPage {
            profile: "default".into(),
            own_loop_skip: false,
            ..Default::default()
        });
        let s = settings_for(&w);
        let ollama_idx = s.providers.iter().position(|p| p.name == "Ollama").expect("Ollama row present");
        w.overlay = Some(Overlay::Settings(s));
        choose_provider(&mut w, ollama_idx);
        assert_eq!(page(&w).provider, ollama_idx);
        assert!(!page(&w).delegate_skip);
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.model = "huihui_ai/gemma-4-abliterated:e4b".into();
        }

        let backend = ratatui::backend::TestBackend::new(110, 28);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let theme = Theme::builtin("dark").unwrap();
        let mut drawn = Drawn::default();
        let s_draw = page(&w).clone();
        terminal.draw(|f| provider_page(f, f.area(), &s_draw, &theme, Color::Reset, &mut drawn)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen = (0..28).map(|y| (0..110).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(screen.contains("No permission prompts"), "Ollama must show No permission prompts toggle:\n{screen}");
        assert!(drawn.hits.iter().any(|h| h.target == Target::DelegateSkip), "DelegateSkip hit target must exist for Ollama");

        click(&mut w, Target::DelegateSkip);
        assert!(page(&w).delegate_skip);
        assert!(page(&w).auth.own_loop_skip);
        assert!(
            matches!(w.outbox.last(), Some(Outgoing::SaveSettings { provider, delegate: (_, true), .. }) if provider == "Ollama"),
            "toggling No permission prompts on Ollama must emit SaveSettings with skip=true: {:?}",
            w.outbox
        );
    }

    #[test]
    fn provider_page_renders_and_toggles_harness_hooks_by_click_and_keyboard() {
        let mut w = on_provider_page();
        w.live = true;
        w.overlay = None;
        w.auth = Some(AuthPage {
            profile: "default".into(),
            hooks_off: vec![],
            ..Default::default()
        });
        let s = settings_for(&w);
        w.overlay = Some(Overlay::Settings(s));

        let backend = ratatui::backend::TestBackend::new(110, 32);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let theme = Theme::builtin("dark").unwrap();
        let mut drawn = Drawn::default();
        let s_draw = page(&w).clone();
        terminal.draw(|f| provider_page(f, f.area(), &s_draw, &theme, Color::Reset, &mut drawn)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen = (0..32).map(|y| (0..110).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(screen.contains("Harness hooks"), "Harness hooks section rendered:\n{screen}");
        for (id, _) in harness_api::HARNESS_HOOKS {
            assert!(screen.contains(id), "hook {id} rendered:\n{screen}");
        }
        assert_eq!(drawn.hits.iter().filter(|h| matches!(h.target, Target::HookToggle(_))).count(), harness_api::HARNESS_HOOKS.len());

        // Click first hook (`docs-mirror`) -> disables it and emits SaveSettings.
        click(&mut w, Target::HookToggle(0));
        assert_eq!(page(&w).hooks_off, vec!["docs-mirror".to_string()]);
        assert!(
            matches!(w.outbox.last(), Some(Outgoing::SaveSettings { hooks_off, .. }) if hooks_off.as_slice() == ["docs-mirror"]),
            "clicking HookToggle(0) must emit SaveSettings with docs-mirror off: {:?}",
            w.outbox
        );

        // Move Down to second hook (`mode-guide`) and toggle via Space -> both disabled.
        let _ = key(&mut w, Key::Down);
        let _ = key(&mut w, Key::Char(' '));
        assert_eq!(page(&w).hooks_off, vec!["docs-mirror".to_string(), "mode-guide".to_string()]);
        assert!(
            matches!(w.outbox.last(), Some(Outgoing::SaveSettings { hooks_off, .. }) if hooks_off.as_slice() == ["docs-mirror", "mode-guide"]),
            "keyboard Space on hook 1 must emit SaveSettings with both off: {:?}",
            w.outbox
        );

        // Click first hook again -> re-enables `docs-mirror`, leaving only `mode-guide` off.
        click(&mut w, Target::HookToggle(0));
        assert_eq!(page(&w).hooks_off, vec!["mode-guide".to_string()]);
    }

    #[test]
    fn protocols_tab_renders_toggles_adds_edits_and_deletes_hooks() {
        let mut w = on_provider_page();
        w.live = true;
        w.overlay = None;
        w.protocols_page = Some(ProtocolsPage {
            rows: vec![crate::model::ProtocolRow {
                name: "facts-first".into(),
                event: "on-start".into(),
                scope: "session".into(),
                enabled: true,
                protocol: None,
                text: "Verify every claim.".into(),
                matcher: String::new(),
                attached: true,
            }],
            ..Default::default()
        });
        let mut s = settings_for(&w);
        s.section = s.sections.iter().position(|n| n == PROTOCOLS_SECTION).expect("Protocols section");
        s.focus = SettingsPane::Page;
        w.overlay = Some(Overlay::Settings(s));

        let backend = ratatui::backend::TestBackend::new(110, 26);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let theme = Theme::builtin("dark").unwrap();
        let mut drawn = Drawn::default();
        let s_draw = page(&w).clone();
        terminal.draw(|f| protocols_page(f, f.area(), &s_draw, &theme, Color::Reset, &mut drawn)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen = (0..26).map(|y| (0..110).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(screen.contains("[x] facts-first") && screen.contains("on-start") && screen.contains("[ Add"), "{screen}");
        assert!(drawn.hits.iter().any(|h| h.target == Target::ProtocolRow(0)));
        assert_eq!(drawn.hits.iter().filter(|h| matches!(h.target, Target::ProtocolButton(_))).count(), 4);

        // Toggle row 0 off with Space.
        let _ = key(&mut w, Key::Char(' '));
        assert!(!page(&w).protocols.rows[0].enabled);
        assert!(matches!(w.outbox.last(), Some(Outgoing::ProtocolHookToggle { name, enabled: false, .. }) if name == "facts-first"));

        // Add new hook via button 0 (`Add`).
        click(&mut w, Target::ProtocolButton(0));
        assert!(matches!(page(&w).protocols.mode, ProtocolsMode::Editing(_)));
        for c in "guard".chars() {
            let _ = key(&mut w, Key::Char(c));
        }
        let _ = key(&mut w, Key::Down); // event -> on-compact
        let _ = key(&mut w, Key::Right);
        let _ = key(&mut w, Key::Down); // scope -> project
        let _ = key(&mut w, Key::Right);
        let _ = key(&mut w, Key::Down); // matcher
        let _ = key(&mut w, Key::Down); // text
        for c in "check facts".chars() {
            let _ = key(&mut w, Key::Char(c));
        }
        let _ = key(&mut w, Key::Ctrl('s'));
        assert!(matches!(
            w.outbox.last(),
            Some(Outgoing::ProtocolHookSave { name, event, scope, text, .. })
                if name == "guard" && event == "on-compact" && scope == "project" && text == "check facts"
        ));

        // Edit existing row 0 via `e` -> Ctrl+S emits ProtocolHookSave with original_name.
        let _ = key(&mut w, Key::Char('e'));
        let _ = key(&mut w, Key::Char('!'));
        let _ = key(&mut w, Key::Ctrl('s'));
        assert!(matches!(
            w.outbox.last(),
            Some(Outgoing::ProtocolHookSave { original_name: Some(orig), text, .. })
                if orig == "facts-first" && text == "Verify every claim.!"
        ));

        // Delete row 0 via `d` then `y`.
        let _ = key(&mut w, Key::Char('d'));
        assert_eq!(page(&w).protocols.mode, ProtocolsMode::Deleting);
        let _ = key(&mut w, Key::Char('y'));
        assert!(matches!(w.outbox.last(), Some(Outgoing::ProtocolHookDelete { name, scope }) if name == "facts-first" && scope == "session"));
    }

    #[test]
    fn policy_page_toggles_zero_trust_approver_on_danger_and_saves() {
        let mut w = on_provider_page();
        w.live = true;
        w.overlay = None;
        w.policy = Some(PolicyPage::default());
        let mut s = settings_for(&w);
        s.section = s.sections.iter().position(|n| n == POLICY_SECTION).expect("Policy section");
        s.focus = SettingsPane::Page;
        w.overlay = Some(Overlay::Settings(s));

        // Initially Zero Trust is off -> toggle ON with Space.
        let _ = key(&mut w, Key::Char(' '));
        assert!(page(&w).policy.zero_trust_enabled);
        assert_eq!(page(&w).policy.zero_trust_mode(), "reviewer");

        // Move to On danger (cursor 2) and cycle to Hard deny.
        let _ = key(&mut w, Key::Down);
        let _ = key(&mut w, Key::Down);
        let _ = key(&mut w, Key::Char(' '));
        assert_eq!(page(&w).policy.on_danger, "deny");

        // Render and verify Zero Trust UI text.
        let backend = ratatui::backend::TestBackend::new(110, 20);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let theme = Theme::builtin("dark").unwrap();
        let s_draw = page(&w).clone();
        terminal.draw(|f| policy_page(f, f.area(), &s_draw, &theme, Color::Reset)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen = (0..20).map(|y| (0..110).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(screen.contains("Zero Trust mode") && screen.contains("Security Subagent") && screen.contains("Hard deny"), "{screen}");

        // Save emits Outgoing::SavePolicy.
        let _ = key(&mut w, Key::Ctrl('s'));
        assert!(matches!(
            w.outbox.last(),
            Some(Outgoing::SavePolicy { zero_trust_mode, zero_trust_on_danger, .. })
                if zero_trust_mode == "reviewer" && zero_trust_on_danger == "deny"
        ));
    }
}
