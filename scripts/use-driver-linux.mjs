// Has the Pi on this computer run the driver built here, where no released one fits: pins its SHA-256 in driver.json, and
// puts the file where that Pi keeps the drivers it downloads. The plugin then checks and starts it like a downloaded one.
//
//   scripts/build-driver-linux.sh && node scripts/use-driver-linux.mjs [the Pi's data directory]
//
// Not for a commit: a released driver's hash belongs there (README.md, "A new driver"). It needs no package: whoever only
// builds the driver runs no npm install.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFile, mkdir, readFile, rename, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const here = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const driver = here("driver-linux/bin/computer-use-driver-linux");
const paths = () => execFileSync("pi-roam", ["paths"], { encoding: "utf8" });
const data = process.argv[2] ?? /^data\s+(.+)$/m.exec(paths())?.[1];
if (data === undefined) throw new Error("say where the Pi keeps its data: pi-roam paths names it");

const pins = JSON.parse(await readFile(here("driver.json"), "utf8"));
const hash = createHash("sha256")
	.update(await readFile(driver))
	.digest("hex");
const { name } = JSON.parse(await readFile(here("plugin.json"), "utf8"));
const kept = join(data, name, `${pins.linux.asset}-${hash}`);
await mkdir(join(data, name), { recursive: true });
await copyFile(driver, `${kept}.new`);
await rename(`${kept}.new`, kept);
pins.linux.sha256 = hash;
await writeFile(here("driver.json"), `${JSON.stringify(pins, null, "\t")}\n`);
console.log(`driver.json names ${hash}\n${kept}`);
