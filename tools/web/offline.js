// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
// The demo page's side of sw.js: registers it for this folder only and says when a newer version
// has taken over. It never reloads by itself: the person does, and the page's leave question holds.
const CHECK_MS = 60 * 60 * 1000;

export async function watch({ v, note, reload }) {
  const sw = navigator.serviceWorker;
  if (!sw) return; // private window, insecure origin, old browser: the page works as before
  let shown = false;
  function show() {
    if (shown) return;
    shown = true;
    const box = document.createElement("div"), text = document.createElement("span"), button = document.createElement("button");
    box.setAttribute("role", "status");
    box.setAttribute("style", "position:fixed;left:50%;bottom:16px;transform:translateX(-50%);z-index:4;display:flex;gap:12px;align-items:center;padding:8px 12px;border-radius:6px;border:1px solid var(--line);background:var(--bg);color:var(--ink);box-shadow:0 2px 12px #0004");
    text.textContent = note;
    button.textContent = reload;
    button.addEventListener("click", () => location.reload());
    box.append(text, button);
    document.body.append(box);
  }
  sw.addEventListener("message", (e) => {
    if (e.data?.type === "version" && e.data.v !== v) show();
  });
  // asked only when another worker takes over: a page newer than the old worker gets no note
  sw.addEventListener("controllerchange", () => sw.controller?.postMessage({ type: "version" }));
  sw.startMessages?.();
  const registration = await sw.register("sw.js", { scope: "./", updateViaCache: "none" });
  const worker = (await sw.ready).active;
  // languages and fonts the first visit fetched before the worker stood by
  const root = new URL("./", location.href).href;
  const paths = performance.getEntriesByType("resource")
    .map((r) => (r.name.startsWith(root) ? r.name.slice(root.length).split("?")[0] : ""))
    .filter((p) => /^editor\/(i18n|help|fonts)\//.test(p));
  worker?.postMessage({ type: "keep", paths, v });
  let last = Date.now();
  const check = () => {
    if (document.visibilityState !== "visible" || Date.now() - last < CHECK_MS) return;
    last = Date.now();
    registration.update().catch(() => {}); // offline
  };
  document.addEventListener("visibilitychange", check);
  setInterval(check, CHECK_MS);
}
