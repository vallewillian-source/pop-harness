import {
    SofaCard,
    SofaMenu,
    SofaStatusIndicator,
    SofaSwitch,
    SofaTag,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import {
    GATES,
    GATE_DESCRIPTION,
    gateEffect,
    type IdGate,
    type JevValues,
} from "../../../api/modelJev";
import { useI18n } from "../../../i18n";
import type { TranslationKey } from "../../../i18n/catalog";

const GATE_KEY: Record<IdGate, TranslationKey> = {
    g1: "agentAdvancedTab.gateG1",
    g2: "agentAdvancedTab.gateG2",
    g3: "agentAdvancedTab.gateG3",
    g4: "agentAdvancedTab.gateG4",
    g5: "agentAdvancedTab.gateG5",
    g6: "agentAdvancedTab.gateG6",
    g7: "agentAdvancedTab.gateG7",
    g8: "agentAdvancedTab.gateG8",
};

export type JevCardProps = {
    value: JevValues;
    preservedKeys: string[];
    disabled: boolean;
    onChange: (next: JevValues) => void;
    onOpenJson: () => void;
};

export function JevCard({ value, preservedKeys, disabled, onChange, onOpenJson }: JevCardProps) {
    const { translate } = useI18n();

    function gateTitle(gate: IdGate): string {
        return translate(GATE_KEY[gate]);
    }

    function status(gate: IdGate): { "text": string; tone: SofaStatusTone } {
        const state = value.gates[gate];
        const active = gateEffect(value, gate);
        if (value.jevOff) {
            return { "text": translate("agentAdvancedTab.gateOffBySwitch"), tone: "muted" };
        }
        if (state === "inherit") {
            return {
                "text": translate(
                    active ? "agentAdvancedTab.gateOn" : "agentAdvancedTab.gateOff",
                ),
                tone: active ? "success" : "muted",
            };
        }
        return {
            "text": translate(
                state === "enabled"
                    ? "agentAdvancedTab.gateOnHere"
                    : "agentAdvancedTab.gateOffHere",
            ),
            tone: state === "enabled" ? "success" : "muted",
        };
    }

    function tag(gate: IdGate) {
        const state = value.gates[gate];
        if (state === "enabled") {
            return translate("agentAdvancedTab.gateTagOn");
        }
        if (state === "disabled") {
            return translate("agentAdvancedTab.gateTagOff");
        }
        return translate("agentAdvancedTab.gateTagInherit");
    }

    function changeGate(gate: IdGate, state: JevValues["gates"][IdGate]) {
        onChange({ ...value, gates: { ...value.gates, [gate]: state } });
    }

    return (
        <SofaCard padding="none" className="poph-av__card poph-av__jev">
            <div className="poph-av__card-head">
                <h2 className="poph-av__card-title">
                    {translate("agentAdvancedTab.jevTitle")}
                </h2>
                <SofaSwitch
                    label={translate(
                        value.jevOff ? "agentAdvancedTab.jevOff" : "agentAdvancedTab.jevOn",
                    )}
                    className="poph-av__jev-switch"
                    disabled={disabled}
                    checked={!value.jevOff}
                    onChange={(event) => onChange({ ...value, jevOff: !event.target.checked })}
                />
            </div>
            <div className="poph-av__gates">
                {GATES.map((gate) => {
                    const current = status(gate);
                    return (
                        <SofaMenu
                            key={gate}
                            align="end"
                            label={translate("agentAdvancedTab.gateMenuLabel", {
                                gate: gateTitle(gate),
                            })}
                            items={[
                                {
                                    id: "inherit",
                                    label: translate("agentAdvancedTab.gateOptionInherit"),
                                    onSelect: () => changeGate(gate, "inherit"),
                                },
                                {
                                    id: "enabled",
                                    label: translate("agentAdvancedTab.gateOptionOn"),
                                    onSelect: () => changeGate(gate, "enabled"),
                                },
                                {
                                    id: "disabled",
                                    label: translate("agentAdvancedTab.gateOptionOff"),
                                    onSelect: () => changeGate(gate, "disabled"),
                                },
                            ]}
                            trigger={
                                <button
                                    type="button"
                                    className="poph-av__gate"
                                    disabled={disabled}
                                    title={GATE_DESCRIPTION[gate].explanation}
                                    aria-label={translate("agentAdvancedTab.gateMenuLabel", {
                                        gate: gateTitle(gate),
                                    })}
                                >
                                    <span className="poph-av__gate-label">
                                        {gateTitle(gate)}
                                    </span>
                                    <span className="poph-av__gate-state">
                                        <SofaStatusIndicator tone={current.tone}>
                                            {current.text}
                                        </SofaStatusIndicator>
                                        <SofaTag tier={value.gates[gate] === "inherit" ? "default" : "strong"}>
                                            {tag(gate)}
                                        </SofaTag>
                                    </span>
                                </button>
                            }
                        />
                    );
                })}
            </div>
            <div className="poph-av__jev-foot">
                <span
                    className="poph-av__preserved"
                    title={preservedKeys.join(", ")}
                >
                    {translate("agentAdvancedTab.preservedKeys", {
                        keys: preservedKeys.join(", "),
                    })}
                </span>
                <button type="button" className="poph-av__link" onClick={onOpenJson}>
                    {translate("agentAdvancedTab.jsonLink")}
                </button>
            </div>
        </SofaCard>
    );
}
