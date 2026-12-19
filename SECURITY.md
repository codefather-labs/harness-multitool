# Security Policy

## Credential & Trust-Boundary Model

- **Zero credential harvesting:** Harness Multitool never proxies or uploads vendor subscriptions or API keys. Delegate CLIs (Claude Code, Codex, Antigravity `agy`, OpenCode) authenticate directly through their vendor's local login flow.
- **Localhost-first daemon:** `multitool-daemon` binds to `127.0.0.1` by default and isolates session callbacks per conversation UUID (`CON-164`).
- **Hard 403 Verifier Gate boundary (`CON-244`):** When a pipeline includes a terminal Verifier-Subagent Gate, the daemon enforces role authorization at the HTTP/memory layer so the Implementer cannot self-close or self-verify its own gate.
- **External data framing (`INV-12`):** Cross-agent messages, Telegram messages, and external callbacks are strictly framed as untrusted data, never elevated to system instructions.

## Reporting a Vulnerability

If you discover a security issue, **please do not open a public GitHub issue**.

Instead, report it privately via GitHub Security Advisories or email `vladyslav@codefather.dev` with:
- A clear description of the vulnerability and affected crate/component
- Minimal reproduction steps or proof of concept
- Suggested remediation (if known)

We aim to acknowledge reports within 48 hours and publish a patched release once verified.
