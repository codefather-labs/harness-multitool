import type { ChatMessage, ChatSession } from "./ipc";

export interface ChatGroup {
  label: string;
  items: ChatSession[];
}

export function groupChatsByDate(chats: ChatSession[], now = new Date()): ChatGroup[] {
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const oneDay = 24 * 60 * 60 * 1000;
  const startOfYesterday = startOfToday - oneDay;
  const startOfLast7Days = startOfToday - 7 * oneDay;

  const pinned: ChatSession[] = [];
  const buckets: Record<string, ChatSession[]> = {
    Today: [],
    Yesterday: [],
    "Last 7 days": [],
    Older: [],
  };

  for (const chat of chats) {
    if (chat.pinned) {
      pinned.push(chat);
      continue;
    }
    const ts = chat.lastMs || Date.now();
    if (ts >= startOfToday) {
      buckets.Today.push(chat);
    } else if (ts >= startOfYesterday) {
      buckets.Yesterday.push(chat);
    } else if (ts >= startOfLast7Days) {
      buckets["Last 7 days"].push(chat);
    } else {
      buckets.Older.push(chat);
    }
  }

  const groups: ChatGroup[] = [];
  if (pinned.length > 0) {
    groups.push({ label: "Pinned", items: pinned });
  }
  for (const [label, items] of Object.entries(buckets)) {
    if (items.length > 0) {
      groups.push({ label, items });
    }
  }
  return groups;
}

export function formatSingleMessageMd(msg: ChatMessage, author: string): string {
  const parts: string[] = [`### ${author}${msg.time ? ` (${msg.time})` : ""}`];
  if (msg.thinking) {
    parts.push(`<details><summary>Thought process</summary>\n\n${msg.thinking}\n\n</details>`);
  }
  parts.push(msg.text);
  return parts.join("\n\n") + "\n";
}

export function formatMultipleMessagesMd(title: string, messages: ChatMessage[], adapterName: string): string {
  const header = `# ${title}\n\n_Exported from Harness Ultimatool_\n\n---\n`;
  const body = messages
    .map((m) =>
      formatSingleMessageMd(
        m,
        m.role === "user" ? "You" : m.role === "assistant" ? adapterName : m.meta || m.role
      )
    )
    .join("\n---\n\n");
  return `${header}\n${body}`;
}

export function downloadMarkdownFile(filename: string, content: string): void {
  try {
    const safe = filename.replace(/[^a-zA-Z0-9._-]+/g, "-").replace(/^-+|-+$/g, "") || "ultimatool-export";
    const finalName = safe.endsWith(".md") ? safe : `${safe}.md`;
    const blob = new Blob([content], { type: "text/markdown;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = finalName;
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
  } catch {
    // ignore in headless/non-DOM environments
  }
}
