// Run only against an isolated server built from the matching Pi Pocket source checkout.
import { createServer } from "node:http";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { createHash } from "node:crypto";

const [checkout, prebuilt] = process.argv.slice(2);
if (!checkout)
    throw Error(
        "usage: node scripts/contract/design-live.mjs <pi-pocket checkout> [desktop test binary]",
    );
const testName = "ui::design::layout_tests::real_server::disposable_design_server";
function build() {
    const output = execFileSync(
        "cargo",
        [
            "test",
            "--locked",
            "-p",
            "pp-desktop",
            "--features",
            "pp-desktop/dev-tooling",
            "--bin",
            "pi-pocket-desktop",
            "--no-run",
            "--message-format=json-render-diagnostics",
        ],
        { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], maxBuffer: 32 * 1024 * 1024 },
    );
    for (const line of output.trim().split("\n")) {
        const event = JSON.parse(line);
        if (event.executable && event.target?.name === "pi-pocket-desktop") return event.executable;
    }
    throw Error("Cargo did not return a test binary");
}
const testBinary = resolve(prebuilt ?? build());
const listing = execFileSync(testBinary, ["--ignored", "--exact", testName, "--list"], {
    encoding: "utf8",
});
if (!listing.includes(testName + ": test")) throw Error("No native Design test in this binary");
const load = (file) => import(pathToFileURL(resolve(checkout, file)).href);
const sandbox = mkdtempSync(join(tmpdir(), "design-client-"));
process.once("exit", () => rmSync(sandbox, { recursive: true, force: true }));
for (const key of [
    "PI_POCKET_URL",
    "PI_POCKET_TOKEN",
    "PI_POCKET_REPO",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "DBUS_SESSION_BUS_ADDRESS",
])
    delete process.env[key];
for (const key of [
    "HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "TMPDIR",
    "PI_POCKET_DIR",
    "PI_CODING_AGENT_DIR",
]) {
    process.env[key] = join(sandbox, key);
    mkdirSync(process.env[key], { mode: 0o700 });
}
const { openApp, scriptedModel, newSession, work, cleanUp, context } =
    await load("test/helpers.ts");
const { ArtifactsDoc, ArtifactAssetDoc } = await load("src/server/docs.ts");
const { publishAll, publishDesign } = await load("test/design-fixtures.ts");
const { createHandler } = await load("src/server/http.ts");
const { writeDesignSystem } = await load("src/server/design/tokens.ts");
const app = await openApp(scriptedModel());
const host = "127.0.0.1";
const handler = createHandler({ app, listen: { host, port: 0 }, restart() {} });
const server = createServer(handler);
// Only this second listener emulates an older server. All other routes still go to the app.
const legacy = createServer((req, res) => {
    if (req.url.includes("/render/")) {
        res.writeHead(404, { "content-type": "application/json" }).end(
            JSON.stringify({ error: "Not found" }),
        );
    } else handler(req, res);
});
const start = async (srv) => {
    srv.listen(0, host);
    await once(srv, "listening");
    return "http://" + host + ":" + srv.address().port;
};
try {
    const room = await newSession(app);
    await publishAll(app, room);
    await publishDesign(app, room, {
        id: "interactive",
        title: "Interactive",
        content: `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Counter</title>
        <style>body{margin:0;font:16px sans-serif}h1,button,p{margin:0;display:block;height:60px;width:300px}p{color:#eeeeee;background:white}button{background:var(--accent,blue);color:white}</style></head>
        <body><h1 data-pid="headline">Counter</h1><button data-pid="save">Save</button><button data-pid="ask">Ask</button><p data-pid="note">Low contrast</p><input type="text" style="height:36px;width:200px" aria-label="Tag">
        <script>let n=0;
        window.addEventListener('message',e=>{if(e.data?.type==='pocket-state'&&e.data.requestId==='init'&&e.data.state){n=e.data.state.n;document.querySelector('h1').textContent='Count '+n}});
        parent.postMessage({type:'pocket-state-get',schema:'v1',requestId:'init'},'*');
        document.querySelector('[data-pid=save]').onclick=()=>{n++;document.querySelector('h1').textContent='Count '+n;parent.postMessage({type:'pocket-state-set',state:{n},schema:'v1',requestId:'save'},'*')};
        document.querySelector('[data-pid=ask]').onclick=()=>parent.postMessage({type:'pocket-follow-up',text:'Explain count '+n+' '+document.querySelector('input').value},'*');
        </script></body></html>`,
    });
    await publishDesign(app, room, {
        id: "guard",
        title: "Bridge lifecycle",
        content: `<!doctype html><style>body{margin:0}button{width:200px;height:60px}</style>
        <button data-pid="counter">Count 0</button><input aria-label="Tag"><p data-pid="reply">Waiting</p>
        <script>
        const button = document.querySelector('button');
        const input = document.querySelector('input');
        let n = 0;
        button.onmousedown = e => e.preventDefault();
        button.onclick = () => {
            button.textContent = 'Count ' + ++n + ' ' + input.value;
            input.focus();
        };
        addEventListener('message', e => {
            if (e.data?.type !== 'pocket-state') return;
            if (e.data.requestId === 'boot' && e.data.ok) {
                parent.postMessage({type:'pocket-state-get',requestId:'second',schema:'v1'}, '*');
            } else if (e.data.requestId === 'second' && e.data.ok) {
                document.querySelector('p').textContent = 'Loaded';
            } else if (!e.data.ok && e.data.error === 'State saves require an active interaction') {
                document.querySelector('p').textContent = 'Save denied';
            }
        });
        parent.postMessage({type:'pocket-state-get',requestId:'boot',schema:'v1'}, '*');
        addEventListener('pocket:tweak', () => parent.postMessage({type:'pocket-state-set',requestId:'tweak',schema:'v1',state:{step:-1}},'*'));
        </script>`,
    });
    const nextPage = Buffer.from(`<!doctype html><p data-pid="status">Waiting</p>
        <script>
        addEventListener('message', e => {
            if (e.data?.type === 'pocket-follow-up' && !e.data.ok && e.data.error === 'Only after the person taps the page') {
                document.querySelector('p').textContent = 'No gesture';
            }
        });
        parent.postMessage({type:'pocket-follow-up',text:'On page load'}, '*');
        </script>`);
    const hash = createHash("sha256").update(nextPage).digest("hex");
    await app.harness.commit(async (tx) => {
        await tx.doc(ArtifactAssetDoc, hash, { base64: nextPage.toString("base64") });
        const artifacts = await tx.doc(ArtifactsDoc, room);
        artifacts.items.guard.versions[0].assets = {
            "next.html": { hash, size: nextPage.length, type: "text/html" },
        };
    }, context);
    writeDesignSystem(work, {
        name: "Design test",
        tokens: { color: { $type: "color", accent: { $value: "#223344" } } },
        modes: { dark: { color: { $type: "color", accent: { $value: "#7799cc" } } } },
        components: {
            button: `<script id="pocket-component" type="application/json">{"name":"Action","states":["default","hover"],"tokens":["color.accent"]}</script>
        <template data-state="default"><button data-pid="normal">Action</button></template>
        <template data-state="hover"><button data-pid="hover">Hover action</button></template>`,
        },
    });
    const viewer = app.config.addUser("Reader", "viewer");
    const base = await start(server);
    const old = await start(legacy);
    console.log("Disposable server", base, "room", room, "legacy adapter", old);
    const child = spawn(testBinary, ["--ignored", "--exact", testName, "--nocapture"], {
        stdio: "inherit",
        cwd: sandbox,
        timeout: 120000,
        env: {
            ...process.env,
            RUST_MIN_STACK: "16777216",
            PI_POCKET_URL: base,
            PI_POCKET_TOKEN: app.config.ownerToken,
            PPD_DESIGN_VIEWER: viewer.token,
            PPD_DESIGN_ROOM: String(room),
            PPD_DESIGN_LEGACY: old,
        },
    });
    const [code] = await once(child, "exit");
    process.exitCode = code ?? 1;
} finally {
    for (const srv of [server, legacy]) {
        srv.closeAllConnections();
        srv.close();
    }
    await app.close();
    cleanUp();
}
