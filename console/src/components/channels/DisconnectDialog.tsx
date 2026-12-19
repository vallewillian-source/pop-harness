import { SofaBanner, SofaConfirmDialog } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import type { WhatsappConnection } from "./channelData";

export type DisconnectDialogProps = {
    open: boolean;
    connection: WhatsappConnection | null;
    busy: boolean;
    error: string;
    onOpenChange: (open: boolean) => void;
    onConfirm: () => void;
};

export function DisconnectDialog({
    open,
    connection,
    busy,
    error,
    onOpenChange,
    onConfirm,
}: DisconnectDialogProps) {
    const { translate: t } = useI18n();
    if (connection === null) return null;
    const phone = formatPhone(connection.phone) || t("whatsapp.noPhone");

    return (
        <SofaConfirmDialog
            open={open}
            onOpenChange={onOpenChange}
            title={t("whatsapp.disconnectTitle", { phone })}
            description={t("whatsapp.disconnectDescription")}
            confirmLabel={t("whatsapp.disconnectConfirm")}
            cancelLabel={t("whatsapp.disconnectCancel")}
            closeLabel={t("whatsapp.disconnectClose")}
            tone="danger"
            loading={busy}
            onConfirm={onConfirm}
        >
            <div className="poph-ch-disconnect">
                {error !== "" && (
                    <SofaBanner tone="danger" title={t("whatsapp.disconnectError")}>
                        {error}
                    </SofaBanner>
                )}
                <ul className="poph-ch-disconnect__list">
                    <li>
                        {connection.owner.kind === "member"
                            ? t("whatsapp.disconnectBulletMember", {
                                  name: connection.owner.person.name,
                              })
                            : connection.agent === null
                              ? t("whatsapp.disconnectBulletNoAssistant")
                              : t("whatsapp.disconnectBulletOne", {
                                    agent: connection.agent.name,
                                })}
                    </li>
                    <li>{t("whatsapp.disconnectBulletTwo")}</li>
                    <li>{t("channels.disconnectOthersKeep")}</li>
                </ul>
            </div>
        </SofaConfirmDialog>
    );
}
