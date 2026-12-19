(function () {
  const root = document.documentElement;
  const saved = localStorage.getItem("ultimatool-theme");
  const initial = saved === "light" || saved === "dark" ? saved : "dark";
  root.setAttribute("data-theme", initial);

  const themeBtn = document.getElementById("theme-toggle");
  function syncThemeLabel() {
    if (!themeBtn) return;
    const isLight = root.getAttribute("data-theme") === "light";
    themeBtn.textContent = isLight ? "Light / Obsidian" : "Obsidian / Light";
  }
  syncThemeLabel();
  if (themeBtn) {
    themeBtn.addEventListener("click", () => {
      const next = root.getAttribute("data-theme") === "light" ? "dark" : "light";
      root.setAttribute("data-theme", next);
      localStorage.setItem("ultimatool-theme", next);
      syncThemeLabel();
    });
  }

  // Interactive sidebar session switching inside the floating desktop window
  const sessBtns = document.querySelectorAll("[data-sess]");
  const panes = document.querySelectorAll("[data-pane]");
  sessBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      const target = btn.getAttribute("data-sess");
      sessBtns.forEach((b) => b.classList.toggle("active", b === btn));
      panes.forEach((p) => p.classList.toggle("active", p.getAttribute("data-pane") === target));
    });
  });

  // Auto-detect OS and highlight matching download card with amber RECOMMENDED glow
  const ua = navigator.userAgent.toLowerCase();
  const os = ua.includes("mac") ? "macos" : ua.includes("win") ? "windows" : "linux";
  document.querySelectorAll("[data-os-card]").forEach((card) => {
    card.classList.toggle("recommended", card.getAttribute("data-os-card") === os);
  });

  // Hydrate primary CTA & version pill from live /api/latest
  fetch("/api/latest")
    .then((r) => (r.ok ? r.json() : null))
    .then((rel) => {
      if (!rel) return;
      const verEl = document.getElementById("live-version");
      if (verEl) verEl.textContent = rel.tag;
      const cta = document.getElementById("primary-download");
      if (!cta) return;
      const pick =
        os === "macos"
          ? rel.macos_dmg
          : os === "windows"
            ? rel.windows_msi || rel.windows_exe
            : rel.linux_appimage || rel.linux_deb;
      if (pick && pick.url) {
        cta.setAttribute("href", pick.url);
        const osName = os === "macos" ? "macOS" : os === "windows" ? "Windows" : "Linux";
        cta.textContent = "Download for " + osName + " (" + rel.tag + ")";
      }
    })
    .catch(() => {});
})();
