import type { ReactNode } from "react";
import type { InboxConversation } from "@console/api/inbox";

export type AskBotSlotProps = {
    orgId: string;
    conversation: InboxConversation;
};

export function AskBotSlot(_props: AskBotSlotProps): ReactNode {
    return null;
}
