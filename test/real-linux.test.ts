// The agents' tools on this computer with the driver built from source, end to end: a real Pi Roam server, the driver put
// where it belongs and started on the desktop this runs in (Linux with Hyprland). Only where both are there
// (`scripts/build-driver-linux.sh`, then `COMPUTER_USE_APP=<a running app of yours> npm test -- test/real-linux.test.ts`).
// It reads that app's window and presses nothing.

import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { rm } from "node:fs/promises";
import { it } from "node:test";
import { fileURLToPath } from "node:url";
import { BACKGROUND_CONTEXT as context } from "@earendil-works/pi-roam/v1";
import { TEST_MODEL_PROVIDER, testServer } from "@earendil-works/pi-roam/v1/testing";
import { agentAt, pluginCopy, TOOLS } from "./world.ts";

const driver = fileURLToPath(new URL("../driver-linux/bin/computer-use-driver-linux", import.meta.url));
const app = process.env.COMPUTER_USE_APP;
const skip = process.platform !== "linux" || !existsSync(driver) || app === undefined;

it("reads a window and takes its picture, and leaves everything as it was", { skip }, async () => {
	process.env.MAC_CU_DRIVER_LINUX = driver;
	const plugin = await pluginCopy();
	const server = await testServer({ plugins: [plugin, TEST_MODEL_PROVIDER] }, context);
	try {
		const agent = await agentAt(server, plugin);
		await agent.addTools();
		const answer = await agent.script(`
			const app = ${JSON.stringify(app)};
			const front = async () => (await ${TOOLS}apps({})).apps.find(({ inFront }) => inFront)?.app;
			const before = await front();
			const status = await ${TOOLS}status({});
			const tree = await ${TOOLS}tree({ app });
			const shot = await ${TOOLS}screenshot({ app });
			return {
				system: status.system, before, after: await front(), elements: tree.elements.length,
				size: [shot.width, shot.height],
			};
		`);
		assert.equal(answer.isError, false, answer.text);
		const { system, before, after, elements, size } = JSON.parse(answer.text.slice(answer.text.indexOf("{")));
		assert.equal(system, "linux");
		assert.equal(after, before);
		assert.ok(size.every((side: number) => side > 0));
		console.log(`${app}: ${elements} elements, ${size.join(" by ")}`);
		await agent.close();
	} finally {
		await server.close(context);
		await rm(plugin, { recursive: true, force: true });
	}
});
