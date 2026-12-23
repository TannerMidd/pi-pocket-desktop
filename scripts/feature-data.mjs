#!/usr/bin/env node
// Writes `crates/pp-state/src/features.json`: what the web app says about each built-in feature (its
// group, icon, line, and longer texts), read from the `pi-pocket` package that the app bundles.
//
//   node scripts/feature-data.mjs --package <dir> [--check]
//
// --package  the pi-pocket package or checkout to read.
// --check    write nothing; exit 1 when the file differs from what the package gives.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

const { values } = parseArgs({ options: { package: { type: "string" }, check: { type: "boolean", default: false } } });

if (values.package === undefined) {
    console.error("Usage: node scripts/feature-data.mjs --package <dir> [--check]");
    process.exit(2);
}

const root = resolve(values.package);
const out = fileURLToPath(new URL("../crates/pp-state/src/features.json", import.meta.url));
const { name, version } = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
const source = `${name} ${version}`;

// The texts came with 0.37.0-beta.2: an older package has nothing to compare with.
if (!existsSync(join(root, "web/feature-details.js"))) {
    if (values.check && version.startsWith("0.36.")) {
        console.log(`${source} has no feature texts: nothing to check.`);
        process.exit(0);
    }

    console.error(`${source} has no web/feature-details.js`);
    process.exit(1);
}

const load = (file) => import(pathToFileURL(join(root, file)).href);
const { featureDetails } = await load("web/feature-details.js");
const { groupOrder, iconOf, libraryRows } = await load("web/sheets/extension-library-model.js");
const modules = [...featureDetails.keys()].map((file) => ({ file, title: file, source: "built-in" }));
const data = {
    groups: groupOrder,
    features: libraryRows(modules).map(({ file, module, group, line }) => ({
        file,
        group,
        icon: iconOf(module),
        line,
        ...featureDetails.get(file),
    })),
};
const json = `${JSON.stringify(data, null, 2)}\n`;

if (!values.check) {
    writeFileSync(out, json);
    console.log(`Wrote ${data.features.length} features from ${source}.`);
} else if (!existsSync(out) || readFileSync(out, "utf8") !== json) {
    console.error(`features.json differs from ${source}. Run: node scripts/feature-data.mjs --package ${values.package}`);
    process.exit(1);
} else {
    console.log(`features.json matches ${source} (${data.features.length} features).`);
}
