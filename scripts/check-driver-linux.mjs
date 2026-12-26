// Checks a built Linux driver on Linux: it needs no library a system does not bring, starts, says its version, answers over
// its protocol whether or not someone is signed in at a screen there, and ends with its input.
//
//   node scripts/check-driver-linux.mjs [the version it has to be, a download's tag]

import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { Decoder, encode, KIND, PROTOCOL } from "../protocol.ts";

const file = fileURLToPath(new URL("../driver-linux/bin/computer-use-driver-linux", import.meta.url));
const wanted = process.argv[2];

const about = execFileSync("readelf", ["-d", file], { encoding: "utf8" });
const needed = [...about.matchAll(/\(NEEDED\).*\[(.+)\]/g)].map(([, name]) => name);
const brought = ["ld-linux-x86-64.so.2", "libc.so.6", "libgcc_s.so.1", "libm.so.6", "libstdc++.so.6"];
assert.deepEqual(
	needed.filter((name) => !brought.includes(name)),
	[],
);

const driver = spawn(file, { stdio: ["pipe", "pipe", "inherit"] });
const timer = setTimeout(() => {
	console.error("the driver did not answer within 30 s");
	driver.kill();
	process.exit(1);
}, 30_000);
const json = ({ body }) => JSON.parse(new TextDecoder().decode(body));
const messages = [];
let heard = () => {};
const decoder = new Decoder((message) => {
	messages.push(message);
	heard();
});
driver.stdout.on("data", (bytes) => decoder.push(bytes));
const next = async () => {
	while (messages.length === 0) {
		await new Promise((resolve) => {
			heard = resolve;
		});
	}
	return messages.shift();
};
const ask = async (id, request) => {
	driver.stdin.write(encode(KIND.request, id, new TextEncoder().encode(JSON.stringify(request))));
	const answer = await next();
	assert.equal(answer.id, id);
	return answer;
};

const hello = await next();
assert.equal(hello.kind, KIND.hello);
assert.equal(json(hello).protocol, PROTOCOL);
assert.equal(json(hello).system, "linux");
const source = readFileSync(new URL("../driver-linux/src/wire.rs", import.meta.url), "utf8");
assert.equal(json(hello).version, source.match(/DRIVER: &str = "([^"]+)"/)?.[1]);
if (wanted !== undefined) assert.equal(json(hello).version, wanted);

const status = await ask(1, { do: "status" });
assert.equal(status.kind, KIND.answer);
assert.deepEqual(json(status).permissions, []);
assert.equal(typeof json(status).signedIn, "boolean");
if (json(status).signedIn === false) {
	assert.equal(typeof json(status).problem, "string");
	const refused = await ask(2, { do: "apps" });
	assert.deepEqual([refused.kind, json(refused).code], [KIND.failure, "no_desktop"]);
}

driver.stdin.end();
await new Promise((resolve) => driver.once("close", resolve));
clearTimeout(timer);
console.log(`ok: ${json(hello).version}`, json(status));
