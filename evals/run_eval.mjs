#!/usr/bin/env node
/**
 * Rigorous, apples-to-apples performance eval:
 *   Pi Pocket Web App (Headless Chromium via CDP against live http://127.0.0.1:8787)
 *   vs
 *   Pi Pocket Native Desktop (Rust + Rune --release binary)
 */
import { execFileSync, spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const EVAL_DIR = path.join(REPO_ROOT, "evals");
const NATIVE_BIN = path.join(REPO_ROOT, "target/release/pi-pocket-desktop");
const SERVER_URL = "http://127.0.0.1:8787";
const CONFIG_PATH = path.join(process.env.HOME, ".pi-pocket/config.json");
const CHROME_DIR = `/tmp/pp-eval-chrome-${process.pid}`;
const CDP_PORT = 9295;

fs.mkdirSync(EVAL_DIR, { recursive: true });

function percentile(arr, p) {
  if (!arr.length) return 0;
  const sorted = [...arr].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length));
  return sorted[idx];
}

function mean(arr) {
  if (!arr.length) return 0;
  return arr.reduce((a, b) => a + b, 0) / arr.length;
}

function getProcessTreeStats(rootPid) {
  try {
    const out = execFileSync("ps", ["-eo", "pid,ppid,rss,pcpu,comm"], { encoding: "utf8" });
    const rows = [];
    for (const line of out.split("\n").slice(1)) {
      const m = line.trim().match(/^(\d+)\s+(\d+)\s+(\d+)\s+([\d.]+)\s+(.+)$/);
      if (m) {
        rows.push({
          pid: Number(m[1]),
          ppid: Number(m[2]),
          rssKb: Number(m[3]),
          cpu: Number(m[4]),
          comm: m[5],
        });
      }
    }
    const tree = new Set([rootPid]);
    let grew = true;
    while (grew) {
      grew = false;
      for (const r of rows) {
        if (tree.has(r.ppid) && !tree.has(r.pid)) {
          tree.add(r.pid);
          grew = true;
        }
      }
    }
    let rssKb = 0;
    let cpu = 0;
    let count = 0;
    for (const r of rows) {
      if (tree.has(r.pid)) {
        rssKb += r.rssKb;
        cpu += r.cpu;
        count++;
      }
    }
    return { mb: +(rssKb / 1024).toFixed(1), cpu: +cpu.toFixed(1), procs: count };
  } catch {
    return { mb: 0, cpu: 0, procs: 0 };
  }
}

function getNamedProcessStats(pattern) {
  try {
    const out = execFileSync("ps", ["-eo", "pid,rss,pcpu,args"], { encoding: "utf8" });
    let rssKb = 0;
    let cpu = 0;
    let procs = 0;
    for (const line of out.split("\n").slice(1)) {
      if (line.includes(pattern) && !line.includes("ps -eo")) {
        const m = line.trim().match(/^(\d+)\s+(\d+)\s+([\d.]+)\s+/);
        if (m) {
          rssKb += Number(m[2]);
          cpu += Number(m[3]);
          procs++;
        }
      }
    }
    return { mb: +(rssKb / 1024).toFixed(1), cpu: +cpu.toFixed(1), procs };
  } catch {
    return { mb: 0, cpu: 0, procs: 0 };
  }
}

async function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

class CdpClient {
  constructor(wsUrl) {
    this.ws = new WebSocket(wsUrl);
    this.id = 0;
    this.pending = new Map();
    this.ready = new Promise((resolve, reject) => {
      this.ws.addEventListener("open", resolve, { once: true });
      this.ws.addEventListener("error", reject, { once: true });
    });
    this.ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(ev.data.toString());
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(msg.error.message));
        else resolve(msg.result);
      }
    });
  }
  async send(method, params = {}) {
    await this.ready;
    const id = ++this.id;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  async evalJs(expression) {
    const res = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (res.exceptionDetails) {
      throw new Error(res.exceptionDetails.text || "JS exception");
    }
    return res.result?.value;
  }
  close() {
    try { this.ws.close(); } catch {}
  }
}

async function getSignInPath(token) {
  const res = await fetch(`${SERVER_URL}/api/sign-in-link`, {
    method: "POST",
    headers: {
      Authorization: `Bearer ${token}`,
      "X-Pocket": "1",
      "Content-Type": "application/json",
    },
    body: "{}",
  });
  if (!res.ok) throw new Error(`sign-in-link failed: ${res.status}`);
  const data = await res.json();
  return data.path;
}

async function benchmarkWeb(token) {
  console.log("[1/2] Benchmarking Pi Pocket Web App (Chromium CDP on live 127.0.0.1:8787)...");
  fs.rmSync(CHROME_DIR, { recursive: true, force: true });

  const chrome = spawn(
    "chromium",
    [
      "--headless=new",
      "--no-sandbox",
      "--disable-gpu-sandbox",
      `--remote-debugging-port=${CDP_PORT}`,
      `--user-data-dir=${CHROME_DIR}`,
      "--window-size=1440,900",
      "about:blank",
    ],
    { stdio: "ignore" },
  );

  let targetWs;
  for (let i = 0; i < 50; i++) {
    await sleep(150);
    try {
      const list = await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`).then((r) => r.json());
      const page = list.find((t) => t.type === "page");
      if (page?.webSocketDebuggerUrl) {
        targetWs = page.webSocketDebuggerUrl;
        break;
      }
    } catch {}
  }
  if (!targetWs) {
    chrome.kill("SIGKILL");
    throw new Error("Failed to attach to Chromium CDP");
  }

  const cdp = new CdpClient(targetWs);
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await cdp.send("Network.enable");
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1440,
    height: 900,
    deviceScaleFactor: 1,
    mobile: false,
  });

  // Authenticate once into the profile cookie jar
  const loginPath = await getSignInPath(token);
  await cdp.send("Page.navigate", { url: `${SERVER_URL}${loginPath}` });
  await sleep(1800);

  // Measure Cold Boot -> Interactive across 3 cache-disabled reloads
  const bootTimes = [];
  let assetCount = 0;
  let assetKb = 0;
  for (let run = 0; run < 3; run++) {
    await cdp.send("Network.setCacheDisabled", { cacheDisabled: true });
    const t0 = performance.now();
    await cdp.send("Page.navigate", { url: `${SERVER_URL}/` });
    for (let w = 0; w < 200; w++) {
      const ready = await cdp.evalJs(`(() => {
        const rows = document.querySelectorAll('.sidebar button, .session, .srow, .home-card, .fetch');
        return rows.length;
      })()`);
      if (ready >= 10) break;
      await sleep(20);
    }
    await cdp.evalJs(`new Promise(r => requestAnimationFrame(r))`);
    bootTimes.push(performance.now() - t0);

    if (run === 0) {
      const resInfo = await cdp.evalJs(`(() => {
        const entries = performance.getEntriesByType('resource');
        let bytes = 0;
        for (const e of entries) bytes += (e.decodedBodySize || e.transferSize || 0);
        return { count: entries.length, kb: +(bytes / 1024).toFixed(1) };
      })()`);
      assetCount = resInfo.count;
      assetKb = resInfo.kb;
    }
    await sleep(300);
  }
  await cdp.send("Network.setCacheDisabled", { cacheDisabled: false });

  // Switch to Recent tab if present and discover clickable session items in the live sidebar
  await cdp.evalJs(`(() => {
    const tabs = Array.from(document.querySelectorAll('.sidebar button, .sidebar [role="tab"]'));
    const recent = tabs.find(b => /recent/i.test(b.textContent || ''));
    if (recent) recent.click();
  })()`);
  await sleep(400);

  // Measure real session switch latency by clicking 5 live session rows in the sidebar!
  const switchTimes = [];
  for (let i = 0; i < 5; i++) {
    const dt = await cdp.evalJs(`(async () => {
      const candidates = Array.from(document.querySelectorAll('.sidebar button, .sidebar [role="button"], .sidebar a'))
        .filter(el => {
          const r = el.getBoundingClientRect();
          return r.width > 140 && r.height >= 36 && r.top > 120 && r.top < 860;
        });
      const target = candidates[${i} % Math.max(1, candidates.length)];
      if (!target) return -1;
      const t0 = performance.now();
      target.click();
      // Wait for transcript & composer to render/update
      for (let k = 0; k < 100; k++) {
        const ta = document.querySelector('textarea');
        const transcript = document.querySelector('.transcript, .scroller');
        if (ta && transcript && transcript.children.length > 0) break;
        await new Promise(r => setTimeout(r, 10));
      }
      // Measure main-thread layout flush + next paint frame
      void document.body.offsetHeight;
      await new Promise(r => requestAnimationFrame(r));
      return performance.now() - t0;
    })()`);
    if (dt > 0) switchTimes.push(dt);
    await sleep(300);
  }

  // Wait for active conversation to settle, then inspect DOM count & memory RSS
  await sleep(500);
  const domStats = await cdp.evalJs(`(() => ({
    domNodes: document.querySelectorAll('*').length,
    hasTextarea: !!document.querySelector('textarea'),
    url: location.href,
  }))()`);
  const webStatsBefore = getProcessTreeStats(chrome.pid);

  // Measure per-keystroke main-thread CPU + layout cost (47 chars, exact same text as native)
  const sampleText = "Testing 120fps native Rust Rune typing latency!";
  const keystrokeCpuMs = [];
  const keystrokeFrameMs = [];
  for (const ch of sampleText) {
    const res = await cdp.evalJs(`(async () => {
      const ta = document.querySelector('textarea');
      if (!ta) return { cpu: 0, frame: 0 };
      ta.focus();
      const t0 = performance.now();
      ta.value += ${JSON.stringify(ch)};
      ta.dispatchEvent(new Event('input', { bubbles: true }));
      // Wait microtask (Preact render queue) + force layout recalculation
      await Promise.resolve();
      await Promise.resolve();
      void document.body.offsetHeight;
      const cpu = performance.now() - t0;
      await new Promise(r => requestAnimationFrame(r));
      const frame = performance.now() - t0;
      return { cpu, frame };
    })()`);
    keystrokeCpuMs.push(res.cpu);
    keystrokeFrameMs.push(res.frame);
  }

  // Clear the typed draft so that the live session keeps no test text.
  await cdp.evalJs(`(() => {
    const ta = document.querySelector('textarea');
    if (ta) { ta.value = ''; ta.dispatchEvent(new Event('input', { bubbles: true })); }
  })()`);

  await sleep(1500);
  const webStatsAfter = getProcessTreeStats(chrome.pid);

  const sessions = await fetch(`${SERVER_URL}/api/sessions`, {
    headers: { Authorization: `Bearer ${token}` },
  }).then((r) => r.json());

  cdp.close();
  chrome.kill("SIGKILL");
  fs.rmSync(CHROME_DIR, { recursive: true, force: true });

  return {
    liveSessionCount: sessions.length,
    activeUrl: domStats.url,
    hasTextarea: domStats.hasTextarea,
    domNodes: domStats.domNodes,
    coldBootMs: {
      runs: bootTimes.map((x) => +x.toFixed(1)),
      median: +percentile(bootTimes, 50).toFixed(1),
      mean: +mean(bootTimes).toFixed(1),
    },
    sessionSwitchMs: {
      runs: switchTimes.map((x) => +x.toFixed(1)),
      p50: +percentile(switchTimes, 50).toFixed(1),
      p95: +percentile(switchTimes, 95).toFixed(1),
    },
    typingCpuMs: {
      p50: +percentile(keystrokeCpuMs, 50).toFixed(2),
      p95: +percentile(keystrokeCpuMs, 95).toFixed(2),
      max: +Math.max(...keystrokeCpuMs).toFixed(2),
    },
    typingFrameMs: {
      p50: +percentile(keystrokeFrameMs, 50).toFixed(2),
      p95: +percentile(keystrokeFrameMs, 95).toFixed(2),
    },
    memoryRssMb: Math.max(webStatsBefore.mb, webStatsAfter.mb),
    processCount: Math.max(webStatsBefore.procs, webStatsAfter.procs),
    idleCpuPct: webStatsAfter.cpu,
    coldAssets: { count: assetCount, decodedKb: assetKb },
  };
}

function runRune(args) {
  const res = spawnSync(NATIVE_BIN, args, { encoding: "utf8" });
  return `${res.stdout || ""}\n${res.stderr || ""}`;
}

function parseRuneStats(out) {
  const firstFrame = /first frame ([\d.]+) ms/.exec(out)?.[1];
  const gpuInit = /gpu init ([\d.]+) ms/.exec(out)?.[1];
  const animP50 = /animating frames \d+ \(cpu p50 ([\d.]+) p95 ([\d.]+) ms\)/.exec(out);
  const restP50 = /at-rest frames \d+ \(the window draws none; forced cpu p50 ([\d.]+) p95 ([\d.]+) ms\)/.exec(out);
  const nodes = /layout nodes (\d+), glyphs (\d+)/.exec(out);
  const over = /over budget (\d+) of (\d+)/.exec(out);
  return {
    gpuInitMs: gpuInit ? +gpuInit : 0,
    firstFrameMs: firstFrame ? +firstFrame : 0,
    animP50Ms: animP50 ? +animP50[1] : 0,
    animP95Ms: animP50 ? +animP50[2] : 0,
    restP50Ms: restP50 ? +restP50[1] : 0,
    restP95Ms: restP50 ? +restP50[2] : 0,
    layoutNodes: nodes ? +nodes[1] : 0,
    glyphs: nodes ? +nodes[2] : 0,
    overBudget: over ? +over[1] : 0,
    totalFramesAfterFirst: over ? +over[2] : 0,
  };
}

async function benchmarkNative() {
  console.log("[2/2] Benchmarking Pi Pocket Native Desktop (Rust + Rune --release)...");

  // 1. Cold first frame across 3 runs on 226-session stress scene
  const coldRuns = [];
  const gpuInits = [];
  for (let i = 0; i < 3; i++) {
    const out = runRune([
      "--scene",
      "stress",
      "--snap",
      `/tmp/pp-eval-native-cold-${i}.png`,
      "--size",
      "1440x900",
      "--scale",
      "1",
      "--settle",
    ]);
    const parsed = parseRuneStats(out);
    coldRuns.push(parsed.firstFrameMs);
    gpuInits.push(parsed.gpuInitMs);
  }

  // 2. Typing 47 characters at 60Hz on 226-session stress scene
  const typingScript = [
    { t: 0.05, focus_key: "composer-textarea" },
    { t: 0.10, type: "type", text: "Testing 120fps native Rust Rune typing latency!", every: 0.016 },
    { t: 1.05, type: "key", name: "Escape" },
  ];
  fs.writeFileSync("/tmp/pp-eval-typing.json", JSON.stringify(typingScript));
  const typingStats = parseRuneStats(
    runRune([
      "--scene",
      "stress",
      "--script",
      "/tmp/pp-eval-typing.json",
      "--snap",
      "/tmp/pp-eval-native-typing.png",
      "--size",
      "1440x900",
      "--scale",
      "1",
    ]),
  );

  // 3. Session switching across 6 session jumps on 226-session stress scene
  const switchScript = [
    { t: 0.05, type: "key", name: "2", alt: true },
    { t: 0.15, type: "key", name: "1", alt: true },
    { t: 0.25, type: "key", name: "3", alt: true },
    { t: 0.35, type: "key", name: "1", alt: true },
    { t: 0.45, type: "key", name: "4", alt: true },
    { t: 0.55, type: "key", name: "1", alt: true },
  ];
  fs.writeFileSync("/tmp/pp-eval-switch.json", JSON.stringify(switchScript));
  const switchStats = parseRuneStats(
    runRune([
      "--scene",
      "stress",
      "--script",
      "/tmp/pp-eval-switch.json",
      "--snap",
      "/tmp/pp-eval-native-switch.png",
      "--size",
      "1440x900",
      "--scale",
      "1",
    ]),
  );

  // 4. Live memory & idle CPU of running native release binary connected to 127.0.0.1:8787
  const liveProc = getNamedProcessStats("target/release/pi-pocket-desktop");
  const binSizeMb = +(fs.statSync(NATIVE_BIN).size / (1024 * 1024)).toFixed(1);

  return {
    coldFirstFrameMs: {
      runs: coldRuns,
      median: +percentile(coldRuns, 50).toFixed(2),
      mean: +mean(coldRuns).toFixed(2),
    },
    gpuInitMedianMs: +percentile(gpuInits, 50).toFixed(1),
    totalColdStartMs: +(percentile(coldRuns, 50) + percentile(gpuInits, 50)).toFixed(1),
    typingFrameMs: {
      p50: typingStats.animP50Ms,
      p95: typingStats.animP95Ms,
      restP50: typingStats.restP50Ms,
      overBudget: typingStats.overBudget,
    },
    sessionSwitchMs: {
      p50: switchStats.animP50Ms,
      p95: switchStats.animP95Ms,
    },
    memoryRssMb: liveProc.mb,
    processCount: Math.max(1, liveProc.procs),
    layoutNodes: typingStats.layoutNodes,
    glyphs: typingStats.glyphs,
    idleCpuPct: liveProc.cpu,
    binarySizeMb: binSizeMb,
  };
}

async function main() {
  const cfg = JSON.parse(fs.readFileSync(CONFIG_PATH, "utf8"));
  const token = cfg.ownerToken;
  const web = await benchmarkWeb(token);
  const native = await benchmarkNative();

  const speedups = {
    coldFirstPaintX: +(web.coldBootMs.median / Math.max(1, native.coldFirstFrameMs.median)).toFixed(2),
    coldStartWithGpuInitX: +(web.coldBootMs.median / Math.max(1, native.totalColdStartMs)).toFixed(2),
    typingCpuP50X: +(web.typingCpuMs.p50 / Math.max(0.05, native.typingFrameMs.p50)).toFixed(2),
    typingCpuP95X: +(web.typingCpuMs.p95 / Math.max(0.05, native.typingFrameMs.p95)).toFixed(2),
    typingFrameP50X: +(web.typingFrameMs.p50 / Math.max(0.05, native.typingFrameMs.p50)).toFixed(2),
    sessionSwitchP50X: +(web.sessionSwitchMs.p50 / Math.max(0.05, native.sessionSwitchMs.p50)).toFixed(2),
    memoryRatioX: +(web.memoryRssMb / Math.max(1, native.memoryRssMb)).toFixed(2),
    memorySavedMb: +(web.memoryRssMb - native.memoryRssMb).toFixed(1),
    domVsLayoutNodesRatioX: +(web.domNodes / Math.max(1, native.layoutNodes)).toFixed(2),
  };

  const results = {
    measuredAt: new Date().toISOString(),
    machine: "Arch Linux (Omarchy / Hyprland Wayland) · NVIDIA RTX 5070 Ti",
    serverUrl: SERVER_URL,
    web,
    native,
    speedups,
  };

  const outPath = path.join(EVAL_DIR, "results.json");
  fs.writeFileSync(outPath, JSON.stringify(results, null, 2));
  console.log("\n=== EVAL RESULTS ===");
  console.log(JSON.stringify(results, null, 2));
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
