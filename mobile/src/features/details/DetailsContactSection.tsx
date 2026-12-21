import { View } from "react-native";
import { formatPhone } from "@console/i18n/format";
import type { InboxConversation } from "@console/api/inbox";
import { useI18n } from "../../i18n";
import { spacing, useTheme } from "../../theme";
import { AppText, Surface } from "../../ui";
import { conversationDisplayName } from "../conversation/header";
import { formatStartedAt } from "./detailsData";

export type DetailsContactSectionProps = {
    conversation: InboxConversation;
    channelLabel: string;
    viaNumber?: string;
};

function FactRow({
    label,
    value,
    testID,
}: {
    label: string;
    value: string;
    testID: string;
}) {
    const { tokens } = useTheme();
    return (
        <View
            style={{
                flexDirection: "row",
                alignItems: "flex-start",
                justifyContent: "space-between",
                gap: spacing.lg,
                paddingVertical: spacing.sm,
                borderBottomWidth: 1,
                borderBottomColor: tokens.popLine,
            }}
        >
            <AppText variant="bodySm" tone="muted">
                {label}
            </AppText>
            <AppText
                testID={testID}
                variant="bodyMd"
                tone="primary"
                selectable
                style={{ flexShrink: 1, textAlign: "right" }}
            >
                {value}
            </AppText>
        </View>
    );
}

export function DetailsContactSection({
    conversation,
    channelLabel,
    viaNumber,
}: DetailsContactSectionProps) {
    const { translate, locale } = useI18n();
    const contactName = conversationDisplayName(conversation);
    const peer = formatPhone(conversation.external_peer);
    const channelLine = channelLabel === "" ? conversation.channel : channelLabel;
    const viaLine =
        viaNumber === undefined || viaNumber === ""
            ? ""
            : translate("inbox.viaNumber", { phone: viaNumber });
    const channelValue = viaLine === "" ? channelLine : `${channelLine} · ${viaLine}`;
    const started = formatStartedAt(locale, conversation.created_at);
    return (
        <View testID="details-section-contact" style={{ gap: spacing.lg }}>
            <AppText variant="labelCaps" tone="muted" accessibilityRole="header">
                {translate("conversation.sectionContact")}
            </AppText>
            <Surface tone="card" rounded="card" padding="lg" style={{ paddingVertical: 0 }}>
                <FactRow
                    label={translate("conversation.contactName")}
                    value={contactName}
                    testID="details-contact-name"
                />
                <FactRow
                    label={translate("conversation.contactPeer")}
                    value={peer === "" ? "—" : peer}
                    testID="details-contact-peer"
                />
                <FactRow
                    label={translate("conversation.contactChannel")}
                    value={channelValue}
                    testID="details-contact-channel"
                />
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "flex-start",
                        justifyContent: "space-between",
                        gap: spacing.lg,
                        paddingVertical: spacing.sm,
                    }}
                >
                    <AppText variant="bodySm" tone="muted">
                        {translate("conversation.contactStarted")}
                    </AppText>
                    <AppText
                        testID="details-contact-started"
                        variant="bodyMd"
                        tone="primary"
                        style={{ flexShrink: 1, textAlign: "right" }}
                    >
                        {started}
                    </AppText>
                </View>
            </Surface>
        </View>
    );
}
