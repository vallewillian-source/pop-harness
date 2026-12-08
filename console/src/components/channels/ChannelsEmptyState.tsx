import { IconLink, IconPhone } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import {
    ListEmptyState,
    type ListEmptyOption,
    type ListEmptyStep,
} from "../inbox/ListEmptyState";
import { IconChat, IconGlobe } from "../shell/icons";

export type ChannelsEmptyStateProps = {
    hasAssistant: boolean;
    canWrite: boolean;
    onConnect: () => void;
    onCreateAssistant: () => void;
    onElement: () => void;
};

export function ChannelsEmptyState({
    hasAssistant,
    canWrite,
    onConnect,
    onCreateAssistant,
    onElement,
}: ChannelsEmptyStateProps) {
    const { translate: t } = useI18n();
    const interactive = hasAssistant && canWrite;

    const options: ListEmptyOption[] = [
        {
            id: "whatsapp",
            icon: <IconPhone size={20} strokeWidth={1.5} />,
            name: t("channels.emptyOptionWhatsappName"),
            description: t("channels.emptyOptionWhatsappBody"),
            onSelect: interactive ? onConnect : undefined,
        },
        {
            id: "site",
            icon: <IconChat size={20} strokeWidth={1.5} />,
            name: t("channels.emptyOptionSiteName"),
            description: t("channels.emptyOptionSiteBody"),
        },
        {
            id: "element",
            icon: <IconLink size={20} strokeWidth={1.5} />,
            name: t("channels.emptyOptionElementName"),
            description: t("channels.emptyOptionElementBody"),
            onSelect: interactive ? onElement : undefined,
        },
    ];

    const connectStep: ListEmptyStep = {
        id: "connect",
        title: t("channels.emptyStepConnectTitle"),
        description: t("channels.emptyStepConnectBody"),
    };
    const testStep: ListEmptyStep = {
        id: "test",
        title: t("channels.emptyStepTestTitle"),
        description: t("channels.emptyStepTestBody"),
    };
    const steps: ListEmptyStep[] = hasAssistant
        ? [
              {
                  id: "choose",
                  title: t("channels.emptyStepChooseTitle"),
                  description: t("channels.emptyStepChooseBody"),
              },
              connectStep,
              testStep,
          ]
        : [
              {
                  id: "create",
                  title: t("channels.emptyStepCreateTitle"),
                  description: t("channels.emptyStepCreateBody"),
              },
              connectStep,
              testStep,
          ];

    const icon = <IconGlobe size={28} strokeWidth={1.5} />;

    if (hasAssistant) {
        return (
            <ListEmptyState
                tone="page"
                icon={icon}
                title={t("channels.emptyConnectTitle")}
                description={t("channels.emptyConnectDescription")}
                action={
                    canWrite
                        ? { label: t("channels.emptyConnectAction"), onClick: onConnect }
                        : undefined
                }
                note={canWrite ? undefined : t("channels.emptyConnectReadOnly")}
                optionsTitle={t("channels.emptyOptionsTitle")}
                options={options}
                stepsTitle={t("channels.emptyStepsTitle")}
                steps={steps}
            />
        );
    }

    return (
        <ListEmptyState
            tone="page"
            icon={icon}
            title={t("channels.emptyNoAssistantTitle")}
            description={t("channels.emptyNoAssistantDescription")}
            action={
                canWrite
                    ? {
                          label: t("channels.emptyNoAssistantAction"),
                          onClick: onCreateAssistant,
                      }
                    : undefined
            }
            note={canWrite ? undefined : t("channels.emptyNoAssistantReadOnly")}
            optionsTitle={t("channels.emptyPreviewTitle")}
            options={options}
            stepsTitle={t("channels.emptyStepsTitle")}
            steps={steps}
        />
    );
}
