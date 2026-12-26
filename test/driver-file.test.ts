// The pinned driver's download, against a local HTTP server: one download for uses at once, kept for the next start,
// refused with a wrong hash, a placeholder in place of a hash, or when the server fails; a local file for development.

import assert from "node:assert/strict";
import { mkdtemp, readdir, rm, utimes, writeFile } from "node:fs/promises";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, it } from "node:test";
import { DriverFiles, sha256 } from "../driver-file.ts";

const driver = Buffer.from("a driver");
const pin = { version: "driver-v1", asset: "driver-macos", sha256: sha256(driver) };

let folder: string;
let server: Server;
let releases: string;
/** The paths asked for, and what the server answers. */
let asked: string[];
let answer: { status: number; body: Buffer };

beforeEach(async () => {
	folder = await mkdtemp(join(tmpdir(), "driver-file-"));
	asked = [];
	answer = { status: 200, body: driver };
	server = createServer((request, response) => {
		asked.push(request.url ?? "");
		response.writeHead(answer.status).end(answer.body);
	});
	await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
	releases = `http://127.0.0.1:${(server.address() as AddressInfo).port}/releases`;
});
afterEach(async () => {
	delete process.env.MAC_CU_DRIVER_MACOS;
	server.close();
	await rm(folder, { recursive: true, force: true });
});

it("downloads the pinned release once for uses at once, and keeps it for the next start", async () => {
	const files = new DriverFiles(folder, { macos: pin, windows: pin, linux: pin }, releases);
	const got = await Promise.all([files.file("macos"), files.file("macos"), files.file("macos")]);
	for (const { bytes } of got) assert.deepEqual(Buffer.from(bytes), driver);
	assert.deepEqual(asked, ["/releases/driver-v1/driver-macos"]);
	server.close();
	assert.deepEqual(
		Buffer.from(
			(await new DriverFiles(folder, { macos: pin, windows: pin, linux: pin }, releases).file("macos")).bytes,
		),
		driver,
	);
	assert.equal(asked.length, 1);
});

it("keeps the pinned driver alone: one of a version before goes once the new one is there", async () => {
	await writeFile(join(folder, "driver-macos-of-before"), "old");
	await new DriverFiles(folder, { macos: pin, windows: pin, linux: pin }, releases).file("macos");
	assert.deepEqual(await readdir(folder), [`driver-macos-${pin.sha256}`]);
});

it("leaves another download alone that is on its way, but not one cut off a day ago", async () => {
	const windows = { version: "driver-windows-v1", asset: "driver-windows", sha256: sha256(Buffer.from("another")) };
	const [fresh, old] = ["fresh", "old"].map((part) => `driver-windows-${windows.sha256}.${part}`) as [string, string];
	for (const name of [fresh, old]) await writeFile(join(folder, name), "half");
	const yesterday = new Date(Date.now() - 25 * 60 * 60_000);
	await utimes(join(folder, old), yesterday, yesterday);
	await new DriverFiles(folder, { macos: pin, windows, linux: pin }, releases).file("macos");
	assert.deepEqual((await readdir(folder)).sort(), [`driver-macos-${pin.sha256}`, fresh].sort());
});

it("throws a download with another hash away and says so", async () => {
	answer.body = Buffer.from("something else");
	await assert.rejects(
		new DriverFiles(folder, { macos: pin, windows: pin, linux: pin }, releases).file("macos"),
		/is not the one this plugin/,
	);
	assert.deepEqual(await readdir(folder), []);
});

it("downloads again when the kept file was damaged", async () => {
	const files = new DriverFiles(folder, { macos: pin, windows: pin, linux: pin }, releases);
	await files.file("macos");
	await writeFile(join(folder, (await readdir(folder))[0]!), "damaged");
	assert.deepEqual(Buffer.from((await files.file("macos")).bytes), driver);
	assert.equal(asked.length, 2);
});

it("says what to do when GitHub does not answer or has no such release, and tries again at the next use", async () => {
	const files = new DriverFiles(folder, { macos: pin, windows: pin, linux: pin }, releases);
	answer.status = 404;
	await assert.rejects(files.file("macos"), /answered 404.*needs to reach github\.com/);
	answer.status = 200;
	assert.equal((await files.file("macos")).sha256, pin.sha256);
	server.close();
	const other = { ...pin, sha256: sha256(Buffer.from("other")) };
	await assert.rejects(
		new DriverFiles(folder, { macos: other, windows: other, linux: other }, releases).file("macos"),
		/could not be downloaded/,
	);
});

it("runs nothing while no hash is pinned", async () => {
	const files = new DriverFiles(
		folder,
		{ macos: { ...pin, sha256: "NOT-RELEASED-YET" }, windows: pin, linux: pin },
		releases,
	);
	await assert.rejects(files.expected("macos"), /has no released driver/);
	await assert.rejects(files.file("macos"), /has no released driver/);
	assert.deepEqual(asked, []);
});

it("takes a developer's local file in the pinned one's place, and says it is local", async () => {
	const local = join(folder, "mine");
	await writeFile(local, "my own");
	process.env.MAC_CU_DRIVER_MACOS = local;
	const file = await new DriverFiles(join(folder, "kept"), { macos: pin, windows: pin, linux: pin }, releases).file(
		"macos",
	);
	assert.deepEqual([Buffer.from(file.bytes).toString(), file.local], ["my own", local]);
	assert.deepEqual(asked, []);
});
