// A server's part that `lifecycle.test.ts` kills: it starts a driver for this machine, asks it something and stays.

import { BACKGROUND_CONTEXT as context } from "@earendil-works/pi-roam/v1";
import { NodeExecutionEnv } from "@earendil-works/pi-roam/v1/server";
import type { MachineHost } from "@earendil-works/pi-roam/v1/server/environments";
import { DriverFiles } from "../driver-file.ts";
import { Drivers } from "../drivers.ts";

const home = process.argv[2]!;
const pin = { version: "driver-v1", asset: "driver", sha256: "none" };
const drivers = new Drivers(new DriverFiles(home, { macos: pin, windows: pin, linux: pin }));
const env = new NodeExecutionEnv({ cwd: home });
const host = { env, home, platform: "posix", hidden: [], uploads: home } as unknown as MachineHost;
const driver = await drivers.driver(host, "mac", context);
await driver.ask({ do: "status" }, context);
drivers.keep(host);
console.log("ready");
