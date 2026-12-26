// What the computers of a place let the plugin do, below the tools' switches: one row per machine the reader may use.
// Nothing is asked of a machine until the reader checks it: opening Settings wakes none. While a permission is missing
// the row asks again every few seconds, so it changes by itself once someone granted it there.

import { Button } from "@earendil-works/elanor-react";
import type { Static, WorkspaceId } from "@earendil-works/pi-roam/v1";
import { type MachineId, Machines } from "@earendil-works/pi-roam/v1/environments";
import {
	ErrorLine,
	type PlainAccess,
	RowHeading,
	RowList,
	RowNote,
	useAction,
	useHeld,
	useMessages,
	ValueRow,
} from "@earendil-works/pi-roam/v1/web";
import { useEffect, useEffectEvent, useState } from "react";
import { messages } from "./messages.ts";
import { type ComputerCheck, ComputerChecks } from "./own.ts";

/** The part: a heading, a note and a row per machine. */
export function ComputersPart({ workspace }: { readonly workspace: WorkspaceId }) {
	const { t } = useMessages(messages);
	const machines = useHeld(Machines, { workspace }, ["machines"]);
	const checks = useHeld(ComputerChecks, { workspace }, []);
	if (machines.kind !== "ready" || checks.kind !== "ready") return null;
	const usable = machines.held.data.machines.rows.filter(({ access }) => access === "use");
	return (
		<div data-computers="">
			<RowHeading>{t("computers")}</RowHeading>
			<RowNote>{usable.length === 0 ? t("noComputers") : t("computersNote")}</RowNote>
			<RowList>
				{usable.map(({ machine, name }) => (
					<ComputerRow checks={checks.held.plain} key={machine} machine={machine} name={name} />
				))}
			</RowList>
		</div>
	);
}

/** The systems' names as people know them. */
const SYSTEMS: Readonly<Record<string, string>> = { macos: "macOS", windows: "Windows", linux: "Linux" };

/** How often a row with a missing permission asks again. */
const AGAIN_MS = 3000;

/** A computer's row: what is missing on it once checked, and the button that asks for it there. */
export function ComputerRow({
	checks,
	machine,
	name,
	asks = false,
	onReady,
}: {
	readonly checks: PlainAccess<typeof ComputerChecks>;
	readonly machine: MachineId;
	readonly name: string;
	/** It is known that something is missing: asks what at once. */
	readonly asks?: boolean;
	/** Called once nothing is missing any more. */
	readonly onReady?: () => void;
}) {
	const { t } = useMessages(messages);
	const { overlap } = useAction(checks);
	const [found, setFound] = useState<Static<typeof ComputerCheck>>();
	const [error, setError] = useState<string>();
	const [busy, setBusy] = useState(false);
	const missing = found?.permissions.filter(({ granted }) => !granted) ?? [];
	const ask = async (what: "check" | "request") => {
		const answer = await overlap((ctx) => checks[what]({ machine }, ctx));
		setError(answer.kind === "failed" ? answer.error : undefined);
		if (answer.kind === "failed") return;
		setFound(answer.value);
		if (answer.value.permissions.every(({ granted }) => granted)) onReady?.();
	};
	const pressed = async (what: "check" | "request") => {
		setBusy(true);
		await ask(what);
		setBusy(false);
	};
	const again = useEffectEvent(() => ask("check"));
	useEffect(() => {
		if (asks) void again();
	}, [asks]);
	const waits = missing.length > 0 && error === undefined;
	useEffect(() => {
		if (!waits) return;
		const timer = setInterval(() => {
			if (!document.hidden) void again();
		}, AGAIN_MS);
		return () => clearInterval(timer);
	}, [waits]);
	const system = found === undefined ? "" : `${SYSTEMS[found.system] ?? found.system} ${found.osVersion}`;
	return (
		<>
			<ValueRow
				control={
					<Button disabled={busy} onClick={() => void pressed(missing.length > 0 ? "request" : "check")}>
						{busy ? t("checking") : missing.length > 0 ? t("grant") : t("check")}
					</Button>
				}
				data={{ "data-computer": machine }}
				label={name}
				// Beside a control a row has no room for a value: it stands below the name.
				description={
					found === undefined
						? undefined
						: missing.length === 0
							? found.problem === undefined
								? t("ready", system)
								: system
							: t("missing", missing.map((permission) => permission.name).join(", "))
				}
			/>
			{missing.length > 0 && found !== undefined ? <RowNote>{t("grantNote", found.holder)}</RowNote> : null}
			{found?.problem !== undefined ? (
				<RowNote>{found.problem}</RowNote>
			) : found?.locked === true ? (
				<RowNote>{t("locked")}</RowNote>
			) : null}
			{found?.system === "windows" ? <RowNote>{t("windowsLimits")}</RowNote> : null}
			{found?.localDriver === undefined ? null : <RowNote>{t("localDriver", found.localDriver)}</RowNote>}
			{error === undefined ? null : <ErrorLine text={error} />}
		</>
	);
}
