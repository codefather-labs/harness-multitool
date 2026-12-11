function refresh() {
  chrome.runtime.sendMessage({ type: "popup_status" }, (res) => {
    if (!res) return;
    const badge = document.getElementById("status");
    badge.textContent = res.connected ? "Connected" : "Disconnected";
    badge.className = "badge " + (res.connected ? "ok" : "off");
    document.getElementById("tabs").textContent = String(res.tabsCount ?? "-");
    document.getElementById("ext-id").textContent = res.extensionId || "-";
    document.getElementById("err").textContent = res.connected ? "" : (res.lastError || "");
  });
}

document.getElementById("reconnect").addEventListener("click", () => {
  chrome.runtime.sendMessage({ type: "popup_reconnect" }, () => setTimeout(refresh, 300));
});

refresh();
