import {
    ConversationFileError,
    uploadConversationFile,
    uploadInternalConversationFile,
} from "@console/api/conversationFiles";
import type { SentMessage } from "@console/api/conversation";
import type { InternalMessage } from "@console/api/internalChat";
import type {
    ConversationUploadInput,
    InternalUploadInput,
    PickedAttachment,
} from "./AttachmentTray";

function webFile(file: PickedAttachment): File {
    if (file.file === undefined) {
        throw new ConversationFileError(0, "invalid", "selected file has no content");
    }
    return file.file;
}

export function uploadConversationAttachment(
    input: ConversationUploadInput,
): Promise<SentMessage> {
    return uploadConversationFile({
        orgId: input.orgId,
        conversationId: input.conversationId,
        file: webFile(input.file),
        clientMessageId: input.clientMessageId,
        caption: input.caption,
        ifMatch: input.ifMatch,
        onProgress: input.onProgress,
        signal: input.signal,
    });
}

export function uploadInternalAttachment(input: InternalUploadInput): Promise<InternalMessage> {
    return uploadInternalConversationFile({
        orgId: input.orgId,
        conversationId: input.conversationId,
        file: webFile(input.file),
        clientMessageId: input.clientMessageId,
        caption: input.caption,
        onProgress: input.onProgress,
        signal: input.signal,
    });
}

export type { ConversationUploadInput, InternalUploadInput, PickedAttachment };
