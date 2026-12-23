#!/usr/bin/env node
// Extracts every HTTP route of a Pi Pocket server checkout (`/api/…` and the top-level paths) and writes
// `crates/pp-protocol/tests/fixtures/server-routes-<version>.json`, the server half of the contract test
// (`crates/pp-protocol/tests/contract.rs`).
//
// Usage:
//   node scripts/contract/extract-routes.mjs [--web <pi-pocket checkout>] [--out <file>] [--check]
//
// --web    the Pi Pocket checkout to read (default: $PI_POCKET_WEB or ../pi-pocket next to this repo).
//          The TypeScript compiler is loaded from that checkout's node_modules.
// --out    where to write (default: crates/pp-protocol/tests/fixtures/server-routes-<version>.json;
//          an older `server-routes-*.json` there is removed, as the test reads exactly one).
// --check  write nothing; exit 1 when the file on disk differs from what the checkout gives.
//
// Two route sources are read:
// 1. The core dispatchers (`src/server/http/*.ts`): imperative `if` chains on the path parts
//    (`first === "c" && third === "submit" && method === "POST"`). The walker below keeps the
//    constraints of every enclosing `if`, and of every earlier guard `if (...) { throw ... }`.
// 2. Extension routes: `web.route(METHOD, "path/:name", ...)` and `web.conversationRoute(...)`
//    anywhere under `src/server/`, served as `/api/x/<module>/<path>`.
//
// The extractor fails loudly when it meets a route shape it cannot read, so a new server
// pattern is never dropped in silence.
import { createRequire } from "node:module";
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, "..", "..");

function parseArgs(argv) {
    const out = { check: false };
    for (let i = 0; i < argv.length; i++) {
        const arg = argv[i];
        if (arg === "--check") out.check = true;
        else if (arg === "--web") out.web = argv[++i];
        else if (arg === "--out") out.out = argv[++i];
        else if (arg === "-h" || arg === "--help") {
            console.log("node scripts/contract/extract-routes.mjs [--web <dir>] [--out <file>] [--check]");
            process.exit(0);
        } else {
            console.error(`Unknown argument: ${arg}`);
            process.exit(2);
        }
    }
    return out;
}

const args = parseArgs(process.argv.slice(2));
const WEB = resolve(args.web ?? process.env.PI_POCKET_WEB ?? join(REPO, "..", "pi-pocket"));
const FIXTURES = join(REPO, "crates/pp-protocol/tests/fixtures");

if (!existsSync(join(WEB, "src/server/http/api.ts"))) {
    console.error(`Not a Pi Pocket checkout: ${WEB}`);
    process.exit(2);
}

const ts = createRequire(join(WEB, "package.json"))("typescript");
const METHODS = new Set(["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD"]);
// Method `ANY`: a top-level path that hands every method on (`/a/…`, `/x/…`).
const PARAM = Symbol("param");
const END = Symbol("end");
const errors = [];

// ── Core dispatchers ────────────────────────────────────────────────────────────────────────
//
// Indexes are positions in the path after `/api/`: `/api/c/12/submit` is ["c", "12", "submit"].
// `parts` is that array in every dispatcher below (api.ts slices `/api` off, conversation
// routes get the same array). `params` names function parameters that hold one part.
const DISPATCHERS = [
    { file: "src/server/http/api.ts", parts: "parts", prefix: {} },
    { file: "src/server/http/conversation-routes.ts", parts: "parts", prefix: { 0: "c", 1: PARAM } },
    {
        file: "src/server/http/browser-routes.ts",
        params: { action: 3 },
        prefix: { 0: "c", 1: PARAM, 2: "browser" },
    },
    { file: "src/server/http/push-routes.ts", params: { action: 1 }, prefix: { 0: "push" } },
    // api.ts passes the parts after `things`.
    { file: "src/server/http/things.ts", parts: "parts", from: 1, prefix: { 0: "things" } },
];

// Files outside `src/server/extensions/` that register routes for a module.
const MODULE_OF_FILE = { "src/server/design/": "design" };

function parse(file) {
    const text = readFileSync(join(WEB, file), "utf8");
    return ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
}

function lineOf(sf, node) {
    return sf.getLineAndCharacterOfPosition(node.getStart(sf)).line + 1;
}

function unwrap(node) {
    while (node && (ts.isParenthesizedExpression(node) || ts.isAsExpression(node) || ts.isNonNullExpression(node))) {
        node = node.expression;
    }
    return node;
}

function stringValue(node) {
    node = unwrap(node);
    if (node && (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node))) return node.text;
    return undefined;
}

function isUndefined(node) {
    node = unwrap(node);
    return node && ts.isIdentifier(node) && node.text === "undefined";
}

/** Constant `new Set([...strings])` declarations at any level of the file, by name. */
function stringSets(sf) {
    const sets = new Map();
    const visit = (node) => {
        if (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name) && node.initializer) {
            const init = unwrap(node.initializer);
            if (ts.isNewExpression(init) && ts.isIdentifier(init.expression) && init.expression.text === "Set") {
                const arg = init.arguments?.[0] && unwrap(init.arguments[0]);
                if (arg && ts.isArrayLiteralExpression(arg)) {
                    const values = arg.elements.map(stringValue);
                    if (values.every((v) => v !== undefined)) sets.set(node.name.text, values);
                }
            }
        }
        ts.forEachChild(node, visit);
    };
    visit(sf);
    return sets;
}

/** One constraint set: path parts by index, method, exact length, full path. */
function empty() {
    return { segs: new Map(), method: undefined, len: undefined, full: undefined };
}

function merge(a, b) {
    const out = { segs: new Map(a.segs), method: a.method, len: a.len, full: a.full };
    for (const [i, v] of b.segs) {
        const have = out.segs.get(i);
        if (have === undefined) out.segs.set(i, v);
        else if (have === v) continue;
        else if (have === PARAM && typeof v === "string") out.segs.set(i, v);
        else if (typeof have === "string" && v === PARAM) continue;
        else return undefined;
    }
    for (const key of ["method", "len", "full"]) {
        if (b[key] !== undefined) {
            if (out[key] !== undefined && out[key] !== b[key]) return undefined;
            out[key] = b[key];
        }
    }
    return out;
}

function cross(left, right) {
    const out = [];
    for (const a of left) for (const b of right) {
        const m = merge(a, b);
        if (m) out.push(m);
    }
    return out;
}

function single(fn) {
    const c = empty();
    fn(c);
    return [c];
}

class Walker {
    constructor(sf, dispatcher) {
        this.sf = sf;
        this.d = dispatcher;
        this.from = dispatcher.from ?? 0;
        this.sets = stringSets(sf);
        this.vars = new Map(Object.entries(dispatcher.params ?? {}));
        this.routes = [];
        if (dispatcher.parts) this.collectPartVars(sf);
    }

    collectPartVars(node) {
        if (ts.isVariableDeclaration(node) && node.initializer) {
            const init = unwrap(node.initializer);
            if (ts.isArrayBindingPattern(node.name) && ts.isIdentifier(init) && init.text === this.d.parts) {
                node.name.elements.forEach((el, i) => {
                    if (ts.isBindingElement(el) && ts.isIdentifier(el.name)) this.vars.set(el.name.text, i + this.from);
                });
            } else if (ts.isIdentifier(node.name)) {
                const index = this.partIndex(init);
                if (index !== undefined) this.vars.set(node.name.text, index);
            }
        }
        ts.forEachChild(node, (child) => this.collectPartVars(child));
    }

    partIndex(node) {
        node = unwrap(node);
        if (!node) return undefined;
        if (ts.isIdentifier(node) && this.vars.has(node.text)) return this.vars.get(node.text);
        if (
            this.d.parts &&
            ts.isElementAccessExpression(node) &&
            ts.isIdentifier(node.expression) &&
            node.expression.text === this.d.parts &&
            ts.isNumericLiteral(node.argumentExpression)
        ) {
            return Number(node.argumentExpression.text) + this.from;
        }
        return undefined;
    }

    isMethod(node) {
        node = unwrap(node);
        return (
            (ts.isIdentifier(node) && node.text === "method") ||
            (ts.isPropertyAccessExpression(node) && node.name.text === "method" && ts.isIdentifier(node.expression) && node.expression.text === "request")
        );
    }

    isLength(node) {
        node = unwrap(node);
        return (
            this.d.parts &&
            ts.isPropertyAccessExpression(node) &&
            node.name.text === "length" &&
            ts.isIdentifier(node.expression) &&
            node.expression.text === this.d.parts
        );
    }

    isPath(node) {
        node = unwrap(node);
        return ts.isIdentifier(node) && node.text === "path";
    }

    /** `SET.has(part)`: the part is one of the set's strings. */
    membership(node) {
        node = unwrap(node);
        if (
            ts.isCallExpression(node) &&
            ts.isPropertyAccessExpression(node.expression) &&
            node.expression.name.text === "has" &&
            ts.isIdentifier(node.expression.expression) &&
            this.sets.has(node.expression.expression.text) &&
            node.arguments.length === 1
        ) {
            const index = this.partIndex(node.arguments[0]);
            if (index !== undefined) return { index, values: this.sets.get(node.expression.expression.text) };
        }
        return undefined;
    }

    /**
     * The constraint alternatives a condition gives, or `null` when it says nothing about the route.
     * `negate` reads the condition as false (a guard that throws).
     */
    cond(node, negate = false) {
        node = unwrap(node);
        if (ts.isPrefixUnaryExpression(node) && node.operator === ts.SyntaxKind.ExclamationToken) {
            return this.cond(node.operand, !negate);
        }
        if (ts.isBinaryExpression(node)) {
            const op = node.operatorToken.kind;
            const isAnd = op === ts.SyntaxKind.AmpersandAmpersandToken;
            const isOr = op === ts.SyntaxKind.BarBarToken;
            if (isAnd || isOr) {
                const left = this.cond(node.left, negate);
                const right = this.cond(node.right, negate);
                // `a && b`, or `!(a || b)` = `!a && !b`: both hold; a side that says nothing drops out.
                if (isAnd !== negate) {
                    if (left === null) return right;
                    if (right === null) return left;
                    return cross(left, right);
                }
                // `a || b`, or `!(a && b)`: either holds; when one side says nothing, the whole says nothing.
                if (left === null || right === null) return null;
                return [...left, ...right];
            }
            const eq = op === ts.SyntaxKind.EqualsEqualsEqualsToken || op === ts.SyntaxKind.EqualsEqualsToken;
            const ne = op === ts.SyntaxKind.ExclamationEqualsEqualsToken || op === ts.SyntaxKind.ExclamationEqualsToken;
            if (eq || ne) {
                const positive = eq !== negate;
                for (const [a, b] of [[node.left, node.right], [node.right, node.left]]) {
                    const index = this.partIndex(a);
                    if (index !== undefined) {
                        const lit = stringValue(b);
                        if (lit !== undefined) {
                            return positive ? single((c) => c.segs.set(index, lit)) : null;
                        }
                        if (isUndefined(b)) {
                            return single((c) => c.segs.set(index, positive ? END : PARAM));
                        }
                        return null;
                    }
                    if (this.isMethod(a)) {
                        const lit = stringValue(b);
                        if (lit !== undefined && METHODS.has(lit) && positive) return single((c) => (c.method = lit));
                        return null;
                    }
                    if (this.isLength(a)) {
                        const n = ts.isNumericLiteral(unwrap(b)) ? Number(unwrap(b).text) : undefined;
                        if (n !== undefined && positive) return single((c) => (c.len = n));
                        return null;
                    }
                    if (this.isPath(a)) {
                        const lit = stringValue(b);
                        if (lit !== undefined && lit.startsWith("/api/") && positive) return single((c) => (c.full = lit));
                        return null;
                    }
                }
            }
            return null;
        }
        const member = this.membership(node);
        if (member && !negate) {
            return member.values.map((value) => {
                const c = empty();
                c.segs.set(member.index, value);
                return c;
            });
        }
        return null;
    }

    emit(ctx, node) {
        for (const c of ctx) {
            if (c.method === undefined) continue;
            if (this.d.root && c.full === undefined && c.segs.get(0) === "api") continue;
            const route = render(c, this.d.root);
            if (route === undefined) {
                errors.push(`${this.d.file}:${lineOf(this.sf, node)}: cannot render a route from these constraints`);
                continue;
            }
            this.routes.push({ ...route, method: c.method, source: `${this.d.file}:${lineOf(this.sf, node)}` });
        }
    }

    /** The alternatives of every route `if` inside `node`. */
    nestedConds(node) {
        const out = [];
        const visit = (n) => {
            if (ts.isFunctionLike(n)) return;
            if (ts.isIfStatement(n)) {
                const own = this.cond(n.expression);
                if (own !== null) out.push(...own);
            }
            ts.forEachChild(n, visit);
        };
        visit(node);
        return out;
    }

    /** Walk a statement list: a guard `if (x) { throw }` narrows every statement after it. */
    statements(list, ctx) {
        for (const stmt of list) {
            this.statement(stmt, ctx);
            if (ts.isIfStatement(stmt) && !stmt.elseStatement && alwaysThrows(stmt.thenStatement)) {
                const narrowed = this.cond(stmt.expression, true);
                if (narrowed !== null) {
                    ctx = cross(ctx, narrowed);
                    // A guard that names the parts it lets through (`!ACTIONS.has(action)`) is a route list.
                    if (narrowed.length > 1) this.emit(ctx, stmt);
                }
            }
        }
    }

    statement(node, ctx) {
        if (!node) return;
        if (ts.isBlock(node)) return this.statements(node.statements, ctx);
        if (ts.isIfStatement(node)) {
            const own = this.cond(node.expression);
            const inner = own === null ? ctx : cross(ctx, own);
            // A route `if` with route `if`s inside is a route only where none of them can match.
            if (own !== null) {
                const nested = this.nestedConds(node.thenStatement);
                let leaf = inner.filter((alt) => !nested.some((n) => merge(alt, n)));
                // At the top level a branch that returns hands the request on, whatever its method.
                if (this.d.root && hasReturn(node.thenStatement)) {
                    leaf = leaf.map((alt) => (alt.method === undefined ? { ...alt, method: "ANY" } : alt));
                }
                this.emit(leaf, node);
            }
            this.statement(node.thenStatement, inner);
            this.statement(node.elseStatement, ctx);
            return;
        }
        if (ts.isTryStatement(node)) {
            this.statement(node.tryBlock, ctx);
            if (node.catchClause) this.statement(node.catchClause.block, ctx);
            this.statement(node.finallyBlock, ctx);
            return;
        }
        if (ts.isForStatement(node) || ts.isForOfStatement(node) || ts.isForInStatement(node) || ts.isWhileStatement(node) || ts.isDoStatement(node) || ts.isLabeledStatement(node)) {
            return this.statement(node.statement, ctx);
        }
        if (ts.isSwitchStatement(node)) {
            for (const clause of node.caseBlock.clauses) this.statements(clause.statements, ctx);
        }
    }

    run() {
        const start = single((c) => {
            for (const [i, v] of Object.entries(this.d.prefix)) c.segs.set(Number(i), v);
        });
        const names = new Set([this.d.parts, this.d.entry, ...Object.keys(this.d.params ?? {})].filter(Boolean));
        const visit = (node) => {
            if (
                (ts.isFunctionDeclaration(node) || ts.isArrowFunction(node) || ts.isFunctionExpression(node)) &&
                node.body &&
                ts.isBlock(node.body) &&
                node.parameters.some((p) => ts.isIdentifier(p.name) && names.has(p.name.text))
            ) {
                this.statements(node.body.statements, start);
                return;
            }
            ts.forEachChild(node, visit);
        };
        visit(this.sf);
        return this.routes;
    }
}

function alwaysThrows(node) {
    if (!node) return false;
    if (ts.isThrowStatement(node)) return true;
    if (ts.isBlock(node)) return node.statements.length > 0 && alwaysThrows(node.statements[node.statements.length - 1]);
    return false;
}

function hasReturn(node) {
    let found = false;
    const visit = (n) => {
        if (found || ts.isFunctionLike(n)) return;
        if (ts.isReturnStatement(n)) {
            found = true;
            return;
        }
        ts.forEachChild(n, visit);
    };
    visit(node);
    return found;
}

function render(c, root = false) {
    if (c.full !== undefined) return { path: c.full, open: false };
    let max = -1;
    let end;
    for (const [i, v] of c.segs) {
        if (v === END) end = end === undefined ? i : Math.min(end, i);
        else max = Math.max(max, i);
    }
    if (end !== undefined && end <= max) return undefined;
    const exact = c.len ?? end;
    if (exact !== undefined && exact <= max) return undefined;
    const last = exact !== undefined ? exact - 1 : max;
    const parts = [];
    for (let i = 0; i <= last; i++) {
        const v = c.segs.get(i);
        if (typeof v === "string") parts.push(v);
        else parts.push(!root && i === 1 && c.segs.get(0) === "c" ? ":id" : ":param");
    }
    return { path: `${root ? "/" : "/api/"}${parts.join("/")}`, open: exact === undefined };
}

// ── Extension routes ────────────────────────────────────────────────────────────────────────

function listFiles(dir) {
    const out = [];
    for (const name of readdirSync(dir)) {
        if (name === "node_modules" || name.startsWith(".")) continue;
        const full = join(dir, name);
        const st = statSync(full);
        if (st.isDirectory()) out.push(...listFiles(full));
        else if (/\.(ts|js|mjs)$/.test(name) && !/\.(test|spec)\.(ts|js)$/.test(name) && !name.endsWith(".d.ts")) out.push(full);
    }
    return out;
}

function moduleOf(file) {
    const m = /^src\/server\/extensions\/([^/.]+)(?:\.ts|\/)/.exec(file);
    if (m) return m[1];
    for (const [prefix, module] of Object.entries(MODULE_OF_FILE)) if (file.startsWith(prefix)) return module;
    return undefined;
}

/** The string values a route path argument can have: a literal, or a parameter typed as a union of literals. */
function pathValues(node) {
    const lit = stringValue(node);
    if (lit !== undefined) return [lit];
    node = unwrap(node);
    if (!ts.isIdentifier(node)) return undefined;
    for (let scope = node.parent; scope; scope = scope.parent) {
        if (ts.isFunctionLike(scope)) {
            const param = scope.parameters?.find((p) => ts.isIdentifier(p.name) && p.name.text === node.text);
            if (param?.type && ts.isUnionTypeNode(param.type)) {
                const values = param.type.types.map((t) =>
                    ts.isLiteralTypeNode(t) && ts.isStringLiteral(t.literal) ? t.literal.text : undefined,
                );
                if (values.every((v) => v !== undefined)) return values;
            }
        }
    }
    return undefined;
}

function extensionRoutes() {
    const routes = [];
    for (const full of listFiles(join(WEB, "src/server"))) {
        const file = relative(WEB, full).split(sep).join("/");
        const text = readFileSync(full, "utf8");
        if (!/\b(route|conversationRoute)\(/.test(text)) continue;
        const sf = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
        const visit = (node) => {
            if (
                ts.isCallExpression(node) &&
                ts.isPropertyAccessExpression(node.expression) &&
                ["route", "conversationRoute"].includes(node.expression.name.text) &&
                node.arguments.length >= 2
            ) {
                const method = stringValue(node.arguments[0]);
                if (method !== undefined && METHODS.has(method)) {
                    const where = `${file}:${lineOf(sf, node)}`;
                    const module = moduleOf(file);
                    const values = pathValues(node.arguments[1]);
                    if (module === undefined) errors.push(`${where}: route in a file with no known module (add it to MODULE_OF_FILE)`);
                    else if (values === undefined) errors.push(`${where}: route path is not a literal or a union of literals`);
                    else {
                        for (const value of values) {
                            const path = `/api/x/${module}/${value.replace(/^\/+/, "")}`.replace(/\/+$/, "");
                            routes.push({ method, path, open: false, source: where });
                        }
                    }
                }
            }
            ts.forEachChild(node, visit);
        };
        visit(sf);
    }
    return routes;
}

// ── Main ────────────────────────────────────────────────────────────────────────────────────

const all = [];
// An older server has no file for the routes that came later.
for (const d of DISPATCHERS) if (existsSync(join(WEB, d.file))) all.push(...new Walker(parse(d.file), d).run());
// `/api/pocket/info` is answered in http.ts before the API router (no sign-in).
// The top level (http.ts): `/api/pocket/info` before the API router (no sign-in), and the paths
// outside `/api/` (`/a/…` artifacts, `/x/…` extension files, …). Those hand the request on without
// a method check, so they count as `ANY`.
all.push(...new Walker(parse("src/server/http.ts"), { file: "src/server/http.ts", parts: "parts", entry: "request", root: true, prefix: {} }).run());
all.push(...extensionRoutes());

if (errors.length > 0) {
    console.error(`extract-routes: ${errors.length} route(s) could not be read:`);
    for (const e of errors) console.error(`  ${e}`);
    process.exit(1);
}

const byKey = new Map();
for (const r of all) {
    const key = `${r.method} ${r.path}${r.open ? "/**" : ""}`;
    if (!byKey.has(key)) byKey.set(key, { key, method: r.method, path: r.path, open: r.open, source: r.source });
}
const routes = [...byKey.values()].sort((a, b) => a.path.localeCompare(b.path) || a.method.localeCompare(b.method));

const pkg = JSON.parse(readFileSync(join(WEB, "package.json"), "utf8"));
const OUT = resolve(args.out ?? join(FIXTURES, `server-routes-${pkg.version}.json`));
let commit = "unknown";
try {
    commit = execFileSync("git", ["-C", WEB, "rev-parse", "--short=12", "HEAD"], { encoding: "utf8" }).trim();
} catch {
    // Not a git checkout (an npm install): the version alone names it.
}

const doc = { server: "pi-pocket", version: pkg.version, commit, generator: "scripts/contract/extract-routes.mjs", routes };
const json = `${JSON.stringify(doc, null, 2)}\n`;

if (args.check) {
    const have = existsSync(OUT) ? readFileSync(OUT, "utf8") : "";
    const strip = (s) => s.replace(/"commit": "[^"]*",?\n/, "");
    if (strip(have) !== strip(json)) {
        console.error(`${relative(REPO, OUT)} is out of date for ${WEB} (pi-pocket ${pkg.version}). Run: node scripts/contract/extract-routes.mjs --web ${WEB}`);
        process.exit(1);
    }
    console.log(`${relative(REPO, OUT)} matches pi-pocket ${pkg.version} (${routes.length} routes).`);
} else {
    mkdirSync(dirname(OUT), { recursive: true });
    if (args.out === undefined) {
        for (const name of readdirSync(FIXTURES)) {
            if (/^server-routes-.*\.json$/.test(name) && join(FIXTURES, name) !== OUT) rmSync(join(FIXTURES, name));
        }
    }
    writeFileSync(OUT, json);
    console.log(`Wrote ${relative(REPO, OUT)}: pi-pocket ${pkg.version} @ ${commit}, ${routes.length} routes.`);
}
