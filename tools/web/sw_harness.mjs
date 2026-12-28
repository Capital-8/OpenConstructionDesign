// Runs sw.js, as `bundle_manifest.py site` wrote it, against stand-in caches and a stand-in server,
// and offline.js against a stand-in page; prints the results as JSON.
// Run by tools/test_web_offline.py: node sw_harness.mjs <old app> <new app>
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

const [OLD, NEW] = process.argv.slice(2);
const ROOT = "https://site.test/app/";
const server = { dir: OLD, down: false, tampered: null, answer: null };
const httpCache = new Map(); // .js by URL, kept for a week as the live host says
const net = async (input, init) => {
  const url = new URL(typeof input === "string" ? input : input.url);
  const fromCache = !init?.cache && url.pathname.endsWith(".js") && httpCache.get(url.href);
  if (fromCache && !server.down) return new Response(fromCache);
  if (server.down) throw new TypeError("offline");
  if (server.answer && url.pathname === "/app/") return server.answer(init);
  const rel = url.pathname.slice("/app/".length) || "index.html";
  const file = join(server.dir, rel);
  if (rel === server.tampered) return new Response("other bytes");
  if (!existsSync(file)) return new Response("no", { status: 404 });
  const bytes = readFileSync(file);
  if (rel.endsWith(".js")) httpCache.set(url.href, bytes);
  return new Response(bytes);
};

const store = new Map(); // name -> Map(url -> bytes), in creation order
let quota = Infinity; // files all caches may hold
let room = 2 ** 40; // bytes the browser says are free
let tabs = [ROOT];
const caches = {
  async open(name) {
    if (!store.has(name)) store.set(name, new Map());
    const m = store.get(name);
    const key = (k) => (typeof k === "string" ? k : k.url);
    return {
      async match(k) { return m.has(key(k)) ? new Response(m.get(key(k))) : undefined; },
      async put(k, r) {
        const bytes = await r.arrayBuffer();
        if ([...store.values()].reduce((n, c) => n + c.size, 0) >= quota) throw Object.assign(new Error("full"), { name: "QuotaExceededError" });
        m.set(key(k), bytes);
      },
      async keys() { return [...m.keys()].map((url) => ({ url })); },
    };
  },
  async has(name) { return store.has(name); },
  async delete(name) { return store.delete(name); },
  async keys() { return [...store.keys()]; },
};

function worker(dir) {
  const on = {};
  const told = [];
  const self = {
    registration: { scope: ROOT },
    navigator: { storage: { estimate: async () => ({ quota: room, usage: 0 }) } },
    clients: { claim: async () => told.push("claim"), matchAll: async () => tabs.map((url) => ({ url })) },
    skipWaiting: async () => told.push("skip"),
    addEventListener: (t, f) => (on[t] = f),
  };
  new Function("self", "caches", "fetch", readFileSync(join(dir, "sw.js"), "utf8"))(self, caches, net);
  const wait = async (type, extra = {}) => {
    let done;
    on[type]({ waitUntil: (p) => (done = p), ...extra });
    await done;
  };
  return {
    told,
    install: () => wait("install"),
    activate: () => wait("activate"),
    message: (data, source) => wait("message", { data, source }),
    async status(path) {
      let answer;
      on.fetch({ request: { url: new URL(path, ROOT).href, mode: "navigate", method: "GET" }, respondWith: (p) => (answer = p) });
      return (await answer).status;
    },
    /** The answer the page gets: its text, "error", or "passed" when the worker stays out. */
    async get(path, { mode = "no-cors", method = "GET", referrer = "" } = {}) {
      let answer = null;
      on.fetch({ request: { url: new URL(path, ROOT).href, mode, method, referrer }, respondWith: (p) => (answer = p) });
      if (!answer) return "passed";
      try {
        const r = await answer;
        return r.type === "error" ? "error" : await r.text();
      } catch {
        return "error";
      }
    },
  };
}

const vOf = (dir) => /const V = "([^"]*)"/.exec(readFileSync(join(dir, "index.html"), "utf8"))[1];
const [v1, v2] = [vOf(OLD), vOf(NEW)];
const out = { v1, v2 };
const page = (w) => w.get("./?lang=de", { mode: "navigate" });
const wasm = (w, v) => w.get(`editor/ddc_web_editor_bg.wasm?v=${v}`);

// first visit, then no network
const one = worker(OLD);
await one.install();
await one.activate();
// the page loaded its imports itself: the browser's own cache holds them
await net(`${ROOT}editor/snippets/a-1/x.js`);
await one.message({ type: "keep", paths: ["editor/i18n/de.json", "../outside", "editor/nothing"] });
server.down = true;
out.offline = {
  page: (await page(one)).includes(v1),
  wasm: await wasm(one, v1),
  snippet: await one.get("editor/snippets/a-1/x.js"),
  language: await one.get(`editor/i18n/de.json?v=${v1}`),
  sample: await one.get(`samples/housing.ddc?v=${v1}`),
  unused_language: await one.get(`editor/i18n/fr.json?v=${v1}`),
};
out.outside = [
  await one.get("https://site.test/", { mode: "navigate" }),
  await one.get("https://site.test/application/x.js"),
  await one.get("other.html", { mode: "navigate" }),
  await one.get("unlisted.json"),
  await one.get("editor/device.js", { method: "POST" }),
];

// a damaged upload: the new build does not install, the old one goes on
server.down = false;
server.dir = NEW;
server.tampered = "editor/ddc_web_editor_bg.wasm";
const two = worker(NEW);
out.tampered = { installed: await two.install().then(() => true, () => false), skipped: two.told.includes("skip"), caches: [...store.keys()] };
server.tampered = null;

// no room for a second build: the old one stays whole
quota = [...store.values()].reduce((n, c) => n + c.size, 0) + 2;
out.full = { installed: await two.install().then(() => true, () => false), caches: [...store.keys()] };
quota = Infinity;
server.down = true;
out.full.offline = await wasm(one, v1);
server.down = false;

// online, the old worker hands the new page to the new files
const glue = `${ROOT}editor/ddc_web_editor.js?v=${v2}`;
out.before_takeover = { page: (await page(one)).includes(v2), wasm: await wasm(one, v2), snippet: await one.get("editor/snippets/a-1/x.js", { referrer: glue }) };
// (each answer above and below renews the browser's copy: put the old one back first)
const stale = () => httpCache.set(`${ROOT}editor/snippets/a-1/x.js`, Buffer.from("snippets/a-1/x.js old"));
stale();
out.before_takeover.no_referrer = await one.get("editor/snippets/a-1/x.js");

out.answers = {};
const stalled = (init) => ({ ok: true, status: 200, arrayBuffer: () => new Promise((_, no) => init.signal.addEventListener("abort", () => no(new Error("aborted")))) });
for (const [name, answer] of [["410", () => new Response("", { status: 410 })], ["404", () => new Response("", { status: 404 })],
  ["redirect", () => ({ ok: false, status: 0, type: "opaqueredirect" })], ["503", () => new Response("", { status: 503 })], ["stalled", stalled]]) {
  server.answer = answer;
  out.answers[name] = await one.status("./");
}
server.answer = null;

// the new build takes over; the tab still on the old one keeps getting old files
await two.install();
await two.activate();
out.takeover = { told: two.told, caches: [...store.keys()], old_tab: await wasm(two, v1), new_tab: await wasm(two, v2) };
let said = null;
await two.message({ type: "version" }, { postMessage: (m) => (said = m.v) });
out.takeover.says = said;
server.down = true;
out.after = {
  page: (await page(two)).includes(v2),
  wasm: await wasm(two, v2),
  language_came_along: await two.get(`editor/i18n/de.json?v=${v2}`),
};

server.down = false;
tabs = [ROOT, `${ROOT}?lang=de`];
await two.message({ type: "keep", paths: [], v: v2 });
out.two_tabs = store.size;
tabs = [ROOT, "https://site.test/other"];
await two.message({ type: "keep", paths: [], v: v2 });
out.one_tab = [...store.keys()];

room = 1000;
out.no_room = { installed: await worker(NEW).install().then(() => true, () => false), caches: store.size };
room = 2 ** 40;

// build one, two, then one deployed again: it is the newest
store.clear();
for (const dir of [OLD, NEW, OLD]) {
  server.dir = dir;
  await worker(dir).install();
}
out.rolled_back = [...store.keys()];
server.dir = NEW;

// offline.js: a note only when a worker of another build has taken over; no reload by itself
async function visit(v, answers) {
  const heard = {}, added = [], posted = [];
  let reloads = 0;
  const el = () => ({ kids: [], setAttribute() {}, addEventListener(t, f) { this[t] = f; }, append(...c) { this.kids.push(...c); } });
  const controller = { postMessage: (m) => posted.push(m) };
  const sw = {
    controller,
    addEventListener: (t, f) => (heard[t] = f),
    register: async (url, o) => ((sw.registered = [url, o.scope, o.updateViaCache]), { update: async () => {} }),
    ready: Promise.resolve({ active: controller }),
  };
  Object.defineProperty(globalThis, "navigator", { value: { serviceWorker: sw }, configurable: true });
  globalThis.location = { href: `${ROOT}?lang=de`, reload: () => reloads++ };
  globalThis.document = { visibilityState: "visible", createElement: el, addEventListener() {}, body: { append: (n) => added.push(n) } };
  globalThis.performance = { getEntriesByType: () => [{ name: `${ROOT}editor/i18n/de.json?v=${v}` }, { name: `${ROOT}editor/device.js` }, { name: "https://site.test/x/editor/i18n/fr.json" }] };
  globalThis.setInterval = () => 0;
  const { watch } = await import(new URL("./offline.js", import.meta.url));
  await watch({ v, note: "new", reload: "Reload" });
  heard.controllerchange();
  for (const a of answers) heard.message({ data: { type: "version", v: a } });
  const before = reloads;
  added[0]?.kids[1].click();
  return { registered: sw.registered, posted, notes: added.length, before, after: reloads };
}
out.same = await visit(v2, [v2]);
out.newer = await visit(v1, [v2, v2]);
console.log(JSON.stringify(out));
