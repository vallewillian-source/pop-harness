import {
    IconChevronDown,
    IconLink,
    IconPhone,
    IconPlus,
    SofaButton,
    SofaMenu,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { IconGlobe } from "../shell/icons";

export type ChannelsHeaderProps = {
    total: number;
    advanced: boolean;
    canConnect: boolean;
    onConnectWhatsapp: () => void;
    onOpenSite: () => void;
    onOpenElement: () => void;
    onOpenElementAdvanced: () => void;
};

export function ChannelsHeader({
    total,
    advanced,
    canConnect,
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
                    className="poph-ch-page-head__connect"
                    icon={<IconPlus size={14} aria-hidden="true" />}
                >
                    {t("channels.connectChannel")}
                    <IconChevronDown size={14} aria-hidden="true" />
                </SofaButton>
            }
        />
    );

    return (
        <header className="poph-ch-page-head">
            <div className="poph-ch-page-head__titleline">
                <h1 className="poph-ch-page-head__title">{t("channels.pageTitle")}</h1>
                {total > 0 && (
                    <span className="poph-ch-page-head__count">
                        <span aria-hidden="true">{total}</span>
                        <span className="sofa-visually-hidden">
                            {total === 1
                                ? t("channels.countOne")
                                : t("channels.countMany", { count: total })}
                        </span>
                    </span>
                )}
            </div>
            <div className="poph-ch-page-head__actions">
                {advanced && (
                    <SofaButton
                        variant="secondary"
                        className="poph-ch-page-head__advanced"
                        onClick={onOpenElementAdvanced}
                    >
                        {t("channels.openMatrix")}
                    </SofaButton>
                )}
                {canConnect && connect}
            </div>
        </header>
    );
}
