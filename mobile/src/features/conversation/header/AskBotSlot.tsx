import type { ReactNode } from "react";
import type { InboxConversation } from "@console/api/inbox";
import { AskBotButton } from "./AskBotButton";

export type AskBotSlotProps = {
    orgId: string;
    conversation: InboxConversation;
};

export function AskBotSlot({ orgId, conversation }: AskBotSlotProps): ReactNode {
    return <AskBotButton orgId={orgId} conversation={conversation} />;
}
