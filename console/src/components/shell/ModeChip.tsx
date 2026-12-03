import { IconSliders } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { useConsoleMode } from "./mode";

export function ModeChip() {
    const { translate } = useI18n();
    const { advanced, toggleMode } = useConsoleMode();
    const label = advanced ? translate("shell.modeAdvanced") : translate("shell.modeEssential");
    const title = advanced ? translate("shell.modeToEssential") : translate("shell.modeToAdvanced");

    return (
        <button
            type="button"
            className="poph-mode-chip"
            aria-pressed={advanced}
            title={title}
            onClick={toggleMode}
        >
            <IconSliders size={13} />
            <span className="poph-mode-chip__label">{label}</span>
        </button>
    );
}
