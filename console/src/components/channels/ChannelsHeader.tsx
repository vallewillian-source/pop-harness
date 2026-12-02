import {
    IconChevronDown,
    IconLink,
    IconPhone,
    IconPlus,
    SofaButton,
    SofaCountChip,
    SofaMenu,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { IconGlobe } from "../shell/icons";

export type ChannelsHeaderProps = {
    orgName: string;
    total: number;
    advanced: boolean;
    onConnectWhatsapp: () => void;
    onOpenSite: () => void;
    onOpenElement: () => void;
    onOpenElementAdvanced: () => void;
};

export function ChannelsHeader({
    orgName,
    total,
    advanced,
    onConnectWhatsapp,
    onOpenSite,
    onOpenElement,
    onOpenElementAdvanced,
}: ChannelsHeaderProps) {
    const { translate: t } = useI18n();

    const connect = (
        <SofaMenu
            label={t("channels.connectMenu")}
            align="end"
            items={[
                {
                    id: "whatsapp",
                    label: t("channels.connectWhatsapp"),
                    icon: <IconPhone size={15} aria-hidden="true" />,
                    onSelect: onConnectWhatsapp,
                },
                {
                    id: "site",
                    label: t("channels.connectSite"),
                    icon: <IconGlobe size={15} aria-hidden="true" />,
                    onSelect: onOpenSite,
                },
                {
                    id: "element",
                    label: t("channels.connectElementChannel"),
                    icon: <IconLink size={15} aria-hidden="true" />,
                    onSelect: onOpenElement,
                },
            ]}
            trigger={
                <SofaButton
                    variant="primary"
                    className="poph-ch-head__connect"
                    icon={<IconPlus size={14} aria-hidden="true" />}
                >
                    {t("channels.connectChannel")}
                    <IconChevronDown size={14} aria-hidden="true" />
                </SofaButton>
            }
        />
    );

    return (
        <header className="poph-ch-head">
            <div className="poph-ch-head__texts">
                <p className="poph-ch-head__eyebrow">
                    {t("channels.eyebrow", { org: orgName })}
                </p>
                <div className="poph-ch-head__titleline">
                    <h1 className="poph-ch-head__title">{t("channels.pageTitle")}</h1>
                    {total > 0 && (
                        <SofaCountChip className="poph-ch-head__count">{total}</SofaCountChip>
                    )}
                </div>
                <p className="poph-ch-head__description">
                    {t("channels.pageDescription")}
                </p>
            </div>
            <div className="poph-ch-head__actions">
                {advanced && (
                    <SofaButton
                        variant="secondary"
                        className="poph-ch-head__advanced"
                        onClick={onOpenElementAdvanced}
                    >
                        {t("channels.openMatrix")}
                    </SofaButton>
                )}
                {connect}
            </div>
        </header>
    );
}
