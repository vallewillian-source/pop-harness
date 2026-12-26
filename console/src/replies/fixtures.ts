import type {
    MessageReply,
    ReplyAuthor,
    ReplyIcon,
    ReplyKind,
    ReplySummaryContext,
} from "./types";

export const fictionalReplyPeople = {
    sessionMemberId: "user_marina",
    sessionMemberName: "Marina Souza",
    otherMemberId: "user_leo",
    otherMemberName: "Léo Mendes",
    contactName: "Ana Paula Ribeiro",
    agentName: "Bia",
} as const;

const contactAuthor: ReplyAuthor = {
    kind: "contact",
    id: null,
    name: fictionalReplyPeople.contactName,
    participant_number: null,
};

const agentAuthor: ReplyAuthor = {
    kind: "agent",
    id: null,
    name: fictionalReplyPeople.agentName,
    participant_number: null,
};

const sessionMemberAuthor: ReplyAuthor = {
    kind: "member",
    id: fictionalReplyPeople.sessionMemberId,
    name: fictionalReplyPeople.sessionMemberName,
    participant_number: null,
};

const otherMemberAuthor: ReplyAuthor = {
    kind: "member",
    id: fictionalReplyPeople.otherMemberId,
    name: fictionalReplyPeople.otherMemberName,
    participant_number: null,
};

const accountAuthor: ReplyAuthor = {
    kind: "account",
    id: null,
    name: null,
    participant_number: null,
};

const unknownAuthor: ReplyAuthor = {
    kind: "unknown",
    id: null,
    name: null,
    participant_number: null,
};

const thumb = { mime: "image/jpeg", data: "Zm9v" };

function makeReply(partial: Partial<MessageReply>): MessageReply {
    return {
        message_id: "msg_quoted",
        state: "linked",
        author: contactAuthor,
        kind: "text",
        text: null,
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
        delivery: null,
        ...partial,
    };
}

export type ReplySummaryExpect = {
    name: string | null;
    icon: ReplyIcon | null;
    text: string;
    label: string;
    duration: string;
    colorToken: string;
    isUnavailable?: boolean;
};

export type ReplyCFixture = {
    rule: string;
    title: string;
    reply: MessageReply;
    context?: ReplySummaryContext;
    expect: ReplySummaryExpect;
};

export const longQuotedText =
    "Boa tarde! Separei as três opções que você pediu: a cafeteira azul de 1,2 litro, a preta com moedor e a compacta para duas xícaras. Todas têm garantia de um ano e a entrega em Niterói sai grátis acima de R$ 250.";

export const replyFixturesC: ReplyCFixture[] = [
    {
        rule: "C1",
        title: "Short text",
        reply: makeReply({ kind: "text", text: "Tem em azul?" }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: null,
            text: "Tem em azul?",
            label: "",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C2",
        title: "Long text clamped by lines on screen",
        reply: makeReply({ kind: "text", text: longQuotedText }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: null,
            text: longQuotedText,
            label: "",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C3",
        title: "Photo without caption",
        reply: makeReply({ kind: "image", text: null, thumbnail: thumb }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "image",
            text: "Foto",
            label: "Foto",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C3",
        title: "Photo with caption",
        reply: makeReply({ kind: "image", text: "É esta aqui?", thumbnail: thumb }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "image",
            text: "É esta aqui?",
            label: "Foto",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C4",
        title: "Video with thumbnail and duration",
        reply: makeReply({ kind: "video", text: null, duration_ms: 18_000, thumbnail: thumb }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "video",
            text: "Vídeo",
            label: "Vídeo",
            duration: "0:18",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C4",
        title: "Video without thumbnail keeps icon and duration",
        reply: makeReply({ kind: "video", text: "Demonstração", duration_ms: 18_000 }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "video",
            text: "Demonstração",
            label: "Vídeo",
            duration: "0:18",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C5",
        title: "GIF without caption",
        reply: makeReply({ kind: "gif", text: null, thumbnail: thumb }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "gif",
            text: "GIF",
            label: "GIF",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C6",
        title: "Sticker",
        reply: makeReply({ kind: "sticker", text: null, thumbnail: thumb }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "sticker",
            text: "Figurinha",
            label: "Figurinha",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C7",
        title: "Voice message with duration",
        reply: makeReply({ kind: "voice", text: null, duration_ms: 32_000 }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "voice",
            text: "Nota de voz",
            label: "Nota de voz",
            duration: "0:32",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C8",
        title: "Audio file with duration",
        reply: makeReply({ kind: "audio", text: null, duration_ms: 185_000 }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "audio",
            text: "Áudio",
            label: "Áudio",
            duration: "3:05",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C9",
        title: "Document without caption shows file name",
        reply: makeReply({ kind: "document", text: null, file_name: "tabela-de-precos-dezembro.pdf" }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "document",
            text: "tabela-de-precos-dezembro.pdf",
            label: "Documento",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C9",
        title: "Document with caption",
        reply: makeReply({
            kind: "document",
            text: "Segue o pedido",
            file_name: "pedido.xlsx",
        }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "document",
            text: "Segue o pedido",
            label: "Documento",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C10",
        title: "Password-protected document",
        reply: makeReply({
            kind: "document",
            text: null,
            file_name: "exame-protegido.pdf",
            protected: true,
        }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "lock",
            text: "exame-protegido.pdf",
            label: "Documento",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C11",
        title: "Location",
        reply: makeReply({ kind: "location", text: null }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "location",
            text: "Localização",
            label: "Localização",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C11",
        title: "Contact card",
        reply: makeReply({ kind: "contact", text: null }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "contact",
            text: "Contato",
            label: "Contato",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C11",
        title: "Poll",
        reply: makeReply({ kind: "poll", text: null }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "poll",
            text: "Enquete",
            label: "Enquete",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C11",
        title: "Unsupported type",
        reply: makeReply({ kind: "other", text: null }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: "other",
            text: "Mensagem não compatível",
            label: "Mensagem não compatível",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C12",
        title: "Deleted original keeps stored summary",
        reply: makeReply({
            kind: "text",
            text: "Tem em azul?",
            state: "missing",
            message_id: null,
        }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: null,
            text: "Tem em azul?",
            label: "",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
    {
        rule: "C13",
        title: "No data of the original",
        reply: makeReply({
            kind: "text",
            text: null,
            author: unknownAuthor,
            state: "missing",
            message_id: null,
        }),
        expect: {
            name: null,
            icon: null,
            text: "Mensagem original indisponível",
            label: "",
            duration: "",
            colorToken: "--pop-text-muted-card",
            isUnavailable: true,
        },
    },
    {
        rule: "C14",
        title: "Reply to a reply shows only its own content",
        reply: makeReply({ kind: "text", text: "Sim, até sexta." }),
        expect: {
            name: "Ana Paula Ribeiro",
            icon: null,
            text: "Sim, até sexta.",
            label: "",
            duration: "",
            colorToken: "--poph-reply-contact-ink",
        },
    },
];

export type ReplyLFixture = {
    rule: string;
    title: string;
    reply: MessageReply;
    context: ReplySummaryContext;
    expectName: string | null;
    expectColorToken: string;
};

export const replyFixturesL: ReplyLFixture[] = [
    {
        rule: "L1",
        title: "Customer quotes the assistant",
        reply: makeReply({ author: agentAuthor, kind: "text", text: "O valor à vista é R$ 289." }),
        context: {},
        expectName: "Bia",
        expectColorToken: "--pop-info-strong",
    },
    {
        rule: "L2",
        title: "Customer quotes another attendant",
        reply: makeReply({
            author: otherMemberAuthor,
            kind: "text",
            text: "Entrego até às 17h.",
        }),
        context: { currentMemberId: fictionalReplyPeople.sessionMemberId },
        expectName: "Léo Mendes",
        expectColorToken: "--pop-identity-members",
    },
    {
        rule: "L2",
        title: "Customer quotes the signed-in attendant",
        reply: makeReply({
            author: sessionMemberAuthor,
            kind: "text",
            text: "Entrego até às 17h.",
        }),
        context: { currentMemberId: fictionalReplyPeople.sessionMemberId },
        expectName: "Você",
        expectColorToken: "--pop-identity-members",
    },
    {
        rule: "L3",
        title: "Customer quotes himself",
        reply: makeReply({ author: contactAuthor, kind: "image", text: "É esta aqui?" }),
        context: {},
        expectName: "Ana Paula Ribeiro",
        expectColorToken: "--poph-reply-contact-ink",
    },
    {
        rule: "L4",
        title: "Signed-in member quotes herself",
        reply: makeReply({
            author: sessionMemberAuthor,
            kind: "text",
            text: "Entrego até às 17h.",
        }),
        context: { currentMemberId: fictionalReplyPeople.sessionMemberId },
        expectName: "Você",
        expectColorToken: "--pop-identity-members",
    },
    {
        rule: "L5",
        title: "Device-sent reply quotes the customer by the cited rule",
        reply: makeReply({ author: contactAuthor, kind: "text", text: "Vai demorar?" }),
        context: {},
        expectName: "Ana Paula Ribeiro",
        expectColorToken: "--poph-reply-contact-ink",
    },
    {
        rule: "L6",
        title: "Device-sent original on the owner personal line",
        reply: makeReply({
            author: accountAuthor,
            kind: "document",
            text: null,
            file_name: "contrato.pdf",
        }),
        context: { isOwnerPersonalLine: true },
        expectName: "Você (pelo aparelho)",
        expectColorToken: "--pop-success-text-card",
    },
    {
        rule: "L6",
        title: "Device-sent original outside the owner personal line",
        reply: makeReply({
            author: accountAuthor,
            kind: "document",
            text: null,
            file_name: "contrato.pdf",
        }),
        context: { isOwnerPersonalLine: false },
        expectName: "Via aparelho",
        expectColorToken: "--pop-success-text-card",
    },
    {
        rule: "L7",
        title: "Colleague quoted in an internal conversation",
        reply: makeReply({
            author: otherMemberAuthor,
            kind: "text",
            text: "Quem abre a loja no sábado?",
        }),
        context: { currentMemberId: fictionalReplyPeople.sessionMemberId },
        expectName: "Léo Mendes",
        expectColorToken: "--pop-identity-members",
    },
    {
        rule: "L7",
        title: "Signed-in member quoted in an internal conversation",
        reply: makeReply({
            author: sessionMemberAuthor,
            kind: "text",
            text: "Eu abro.",
        }),
        context: { currentMemberId: fictionalReplyPeople.sessionMemberId },
        expectName: "Você",
        expectColorToken: "--pop-identity-members",
    },
    {
        rule: "L8",
        title: "Attendant quotes the assistant",
        reply: makeReply({ author: agentAuthor, kind: "text", text: "Entregamos em Niterói em 2 dias úteis." }),
        context: { currentMemberId: fictionalReplyPeople.sessionMemberId },
        expectName: "Bia",
        expectColorToken: "--pop-info-strong",
    },
    {
        rule: "L9",
        title: "Attendant quotes the customer",
        reply: makeReply({ author: contactAuthor, kind: "text", text: "Quando chega?" }),
        context: { currentMemberId: fictionalReplyPeople.sessionMemberId },
        expectName: "Ana Paula Ribeiro",
        expectColorToken: "--poph-reply-contact-ink",
    },
    {
        rule: "L10",
        title: "Group participant without a name",
        reply: makeReply({
            author: { kind: "participant", id: null, name: null, participant_number: 2 },
            kind: "text",
            text: "Que horas a gente se encontra?",
        }),
        context: {},
        expectName: "Participante 2",
        expectColorToken: "--poph-reply-contact-ink",
    },
    {
        rule: "L10",
        title: "Group participant with a name",
        reply: makeReply({
            author: {
                kind: "participant",
                id: null,
                name: "Rafael Teixeira",
                participant_number: 2,
            },
            kind: "text",
            text: "Que horas a gente se encontra?",
        }),
        context: {},
        expectName: "Rafael Teixeira",
        expectColorToken: "--poph-reply-contact-ink",
    },
    {
        rule: "unknown",
        title: "Unknown author keeps the stored text without a name",
        reply: makeReply({
            author: unknownAuthor,
            kind: "text",
            text: "Tem em azul?",
        }),
        context: {},
        expectName: null,
        expectColorToken: "--pop-text-muted-card",
    },
];

export type ReplyResponseKind =
    | "text"
    | "image"
    | "video"
    | "voice"
    | "audio"
    | "document"
    | "sticker"
    | "emoji";

export type ReplyRFixture = {
    rule: string;
    title: string;
    responseKind: ReplyResponseKind;
    hasReactions?: boolean;
    reply: MessageReply;
    context?: ReplySummaryContext;
    expect: Pick<ReplySummaryExpect, "name" | "icon" | "text">;
};

const sessionContext: ReplySummaryContext = {
    currentMemberId: fictionalReplyPeople.sessionMemberId,
};

export const replyFixturesR: ReplyRFixture[] = [
    {
        rule: "R1",
        title: "Text reply",
        responseKind: "text",
        reply: makeReply({ kind: "image", text: "É esta aqui?", thumbnail: thumb }),
        expect: { name: "Ana Paula Ribeiro", icon: "image", text: "É esta aqui?" },
    },
    {
        rule: "R2",
        title: "Photo reply without caption",
        responseKind: "image",
        reply: makeReply({ kind: "text", text: "Consegue me mandar os detalhes?" }),
        expect: { name: "Ana Paula Ribeiro", icon: null, text: "Consegue me mandar os detalhes?" },
    },
    {
        rule: "R2",
        title: "Photo reply with caption",
        responseKind: "image",
        reply: makeReply({ kind: "image", text: "É esta aqui?", thumbnail: thumb }),
        context: sessionContext,
        expect: { name: "Ana Paula Ribeiro", icon: "image", text: "É esta aqui?" },
    },
    {
        rule: "R3",
        title: "Video reply",
        responseKind: "video",
        reply: makeReply({ kind: "text", text: "Consegue me mandar os detalhes?" }),
        expect: { name: "Ana Paula Ribeiro", icon: null, text: "Consegue me mandar os detalhes?" },
    },
    {
        rule: "R4",
        title: "Voice reply",
        responseKind: "voice",
        reply: makeReply({
            author: sessionMemberAuthor,
            kind: "text",
            text: "Envio para o mesmo endereço?",
        }),
        context: sessionContext,
        expect: { name: "Você", icon: null, text: "Envio para o mesmo endereço?" },
    },
    {
        rule: "R5",
        title: "Document reply",
        responseKind: "document",
        reply: makeReply({ kind: "text", text: "Consegue me mandar os detalhes?" }),
        expect: { name: "Ana Paula Ribeiro", icon: null, text: "Consegue me mandar os detalhes?" },
    },
    {
        rule: "R6",
        title: "Sticker reply",
        responseKind: "sticker",
        reply: makeReply({
            author: sessionMemberAuthor,
            kind: "text",
            text: "Chegou tudo certo?",
        }),
        context: sessionContext,
        expect: { name: "Você", icon: null, text: "Chegou tudo certo?" },
    },
    {
        rule: "R7",
        title: "Emoji-only text reply",
        responseKind: "emoji",
        reply: makeReply({
            author: sessionMemberAuthor,
            kind: "text",
            text: "Fechado para sexta às 15h, combinado?",
        }),
        context: sessionContext,
        expect: { name: "Você", icon: null, text: "Fechado para sexta às 15h, combinado?" },
    },
    {
        rule: "R8",
        title: "Reply with reactions outside the bubble",
        responseKind: "text",
        hasReactions: true,
        reply: makeReply({ kind: "image", text: "É esta aqui?", thumbnail: thumb }),
        expect: { name: "Ana Paula Ribeiro", icon: "image", text: "É esta aqui?" },
    },
];

export type { ReplyKind };
