// A Linux machine: one with Hyprland is found, any other is refused before anything is copied; its driver is put into the
// user's cache under its hash, checked, and never started once its file was changed. The machine is this one where it runs
// Linux, saying what it is.

import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, it } from "node:test";
import { BACKGROUND_CONTEXT as context } from "@earendil-works/pi-roam/v1";
import { type ExecutionEnv, NodeExecutionEnv } from "@earendil-works/pi-roam/v1/server";
import type { MachineHost } from "@earendil-works/pi-roam/v1/server/environments";
import { sha256 } from "../driver-file.ts";
import { findSystem, install, run, type System } from "../systems.ts";

const driver = Buffer.from('#!/bin/sh\necho "started $*"\n');
const hash = sha256(driver);
/** `sha256sum` lies there on every Linux; elsewhere only what the machine is can be tried. */
const skip = process.platform !== "linux";

let home: string;
/** What the machine says it is. */
let says: string;

beforeEach(async () => {
	home = await mkdtemp(join(tmpdir(), "linux-"));
	says = "Linux\nx86_64\n/usr/bin/Hyprland";
});
afterEach(() => rm(home, { recursive: true, force: true }));

class LinuxLike extends NodeExecutionEnv {
	override exec(...[command, options, ctx]: Parameters<ExecutionEnv["exec"]>): ReturnType<ExecutionEnv["exec"]> {
		if (!command.includes("-c") || !command.at(-1)!.includes("uname")) return super.exec(command, options, ctx);
		options?.onOutput?.(says, ctx, { stream: "stdout" });
		return Promise.resolve({ ok: true, value: { exitCode: 0 } });
	}
}

function computer(): MachineHost {
	const env = new LinuxLike({ cwd: home });
	return { env, home, platform: "posix", hidden: [], uploads: home } as unknown as MachineHost;
}

async function linux(host: MachineHost): Promise<System> {
	const found = await findSystem(host, context);
	assert.equal(found.kind, "found");
	return (found as Extract<typeof found, { kind: "found" }>).system;
}

it("is found where Hyprland is installed", async () => {
	assert.equal((await linux(computer())).name, "linux");
});

it("is refused without Hyprland, and on another processor", async () => {
	for (says of ["Linux\nx86_64", "Linux\naarch64\n/usr/bin/Hyprland"]) {
		const found = await findSystem(computer(), context);
		const why = found.kind === "none" ? found.why("server").message : "";
		assert.match(why, /^server is neither a Mac, a Windows PC nor a PC with Omarchy/);
	}
});

it("gets the driver once, under its hash, in the user's cache, and starts it", { skip }, async () => {
	const host = computer();
	const system = await linux(host);
	const path = await install(host, system, hash, async () => driver, context);
	assert.equal(path, join(home, ".cache/badlogic.mac-cu", hash, "computer-use-driver"));
	assert.deepEqual(await readFile(path), driver);
	assert.equal((await stat(path)).mode & 0o777, 0o755);
	await install(host, system, hash, () => assert.fail("it is there"), context);
	const started = await run(host.env, system.start(path, hash, "permissions"), context);
	assert.deepEqual(started, { code: 0, out: "started permissions" });
});

it("is not started once its file was changed, and put there anew", { skip }, async () => {
	const host = computer();
	const system = await linux(host);
	const path = await install(host, system, hash, async () => driver, context);
	await writeFile(path, "#!/bin/sh\necho another\n");
	const { code, out } = await run(host.env, system.start(path, hash), context);
	assert.deepEqual([code, out], [97, "the driver's file was changed: try again"]);
	await install(host, system, hash, async () => driver, context);
	assert.deepEqual(await readFile(path), driver);
});
