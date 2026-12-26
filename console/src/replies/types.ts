export type ReplyKind =
    | "text"
    | "image"
    | "video"
    | "gif"
    | "sticker"
    | "voice"
    | "audio"
    | "document"
    | "location"
    | "contact"
    | "poll"
    | "other";

export type ReplyAuthorKind = "contact" | "agent" | "member" | "account" | "participant" | "unknown";

export type ReplyState = "linked" | "missing" | "other_conversation" | "other_chat";

export type ReplyDeliveryState = "pending" | "sent" | "skipped";

export type ReplyAuthor = {
    kind: ReplyAuthorKind | (string & {});
    id: string | null;
    name: string | null;
    participant_number: number | null;
};

export type ReplyThumbnail = {
    mime: string;
    data: string;
};

export type MessageReply = {
    message_id: string | null;
    state: ReplyState | (string & {});
    author: ReplyAuthor;
    kind: ReplyKind | (string & {});
    text: string | null;
    duration_ms: number | null;
    file_name: string | null;
    protected: boolean;
    thumbnail: ReplyThumbnail | null;
    delivery: ReplyDeliveryState | (string & {}) | null;
};

export type ReplyFields = {
    can_reply?: boolean;
    reply?: MessageReply | null;
};

export type ReplyTarget = {
    message_id: string;
    author: ReplyAuthor;
    kind: ReplyKind | (string & {});
    text: string | null;
    duration_ms: number | null;
    file_name: string | null;
    protected: boolean;
    thumbnail: ReplyThumbnail | null;
};

export type ReplySummaryContext = {
    currentMemberId?: string | null;
    isOwnerPersonalLine?: boolean;
};

export type ReplyIcon =
    | "image"
    | "video"
    | "gif"
    | "sticker"
    | "voice"
    | "audio"
    | "document"
    | "lock"
    | "location"
    | "contact"
    | "poll"
    | "other";

export type ReplySummary = {
    name: string | null;
    icon: ReplyIcon | null;
    text: string;
    label: string;
    duration: string;
    durationMs: number | null;
    colorToken: string;
    kind: ReplyKind;
    messageId: string | null;
    state: ReplyState | (string & {}) | null;
    fileName: string | null;
    protected: boolean;
    thumbnail: ReplyThumbnail | null;
    isUnavailable: boolean;
    lineClamp: number;
};

export type ReplySourceMessage = {
    id: string;
    channel?: string | null;
    direction?: string | null;
    origin?: string | null;
    role?: string | null;
    author_id?: string | null;
    author_name?: string | null;
    text?: string | null;
    attachments?: unknown;
};

export type ReplyTargetOptions = {
    fallbackAuthorName?: string | null;
};
