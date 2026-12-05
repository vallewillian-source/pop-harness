import { IconChevronRight, SofaAvatar } from "@sofacoding/sofa-ui";
import type { AssistantResource } from "../../api/assistant";

export function AssistantResourceCard({ resource }: { resource: AssistantResource }) {
    return (
        <button type="button" className="poph-assistant__resource">
            <SofaAvatar name={resource.title} size={32} className="poph-assistant__resource-avatar" />
            <span className="poph-assistant__resource-text">
                <span className="poph-assistant__resource-title">{resource.title}</span>
                {resource.subtitle !== undefined && resource.subtitle !== "" && (
                    <span className="poph-assistant__resource-subtitle">{resource.subtitle}</span>
                )}
            </span>
            {resource.meta !== undefined && resource.meta !== "" && (
                <span
                    className={
                        resource.urgent === true
                            ? "poph-assistant__resource-meta poph-assistant__resource-meta--urgent"
                            : "poph-assistant__resource-meta"
                    }
                >
                    {resource.meta}
                </span>
            )}
            <IconChevronRight size={14} aria-hidden="true" className="poph-assistant__resource-chevron" />
        </button>
    );
}
