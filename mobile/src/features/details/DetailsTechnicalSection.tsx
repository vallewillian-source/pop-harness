import { useState, type ReactNode } from "react";
import { Pressable, View } from "react-native";
import * as Clipboard from "expo-clipboard";
import { useI18n } from "../../i18n";
import { IconChevronDown, IconChevronUp, IconCopy } from "../../icons";
import { sizes, spacing, useTheme } from "../../theme";
import { AppText, IconButton, Surface } from "../../ui";

export type DetailsTechnicalSectionProps = {
    conversationId: string;
    channel: string;
    lastOutboxState: string | null;
    lastEventId: number | null;
};

function TechnicalFact({
    label,
    children,
    testID,
}: {
    label: string;
    children: ReactNode;
    testID: string;
}) {
    return (
        <View testID={testID} style={{ gap: spacing.xs }}>
            <AppText variant="bodySm" tone="muted">
                {label}
            </AppText>
            {children}
        </View>
    );
}

export function DetailsTechnicalSection({
    conversationId,
    channel,
    lastOutboxState,
    lastEventId,
}: DetailsTechnicalSectionProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const [expanded, setExpanded] = useState(false);
    const [copied, setCopied] = useState(false);
    const copyConversationId = async () => {
        try {
            const written = await Clipboard.setStringAsync(conversationId);
            setCopied(written);
        } catch {
            setCopied(false);
        }
    };
    return (
        <View testID="details-section-technical">
            <Surface tone="card" rounded="card" padding="lg" style={{ gap: spacing.md }}>
                <Pressable
                    testID="details-technical-toggle"
                    accessibilityRole="button"
                    accessibilityLabel={translate(
                        expanded ? "details.hideTechnical" : "details.showTechnical",
                    )}
                    accessibilityState={{ expanded }}
                    aria-expanded={expanded}
                    onPress={() => setExpanded((value) => !value)}
                    style={{
                        minHeight: sizes.minTapTarget,
                        flexDirection: "row",
                        alignItems: "center",
                        justifyContent: "space-between",
                        gap: spacing.md,
                    }}
                >
                    <AppText
                        variant="labelCaps"
                        tone="muted"
                        accessibilityRole="header"
                        style={{ flexShrink: 1 }}
                    >
                        {translate("conversation.sectionTechDelivery")}
                    </AppText>
                    {expanded ? (
                        <IconChevronUp size={16} color={tokens.popTextMuted} />
                    ) : (
                        <IconChevronDown size={16} color={tokens.popTextMuted} />
                    )}
                </Pressable>
                {expanded ? (
                    <View testID="details-technical-content" style={{ gap: spacing.lg }}>
                        <TechnicalFact
                            label={translate("conversation.techConversationId")}
                            testID="details-tech-conversation-fact"
                        >
                            <View
                                style={{
                                    flexDirection: "row",
                                    alignItems: "center",
                                    gap: spacing.sm,
                                }}
                            >
                                <AppText
                                    testID="details-tech-conversation-id"
                                    variant="monoBody"
                                    tone="primary"
                                    selectable
                                    style={{ flexShrink: 1 }}
                                >
                                    {conversationId}
                                </AppText>
                                <IconButton
                                    testID="details-tech-copy"
                                    label={translate(
                                        copied
                                            ? "conversation.copiedValue"
                                            : "conversation.copyValue",
                                    )}
                                    accessibilityHint={translate(
                                        "conversation.copyConversationId",
                                    )}
                                    variant="subtle"
                                    size={24}
                                    onPress={() => void copyConversationId()}
                                >
                                    <IconCopy size={16} />
                                </IconButton>
                            </View>
                        </TechnicalFact>
                        <TechnicalFact
                            label={translate("conversation.techChannelAdapter")}
                            testID="details-tech-adapter-fact"
                        >
                            <AppText
                                testID="details-tech-adapter"
                                variant="monoBody"
                                tone="primary"
                                selectable
                            >
                                {channel}
                            </AppText>
                        </TechnicalFact>
                        <TechnicalFact
                            label={translate("conversation.techOutbox")}
                            testID="details-tech-outbox-fact"
                        >
                            <AppText
                                testID="details-tech-outbox"
                                variant="monoBody"
                                tone="primary"
                            >
                                {lastOutboxState ?? "—"}
                            </AppText>
                            {lastOutboxState === null ? (
                                <AppText
                                    testID="details-tech-outbox-note"
                                    variant="bodySm"
                                    tone="muted"
                                >
                                    {translate("conversation.techOutboxUnavailable")}
                                </AppText>
                            ) : null}
                        </TechnicalFact>
                        <TechnicalFact
                            label={translate("conversation.techLastEventId")}
                            testID="details-tech-last-event-fact"
                        >
                            <AppText
                                testID="details-tech-last-event"
                                variant="monoBody"
                                tone="primary"
                            >
                                {lastEventId ?? "—"}
                            </AppText>
                        </TechnicalFact>
                    </View>
                ) : null}
            </Surface>
        </View>
    );
}
