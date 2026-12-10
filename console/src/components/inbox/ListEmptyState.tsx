import { useId, type ReactNode } from "react";
import { IconChevronRight, SofaButton } from "@sofacoding/sofa-ui";
import { MiniButton } from "../../ui/MiniButton";
import { InfoPopover } from "./InfoPopover";
import "../../styles/list-empty.css";

export type ListEmptyTone = "welcome" | "result" | "page";

export type ListEmptyAction = {
    label: string;
    onClick: () => void;
};

export type ListEmptyHint = {
    term: string;
    description: string;
};

export type ListEmptyOption = {
    id: string;
    icon: ReactNode;
    name: string;
    description: string;
    onSelect?: () => void;
};

export type ListEmptyStep = {
    id: string;
    title: string;
    description?: string;
};

export type ListEmptyStateProps = {
    tone: ListEmptyTone;
    icon: ReactNode;
    title: string;
    description: string;
    action?: ListEmptyAction;
    secondaryAction?: ListEmptyAction;
    actions?: ReactNode;
    note?: string;
    hintsTitle?: string;
    hintsLabel?: string;
    hints?: readonly ListEmptyHint[];
    optionsTitle?: string;
    options?: readonly ListEmptyOption[];
    stepsTitle?: string;
    steps?: readonly ListEmptyStep[];
};

function ListEmptyOptions({
    title,
    options,
}: {
    title: string;
    options: readonly ListEmptyOption[];
}) {
    const titleId = useId();
    return (
        <div className="poph-list-empty__section">
            <h3 className="poph-list-empty__section-title" id={titleId}>
                {title}
            </h3>
            <ul className="poph-list-empty__options" aria-labelledby={titleId}>
                {options.map((option) => (
                    <li className="poph-list-empty__option-item" key={option.id}>
                        {option.onSelect !== undefined ? (
                            <button
                                type="button"
                                className="poph-list-empty__option"
                                onClick={option.onSelect}
                            >
                                <ListEmptyOptionBody option={option} />
                                <IconChevronRight
                                    className="poph-list-empty__option-chevron"
                                    size={16}
                                    strokeWidth={1.5}
                                    aria-hidden="true"
                                />
                            </button>
                        ) : (
                            <div className="poph-list-empty__option poph-list-empty__option--static">
                                <ListEmptyOptionBody option={option} />
                            </div>
                        )}
                    </li>
                ))}
            </ul>
        </div>
    );
}

function ListEmptyOptionBody({ option }: { option: ListEmptyOption }) {
    return (
        <>
            <span className="poph-list-empty__option-icon" aria-hidden="true">
                {option.icon}
            </span>
            <span className="poph-list-empty__option-text">
                <span className="poph-list-empty__option-name">{option.name}</span>
                <span className="poph-list-empty__option-description">{option.description}</span>
            </span>
        </>
    );
}

function ListEmptySteps({
    title,
    steps,
}: {
    title: string;
    steps: readonly ListEmptyStep[];
}) {
    const titleId = useId();
    return (
        <div className="poph-list-empty__section">
            <h3 className="poph-list-empty__section-title" id={titleId}>
                {title}
            </h3>
            <ol className="poph-list-empty__steps" aria-labelledby={titleId}>
                {steps.map((step, index) => (
                    <li className="poph-list-empty__step" key={step.id}>
                        <span className="poph-list-empty__step-number" aria-hidden="true">
                            {index + 1}
                        </span>
                        <span className="poph-list-empty__step-text">
                            <span className="poph-list-empty__step-title">{step.title}</span>
                            {step.description !== undefined && (
                                <span className="poph-list-empty__step-description">
                                    {step.description}
                                </span>
                            )}
                        </span>
                    </li>
                ))}
            </ol>
        </div>
    );
}

function ActionButton({
    mini,
    variant,
    onClick,
    children,
}: {
    mini: boolean;
    variant: "primary" | "secondary" | "subtle";
    onClick: () => void;
    children: ReactNode;
}) {
    return mini ? (
        <MiniButton variant={variant} onClick={onClick}>
            {children}
        </MiniButton>
    ) : (
        <SofaButton variant={variant} size="md" onClick={onClick}>
            {children}
        </SofaButton>
    );
}

export function ListEmptyState({
    tone,
    icon,
    title,
    description,
    action,
    secondaryAction,
    actions,
    note,
    hintsTitle,
    hintsLabel,
    hints,
    optionsTitle,
    options,
    stepsTitle,
    steps,
}: ListEmptyStateProps) {
    const titleId = useId();
    const prominent = tone !== "result";
    const mini = tone !== "page";
    const hasActions =
        action !== undefined || secondaryAction !== undefined || actions !== undefined;
    const hasHints = hints !== undefined && hints.length > 0 && hintsLabel !== undefined;
    const hasOptions =
        optionsTitle !== undefined && options !== undefined && options.length > 0;
    const hasSteps = stepsTitle !== undefined && steps !== undefined && steps.length > 0;
    return (
        <section
            className={`poph-list-empty poph-list-empty--${tone}`}
            aria-labelledby={titleId}
            data-tone={tone}
        >
            <div className="poph-list-empty__content">
                <span className="poph-list-empty__icon" aria-hidden="true">
                    {icon}
                </span>
                <div className="poph-list-empty__message" role="status" aria-live="polite">
                    <h2 className="poph-list-empty__title" id={titleId}>
                        {title}
                    </h2>
                    <p className="poph-list-empty__description">
                        {description}
                        {hasHints && (
                            <InfoPopover label={hintsLabel} title={hintsTitle} items={hints} />
                        )}
                    </p>
                    {note !== undefined && <p className="poph-list-empty__note">{note}</p>}
                </div>
                {hasActions && (
                    <div className="poph-list-empty__actions">
                        {action !== undefined && (
                            <ActionButton
                                mini={mini}
                                variant={prominent ? "primary" : "secondary"}
                                onClick={action.onClick}
                            >
                                {action.label}
                            </ActionButton>
                        )}
                        {secondaryAction !== undefined && (
                            <ActionButton
                                mini={mini}
                                variant="subtle"
                                onClick={secondaryAction.onClick}
                            >
                                {secondaryAction.label}
                            </ActionButton>
                        )}
                        {actions}
                    </div>
                )}
                {hasOptions && <ListEmptyOptions title={optionsTitle} options={options} />}
                {hasSteps && <ListEmptySteps title={stepsTitle} steps={steps} />}
            </div>
        </section>
    );
}
