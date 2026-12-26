// What the plugin's own facets share: the agents' object their tools call, the permissions' object the page asks, and the
// screens' socket.

import {
	arr,
	type Brand,
	bool,
	bytes,
	int,
	listOf,
	lit,
	method,
	nul,
	obj,
	oneOf,
	opt,
	Server,
	SessionId,
	type Static,
	str,
	union,
	WorkspaceId,
} from "@earendil-works/pi-roam/v1";
import { MachineId } from "@earendil-works/pi-roam/v1/environments";
import { computerPlugin } from "./plugin.ts";
import { Command, Permission } from "./protocol.ts";

/**
 * The computers of a session, for its agents alone: `run` does one command on a machine they may work on, and answers
 * the driver's JSON, a picture's bytes beside it (bytes cross a link as they are). For a session's own worker while a
 * computer use tools thing gives its agents Use.
 */
export const AgentComputers = computerPlugin.remote("agent-computers", {
	version: 1,
	params: { session: SessionId },
	hostAddress: () => Server(),
	admission: obj({}),
	state: {},
	methods: {
		run: method(obj({ machine: MachineId, command: Command }), obj({ answer: str(), picture: opt(bytes()) })),
	},
});

/** What a computer lets the plugin do, as a person is shown it. */
export const ComputerCheck = obj({
	system: str(),
	osVersion: str(),
	locked: bool(),
	permissions: arr(Permission),
	/** The program its system's settings list for the permissions; empty where there is none. */
	holder: str(),
	/** Why nothing works there now, in the driver's words. */
	problem: opt(str()),
	/** A developer's own driver runs in place of the released one: its file. */
	localDriver: opt(str()),
});

/**
 * What the computers of a place let the plugin do, for a person with Use there: `check` reads the permissions of one,
 * `request` brings up its system's own prompts and settings page for the missing ones.
 */
export const ComputerChecks = computerPlugin.remote("computer-checks", {
	version: 1,
	params: { workspace: WorkspaceId },
	hostAddress: () => Server(),
	admission: obj({}),
	state: {},
	methods: {
		check: method(obj({ machine: MachineId }), ComputerCheck),
		request: method(obj({ machine: MachineId }), ComputerCheck),
	},
});

/** A tab's id, the page's own making. */
export type TabId = Brand<string, "mac-cu-tab">;
export const TabId = str<TabId>({ min: 1, max: 60 });

/** What a tab shows: a computer, and which display of it (0: its main one, else `label` tells it from the others). */
export const ScreenTab = obj({
	tab: TabId,
	machine: MachineId,
	display: int({ min: 0, max: 0xffff_ffff }),
	label: str({ max: 40 }),
});

/** What a tab shows (see `ScreenTab`). */
export type ScreenTab = Static<typeof ScreenTab>;

/** What a computer runs, as far as its screen can be shown: a system with a driver, or `none`. */
export const MachineSystem = oneOf("macos", "windows", "linux", "none");

/**
 * A session's screens, for the people present in it: `tabs` says what each tab shows; `open` names the machines whose
 * pictures someone who may use them has there now.
 *
 * - `computers` answers what each machine the caller may use runs, looked at where that is not known yet; `null` for one
 *   that does not answer now.
 * - `show` says what a tab shows from now on, with Use of the machine.
 * - `attach` answers where a page opens a screen (the screens' socket), signed in for one use: with Use of the machine, or
 *   with Read alone one that is open.
 * - `close` ends a machine's screen for everyone there, with Use.
 */
export const SessionScreens = computerPlugin.remote("session-screens", {
	version: 3,
	params: { session: SessionId },
	hostAddress: () => Server(),
	admission: obj({}),
	state: { tabs: listOf(ScreenTab), open: arr(MachineId) },
	methods: {
		computers: method(obj({}), arr(obj({ machine: MachineId, system: union([MachineSystem, nul()]) }))),
		show: method(ScreenTab),
		attach: method(obj({ machine: MachineId }), obj({ url: str() })),
		close: method(obj({ machine: MachineId })),
	},
});

/** The screens' socket: below it, the session a screen is opened in and its machine. */
export const SCREEN_PATH = computerPlugin.route("screen");

/** The socket's address of `machine`'s screen in `session`: both in the path, so a single-use sign-in is for it alone. */
export function screenPath(session: SessionId, machine: MachineId): string {
	return `${SCREEN_PATH}/${encodeURIComponent(session)}/${encodeURIComponent(machine)}`;
}

/** The close codes after which the page opens no socket again: no longer allowed, no such screen, and closed for everyone. */
export const CLOSE_FORBIDDEN = 4403;
export const CLOSE_GONE = 4404;
export const CLOSE_CLOSED = 4410;

/** Closed because the person's rights could not be followed: the page opens another, which reads them anew. */
export const CLOSE_AGAIN = 4408;

/**
 * What a page asks over the socket, as a request of the driver's protocol (`protocol.ts`): the screen as video it decodes
 * at the size it shows, no more of it, and to control it or only watch.
 */
export const ScreenRequest = union([
	obj({
		do: lit("view"),
		codecs: arr(oneOf("hevc", "h264"), { max: 2 }),
		width: int({ min: 0, max: 65_535 }),
		height: int({ min: 0, max: 65_535 }),
		display: opt(int({ min: 0, max: 0xffff_ffff })),
	}),
	obj({ do: lit("unview") }),
	/**
	 * Answered at once: how a page notices a connection that died without a word. With `clock` the computer is asked what its
	 * clock says (`at`, in microseconds, as pictures say when they were captured), where its driver tells.
	 */
	obj({ do: lit("ping"), clock: opt(bool()) }),
	obj({ do: lit("control"), on: bool() }),
]);

/** What a page asks over the socket (see `ScreenRequest`). */
export type ScreenRequest = Static<typeof ScreenRequest>;

/** A place in the picture as the protocol counts it: 0 to 65535 each way. */
export type Point = { readonly x: number; readonly y: number };

/** `point` as its message's body; nowhere: an empty one. */
export function encodePoint(point: Point | undefined): Uint8Array<ArrayBuffer> {
	if (point === undefined) return new Uint8Array(0);
	const body = new Uint8Array(4);
	const view = new DataView(body.buffer);
	view.setUint16(0, point.x, true);
	view.setUint16(2, point.y, true);
	return body;
}

/** The point message `body` says; none for an empty one. */
export function parsePoint(body: Uint8Array): Point | undefined {
	if (body.length !== 4) return undefined;
	const view = new DataView(body.buffer, body.byteOffset);
	return { x: view.getUint16(0, true), y: view.getUint16(2, true) };
}

/** A display of a computer. */
export type Display = {
	readonly display: number;
	readonly name: string;
	readonly width: number;
	readonly height: number;
	readonly main: boolean;
};
