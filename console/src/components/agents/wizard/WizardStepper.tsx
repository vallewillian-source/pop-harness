import { IconCheck } from "@sofacoding/sofa-ui";
import type { WizardStep } from "./wizardTypes";

export type StepperEntry = {
    step: WizardStep;
    label: string;
};

export type WizardStepperProps = {
    entries: readonly StepperEntry[];
    current: WizardStep;
    label: string;
    onSelect: (step: WizardStep) => void;
};

export function WizardStepper({ entries, current, label, onSelect }: WizardStepperProps) {
    return (
        <ol className="poph-wz-stepper" aria-label={label}>
            {entries.map((entry) => {
                const state =
                    entry.step < current
                        ? "done"
                        : entry.step === current
                          ? "current"
                          : "pending";
                const body = (
                    <>
                        <span className="poph-wz-stepper__badge" aria-hidden="true">
                            {state === "done" ? <IconCheck size={12} /> : entry.step}
                        </span>
                        <span className="poph-wz-stepper__label">{entry.label}</span>
                    </>
                );
                return (
                    <li
                        key={entry.step}
                        className={`poph-wz-stepper__item poph-wz-stepper__item--${state}`}
                    >
                        {state === "done" ? (
                            <button
                                type="button"
                                className="poph-wz-stepper__button poph-wz-stepper__button--link"
                                onClick={() => onSelect(entry.step)}
                            >
                                {body}
                            </button>
                        ) : (
                            <span
                                className="poph-wz-stepper__button"
                                aria-current={state === "current" ? "step" : undefined}
                            >
                                {body}
                            </span>
                        )}
                    </li>
                );
            })}
        </ol>
    );
}
