import { useContext } from "react";
import { View } from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { useTheme } from "../../../theme";
import type { ConversationControl } from "../control";
import { ConversationComposer } from "./ConversationComposer";

const ZERO_INSETS: EdgeInsets = { top: 0, right: 0, bottom: 0, left: 0 };

export type ConversationComposerSlotProps = {
    control: ConversationControl;
    currentMemberId?: string | null;
    isOwnerPersonalLine?: boolean;
};

export function ConversationComposerSlot({
    control,
    currentMemberId = null,
    isOwnerPersonalLine = false,
}: ConversationComposerSlotProps) {
    const { tokens } = useTheme();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    return (
        <View
            testID="conversation-composer-slot"
            style={{
                backgroundColor: tokens.popSurfacePanel,
                paddingBottom: insets.bottom,
            }}
        >
            <ConversationComposer
                draft={control.draft}
                onDraftChange={control.setDraft}
                canReply={control.canReply}
                closed={control.closed}
                reopenOnSend={control.reopenOnSend}
                aiActive={control.aiActive}
                actorName={control.actorName}
                sending={control.sending}
                error={control.sendError}
                conflict={control.conflict}
                onReload={control.reloadAfterConflict}
                channel={control.channel}
                onSend={control.send}
                reopened={control.reopened}
                orgId={control.orgId}
                conversationId={control.conversationId}
                onUploadFile={control.uploadFile}
                replyTarget={control.replyTarget}
                replyFocusRequest={control.replyFocusRequest}
                onCancelReply={control.clearReplyTarget}
                onReplyConsumed={control.consumeReplyTarget}
                currentMemberId={currentMemberId}
                isOwnerPersonalLine={isOwnerPersonalLine}
            />
        </View>
    );
}
