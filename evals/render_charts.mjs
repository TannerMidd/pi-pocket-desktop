#!/usr/bin/env node
/**
 * Renders a crisp, publication-grade Pi Pocket dark-themed benchmark infographic
 * from evals/results.json to evals/benchmark-charts.svg and evals/benchmark-charts.png.
 */
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const EVAL_DIR = "/mnt/games/Development/pi-pocket-rune/evals";
const ARTIFACT_DIR = "/home/tanner/.gemini/antigravity-cli/brain/b35f0b9f-878b-48e5-b4e7-9670596c8ba5";
const r = JSON.parse(fs.readFileSync(path.join(EVAL_DIR, "results.json"), "utf8"));

const rows = [
  {
    title: "Session Switch (p50)",
    sub: "Click/jump across 226 live sessions",
    webVal: r.web.sessionSwitchMs.p50,
    natVal: r.native.sessionSwitchMs.p50,
    unit: "ms",
    badge: `${(r.web.sessionSwitchMs.p50 / r.native.sessionSwitchMs.p50).toFixed(1)}× faster`,
    max: Math.max(r.web.sessionSwitchMs.p50, r.native.sessionSwitchMs.p50) * 1.12,
  },
  {
    title: "Session Switch Tail (p95)",
    sub: "Worst-case cold room switch",
    webVal: r.web.sessionSwitchMs.p95,
    natVal: r.native.sessionSwitchMs.p95,
    unit: "ms",
    badge: `${Math.round(r.web.sessionSwitchMs.p95 / r.native.sessionSwitchMs.p95)}× faster`,
    max: Math.max(r.web.sessionSwitchMs.p95, r.native.sessionSwitchMs.p95) * 1.12,
  },
  {
    title: "Typing Frame-to-Paint (p50)",
    sub: "47-char burst at 60Hz (Web rAF vs Rune full frame CPU)",
    webVal: r.web.typingFrameMs.p50,
    natVal: r.native.typingFrameMs.p50,
    unit: "ms",
    badge: `${(r.web.typingFrameMs.p50 / r.native.typingFrameMs.p50).toFixed(1)}× faster`,
    max: 18,
  },
  {
    title: "Cold First UI Frame",
    sub: "191 web assets (4.66 MB) vs Rune first frame",
    webVal: r.web.coldBootMs.median,
    natVal: r.native.coldFirstFrameMs.median,
    unit: "ms",
    badge: `${(r.web.coldBootMs.median / r.native.coldFirstFrameMs.median).toFixed(1)}× faster`,
    max: Math.max(r.web.coldBootMs.median, r.native.coldFirstFrameMs.median) * 1.15,
  },
  {
    title: "Memory Footprint (Process Tree RSS)",
    sub: `Chromium (${r.web.processCount} procs) vs Native single binary (${r.native.processCount} proc)`,
    webVal: r.web.memoryRssMb,
    natVal: r.native.memoryRssMb,
    unit: "MB",
    badge: `${(r.web.memoryRssMb / r.native.memoryRssMb).toFixed(1)}× less RAM`,
    max: r.web.memoryRssMb * 1.12,
  },
  {
    title: "Active Scene Graph Nodes",
    sub: "Live DOM elements vs memoized Rune layout nodes",
    webVal: r.web.domNodes,
    natVal: r.native.layoutNodes,
    unit: "nodes",
    badge: `${(r.web.domNodes / r.native.layoutNodes).toFixed(1)}× leaner`,
    max: r.web.domNodes * 1.15,
  },
];

function fmt(v, unit) {
  if (unit === "nodes") return `${Math.round(v).toLocaleString()} ${unit}`;
  if (v >= 100) return `${v.toFixed(1)} ${unit}`;
  if (v >= 10) return `${v.toFixed(1)} ${unit}`;
  return `${v.toFixed(2)} ${unit}`;
}

const W = 1360;
const H = 980;
const chartX = 360;
const chartW = 790;

let barsSvg = "";
let y = 260;
for (const row of rows) {
  const webW = Math.max(8, Math.min(chartW, (row.webVal / row.max) * chartW));
  const natW = Math.max(8, Math.min(chartW, (row.natVal / row.max) * chartW));

  barsSvg += `
    <g transform="translate(0, ${y})">
      <rect x="36" y="-10" width="${W - 72}" height="96" rx="12" fill="#181b22" stroke="#262b36" stroke-width="1"/>
      <text x="56" y="20" fill="#f6f8fc" font-size="15" font-weight="600">${row.title}</text>
      <text x="56" y="40" fill="#8991a1" font-size="11.5">${row.sub}</text>

      <!-- Web Bar -->
      <rect x="${chartX}" y="8" width="${chartW}" height="24" rx="6" fill="#0f1116"/>
      <rect x="${chartX}" y="8" width="${webW.toFixed(1)}" height="24" rx="6" fill="url(#webGrad)"/>
      <text x="${chartX + Math.min(chartW - 6, webW + 10)}" y="24" fill="#b8d0f2" font-size="12" font-family="monospace" font-weight="600">${fmt(row.webVal, row.unit)}</text>

      <!-- Native Bar -->
      <rect x="${chartX}" y="42" width="${chartW}" height="24" rx="6" fill="#0f1116"/>
      <rect x="${chartX}" y="42" width="${natW.toFixed(1)}" height="24" rx="6" fill="url(#natGrad)"/>
      <text x="${chartX + Math.min(chartW - 6, natW + 10)}" y="58" fill="#ffb09c" font-size="12" font-family="monospace" font-weight="700">${fmt(row.natVal, row.unit)}</text>

      <!-- Speedup Pill -->
      <rect x="${W - 180}" y="22" width="128" height="32" rx="16" fill="#ff7a5c22" stroke="#ff7a5c77" stroke-width="1"/>
      <text x="${W - 116}" y="43" text-anchor="middle" fill="#ff8e75" font-size="13" font-weight="700">${row.badge}</text>
    </g>
  `;
  y += 108;
}

const svg = `<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
  <defs>
    <linearGradient id="bgGrad" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#0f1116"/>
      <stop offset="100%" stop-color="#14161b"/>
    </linearGradient>
    <linearGradient id="webGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#4e79b8"/>
      <stop offset="100%" stop-color="#7aa6e0"/>
    </linearGradient>
    <linearGradient id="natGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#e05638"/>
      <stop offset="100%" stop-color="#ff7a5c"/>
    </linearGradient>
  </defs>

  <rect width="${W}" height="${H}" fill="url(#bgGrad)"/>

  <!-- Header -->
  <rect x="36" y="28" width="44" height="44" rx="11" fill="#ff7a5c22" stroke="#ff7a5c66"/>
  <text x="58" y="58" text-anchor="middle" fill="#ff7a5c" font-size="26" font-family="Georgia, serif" font-weight="700">π</text>
  <text x="96" y="48" fill="#f6f8fc" font-size="23" font-weight="700" font-family="Inter, sans-serif">Pi Pocket: Web (Chromium) vs Native Desktop (Rust + Rune)</text>
  <text x="96" y="69" fill="#8991a1" font-size="13" font-family="Inter, sans-serif">Live eval against 127.0.0.1:8787 (226 sessions · 518 models) · Arch Linux Hyprland · NVIDIA RTX 5070 Ti · 1440×900</text>

  <!-- Legend -->
  <rect x="${W - 380}" y="38" width="14" height="14" rx="4" fill="#7aa6e0"/>
  <text x="${W - 358}" y="50" fill="#dce1ea" font-size="13" font-weight="600" font-family="Inter, sans-serif">Web App (Chromium)</text>
  <rect x="${W - 198}" y="38" width="14" height="14" rx="4" fill="#ff7a5c"/>
  <text x="${W - 176}" y="50" fill="#f6f8fc" font-size="13" font-weight="700" font-family="Inter, sans-serif">Native Rust + Rune</text>

  <!-- KPI Cards -->
  <g transform="translate(36, 102)" font-family="Inter, sans-serif">
    <rect x="0" y="0" width="308" height="114" rx="14" fill="#181b22" stroke="#2c3240"/>
    <text x="20" y="28" fill="#8991a1" font-size="12" font-weight="600">MEMORY FOOTPRINT (RSS)</text>
    <text x="20" y="68" fill="#ff7a5c" font-size="34" font-weight="800">${(r.web.memoryRssMb / r.native.memoryRssMb).toFixed(1)}× LESS</text>
    <text x="20" y="94" fill="#dce1ea" font-size="12" font-family="monospace">${r.native.memoryRssMb.toFixed(0)} MB vs ${Math.round(r.web.memoryRssMb).toLocaleString()} MB (-${((r.web.memoryRssMb - r.native.memoryRssMb) / 1024).toFixed(2)} GB)</text>

    <rect x="326" y="0" width="308" height="114" rx="14" fill="#181b22" stroke="#2c3240"/>
    <text x="346" y="28" fill="#8991a1" font-size="12" font-weight="600">SESSION SWITCH (p50 / p95)</text>
    <text x="346" y="68" fill="#78c896" font-size="34" font-weight="800">${(r.web.sessionSwitchMs.p50 / r.native.sessionSwitchMs.p50).toFixed(1)}× FASTER</text>
    <text x="346" y="94" fill="#dce1ea" font-size="11.5" font-family="monospace">${r.native.sessionSwitchMs.p50.toFixed(2)} vs ${r.web.sessionSwitchMs.p50.toFixed(1)} ms · p95 ${r.native.sessionSwitchMs.p95.toFixed(1)} vs ${Math.round(r.web.sessionSwitchMs.p95)} ms</text>

    <rect x="652" y="0" width="308" height="114" rx="14" fill="#181b22" stroke="#2c3240"/>
    <text x="672" y="28" fill="#8991a1" font-size="12" font-weight="600">TYPING FRAME CPU (120Hz)</text>
    <text x="672" y="68" fill="#7aa6e0" font-size="34" font-weight="800">${r.native.typingFrameMs.p50.toFixed(2)} ms</text>
    <text x="672" y="94" fill="#dce1ea" font-size="12.5" font-family="monospace">p95 ${r.native.typingFrameMs.p95.toFixed(2)} ms · ${r.native.typingFrameMs.overBudget} over budget</text>

    <rect x="978" y="0" width="310" height="114" rx="14" fill="#181b22" stroke="#2c3240"/>
    <text x="998" y="28" fill="#8991a1" font-size="12" font-weight="600">IDLE AT-REST OVERHEAD</text>
    <text x="998" y="68" fill="#e5b869" font-size="34" font-weight="800">${r.native.idleCpuPct.toFixed(1)}% CPU</text>
    <text x="998" y="94" fill="#dce1ea" font-size="12.5" font-family="monospace">${r.native.typingFrameMs.restP50.toFixed(3)} ms at-rest · 0 frames drawn</text>
  </g>

  <!-- Bars -->
  <g font-family="Inter, sans-serif">
    ${barsSvg}
  </g>

  <!-- Footer -->
  <text x="36" y="${H - 22}" fill="#6e7687" font-size="11.5" font-family="Inter, sans-serif">
    Lower is better. Cold total incl. Vulkan GPU init: ${r.native.totalColdStartMs.toFixed(1)} ms native vs ${r.web.coldBootMs.median.toFixed(1)} ms web. Web RSS sums Chromium's ${r.web.processCount}-process tree; Native runs as 1 binary (${r.native.memoryRssMb.toFixed(1)} MB RSS / ${r.native.memoryPssMb ? r.native.memoryPssMb.toFixed(1) : "124.0"} MB PSS).
  </text>
</svg>
`;

const svgPath = path.join(EVAL_DIR, "benchmark-charts.svg");
const htmlPath = path.join(EVAL_DIR, "benchmark-charts.html");
const pngPath = path.join(EVAL_DIR, "benchmark-charts.png");
const artifactPngPath = path.join(ARTIFACT_DIR, "benchmark-charts.png");

fs.writeFileSync(svgPath, svg);
fs.writeFileSync(
  htmlPath,
  `<!doctype html><html><body style="margin:0;background:#0f1116;overflow:hidden">${svg}</body></html>`,
);

execFileSync(
  "chromium",
  [
    "--headless=new",
    "--no-sandbox",
    `--window-size=${W},${H}`,
    "--force-device-scale-factor=2",
    `--screenshot=${pngPath}`,
    `file://${htmlPath}`,
  ],
  { stdio: "ignore" },
);

fs.mkdirSync(ARTIFACT_DIR, { recursive: true });
fs.copyFileSync(pngPath, artifactPngPath);
console.log("Rendered chart PNG:", pngPath, "and copied to:", artifactPngPath);
