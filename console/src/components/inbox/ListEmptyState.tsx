import { useId, type ReactNode } from "react";
import { SofaButton } from "@sofacoding/sofa-ui";
import "../../styles/list-empty.css";

export type ListEmptyTone = "welcome" | "result";

export type ListEmptyAction = {
    label: string;
    onClick: () => void;
};

export type ListEmptyHint = {
    term: string;
    description: string;
};

export type ListEmptyStateProps = {
    tone: ListEmptyTone;
    icon: ReactNode;
    title: string;
    description: string;
    action?: ListEmptyAction;
    secondaryAction?: ListEmptyAction;
    hintsTitle?: string;
    hints?: readonly ListEmptyHint[];
};

export function ListEmptyState({
    tone,
    icon,
    title,
    description,
    action,
    secondaryAction,
    hintsTitle,
    hints,
}: ListEmptyStateProps) {
    const titleId = useId();
    const hintsId = useId();
    const welcome = tone === "welcome";
    const hasActions = action !== undefined || secondaryAction !== undefined;
    const hasHints = hints !== undefined && hints.length > 0;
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
                    <p className="poph-list-empty__description">{description}</p>
                </div>
                {hasActions && (
                    <div className="poph-list-empty__actions">
                        {action !== undefined && (
                            <SofaButton
                                variant={welcome ? "primary" : "secondary"}
                                size="md"
                                onClick={action.onClick}
                            >
                                {action.label}
                            </SofaButton>
                        )}
                        {secondaryAction !== undefined && (
                            <SofaButton
                                variant="subtle"
                                size="md"
                                onClick={secondaryAction.onClick}
                            >
                                {secondaryAction.label}
                            </SofaButton>
                        )}
                    </div>
                )}
                {hasHints && (
                    <div className="poph-list-empty__hints">
                        {hintsTitle !== undefined && (
                            <p className="poph-list-empty__hints-title" id={hintsId}>
                                {hintsTitle}
                            </p>
                        )}
                        <dl
                            className="poph-list-empty__hint-list"
                            aria-labelledby={hintsTitle !== undefined ? hintsId : undefined}
                        >
                            {hints.map((hint) => (
                                <div className="poph-list-empty__hint" key={hint.term}>
                                    <dt className="poph-list-empty__hint-term">{hint.term}</dt>
                                    <dd className="poph-list-empty__hint-description">
                                        {hint.description}
                                    </dd>
                                </div>
                            ))}
                        </dl>
                    </div>
                )}
            </div>
        </section>
    );
}
