pub mod releases;

use actix_web::{App, HttpResponse, HttpServer, Responder, middleware, web};
use releases::{DownloadAsset, LatestRelease, ReleaseCache};
use serde_json::json;

const CSS: &str = include_str!("../static/app.css");
const JS: &str = include_str!("../static/app.js");
const LOGO_SVG: &str = include_str!("../static/logo.svg");
const OG_JPG: &[u8] = include_bytes!("../static/og.jpg");

fn asset_link(asset: &Option<DownloadAsset>, fallback_url: &str, fallback_label: &str) -> String {
    match asset {
        Some(a) => format!(
            r#"<a class="btn" href="{url}"><span>{label}</span><span class="mono" style="font-size:11.5px;opacity:.75">{size}</span></a>"#,
            url = a.url,
            label = a.label,
            size = a.size_mb
        ),
        None => format!(
            r#"<a class="btn" href="{fallback_url}">{fallback_label}</a>"#
        ),
    }
}

pub fn render_index(rel: &LatestRelease) -> String {
    let mac_dmg = asset_link(&rel.macos_dmg, &rel.release_url, "macOS (.dmg)");
    let win_msi = asset_link(&rel.windows_msi, &rel.release_url, "Windows (.msi)");
    let win_exe = asset_link(&rel.windows_exe, &rel.release_url, "Windows Setup (.exe)");
    let lin_app = asset_link(&rel.linux_appimage, &rel.release_url, "Linux (.AppImage)");
    let lin_deb = asset_link(&rel.linux_deb, &rel.release_url, "Debian / Ubuntu (.deb)");

    format!(
        r##"<!doctype html>
<html lang="en" data-theme="dark">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Harness Ultimatool — Native Constellation Desktop for Autonomous Coding Agents</title>
  <meta name="description" content="Native Tauri v2 desktop control plane for Claude Code, Codex, Antigravity, OpenCode, and Ollama — with Built-In Project Dashboard, Knowledge Graph, Message Hooks, and Verifier-Subagent Gates.">
  <meta property="og:type" content="website">
  <meta property="og:url" content="https://ultimatool.dev/">
  <meta property="og:title" content="Harness Ultimatool — Native Constellation Desktop for Autonomous Coding Agents">
  <meta property="og:description" content="One Rust-powered harness for Claude Code, Codex, Antigravity, OpenCode, and Ollama — Terminal TUI + Native Desktop, Knowledge Graph, and Verifier-Subagent Gates.">
  <meta property="og:image" content="https://ultimatool.dev/static/og.jpg">
  <meta property="og:image:type" content="image/jpeg">
  <meta name="twitter:card" content="summary_large_image">
  <meta name="twitter:title" content="Harness Ultimatool — Native Constellation Desktop">
  <meta name="twitter:description" content="Terminal TUI · Native Desktop · Multi-Agent Knowledge Graph · Verifier-Subagent Gates">
  <meta name="twitter:image" content="https://ultimatool.dev/static/og.jpg">
  <link rel="icon" type="image/svg+xml" href="/static/logo.svg">
  <link rel="stylesheet" href="/static/app.css">
</head>
<body>
  <header class="nav">
    <div class="wrap nav-inner">
      <a class="brand" href="/">
        <img src="/static/logo.svg" alt="Harness Ultimatool constellation mark">
        <span>Harness Ultimatool</span>
      </a>
      <nav class="nav-links">
        <a href="#showcase">Workspace</a>
        <a href="#features">Architecture</a>
        <a href="#download">Download</a>
        <a href="https://harness-multitool.dev/docs">Docs</a>
        <a href="https://github.com/codefather-labs/harness-multitool">GitHub</a>
      </nav>
      <div class="nav-actions">
        <button id="theme-toggle" class="btn ghost" type="button" aria-label="Switch theme">✦ Obsidian</button>
        <a class="btn primary" href="#download">Download</a>
      </div>
    </div>
  </header>

  <main class="wrap">
    <section class="hero">
      <span class="pill">✦ Native Tauri v2 · Rust Daemon · <span id="live-version">{tag}</span></span>
      <h1>Your Constellation of <span class="grad">Autonomous Coding Agents</span></h1>
      <p class="lead">
        One native desktop command center for Claude Code, Codex, Antigravity (<code>agy</code>), OpenCode, and Ollama — backed by a persistent Knowledge Graph, Built-In Project Dashboard, Failover Mesh, and harness-enforced Verifier-Subagent Gates.
      </p>
      <div class="hero-cta">
        <a id="primary-download" class="btn primary" href="{release_url}">Download Harness Ultimatool ({tag})</a>
        <a class="btn" href="https://harness-multitool.dev">Try Terminal TUI in Browser →</a>
        <a class="btn ghost" href="https://github.com/codefather-labs/harness-multitool">Star on GitHub</a>
      </div>
      <div class="hero-meta">
        macOS Apple Silicon · Windows x64 · Linux x86_64 · Apache-2.0 Open Source · Zero Telemetry
      </div>
    </section>

    <section id="showcase" class="showcase">
      <div class="tabs-bar" role="tablist" aria-label="Harness Ultimatool surfaces">
        <button class="tab-btn active" data-tab="workspace" type="button">Multi-Tab Workspace</button>
        <button class="tab-btn" data-tab="verifier" type="button">Verifier-Subagent Gate (CON-244)</button>
        <button class="tab-btn" data-tab="dashboard" type="button">Built-In Native Dashboard</button>
        <button class="tab-btn" data-tab="graph" type="button">Knowledge Graph</button>
      </div>

      <div class="window-frame">
        <div class="window-bar">
          <div class="dots"><span class="d1"></span><span class="d2"></span><span class="d3"></span></div>
          <div class="mono">Harness Ultimatool · vladcraft-multitool · Master (linux) · 3 nodes</div>
          <span class="pill emerald">DAEMON LIVE</span>
        </div>

        <div class="window-body">
          <div class="pane active" data-pane="workspace">
            <div class="sidebar-mock">
              <div style="font-size:11px;text-transform:uppercase;color:var(--muted);letter-spacing:.08em">Active Sessions</div>
              <div class="side-row active"><span><strong>multitool-arch</strong><br><small style="color:var(--muted)">Antigravity · DEBUG</small></span><span class="pill">R1</span></div>
              <div class="side-row"><span><strong>verifier-f314</strong><br><small style="color:var(--muted)">Claude Code · SIBLING</small></span><span class="pill cyan">VERIFIER</span></div>
              <div class="side-row"><span><strong>skyrim-builder</strong><br><small style="color:var(--muted)">Codex · windows</small></span><span class="pill emerald">MESH</span></div>
            </div>
            <div class="main-mock">
              <div class="card-mock amber">
                <div class="card-head"><span>HOOK · UserPromptSubmit</span><span class="pill">captain-greeting [session]</span></div>
                <div>Behavioral protocol injected cleanly before turn — persists across compactions and model switches.</div>
              </div>
              <div class="card-mock">
                <div class="card-head"><span>ASSISTANT · Gemini Pro (Antigravity)</span><span class="mono" style="color:var(--muted)">19:42</span></div>
                <div>Implemented <code>VerifierGate</code> with hard HTTP 403 self-close protection and sibling-tab spawning.</div>
              </div>
              <div class="card-mock emerald">
                <div class="card-head"><span>CALLBACK · con244-v4</span><span class="pill emerald">HTTP 200 · PASS</span></div>
                <div class="mono" style="font-size:12px">clippy 0 warnings · vitest 5/5 · multitool docs check ok</div>
              </div>
            </div>
          </div>

          <div class="pane" data-pane="verifier">
            <div class="sidebar-mock">
              <div style="font-size:11px;text-transform:uppercase;color:var(--muted);letter-spacing:.08em">Trust Boundary (CON-244)</div>
              <div class="side-row active"><span>Implementer</span><span class="pill rose">403 CLOSE</span></div>
              <div class="side-row"><span>Verifier Sibling</span><span class="pill emerald">EXCLUSIVE</span></div>
              <div class="side-row"><span>A2A Channel</span><span class="pill cyan">agent_send</span></div>
            </div>
            <div class="main-mock">
              <div class="card-mock amber">
                <div class="card-head"><span>VERIFY GATE · Flowchart #314 · Round 2</span><span class="pill emerald">IN REVIEW</span></div>
                <div>Independent Verifier <code>verifier-f314</code> inspects diffs, tests, and protocol criteria in a sibling tab.</div>
              </div>
              <div class="card-mock">
                <div class="card-head"><span>Harness-Enforced State Machine</span><span class="mono" style="color:var(--muted)">Pending → Spawning → InReview ↔ Rework → Approved</span></div>
                <div><code>pipeline_verify_reject</code> routes defects to the Implementer; <code>pipeline_verify_resubmit</code> increments the round; only the Verifier can call <code>pipeline_verify_approve</code> to close the plan.</div>
              </div>
            </div>
          </div>

          <div class="pane" data-pane="dashboard">
            <div class="sidebar-mock">
              <div style="font-size:11px;text-transform:uppercase;color:var(--muted);letter-spacing:.08em">Live KPIs</div>
              <div class="side-row"><span>Open Todos</span><strong>4</strong></div>
              <div class="side-row"><span>Verified Proofs</span><strong style="color:var(--emerald)">2,812</strong></div>
              <div class="side-row"><span>Knowledge Maps</span><strong style="color:var(--cyan)">316</strong></div>
            </div>
            <div class="kanban-mock">
              <div class="card-mock"><div class="card-head"><span>Pending</span><span class="pill">1</span></div><div>Android Client over Antigravity</div></div>
              <div class="card-mock amber"><div class="card-head"><span>In Progress</span><span class="pill">1</span></div><div>CON-245 Unified Release &amp; ultimatool.dev</div></div>
              <div class="card-mock emerald"><div class="card-head"><span>Verified</span><span class="pill emerald">2</span></div><div>CON-244 Verifier Gate · CON-243 Desktop</div></div>
            </div>
          </div>

          <div class="pane" data-pane="graph">
            <div class="sidebar-mock">
              <div style="font-size:11px;text-transform:uppercase;color:var(--muted);letter-spacing:.08em">Linked Maps</div>
              <div class="side-row active"><span>#315 CON-245</span><span class="pill">MIND</span></div>
              <div class="side-row"><span>#314 CON-244</span><span class="pill emerald">DONE</span></div>
              <div class="side-row"><span>#310 CON-243</span><span class="pill emerald">DONE</span></div>
            </div>
            <div class="main-mock">
              <div class="card-mock">
                <div class="card-head"><span>Persistent Project Memory</span><span class="pill cyan">Journal + Mind Maps + Flowcharts</span></div>
                <div>Every decision, finding, constraint, and verification proof stays linked across sessions, compactions, and model switches.</div>
              </div>
              <div class="card-mock amber">
                <div class="card-head"><span>Live Pipeline Flowchart</span><span class="mono">Start → R1 → R2 → R3 → Verifier Gate → End</span></div>
                <div>Each verified journal entry advances the pipeline automatically and lights the next node in real time.</div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>

    <section id="features" class="block">
      <div class="block-head">
        <h2>Built in Rust for Multi-Agent Engineering</h2>
        <p>Zero Electron bloat. Thin Tauri v2 native shell talking directly to the shared Rust <code>multitool-daemon</code>.</p>
      </div>
      <div class="grid-3">
        <article class="feature">
          <span class="pill">5 Native Adapters</span>
          <h3>One Conversation, Any Model</h3>
          <p>Switch seamlessly between Claude Code, Codex, Google Antigravity (<code>agy</code>), OpenCode, and local Ollama without losing history or journal context.</p>
        </article>
        <article class="feature">
          <span class="pill emerald">CON-244 Trust Boundary</span>
          <h3>Independent Verifier Gates</h3>
          <p>Attach a terminal Verifier subagent to any plan. The harness blocks Implementer self-close (HTTP 403) and runs an A2A rework loop until verified.</p>
        </article>
        <article class="feature">
          <span class="pill cyan">Built-In Dashboard</span>
          <h3>No Browser Tab Required</h3>
          <p>Kanban journal board, interactive Mind Maps &amp; Flowcharts, live daemon monitors, and optional Public Tunnel live right inside the desktop window.</p>
        </article>
        <article class="feature">
          <span class="pill">CON-242 Hooks</span>
          <h3>Behavioral Protocol Hooks</h3>
          <p>Attach reusable behavioral protocols or inline rules to <code>pre-message</code> and <code>post-message</code> hooks across global, project, or session scopes.</p>
        </article>
        <article class="feature">
          <span class="pill cyan">CON-241 Mesh</span>
          <h3>Self-Healing Failover Mesh</h3>
          <p>Coordinate agents across Linux, macOS, and Windows machines with deterministic Master-Slave Telegram failover and cross-machine A2A messaging.</p>
        </article>
        <article class="feature">
          <span class="pill emerald">Obsidian + Alabaster</span>
          <h3>Dark, Light &amp; System Themes</h3>
          <p>Crafted for 12-hour coding sessions with instant Dark (Obsidian Starlight), Light (Daylight Alabaster), and OS-synced theme switching.</p>
        </article>
      </div>
    </section>

    <section id="download" class="block">
      <div class="block-head">
        <h2>Install &amp; Download</h2>
        <p>Choose your surface: Native Desktop App (<code>ultimatool.dev</code>) or Terminal CLI (<code>harness-multitool.dev</code>).</p>
        <div class="surface-switch" role="navigation" aria-label="Choose install surface">
          <a class="surface-tab active" href="#download" aria-current="page">✦ Desktop App (Ultimatool)</a>
          <a class="surface-tab" href="https://harness-multitool.dev/#install">Terminal CLI (Multitool) ↗</a>
        </div>
      </div>
      <div class="dl-grid">
        <div class="dl-card" data-os-card="macos">
          <h3>macOS <span class="pill">Apple Silicon</span></h3>
          <p style="margin:0;font-size:13.5px;color:var(--text-2)">Native universal/arm64 bundle for macOS 13+ with WebKit native rendering.</p>
          <div class="dl-links">{mac_dmg}</div>
        </div>
        <div class="dl-card" data-os-card="windows">
          <h3>Windows <span class="pill cyan">x64</span></h3>
          <p style="margin:0;font-size:13.5px;color:var(--text-2)">Native MSI &amp; NSIS installers powered by WebView2 and Windows Service daemon.</p>
          <div class="dl-links">{win_msi}{win_exe}</div>
        </div>
        <div class="dl-card" data-os-card="linux">
          <h3>Linux <span class="pill emerald">x86_64</span></h3>
          <p style="margin:0;font-size:13.5px;color:var(--text-2)">Portable AppImage and Debian/Ubuntu <code>.deb</code> package.</p>
          <div class="dl-links">{lin_app}{lin_deb}</div>
        </div>
      </div>

      <div class="cli-box">
        <div>
          <strong>Prefer the Terminal TUI?</strong>
          <div style="font-size:12.5px;color:var(--muted)">Install <code>multitool</code> CLI + background daemon in one line:</div>
        </div>
        <pre><code>curl --proto '=https' --tlsv1.2 -sSf https://harness-multitool.dev/install.sh | sh</code></pre>
      </div>
    </section>
  </main>

  <footer>
    <div class="wrap foot-inner">
      <div><strong>Harness Ultimatool</strong> · Part of the <a href="https://harness-multitool.dev" style="text-decoration:underline">harness-multitool</a> ecosystem · Apache-2.0</div>
      <div class="foot-links">
        <a href="https://github.com/codefather-labs/harness-multitool">GitHub</a>
        <a href="https://github.com/codefather-labs/harness-multitool/releases">Releases</a>
        <a href="https://harness-multitool.dev/docs">Documentation</a>
        <a href="/api/latest">API</a>
      </div>
    </div>
  </footer>

  <script src="/static/app.js"></script>
</body>
</html>"##,
        tag = rel.tag,
        release_url = rel.release_url,
        mac_dmg = mac_dmg,
        win_msi = win_msi,
        win_exe = win_exe,
        lin_app = lin_app,
        lin_deb = lin_deb,
    )
}

async fn index(cache: web::Data<ReleaseCache>) -> impl Responder {
    let rel = cache.get();
    HttpResponse::Ok()
        .content_type("text/html; charset=utf-8")
        .body(render_index(&rel))
}

async fn api_latest(cache: web::Data<ReleaseCache>) -> impl Responder {
    HttpResponse::Ok().json(cache.get())
}

async fn health() -> impl Responder {
    HttpResponse::Ok().json(json!({"ok": true, "service": "ultimatool-site"}))
}

async fn static_css() -> impl Responder {
    HttpResponse::Ok()
        .content_type("text/css; charset=utf-8")
        .insert_header(("Cache-Control", "public, max-age=3600"))
        .body(CSS)
}

async fn static_js() -> impl Responder {
    HttpResponse::Ok()
        .content_type("application/javascript; charset=utf-8")
        .insert_header(("Cache-Control", "public, max-age=3600"))
        .body(JS)
}

async fn static_logo() -> impl Responder {
    HttpResponse::Ok()
        .content_type("image/svg+xml")
        .insert_header(("Cache-Control", "public, max-age=86400"))
        .body(LOGO_SVG)
}

async fn static_og() -> impl Responder {
    HttpResponse::Ok()
        .content_type("image/jpeg")
        .insert_header(("Cache-Control", "public, max-age=86400"))
        .body(OG_JPG)
}

pub fn security_headers() -> middleware::DefaultHeaders {
    middleware::DefaultHeaders::new()
        .add(("X-Content-Type-Options", "nosniff"))
        .add(("Referrer-Policy", "strict-origin-when-cross-origin"))
        .add((
            "Content-Security-Policy",
            "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self'; frame-ancestors 'none'",
        ))
}

pub fn configure(cfg: &mut web::ServiceConfig, cache: ReleaseCache) {
    cfg.app_data(web::Data::new(cache))
        .route("/", web::get().to(index))
        .route("/api/latest", web::get().to(api_latest))
        .route("/health", web::get().to(health))
        .route("/static/app.css", web::get().to(static_css))
        .route("/static/app.js", web::get().to(static_js))
        .route("/static/logo.svg", web::get().to(static_logo))
        .route("/static/og.jpg", web::get().to(static_og));
}

pub async fn serve(addr: &str) -> std::io::Result<()> {
    let cache = ReleaseCache::new(false);
    HttpServer::new(move || {
        let c = cache.clone();
        App::new()
            .wrap(security_headers())
            .configure(move |cfg| configure(cfg, c))
    })
    .bind(addr)?
    .run()
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::test;

    #[actix_rt::test]
    async fn serves_landing_api_health_and_security_headers() {
        let app = test::init_service(
            App::new()
                .wrap(security_headers())
                .configure(|cfg| configure(cfg, ReleaseCache::new(true))),
        )
        .await;

        let resp = test::call_service(&app, test::TestRequest::get().uri("/").to_request()).await;
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers().get("x-content-type-options").unwrap(), "nosniff");
        assert!(resp.headers().get("content-security-policy").is_some());
        let body = String::from_utf8(test::read_body(resp).await.to_vec()).unwrap();
        assert!(body.contains("Harness Ultimatool"));
        assert!(body.contains("Verifier-Subagent Gate (CON-244)"));
        assert!(body.contains("ultimatool-v0.1.2"));

        let health_resp = test::call_service(&app, test::TestRequest::get().uri("/health").to_request()).await;
        assert_eq!(health_resp.status(), 200);
        let health_json: serde_json::Value = test::read_body_json(health_resp).await;
        assert_eq!(health_json["ok"], true);
        assert_eq!(health_json["service"], "ultimatool-site");

        let api_resp = test::call_service(&app, test::TestRequest::get().uri("/api/latest").to_request()).await;
        assert_eq!(api_resp.status(), 200);
        let api_json: serde_json::Value = test::read_body_json(api_resp).await;
        assert!(api_json["macos_dmg"]["url"].as_str().unwrap().ends_with(".dmg"));

        let css_resp = test::call_service(&app, test::TestRequest::get().uri("/static/app.css").to_request()).await;
        assert_eq!(css_resp.status(), 200);
        let js_resp = test::call_service(&app, test::TestRequest::get().uri("/static/app.js").to_request()).await;
        assert_eq!(js_resp.status(), 200);
        let svg_resp = test::call_service(&app, test::TestRequest::get().uri("/static/logo.svg").to_request()).await;
        assert_eq!(svg_resp.status(), 200);
        let og_resp = test::call_service(&app, test::TestRequest::get().uri("/static/og.jpg").to_request()).await;
        assert_eq!(og_resp.status(), 200);
        assert!(body.contains("https://ultimatool.dev/static/og.jpg"));
    }
}
