pub mod releases;

use actix_web::{App, HttpResponse, HttpServer, Responder, middleware, web};
use releases::{DownloadAsset, LatestRelease, ReleaseCache};
use serde_json::json;

const CSS: &str = include_str!("../static/app.css");
const JS: &str = include_str!("../static/app.js");
const LOGO_SVG: &str = include_str!("../static/logo.svg");
const OG_JPG: &[u8] = include_bytes!("../static/og.jpg");

fn asset_hash(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn dl_button(asset: &Option<DownloadAsset>, fallback_url: &str, short_label: &str) -> String {
    match asset {
        Some(a) => format!(
            r#"<a class="dl-btn" href="{url}" title="{name}">{short_label}</a>"#,
            url = a.url,
            name = a.name,
            short_label = short_label
        ),
        None => format!(r#"<a class="dl-btn" href="{fallback_url}">{short_label}</a>"#),
    }
}

pub fn render_index(rel: &LatestRelease) -> String {
    let mac_dmg = dl_button(&rel.macos_dmg, &rel.release_url, ".dmg (Apple Silicon)");
    let win_msi = dl_button(&rel.windows_msi, &rel.release_url, ".msi");
    let win_exe = dl_button(&rel.windows_exe, &rel.release_url, "-setup.exe");
    let lin_app = dl_button(&rel.linux_appimage, &rel.release_url, ".AppImage");
    let lin_deb = dl_button(&rel.linux_deb, &rel.release_url, ".deb");
    let css_v = asset_hash(CSS.as_bytes());
    let js_v = asset_hash(JS.as_bytes());

    format!(
        r##"<!doctype html>
<html lang="en" data-theme="dark">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Harness Ultimatool — Your Constellation of Autonomous Coding Agents</title>
  <meta name="description" content="Native Tauri v2 desktop control center for Claude Code, Codex, Antigravity, OpenCode, and Ollama — with Knowledge Graph, Built-In Dashboard, Behavioral Hooks, Failover Mesh, and Verifier-Subagent Gates.">
  <meta property="og:type" content="website">
  <meta property="og:url" content="https://ultimatool.dev/">
  <meta property="og:title" content="Harness Ultimatool — Your Constellation of Autonomous Coding Agents">
  <meta property="og:description" content="Claude Code, Codex, Antigravity, OpenCode &amp; Ollama under one native Rust + Tauri v2 desktop app.">
  <meta property="og:image" content="https://ultimatool.dev/static/og.jpg">
  <meta property="og:image:type" content="image/jpeg">
  <meta name="twitter:card" content="summary_large_image">
  <meta name="twitter:title" content="Harness Ultimatool — Native Constellation Desktop">
  <meta name="twitter:description" content="Terminal TUI · Native Desktop · Multi-Agent Knowledge Graph · Verifier-Subagent Gates">
  <meta name="twitter:image" content="https://ultimatool.dev/static/og.jpg">
  <link rel="icon" type="image/svg+xml" href="/static/logo.svg">
  <link rel="stylesheet" href="/static/app.css?v={css_v}">
</head>
<body>
  <div class="nav-shell">
    <header class="nav-pill">
      <a class="brand" href="/">
        <img src="/static/logo.svg" alt="Harness Ultimatool constellation mark">
        <span><span class="brand-sub">Harness</span>Ultimatool</span>
      </a>
      <nav class="nav-links" aria-label="Primary navigation">
        <a href="#workspace">Workspace</a>
        <a href="#architecture">Architecture</a>
        <a href="#download">Download</a>
        <a href="https://harness-multitool.dev/docs">Docs</a>
        <a href="https://github.com/codefather-labs/harness-multitool">GitHub</a>
      </nav>
      <div class="nav-actions">
        <button id="theme-toggle" class="theme-pill" type="button" aria-label="Switch theme">Obsidian / Light</button>
        <a class="nav-cta" href="#download">Download</a>
      </div>
    </header>
  </div>

  <main class="wrap">
    <section class="hero">
      <div class="ver-pill">Native Tauri v2 · Rust Daemon · <span id="live-version">{tag}</span></div>
      <h1>Your Constellation of<br><span class="grad-title">Autonomous Coding Agents</span></h1>
      <p class="lead">Claude Code, Codex, Antigravity, OpenCode &amp; Ollama under one native desktop app.</p>

      <div class="surface-switch" role="navigation" aria-label="Choose install surface">
        <a class="surface-tab active" href="#download" aria-current="page">Desktop App (Ultimatool)</a>
        <a class="surface-tab" href="https://harness-multitool.dev/#install">Terminal CLI → harness-multitool.dev</a>
      </div>

      <div class="cta-row">
        <a id="primary-download" class="cta-glow" href="{release_url}">Download for macOS / Windows / Linux</a>
      </div>
    </section>

    <!-- Floating Glassmorphic Desktop Window Centerpiece -->
    <section id="workspace" class="stage" aria-label="Interactive Harness Ultimatool Desktop Preview">
      <div class="win">
        <div class="win-bar">
          <div class="win-dots"><span class="r"></span><span class="y"></span><span class="g"></span></div>
          <div class="win-title">Harness Ultimatool · Local Workspace</div>
          <div></div>
        </div>
        <div class="win-grid">
          <aside class="win-side" aria-label="Active sessions">
            <button class="sess-btn active" data-sess="arch" type="button">
              <span>workspace</span>
              <span class="badge emerald">LIVE</span>
            </button>
            <button class="sess-btn" data-sess="verifier" type="button">
              <span>verifier-gate</span>
              <span class="badge amber">VERIFIER</span>
            </button>
            <button class="sess-btn" data-sess="mesh" type="button">
              <span>remote-node</span>
              <span class="badge cyan">MESH</span>
            </button>
          </aside>

          <div class="win-canvas">
            <!-- Pane 1: Live Animated Knowledge Graph & Verifier Gate -->
            <div class="win-pane active" data-pane="arch">
              <svg class="flow-svg" viewBox="0 0 680 210" role="img" aria-label="PLAN to BUILD to VERIFY GATE pipeline flowchart">
                <defs>
                  <linearGradient id="edgeCyan" x1="0%" y1="0%" x2="100%" y2="0%">
                    <stop offset="0%" stop-color="#38bdf8"/>
                    <stop offset="100%" stop-color="#60a5fa"/>
                  </linearGradient>
                  <linearGradient id="edgeAmber" x1="0%" y1="0%" x2="100%" y2="0%">
                    <stop offset="0%" stop-color="#38bdf8"/>
                    <stop offset="100%" stop-color="#f59e0b"/>
                  </linearGradient>
                  <filter id="glowCyan" x="-30%" y="-30%" width="160%" height="160%">
                    <feDropShadow dx="0" dy="0" stdDeviation="6" flood-color="#38bdf8" flood-opacity="0.45"/>
                  </filter>
                  <filter id="glowAmber" x="-30%" y="-30%" width="160%" height="160%">
                    <feDropShadow dx="0" dy="0" stdDeviation="7" flood-color="#f59e0b" flood-opacity="0.5"/>
                  </filter>
                </defs>

                <!-- Curved Bezier Edges + Traveling Pulses -->
                <path class="flow-edge" d="M 164 56 C 218 56, 206 112, 258 112" stroke="url(#edgeCyan)" stroke-opacity="0.7"/>
                <path class="flow-pulse" d="M 164 56 C 218 56, 206 112, 258 112" stroke="#7dd3fc"/>

                <path class="flow-edge" d="M 386 112 C 440 112, 428 164, 476 164" stroke="url(#edgeAmber)" stroke-opacity="0.8"/>
                <path class="flow-pulse" d="M 386 112 C 440 112, 428 164, 476 164" stroke="#fcd34d"/>

                <!-- PLAN Node -->
                <g filter="url(#glowCyan)">
                  <rect x="44" y="34" width="120" height="44" rx="12" fill="#0d1424" stroke="#38bdf8" stroke-opacity="0.65" stroke-width="1.4"/>
                  <text x="104" y="61" text-anchor="middle" fill="#f8fafc" font-size="13.5" font-weight="700" font-family="Inter,sans-serif">PLAN</text>
                </g>

                <!-- BUILD Node -->
                <g filter="url(#glowCyan)">
                  <rect x="258" y="90" width="128" height="44" rx="12" fill="#0d1729" stroke="#38bdf8" stroke-width="1.6"/>
                  <text x="322" y="117" text-anchor="middle" fill="#f8fafc" font-size="13.5" font-weight="700" font-family="Inter,sans-serif">BUILD</text>
                </g>

                <!-- VERIFY GATE Node -->
                <g filter="url(#glowAmber)">
                  <rect x="476" y="142" width="166" height="44" rx="12" fill="#18130c" stroke="#f59e0b" stroke-width="1.7"/>
                  <text x="559" y="169" text-anchor="middle" fill="#fbbf24" font-size="13" font-weight="700" font-family="Inter,sans-serif">🛡 VERIFY GATE</text>
                </g>
              </svg>

              <div class="win-footer-row">
                <div class="gate-pass"><span class="gate-dot"></span>VERIFY GATE · PASS</div>
                <div class="mini-cards">
                  <div class="mini-card"><small>HOOK</small><strong class="mono" style="font-size:13px;color:var(--amber-bright)">PRE-TURN</strong></div>
                  <div class="mini-card"><small>CALLBACK</small><strong class="mono">200</strong></div>
                </div>
              </div>
            </div>

            <!-- Pane 2: Verifier-Subagent Gate -->
            <div class="win-pane" data-pane="verifier">
              <div class="pane-cards">
                <div class="pane-card" style="border-color:var(--border-amber)">
                  <h4><span>Verifier-Subagent Gate</span><span class="badge amber">A2A GATE</span></h4>
                  <p>Independent sibling tab <code>verifier-gate</code> inspects diffs, tests, and protocol criteria. Implementer self-close returns <strong>HTTP 403</strong>.</p>
                </div>
                <div class="pane-card" style="border-color:rgba(52,211,153,0.4)">
                  <h4><span>Exclusive Approval Handle</span><span class="badge emerald">VERIFIER ONLY</span></h4>
                  <p><code>pipeline_verify_reject</code> routes defects; <code>pipeline_verify_resubmit</code> bumps the round; only the Verifier can call <code>pipeline_verify_approve</code>.</p>
                </div>
              </div>
              <div class="win-footer-row">
                <div class="gate-pass"><span class="gate-dot"></span>A2A REWORK LOOP · VERIFIED</div>
                <div class="mini-cards">
                  <div class="mini-card"><small>SELF-CLOSE</small><strong class="mono" style="color:var(--rose)">403</strong></div>
                  <div class="mini-card"><small>CONTRACT</small><strong class="mono">.harness</strong></div>
                </div>
              </div>
            </div>

            <!-- Pane 3: Failover Mesh & Built-In Dashboard -->
            <div class="win-pane" data-pane="mesh">
              <div class="pane-cards">
                <div class="pane-card" style="border-color:var(--border-cyan)">
                  <h4><span>Self-Healing Failover Mesh</span><span class="badge cyan">MULTI-NODE</span></h4>
                  <p><code>primary-node</code> ↔ <code>standby-1</code> ↔ <code>standby-2</code>. Cross-machine <code>agent_send</code> + Telegram fan-out.</p>
                </div>
                <div class="pane-card">
                  <h4><span>Built-In Native Dashboard</span><span class="badge emerald">ON DEMAND</span></h4>
                  <p>Click <strong>Open Project</strong> on any folder with a <code>.harness</code> contract to inspect live Journal Kanban, Mind Maps, and Flowcharts.</p>
                </div>
              </div>
              <div class="win-footer-row">
                <div class="gate-pass"><span class="gate-dot"></span>MESH READY · LOCAL DAEMON</div>
                <div class="mini-cards">
                  <div class="mini-card"><small>PROJECT</small><strong class="mono">Open</strong></div>
                  <div class="mini-card"><small>CONTRACT</small><strong class="mono">.harness</strong></div>
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>

    <!-- 2x3 Bento Feature Grid -->
    <section id="architecture" class="bento" aria-label="Core capabilities">
      <article class="bento-card">
        <div class="icon-box amber" aria-hidden="true">
          <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 22v-5"/><path d="M9 8V2"/><path d="M15 8V2"/><path d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"/></svg>
        </div>
        <h3>5 Native Adapters</h3>
        <p>Multi-model seamless orchestration across Claude Code, Codex, Antigravity, OpenCode &amp; Ollama.</p>
      </article>

      <article class="bento-card">
        <div class="icon-box amber" aria-hidden="true">
          <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10"/><path d="m9 12 2 2 4-4"/></svg>
        </div>
        <h3>Verifier-Subagent Gates</h3>
        <p>Automated sibling-tab verification, hard HTTP 403 self-close blocks, and A2A rework loops.</p>
      </article>

      <article class="bento-card">
        <div class="icon-box cyan" aria-hidden="true">
          <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 3v18h18"/><path d="m19 9-5 5-4-4-3 3"/></svg>
        </div>
        <h3>Built-In Dashboard</h3>
        <p>Real-time Journal Kanban, Knowledge Graph, daemon monitors, and optional public tunnel.</p>
      </article>

      <article class="bento-card">
        <div class="icon-box amber" aria-hidden="true">
          <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>
        </div>
        <h3>Behavioral Hooks</h3>
        <p>Attach portable behavioral protocols or standing rules to pre-message and post-message turns.</p>
      </article>

      <article class="bento-card">
        <div class="icon-box cyan" aria-hidden="true">
          <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="2" width="6" height="6" rx="1"/><rect x="16" y="16" width="6" height="6" rx="1"/><rect x="2" y="16" width="6" height="6" rx="1"/><rect x="16" y="2" width="6" height="6" rx="1"/><path d="M8 5h8M5 8v8M19 8v8M8 19h8"/></svg>
        </div>
        <h3>Failover Mesh</h3>
        <p>Resilient multi-machine Master-Slave peer topology with instant Telegram &amp; A2A failover.</p>
      </article>

      <article class="bento-card">
        <div class="icon-box slate" aria-hidden="true">
          <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 3v18a9 9 0 0 0 0-18Z" fill="currentColor"/></svg>
        </div>
        <h3>Obsidian &amp; Alabaster Themes</h3>
        <p>High-contrast Dark, Light, and OS-synced themes crafted for long engineering sessions.</p>
      </article>
    </section>

    <!-- Platform Download Cards -->
    <section id="download" class="dl-section" aria-label="Download Harness Ultimatool">
      <div class="dl-grid">
        <div class="dl-card" data-os-card="macos">
          <div class="dl-head">
            <div class="dl-title">
              <span class="icon-box slate" style="margin:0" aria-hidden="true">⌘</span>
              <div><strong>macOS</strong><span>Apple Silicon · .dmg</span></div>
            </div>
            <span class="rec-tag">RECOMMENDED</span>
          </div>
          <div class="dl-btns">{mac_dmg}</div>
        </div>

        <div class="dl-card" data-os-card="windows">
          <div class="dl-head">
            <div class="dl-title">
              <span class="icon-box cyan" style="margin:0" aria-hidden="true">⊞</span>
              <div><strong>Windows</strong><span>x64 · .msi / .exe</span></div>
            </div>
            <span class="rec-tag">RECOMMENDED</span>
          </div>
          <div class="dl-btns">{win_msi}{win_exe}</div>
        </div>

        <div class="dl-card" data-os-card="linux">
          <div class="dl-head">
            <div class="dl-title">
              <span class="icon-box amber" style="margin:0" aria-hidden="true">🐧</span>
              <div><strong>Linux</strong><span>x86_64 · .AppImage / .deb</span></div>
            </div>
            <span class="rec-tag">RECOMMENDED</span>
          </div>
          <div class="dl-btns">{lin_app}{lin_deb}</div>
        </div>
      </div>
    </section>
  </main>

  <footer>
    <div class="wrap">
      <a href="https://ultimatool.dev">ultimatool.dev</a> &nbsp;·&nbsp;
      <a href="https://harness-multitool.dev">harness-multitool.dev</a> &nbsp;·&nbsp;
      <a href="https://github.com/codefather-labs/harness-multitool">GitHub</a> &nbsp;·&nbsp;
      by <a href="https://codefather.dev">codefather.dev</a>
    </div>
  </footer>

  <script src="/static/app.js?v={js_v}"></script>
</body>
</html>"##,
        tag = rel.tag,
        release_url = rel.release_url,
        mac_dmg = mac_dmg,
        win_msi = win_msi,
        win_exe = win_exe,
        lin_app = lin_app,
        lin_deb = lin_deb,
        css_v = css_v,
        js_v = js_v,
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
        assert!(body.contains("Verifier-Subagent Gates"));
        assert!(body.contains("ultimatool-v0.1.2"));
        assert!(body.contains("https://ultimatool.dev/static/og.jpg"));
        assert!(body.contains("https://harness-multitool.dev/#install"));
        assert!(body.contains("/static/app.css?v="));
        assert!(body.contains("/static/app.js?v="));
        for forbidden in ["vladcraft", "skyrim", "multitool-arch", "verifier-f314"] {
            assert!(!body.contains(forbidden), "forbidden internal mock found: {forbidden}");
        }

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
    }
}
