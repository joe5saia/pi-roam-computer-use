// A remote desktop beside a session, a tab of the session's own area each: "+" opens a new one, which shows the only computer
// there is or asks which; two can stand side by side. Who may use a computer in the session opens and works it, by the
// terminals' rule; who may only read sees one that someone else has before them there.

import { Button } from "@earendil-works/elanor-react";
import { checkValue, idOf, type SessionId } from "@earendil-works/pi-roam/v1";
import { type MachineId, Machines } from "@earendil-works/pi-roam/v1/environments";
import { AgentKind } from "@earendil-works/pi-roam/v1/sessions";
import {
	ErrorLine,
	NotAvailable,
	type RouteShape,
	RowNote,
	useAction,
	useHeld,
	useMessages,
	useThing,
	useThings,
} from "@earendil-works/pi-roam/v1/web";
import { usePaneShown } from "@earendil-works/pi-roam/v1/web/layout";
import type { SidePartProps, SideTabNameProps } from "@earendil-works/pi-roam/v1/web/transcript";
import { Fragment, type ReactNode, useEffect, useEffectEvent, useState } from "react";
import { type Computer, ComputerChoice } from "./computer-choice.tsx";
import { noteTab, tabShowing } from "./desktop-tab.ts";
import { messages } from "./messages.ts";
import { type ScreenTab, SessionScreens, TabId } from "./own.ts";
import { OpenScreen } from "./screen-view.tsx";
import { rememberTab } from "./tab-names.ts";

/** A tab opened without an id of its own, by an address of before. */
const FIRST = "first" as TabId;

/** The tab's piece of the address: its id. Opened from "+" it is a new one, so each press opens another tab. */
export const screenRoute: RouteShape<TabId | undefined> = {
	parse: ([tab, ...rest]) => {
		if (tab === undefined) return { value: FIRST, inner: [] };
		// A segment of the address: checked before it is taken as an id.
		if (rest.length > 0 || checkValue(TabId, tab) !== undefined) return undefined;
		return { value: tab as TabId, inner: [] };
	},
	format: (tab) => [tab ?? crypto.randomUUID()],
};

/** How soon a screen that others show is looked for again after it was closed. */
const AGAIN_MS = 1000;

const TABS = ["tabs", "open"] as const;
const NAMES = ["tabs"] as const;

/** The tab's name: its computer's, and which display where it is not the main one. */
export function ScreenTabName({ session, value, onName }: SideTabNameProps<TabId | undefined>) {
	const machines = useHeld(Machines, { workspace: session as never }, ["machines"]);
	const screens = useHeld(SessionScreens, { session }, NAMES);
	const tab = screens.kind === "ready" ? screens.held.data.tabs.rows.find((row) => row.tab === value) : undefined;
	const machine =
		machines.kind === "ready"
			? machines.held.data.machines.rows.find((row) => row.machine === tab?.machine)
			: undefined;
	const name =
		tab === undefined || machine === undefined
			? undefined
			: [machine.name, tab.label].filter((word) => word !== "").join(" · ");
	const say = useEffectEvent((now: string | undefined) => {
		onName(now);
		if (now !== undefined && value !== undefined) rememberTab(value, now);
	});
	useEffect(() => say(name), [name]);
	return null;
}

/** The tab; started over when what it needs could not be had and the person asks for it again. */
export function SessionScreen({ session, route }: SidePartProps<TabId | undefined>) {
	const [turn, setTurn] = useState(0);
	return <Pane again={() => setTurn(turn + 1)} key={turn} session={session} tab={route.value ?? FIRST} />;
}

function Pane({
	session,
	tab,
	again,
}: {
	readonly session: SessionId;
	readonly tab: TabId;
	readonly again: () => void;
}) {
	const { t } = useMessages(messages);
	const machines = useHeld(Machines, { workspace: session as never }, ["machines"]);
	const screens = useHeld(SessionScreens, { session }, TABS);
	const { run, overlap, error } = useAction(screens.kind === "ready" ? screens.held : undefined);
	const isFront = usePaneShown();
	const shown =
		screens.kind === "ready" ? screens.held.data.tabs.rows.find((row) => row.tab === tab)?.machine : undefined;
	useEffect(() => (shown === undefined ? undefined : noteTab(tab, session, shown)), [tab, session, shown]);
	/** Closed for everyone: it is not there again by itself for who may use it. */
	const [isClosed, setClosed] = useState(false);
	if (screens.kind === "unavailable" || machines.kind === "unavailable") return <NotAvailable />;
	const failed = [screens, machines].find((hold) => hold.kind === "failed");
	if (failed !== undefined) {
		return (
			<div data-screen-failed="">
				<ErrorLine text={failed.error} />
				<Button onClick={again}>{t("again")}</Button>
			</div>
		);
	}
	if (screens.kind !== "ready" || machines.kind !== "ready") return <RowNote>{t("connecting")}</RowNote>;
	const { plain } = screens.held;
	const { tabs, open } = screens.held.data;
	const { rows } = machines.held.data.machines;
	const shows = tabs.rows.find((row) => row.tab === tab);
	const access = rows.find((row) => row.machine === shows?.machine)?.access ?? "none";
	const show = (desktop: Omit<ScreenTab, "tab">) => {
		setClosed(false);
		void run((ctx) => plain.show({ ...desktop, tab }, ctx));
	};
	if (shows === undefined || access === "none" || isClosed) {
		return (
			<NewTab
				error={error}
				isLeft={isClosed || shows !== undefined}
				look={() => overlap((ctx) => plain.computers({}, ctx))}
				onPick={(machine) => show({ machine, display: 0, label: "" })}
				isOpenHere={(machine) => tabShowing(machine, session, tab) !== undefined}
				open={open}
				rows={rows}
				session={session}
			/>
		);
	}
	const { machine, display } = shows;
	const mayUse = access === "use";
	if (!mayUse && !open.includes(machine)) return <RowNote>{t("notOpen")}</RowNote>;
	return (
		<Again key={`${machine} ${access}`}>
			{(closed) => (
				<OpenScreen
					attach={(ctx) => plain.attach({ machine }, ctx)}
					display={display === 0 ? undefined : display}
					isFront={isFront}
					machine={machine}
					mayUse={mayUse}
					onClose={() => void run((ctx) => plain.close({ machine }, ctx))}
					onClosed={() => (mayUse ? setClosed(true) : closed())}
					onDisplay={(one, label) => show({ machine, display: one, label })}
					overlap={overlap}
					workspace={session as never}
				/>
			)}
		</Again>
	);
}

/** Starts what it shows over a moment after that was closed: someone else may show it again. */
function Again({ children }: { readonly children: (closed: () => void) => ReactNode }) {
	const [turn, setTurn] = useState(0);
	return (
		<Fragment key={turn}>{children(() => void setTimeout(() => setTurn((before) => before + 1), AGAIN_MS))}</Fragment>
	);
}

type Looked = readonly {
	readonly machine: MachineId;
	readonly system: "macos" | "windows" | "linux" | "none" | null;
}[];

/** A tab that shows nothing yet: the only computer that can be shown, at once, else the choice. */
function NewTab({
	session,
	rows,
	open,
	look,
	onPick,
	isLeft,
	isOpenHere,
	error,
}: {
	readonly session: SessionId;
	/** Another tab of this page shows it. */
	readonly isOpenHere: (machine: MachineId) => boolean;
	readonly rows: readonly { readonly machine: MachineId; readonly name: string; readonly status: string }[];
	readonly open: readonly MachineId[];
	readonly look: () => Promise<{ readonly kind: string; readonly value?: Looked }>;
	readonly onPick: (machine: MachineId) => void;
	readonly isLeft: boolean;
	readonly error: string | undefined;
}) {
	const own = useSessionMachine(session);
	const [found, setFound] = useState<Looked>();
	const ask = useEffectEvent(async () => {
		const looked = await look();
		if (looked.value !== undefined) setFound(looked.value);
	});
	useEffect(() => void ask(), []);
	const computers = found?.flatMap(({ machine, system }): Computer[] => {
		const row = rows.find((one) => one.machine === machine);
		if (row === undefined || system === null || system === "none") return [];
		const isOffline = row.status === "unavailable";
		return [
			{
				machine,
				name: row.name,
				system,
				isOffline,
				isOpen: open.includes(machine),
				isOpenHere: isOpenHere(machine),
			},
		];
	});
	// The one the session works on first.
	computers?.sort((a, b) => Number(b.machine === own) - Number(a.machine === own));
	const only =
		computers?.length === 1 && !computers[0]!.isOffline && !isLeft && !isOpenHere(computers[0]!.machine)
			? computers[0]!.machine
			: undefined;
	const pickOnly = useEffectEvent(() => {
		if (only !== undefined) onPick(only);
	});
	// biome-ignore lint/correctness/useExhaustiveDependencies: looked at once it is known that there is only one.
	useEffect(() => pickOnly(), [only]);
	return <ComputerChoice computers={only === undefined ? computers : undefined} error={error} onPick={onPick} />;
}

/** What is read of the session's agent. */
const LOCATION = ["location"] as const;

/** The machine session `session` works on, once it is known. */
function useSessionMachine(session: SessionId): MachineId | undefined {
	const agents = useThings(session, { kind: AgentKind });
	// Rows come nearest last: the session's own is linked right there.
	const nearest = agents.kind === "ready" ? agents.rows.at(-1) : undefined;
	const own = nearest?.from === null ? idOf(AgentKind, nearest) : undefined;
	const agent = useThing(AgentKind, session, own, LOCATION);
	return agent.kind === "ready" ? agent.held.data.location?.machine : undefined;
}
