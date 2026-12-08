import {
    IconLink,
    IconPhone,
    IconPlus,
    SofaButton,
    SofaMenu,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { PageHeader, PageHeaderButtonLabel } from "../../ui/PageHeader";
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
                <SofaButton variant="primary" icon={<IconPlus size={14} aria-hidden="true" />}>
                    <PageHeaderButtonLabel
                        label={t("channels.connectChannel")}
                        short={t("channels.connectShort")}
                        menu
                    />
                </SofaButton>
            }
        />
    );

    const actions =
        advanced || canConnect ? (
            <>
                {advanced && (
                    <SofaButton
                        variant="secondary"
                        className="poph-page-header__secondary"
                        onClick={onOpenElementAdvanced}
                    >
                        {t("channels.openMatrix")}
                    </SofaButton>
                )}
                {canConnect && connect}
            </>
        ) : undefined;

    return (
        <PageHeader
            title={t("shell.navChannels")}
            count={total}
            countLabel={
                total === 1 ? t("channels.countOne") : t("channels.countMany", { count: total })
            }
            actions={actions}
        />
    );
}
