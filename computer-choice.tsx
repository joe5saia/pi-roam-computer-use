// Which computer a new tab shows: those the person may use whose screen can be shown, as rows to press. What a computer runs is
// known from the last time, or looked at now; one that is off is there, greyed, once it is known to be one.

import type { MachineId } from "@earendil-works/pi-roam/v1/environments";
import {
	ChoiceRow,
	ComputerIcon,
	ErrorLine,
	RowHeading,
	RowList,
	RowNote,
	useMessages,
} from "@earendil-works/pi-roam/v1/web";
import { messages } from "./messages.ts";
import styles from "./screen.module.css";

/** A computer to choose. */
export type Computer = {
	readonly machine: MachineId;
	readonly name: string;
	readonly system: "macos" | "windows" | "linux";
	readonly isOffline: boolean;
	/** Someone shows it in this session already. */
	readonly isOpen: boolean;
	/** One of this page's tabs shows it: it is there already. */
	readonly isOpenHere: boolean;
};

const SYSTEMS = { macos: "macOS", windows: "Windows", linux: "Linux" } as const;

/** `computers` to choose from; `undefined`: not known yet. */
export function ComputerChoice({
	computers,
	error,
	onPick,
}: {
	readonly computers: readonly Computer[] | undefined;
	readonly error: string | undefined;
	readonly onPick: (machine: MachineId) => void;
}) {
	const { t } = useMessages(messages);
	if (computers === undefined) {
		return error === undefined ? <RowNote>{t("choosing")}</RowNote> : <ErrorLine text={error} />;
	}
	return (
		<div className={styles.choice} data-screen-choice="">
			{computers.length === 0 ? <RowNote>{t("noScreens")}</RowNote> : <RowHeading>{t("chooseTitle")}</RowHeading>}
			{computers.length > 0 && computers.every(({ isOpenHere }) => isOpenHere) ? (
				<RowNote>{t("allOpen")}</RowNote>
			) : null}
			<RowList>
				{computers.map(({ machine, name, system, isOffline, isOpen, isOpenHere }) => (
					<ChoiceRow
						Icon={ComputerIcon}
						data={{ "data-screen-machine": machine }}
						description={[
							SYSTEMS[system],
							isOffline ? t("offline") : isOpenHere ? t("openTab") : isOpen ? t("openHere") : "",
						]
							.filter((word) => word !== "")
							.join(" · ")}
						disabled={isOffline || isOpenHere}
						key={machine}
						name={name}
						onChoose={() => onPick(machine)}
					/>
				))}
			</RowList>
			<ErrorLine text={error} />
		</div>
	);
}
