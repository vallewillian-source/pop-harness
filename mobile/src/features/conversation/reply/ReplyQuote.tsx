import type { ReactNode } from "react";
import { Image, Pressable, View, type StyleProp, type ViewStyle } from "react-native";
import Svg, { Circle, Path, Rect } from "react-native-svg";
import { replyDurationSuffix, replySummary } from "@console/replies/replySummary";
import type { MessageReply, ReplyIcon, ReplySummary, ReplyTarget } from "@console/replies/types";
import { useI18n } from "../../../i18n";
import {
    IconAlertCircle,
    IconBarChart,
    IconFile,
    IconLock,
    IconMapPin,
    IconMic,
    IconPlay,
    IconUser,
} from "../../../icons";
import { fontFamilies, useTheme, type ThemeTokens } from "../../../theme";
import { AppText } from "../../../ui";

export const QUOTE_MIN_WIDTH = 176;
export const QUOTE_MIN_HEIGHT = 48;
export const QUOTE_RADIUS = 8;
export const QUOTE_BAR_WIDTH = 3;
export const QUOTE_PADDING_TOP = 6;
export const QUOTE_PADDING_BOTTOM = 6;
export const QUOTE_PADDING_LEFT = 8;
export const QUOTE_PADDING_RIGHT = 10;
export const QUOTE_THUMBNAIL_WIDTH = 48;
export const QUOTE_STICKER_SIZE = 36;
export const QUOTE_ICON_SIZE = 14;
export const QUOTE_ICON_GAP = 4;

const TOKEN_KEY_BY_COLOR_TOKEN: Record<string, keyof ThemeTokens> = {
    "--poph-reply-contact-ink": "pophReplyContactInk",
    "--pop-info-strong": "popInfoStrong",
    "--pop-identity-members": "popIdentityMembers",
    "--pop-success-text-card": "popSuccessTextCard",
    "--pop-text-muted-card": "popTextMutedCard",
};

export function replyInkColor(summary: Pick<ReplySummary, "colorToken">, tokens: ThemeTokens): string {
    const key = TOKEN_KEY_BY_COLOR_TOKEN[summary.colorToken] ?? "popTextMutedCard";
    return tokens[key];
}

function glyphSvg(color: string, children: ReactNode) {
    return (
        <Svg
            width={QUOTE_ICON_SIZE}
            height={QUOTE_ICON_SIZE}
            viewBox="0 0 24 24"
            fill="none"
            stroke={color}
            strokeWidth={1.8}
            strokeLinecap="round"
            strokeLinejoin="round"
            accessible={false}
        >
            {children}
        </Svg>
    );
}

function KindGlyph({ icon, color }: { icon: ReplyIcon; color: string }) {
    switch (icon) {
        case "image":
            return glyphSvg(color, <><Rect x={3} y={3} width={18} height={18} rx={3} /><Circle cx={9} cy={9} r={1.6} /><Path d="m21 15-4-4L6 21" /></>);
        case "video":
            return glyphSvg(color, <><Rect x={2} y={6} width={14} height={12} rx={2} /><Path d="m16 10 6-3v10l-6-3" /></>);
        case "gif":
            return glyphSvg(color, <><Rect x={2} y={5} width={20} height={14} rx={3} /><Path d="M9 10H7a1.6 1.6 0 0 0 0 4h2v-2M12.5 10v4M16 14v-4h2.5M16 12h2" /></>);
        case "sticker":
            return glyphSvg(color, <><Path d="M15 3H6a3 3 0 0 0-3 3v12a3 3 0 0 0 3 3h12a3 3 0 0 0 3-3V9z" /><Path d="M15 3v4a2 2 0 0 0 2 2h4M8 13s1.2 2.5 4 2.5S16 13 16 13" /></>);
        case "voice":
            return <IconMic size={QUOTE_ICON_SIZE} color={color} />;
        case "audio":
            return glyphSvg(color, <><Path d="M9 18V5l11-2v13" /><Circle cx={6} cy={18} r={3} /><Circle cx={17} cy={16} r={3} /></>);
        case "document":
            return <IconFile size={QUOTE_ICON_SIZE} color={color} />;
        case "lock":
            return <IconLock size={QUOTE_ICON_SIZE} color={color} />;
        case "location":
            return <IconMapPin size={QUOTE_ICON_SIZE} color={color} />;
        case "contact":
            return <IconUser size={QUOTE_ICON_SIZE} color={color} />;
        case "poll":
            return <IconBarChart size={QUOTE_ICON_SIZE} color={color} />;
        default:
            return <IconAlertCircle size={QUOTE_ICON_SIZE} color={color} />;
    }
}

function QuoteThumbnail({
    summary,
    tokens,
    testID,
}: {
    summary: ReplySummary;
    tokens: ThemeTokens;
    testID: string;
}) {
    const thumbnail = summary.thumbnail;
    if (thumbnail === null) return null;
    const uri = `data:${thumbnail.mime};base64,${thumbnail.data}`;
    const sticker = summary.kind === "sticker";
    return (
        <View
            testID={`${testID}-thumbnail`}
            accessible={false}
            style={{
                width: QUOTE_THUMBNAIL_WIDTH,
                alignSelf: "stretch",
                minHeight: QUOTE_MIN_HEIGHT,
                alignItems: "center",
                justifyContent: "center",
                overflow: "hidden",
            }}
        >
            {sticker ? (
                <Image
                    testID={`${testID}-thumbnail-image`}
                    source={{ uri }}
                    resizeMode="contain"
                    fadeDuration={0}
                    accessible={false}
                    style={{ width: QUOTE_STICKER_SIZE, height: QUOTE_STICKER_SIZE }}
                />
            ) : (
                <Image
                    testID={`${testID}-thumbnail-image`}
                    source={{ uri }}
                    resizeMode="cover"
                    fadeDuration={0}
                    accessible={false}
                    style={{ position: "absolute", top: 0, right: 0, bottom: 0, left: 0 }}
                />
            )}
            {summary.kind === "video" ? (
                <View
                    testID={`${testID}-thumbnail-play`}
                    pointerEvents="none"
                    style={{
                        width: 20,
                        height: 20,
                        borderRadius: 10,
                        alignItems: "center",
                        justifyContent: "center",
                        backgroundColor: tokens.pophAvatarScrim,
                    }}
                >
                    <IconPlay size={10} color={tokens.pophAvatarScrimInk} />
                </View>
            ) : null}
        </View>
    );
}

export type ReplyQuoteProps = {
    reply: MessageReply | ReplyTarget;
    currentMemberId?: string | null;
    isOwnerPersonalLine?: boolean;
    lineClamp?: number;
    onPress?: () => void;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

export function ReplyQuote({
    reply,
    currentMemberId = null,
    isOwnerPersonalLine = false,
    lineClamp,
    onPress,
    testID = "reply-quote",
    style,
}: ReplyQuoteProps) {
    const { locale, translate } = useI18n();
    const { tokens } = useTheme();
    const summary = replySummary(reply, locale, {
        currentMemberId,
        isOwnerPersonalLine,
    });
    const ink = replyInkColor(summary, tokens);
    const muted = tokens.popTextMutedCard;
    const clamp = lineClamp ?? summary.lineClamp;
    const name = summary.name;
    const label =
        name === null || name === ""
            ? translate("conversation.reply.quoteLabelNoName", { summary: summary.text })
            : translate("conversation.reply.quoteLabel", { name, summary: summary.text });
    const textColor = summary.isUnavailable ? muted : tokens.popTextSecondary;
    return (
        <Pressable
            testID={testID}
            accessibilityRole="button"
            accessibilityLabel={label}
            onPress={onPress}
            style={[
                {
                    alignSelf: "stretch",
                    maxWidth: "100%",
                    minWidth: QUOTE_MIN_WIDTH,
                    minHeight: QUOTE_MIN_HEIGHT,
                    flexDirection: "row",
                    alignItems: "stretch",
                    borderRadius: QUOTE_RADIUS,
                    backgroundColor: tokens.popSurfaceCardTile,
                    overflow: "hidden",
                },
                style,
            ]}
        >
            <View
                testID={`${testID}-bar`}
                style={{ width: QUOTE_BAR_WIDTH, alignSelf: "stretch", backgroundColor: ink }}
            />
            <View
                testID={`${testID}-body`}
                style={{
                    flex: 1,
                    minWidth: 0,
                    justifyContent: "center",
                    gap: 1,
                    paddingTop: QUOTE_PADDING_TOP,
                    paddingBottom: QUOTE_PADDING_BOTTOM,
                    paddingLeft: QUOTE_PADDING_LEFT,
                    paddingRight: QUOTE_PADDING_RIGHT,
                }}
            >
                {name === null || name === "" ? null : (
                    <AppText
                        testID={`${testID}-name`}
                        numberOfLines={1}
                        ellipsizeMode="tail"
                        style={{
                            fontFamily: fontFamilies.sansSemibold,
                            fontWeight: "600",
                            fontSize: 12,
                            lineHeight: 16,
                            color: ink,
                        }}
                    >
                        {name}
                    </AppText>
                )}
                <View
                    testID={`${testID}-line-row`}
                    style={{ flexDirection: "row", alignItems: "flex-start", gap: QUOTE_ICON_GAP, minWidth: 0 }}
                >
                    {summary.icon === null ? null : (
                        <View testID={`${testID}-icon`} style={{ marginTop: 1.5, flexShrink: 0 }}>
                            <KindGlyph icon={summary.icon} color={muted} />
                        </View>
                    )}
                    <AppText
                        testID={`${testID}-line`}
                        numberOfLines={clamp}
                        ellipsizeMode="tail"
                        style={{
                            flex: 1,
                            minWidth: 0,
                            fontFamily: fontFamilies.sansRegular,
                            fontSize: 12,
                            lineHeight: 17,
                            color: textColor,
                            fontStyle: summary.isUnavailable ? "italic" : "normal",
                        }}
                    >
                        {summary.text}
                        {summary.duration === "" ? null : (
                            <AppText testID={`${testID}-duration`} style={{ fontFamily: fontFamilies.monoRegular, fontSize: 11, lineHeight: 17, color: textColor }}>
                                {replyDurationSuffix(summary)}
                            </AppText>
                        )}
                    </AppText>
                </View>
            </View>
            <QuoteThumbnail summary={summary} tokens={tokens} testID={testID} />
        </Pressable>
    );
}
