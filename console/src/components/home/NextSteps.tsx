import { Link } from "react-router-dom";
import { IconArrowRight, IconCheck, SofaCard, SofaProgress } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";

export type HomeStep = {
    id: string;
    title: string;
    meta?: string;
    action?: string;
    to: string;
    done: boolean;
};

export type NextStepsProps = {
    steps: HomeStep[];
};

export function NextSteps({ steps }: NextStepsProps) {
    const { translate } = useI18n();
    const total = steps.length;
    const done = steps.filter((step) => step.done).length;
    const progressText = translate("home.nextStepsProgress", { done, total });
    const firstPending = steps.findIndex((step) => !step.done);

    return (
        <SofaCard padding="none" className="poph-hm-steps">
            <div className="poph-hm-steps__header">
                <h2 className="poph-hm-steps__title">{translate("home.nextStepsTitle")}</h2>
                <div className="poph-hm-steps__progress">
                    <span className="poph-hm-steps__count">{progressText}</span>
                    <SofaProgress
                        className="poph-hm-steps__bar"
                        value={done}
                        max={total}
                        height={4}
                        color="var(--poph-success)"
                        label={progressText}
                    />
                </div>
            </div>
            <div className={`poph-hm-steps__list${total === 5 ? " poph-hm-steps__list--setup" : ""}`}>
                {steps.map((step, index) => {
                    const pending = !step.done;
                    const highlight = pending && index === firstPending;
                    const classNames = [
                        "poph-hm-step",
                        step.done ? "poph-hm-step--done" : "poph-hm-step--pending",
                        highlight ? "poph-hm-step--highlight" : "",
                        index === 0 ? "poph-hm-step--first" : "",
                        index === total - 1 ? "poph-hm-step--last" : "",
                    ]
                        .filter(Boolean)
                        .join(" ");
                    return (
                        <Link key={step.id} className={classNames} to={step.to}>
                            <span className="poph-hm-step__seal">
                                {step.done ? <IconCheck size={12} /> : index + 1}
                            </span>
                            <span className="poph-hm-step__text">
                                <span className="poph-hm-step__title">{step.title}</span>
                                {(step.done || highlight) && step.meta !== undefined && (
                                    <span className="poph-hm-step__meta">{step.meta}</span>
                                )}
                                {(step.done || highlight) && step.action !== undefined && (
                                    <span className="poph-hm-step__action">
                                        {step.action}
                                        <IconArrowRight size={11} />
                                    </span>
                                )}
                            </span>
                        </Link>
                    );
                })}
            </div>
        </SofaCard>
    );
}
