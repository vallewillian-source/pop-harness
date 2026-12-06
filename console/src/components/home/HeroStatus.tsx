import {
    IconCheck,
    IconClose,
    SofaButton,
    SofaCard,
    SofaIconButton,
    SofaTag,
} from "@sofacoding/sofa-ui";
import { IconSparkles } from "../shell/icons";

export type HeroTone = "success" | "attention" | "empty";

export type HeroStatusProps = {
    tone: HeroTone;
    title: string;
    body: string;
    tag: string;
    action: string;
    onAction: () => void;
    onDismiss?: () => void;
    dismissLabel?: string;
};

export function HeroStatus({
    tone,
    title,
    body,
    tag,
    action,
    onAction,
    onDismiss,
    dismissLabel,
}: HeroStatusProps) {
    const success = tone === "success";
    return (
        <SofaCard padding="none" className={`poph-hm-hero poph-hm-hero--${tone}`}>
            <div className="poph-hm-hero__body">
                <span className="poph-hm-hero__seal">
                    {success ? <IconCheck size={18} /> : <IconSparkles size={18} />}
                </span>
                <span className="poph-hm-hero__text">
                    <h2 className="poph-hm-hero__title">{title}</h2>
                    <span className="poph-hm-hero__line">{body}</span>
                </span>
            </div>
            <div className="poph-hm-hero__actions">
                <SofaTag tier="strong" className="poph-hm-hero__tag">
                    {tag}
                </SofaTag>
                <SofaButton
                    variant={success ? "secondary" : "primary"}
                    size="sm"
                    className="poph-hm-hero__action"
                    onClick={onAction}
                >
                    {action}
                </SofaButton>
                {success && onDismiss !== undefined && (
                    <SofaIconButton
                        size={28}
                        className="poph-hm-hero__dismiss"
                        label={dismissLabel ?? ""}
                        onClick={onDismiss}
                    >
                        <IconClose size={15} aria-hidden="true" />
                    </SofaIconButton>
                )}
            </div>
        </SofaCard>
    );
}
