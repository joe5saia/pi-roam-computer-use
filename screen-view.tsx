// A computer's screen: its picture, who has it open, and the one press that takes control. It opens watching. Until a
// machine is chosen it offers those the person may use; a computer that lacks a permission says which, with the button
// that asks for it there.

import { Button, IconButton } from "@earendil-works/elanor-react";
import { bool, oneOf, type Static, type WorkspaceId } from "@earendil-works/pi-roam/v1";
import { type MachineId, Machines } from "@earendil-works/pi-roam/v1/environments";
import {
	KeepIcon,
	KeyboardIcon,
	plugin,
	RowList,
	useHeld,
	useMessages,
	useMessageText,
	usePageSlot,
} from "@earendil-works/pi-roam/v1/web";
import { type ReactNode, useEffect, useEffectEvent, useRef, useState } from "react";
import { ComputerRow } from "./computers-part.tsx";
import type { Point } from "./gestures.ts";
import { useKeyboardUp } from "./keyboard-up.ts";
import { messages } from "./messages.ts";
import { ComputerChecks } from "./own.ts";
import { computerPlugin } from "./plugin.ts";
import styles from "./screen.module.css";
import { Cursors } from "./screen-cursors.tsx";
import { ALT, CMD, CTRL, pressKey, SHIFT } from "./screen-input.ts";
import type { Attach, Run } from "./screen-link.ts";
import { OPENING, type Problem, ScreenSession, type ScreenState } from "./screen-session.ts";
import { ScreenSheet } from "./screen-sheet.tsx";
import { ScreenStage, type StageHandle } from "./screen-stage.tsx";

/** What fingers on the picture do: move the pointer from where it is, or point where they touch. */
const Touching = oneOf("trackpad", "direct");
type Touching = Static<typeof Touching>;

/** That, as the person chose it on this device. */
const Touch = plugin(computerPlugin.name).pageSlot<Touching>("touch", {
	initial: "trackpad",
	stored: { version: 1, schema: Touching },
});

/** Whether the person was told on this device how to drag, and how long it is said, once. */
const HoldTold = plugin(computerPlugin.name).pageSlot<boolean>("hold-told", {
	initial: false,
	stored: { version: 1, schema: bool() },
});
const HINT_MS = 7000;

/** What a person is told of what was left out. */
const DROPPED = {
	holds: "droppedHolds",
	types: "droppedTypes",
	computer: "droppedComputer",
	late: "droppedLate",
	refused: "droppedRefused",
	expired: "droppedExpired",
	long: "droppedLong",
	slow: "droppedSlow",
} as const;

/** `machine`'s screen in a session, for as long as it is mounted. */
export function OpenScreen({
	machine,
	workspace,
	mayUse,
	attach,
	overlap,
	display,
	isFront,
	onClose,
	onClosed,
	onDisplay,
}: {
	readonly machine: MachineId;
	readonly workspace: WorkspaceId;
	/** The person may use the machine: they work the screen; else they see it for as long as someone shows it. */
	readonly mayUse: boolean;
	readonly attach: Attach;
	readonly overlap: Run;
	/** The display to show; its main one where none is given. */
	readonly display: number | undefined;
	/** The person has it before them; one behind another tab keeps its last picture and stops its video. */
	readonly isFront: boolean;
	/** Ends it for everyone in the session. */
	readonly onClose: () => void;
	/** It was ended for everyone, or nobody shows it any more. */
	readonly onClosed: () => void;
	readonly onDisplay: (display: number, label: string) => void;
}) {
	const { t } = useMessages(messages);
	const canvas = useRef<HTMLCanvasElement>(null);
	const field = useRef<HTMLTextAreaElement>(null);
	const session = useRef<ScreenSession>(undefined);
	const [state, setState] = useState<ScreenState>(OPENING);
	const [keys, setKeys] = useState(0);
	const [touch, setTouch] = usePageSlot(Touch);
	/** What it showed last, while another tab was in front. */
	const last = useRef<HTMLCanvasElement>(null);
	const ask = useEffectEvent(attach);
	const closed = useEffectEvent(onClosed);
	const corner = useRef<HTMLDivElement>(null);
	const stage = useRef<StageHandle>(null);
	const isTouch = matchMedia("(pointer: coarse)").matches;
	const isTyping = useKeyboardUp(isTouch);
	/** The left button is held down by the button for it: for a drag without holding still first. */
	const [isHeld, setHeld] = useState(false);
	/** Whether it was down there at the last news: once it came up, by whatever, the button for it is out too. */
	const before = useRef(false);
	const kept = useEffectEvent(() => keepPicture(canvas.current, last.current));
	const first = useEffectEvent(() => display);
	const runOf = useEffectEvent(() => overlap);
	useEffect(() => {
		const shown = () => {
			const box = canvas.current?.closest("[data-screen-stage]")?.getBoundingClientRect();
			const own = canvas.current?.getBoundingClientRect();
			// At least the pane's own size: before the first picture the canvas has none.
			const width = Math.max(box?.width ?? 0, own?.width ?? 0) * devicePixelRatio;
			const height = Math.max(box?.height ?? 0, own?.height ?? 0) * devicePixelRatio;
			return { width: Math.min(Math.round(width), 65_535), height: Math.min(Math.round(height), 65_535) };
		};
		const opened = new ScreenSession(
			canvas.current!,
			{ attach: (ctx) => ask(ctx), runOf: () => runOf() },
			shown,
			(next) => {
				setState(next);
				const was = before.current;
				before.current = next.holds === true;
				if (next.link === "closed") closed();
				if ((!next.controls && !next.taking) || next.dropped !== undefined || (was && next.holds !== true)) {
					setHeld(false);
				}
			},
			() => kept(),
			first(),
			(at, shape) => stage.current?.moved(at, shape),
		);
		session.current = opened;
		opened.start();
		return () => opened.stop();
	}, []);
	useEffect(() => session.current?.setFront(isFront), [isFront]);
	const isShowing = useRef(display);
	useEffect(() => {
		if (isShowing.current === display) return;
		isShowing.current = display;
		// Another display is another picture: it takes another click.
		void session.current?.control(false);
		void session.current?.show(display);
	}, [display]);
	const { controls } = state;
	const [isTold, setTold] = usePageSlot(HoldTold);
	const saysHold = isTouch && mayUse && touch === "trackpad" && controls && !isTold;
	useEffect(() => {
		if (!saysHold) return;
		const timer = setTimeout(() => setTold(true), HINT_MS);
		return () => clearTimeout(timer);
	}, [saysHold, setTold]);
	const input = (record: Uint8Array) => session.current?.input(record);
	const use = () => {
		if (mayUse) session.current?.use();
	};
	const root = useRef<HTMLDivElement>(null);
	const isInUse = controls || state.taking;
	// As a terminal: what is done elsewhere, in Pi or in another window, is not for the computer any more.
	const went = useEffectEvent((to: EventTarget | null) => {
		const isHere = to instanceof Node && root.current?.contains(to) === true;
		if (isInUse && !isHere) void session.current?.control(false);
	});
	useEffect(() => {
		const pressed = (event: PointerEvent) => went(event.target);
		const focused = ({ target }: FocusEvent) => {
			// What holds the picture gets the focus with it: a pane does so at each press.
			if (!(target instanceof Node && target.contains(root.current))) went(target);
		};
		const away = () => went(null);
		document.addEventListener("pointerdown", pressed, { capture: true });
		document.addEventListener("focusin", focused);
		window.addEventListener("blur", away);
		return () => {
			document.removeEventListener("pointerdown", pressed, { capture: true });
			document.removeEventListener("focusin", focused);
			window.removeEventListener("blur", away);
		};
	}, []);
	const control = async (on: boolean) => {
		await session.current?.control(on);
		if (on && !matchMedia("(pointer: coarse)").matches) field.current?.focus({ preventScroll: true });
	};
	return (
		<div className={styles.screen} data-front={isFront} data-screen="" data-screen-link={state.link} ref={root}>
			<div style={{ position: "relative", display: "flex", flex: 1, minHeight: 0 }}>
				<ScreenStage
					handle={stage}
					isHeld={isHeld && isInUse}
					near={(at) => keepClear(corner.current, at)}
					canvas={canvas}
					controls={isInUse}
					mayUse={mayUse}
					use={use}
					field={field}
					held={{ value: keys, clear: () => setKeys(0) }}
					alone={!state.people.some((person) => person.controls)}
					input={input}
					isTrackpad={touch === "trackpad"}
					label={t("screenView")}
					over={
						session.current === undefined ? null : (
							<Cursors
								onPoints={session.current.onPoints}
								people={state.people}
								points={session.current.points}
							/>
						)
					}
					point={(at) => session.current?.point(at)}
					type={(text) => session.current?.type(text)}
					resized={() => session.current?.resized()}
					size={state.size}
					windows={state.system === "windows"}
					caret={state.caret}
				/>
				{state.dropped === undefined ? null : (
					<output className={styles.dropped} data-screen-dropped={state.dropped.why}>
						{t(DROPPED[state.dropped.why], state.dropped.by)}
					</output>
				)}
				<canvas
					className={styles.last}
					data-screen-last=""
					hidden={state.size !== undefined || state.locked || state.problem !== undefined || state.link !== "open"}
					ref={last}
				/>
				{saysHold && state.dropped === undefined ? (
					<output className={`${styles.dropped} ${styles.hint}`} data-screen-hint="">
						{t("holdHint")}
					</output>
				) : null}
				<div className={styles.corner} data-screen-corner="" ref={corner}>
					<ScreenSheet
						isFitted={() => stage.current?.isFitted() === true}
						isTrackpad={touch === "trackpad"}
						mayUse={mayUse}
						onClose={onClose}
						onDisplay={onDisplay}
						onFit={() => stage.current?.fit()}
						onTrackpad={(isOn) => setTouch(isOn ? "trackpad" : "direct")}
						session={session}
						stage={() => root.current?.querySelector<HTMLElement>("[data-screen-stage]") ?? null}
						state={state}
					/>
				</div>
				{isTouch && mayUse && touch === "trackpad" ? (
					<IconButton
						aria-label={t("holdButton")}
						aria-pressed={isHeld && isInUse}
						className={`${styles.float} ${styles.hold}`}
						data-screen-hold=""
						density="default"
						hierarchy={isHeld && isInUse ? "primary" : "secondary"}
						onClick={() => {
							const isDown = !(isHeld && isInUse);
							setHeld(isDown);
							navigator.vibrate?.(15);
							stage.current?.hold(isDown);
						}}
						onPointerDown={(event) => event.preventDefault()}
					>
						<KeepIcon />
					</IconButton>
				) : null}
				{isTouch && mayUse && !isTyping ? (
					<IconButton
						aria-label={t("keyboard")}
						className={`${styles.float} ${styles.keyboard}`}
						data-screen-keyboard=""
						density="default"
						hierarchy="secondary"
						onClick={() => {
							use();
							field.current?.focus({ preventScroll: true });
						}}
					>
						<KeyboardIcon />
					</IconButton>
				) : null}
				<Notice
					again={() => void session.current?.view()}
					controlAgain={async () => {
						// A driver that lacked the permission was replaced: its pictures come anew, then the control.
						await session.current?.view();
						await control(true);
					}}
					machine={machine}
					state={state}
					watch={() => void session.current?.control(false)}
					workspace={workspace}
				/>
			</div>
			{isTyping && mayUse ? (
				<KeyRow
					held={keys}
					input={(record) => {
						use();
						input(record);
					}}
					setHeld={setKeys}
					type={(text) => session.current?.type(text)}
					system={state.system}
				/>
			) : null}
		</div>
	);
}

/** How near the pointer comes to the button in the corner before that goes to the other side, in the page's pixels. */
const CLEAR_PX = 72;

/** Moves `corner` away from a pointer at `at` of the page. */
function keepClear(corner: HTMLElement | null, at: Point): void {
	if (corner === null) return;
	const { left, right, top, bottom } = corner.getBoundingClientRect();
	const [x, y] = [Math.max(left - at.x, 0, at.x - right), Math.max(top - at.y, 0, at.y - bottom)];
	if (Math.hypot(x, y) < CLEAR_PX) corner.dataset.side = corner.dataset.side === "start" ? "end" : "start";
}

/** Copies what `from` shows to `to`, for as long as nothing new comes. */
function keepPicture(from: HTMLCanvasElement | null, to: HTMLCanvasElement | null): void {
	if (from === null || to === null || from.width === 0) return;
	to.width = from.width;
	to.height = from.height;
	to.getContext("2d")?.drawImage(from, 0, 0);
}

/** What stands in the way of the picture, over it. */
function Notice({
	state,
	machine,
	workspace,
	again,
	controlAgain,
	watch,
}: {
	readonly state: ScreenState;
	readonly machine: MachineId;
	readonly workspace: WorkspaceId;
	/** Asks for the pictures again; for control; and leaves it at watching. */
	readonly again: () => void;
	readonly controlAgain: () => void;
	readonly watch: () => void;
}) {
	const { t } = useMessages(messages);
	const text = useMessageText();
	const wordsOf = ({ said, message }: Problem) => (said === undefined ? message : text(said));
	const note = (content: ReactNode) => (
		<div className={styles.note} data-screen-note={(state.problem ?? state.controlProblem)?.code ?? state.link}>
			{content}
		</div>
	);
	switch (state.link) {
		case "connecting":
			return note(t("connecting"));
		case "lost":
			return note(t("reconnecting"));
		case "forbidden":
			return note(t("notAllowed"));
		case "gone":
		case "closed":
			return note(t("gone"));
		case "open":
			break;
	}
	if (state.locked) return note(t("screenLocked"));
	if (state.problem === undefined && state.controlProblem !== undefined) {
		const { code } = state.controlProblem;
		return note(
			<>
				{code === "not_permitted" ? (
					<PermissionNote again={controlAgain} machine={machine} workspace={workspace} />
				) : (
					t("failed", wordsOf(state.controlProblem))
				)}
				<Button onClick={watch}>{t("watchInstead")}</Button>
			</>,
		);
	}
	if (state.problem === undefined) {
		if (state.size !== undefined) return null;
		if (state.tries === 0 && state.trouble === undefined) return note(t("starting"));
		const why = state.trouble === undefined ? t("noPicture") : t("stopped", wordsOf(state.trouble));
		return note(
			<>
				<span data-screen-again={state.tries}>
					{why} {t("tryingAgain")}
				</span>
				<Button onClick={again}>{t("again")}</Button>
			</>,
		);
	}
	switch (state.problem.code) {
		case "no_codecs":
			return note(t("noCodecs"));
		case "locked":
			return note(<LockedNote again={again} />);
		case "not_permitted":
			return note(<PermissionNote again={again} machine={machine} workspace={workspace} />);
		case "stopped_there":
			return note(
				<>
					{t("stoppedThere")}
					<Button onClick={again}>{t("showAgain")}</Button>
				</>,
			);
		default:
			return note(
				<>
					{t("stopped", wordsOf(state.problem))}
					<Button onClick={again}>{t("again")}</Button>
				</>,
			);
	}
}

function LockedNote({ again }: { readonly again: () => void }) {
	const { t } = useMessages(messages);
	return (
		<>
			{t("screenLocked")}
			<Button onClick={again}>{t("again")}</Button>
		</>
	);
}

/** The computer's own row of what it still has to allow; the picture comes once it does. */
function PermissionNote({
	machine,
	workspace,
	again,
}: {
	readonly machine: MachineId;
	readonly workspace: WorkspaceId;
	readonly again: () => void;
}) {
	const { t } = useMessages(messages);
	const checks = useHeld(ComputerChecks, { workspace }, []);
	const machines = useHeld(Machines, { workspace }, ["machines"]);
	if (checks.kind !== "ready" || machines.kind !== "ready") return null;
	const name = machines.held.data.machines.rows.find((row) => row.machine === machine)?.name ?? "";
	return (
		<div>
			<RowList>
				<ComputerRow asks checks={checks.held.plain} machine={machine} name={name} onReady={again} />
			</RowList>
			<Button onClick={again}>{t("again")}</Button>
		</div>
	);
}

/** The keys a phone's keyboard lacks, right above it. */
function KeyRow({
	held,
	input,
	setHeld,
	system,
	type,
}: {
	readonly held: number;
	readonly input: (record: Uint8Array) => void;
	readonly setHeld: (held: number) => void;
	/** The computer's system, once it said so. */
	readonly system: string | undefined;
	readonly type: (text: string) => void;
}) {
	const { t } = useMessages(messages);
	const send = (usage: number) => {
		input(pressKey(usage, true, held));
		input(pressKey(usage, false, held));
		setHeld(0);
	};
	const paste = async () => {
		const text = await navigator.clipboard?.readText().catch(() => "");
		type(text ?? "");
	};
	// A press must not take the focus from the field: the phone's keyboard would go.
	const stay = (event: { preventDefault(): void }) => event.preventDefault();
	const key = (name: string, onClick: () => void, isHeld?: boolean) => (
		<Button
			aria-pressed={isHeld}
			className={styles.key}
			density="compact"
			hierarchy={isHeld === true ? "secondary" : "tertiary"}
			key={name}
			onClick={onClick}
			onPointerDown={stay}
		>
			{name}
		</Button>
	);
	return (
		<div className={styles.keys} data-screen-keys="" role="toolbar">
			{key("esc", () => send(0x29))}
			{key("tab", () => send(0x2b))}
			{(HELD_KEYS[system ?? ""] ?? HELD_KEYS.macos!).map(([name, bit]) =>
				key(name, () => setHeld(held ^ bit), (held & bit) !== 0),
			)}
			{ARROWS.map(([name, usage]) => key(name, () => send(usage)))}
			{key(t("paste"), () => void paste())}
		</div>
	);
}

const ARROWS = [
	["←", 0x50],
	["↑", 0x52],
	["↓", 0x51],
	["→", 0x4f],
] as const;

/** The modifiers, as the computer's own keyboard names them. */
const HELD_KEYS: Readonly<Record<string, readonly (readonly [string, number])[]>> = {
	macos: [
		["⌘", CMD],
		["⌃", CTRL],
		["⌥", ALT],
		["⇧", SHIFT],
	],
	windows: [
		["Ctrl", CTRL],
		["Alt", ALT],
		["⇧", SHIFT],
		["Win", CMD],
	],
	linux: [
		["Super", CMD],
		["Ctrl", CTRL],
		["Alt", ALT],
		["⇧", SHIFT],
	],
};
