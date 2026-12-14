import { useCallback, useEffect, useRef, useState } from "react";
import {
    loadMessageReactions,
    removeMessageReaction,
    setMessageReaction,
    REACTION_DEBOUNCE_MS,
    type ConversationMessage,
    type MessageReactions,
    type ReactionActor,
    type ReactionGroup,
} from "../../../api/conversation";
import type { ReactionEventRef } from "../../../api/events";
import type { TranslationKey } from "../../../i18n/catalog";
import { useI18n } from "../../../i18n";
import {
    messageRevision,
    ownReaction,
    reactionErrorKey,
    sameEmoji,
    withOwnReaction,
} from "../conversationData";

export type ReactionChoice = string | null;

export type ReactionErrorState = {
    key: TranslationKey;
    choice: ReactionChoice;
};

export type UseReactionsOptions = {
    orgId: string;
    conversationId: string;
    messages: ConversationMessage[];
    ready: boolean;
    actorId: string | null;
    actorName: string;
    patchReactions: (patch: MessageReactions) => void;
    patchOwnReactions: (
        messageId: string,
        patch: Omit<MessageReactions, "message_id">,
    ) => void;
};

export type UseReactions = {
    announcement: string;
    errors: Record<string, ReactionErrorState>;
    pendingIds: ReadonlySet<string>;
    choose: (messageId: string, emoji: string) => void;
    retry: (messageId: string) => void;
    noteEvent: (ref: ReactionEventRef) => void;
};

type Flight = {
    inFlight: ReactionChoice | undefined;
    queued: ReactionChoice | undefined;
    burstOwn: string | null;
    confirmed: MessageReactions;
};

function sameChoice(left: ReactionChoice, right: ReactionChoice): boolean {
    if (left === null || right === null) return left === right;
    return sameEmoji(left, right);
}

function reactorIdentity(reactor: ReactionActor): string {
    if (reactor.kind === "account") {
        return `account:${reactor.operator_actor_id ?? reactor.operator_name ?? ""}`;
    }
    if (reactor.kind === "participant") {
        return `participant:${reactor.participant_number ?? reactor.name ?? ""}`;
    }
    return `contact:${reactor.name ?? ""}`;
}

export function reactionActorName(
    reactor: ReactionActor,
    labels: { you: string; youBy: (operator: string) => string; participant: (n: number) => string },
): string {
    if (reactor.kind === "account") {
        const operator = reactor.operator_name?.trim() ?? "";
        return operator === "" ? labels.you : labels.youBy(operator);
    }
    const name = reactor.name?.trim() ?? "";
    if (name !== "") return name;
    if (reactor.kind === "participant") {
        return labels.participant(reactor.participant_number ?? 0);
    }
    return labels.you;
}

function diffAnnouncement(
    before: ReactionGroup[],
    after: ReactionGroup[],
    labels: {
        you: string;
        youBy: (operator: string) => string;
        participant: (n: number) => string;
        add: (author: string, emoji: string) => string;
        change: (author: string, emoji: string) => string;
        remove: (author: string) => string;
    },
): string {
    const beforeKeys = new Map<string, ReactionGroup>();
    for (const group of before) beforeKeys.set(group.emoji, group);
    const afterKeys = new Map<string, ReactionGroup>();
    for (const group of after) afterKeys.set(group.emoji, group);

    let added: { emoji: string; reactor: ReactionActor } | null = null;
    let removed: { emoji: string; reactor: ReactionActor } | null = null;

    for (const group of after) {
        const previous = beforeKeys.get(group.emoji);
        const previousIds = new Set((previous?.reactors ?? []).map(reactorIdentity));
        for (const reactor of group.reactors) {
            if (!previousIds.has(reactorIdentity(reactor)) && added === null) {
                added = { emoji: group.emoji, reactor };
            }
        }
    }
    for (const group of before) {
        const current = afterKeys.get(group.emoji);
        const currentIds = new Set((current?.reactors ?? []).map(reactorIdentity));
        for (const reactor of group.reactors) {
            if (!currentIds.has(reactorIdentity(reactor)) && removed === null) {
                removed = { emoji: group.emoji, reactor };
            }
        }
    }

    if (added !== null) {
        const author = reactionActorName(added.reactor, labels);
        if (
            removed !== null &&
            reactorIdentity(removed.reactor) === reactorIdentity(added.reactor)
        ) {
            return labels.change(author, added.emoji);
        }
        return labels.add(author, added.emoji);
    }
    if (removed !== null) {
        return labels.remove(reactionActorName(removed.reactor, labels));
    }
    return "";
}

export function useReactions(options: UseReactionsOptions): UseReactions {
    const { translate: t } = useI18n();
    const [announcement, setAnnouncement] = useState("");
    const [errors, setErrors] = useState<Record<string, ReactionErrorState>>({});
    const [pendingIds, setPendingIds] = useState<ReadonlySet<string>>(new Set());

    const optionsRef = useRef(options);
    optionsRef.current = options;
    const messagesRef = useRef(options.messages);
    messagesRef.current = options.messages;
    const flightsRef = useRef(new Map<string, Flight>());
    const pendingRef = useRef(new Map<string, number>());
    const fetchingRef = useRef(false);
    const timerRef = useRef<number | undefined>(undefined);

    const labelsRef = useRef({
        you: "",
        youBy: (operator: string) => operator,
        participant: (n: number) => String(n),
    });
    labelsRef.current = {
        you: t("conversation.reactions.you"),
        youBy: (operator) => t("conversation.reactions.youBy", { operator }),
        participant: (n) => t("conversation.reactions.participant", { number: n }),
    };

    const scopeKey = `${options.orgId}:${options.conversationId}`;
    const scopeRef = useRef(scopeKey);
    useEffect(() => {
        if (scopeRef.current === scopeKey) return;
        scopeRef.current = scopeKey;
        flightsRef.current.clear();
        pendingRef.current.clear();
        if (timerRef.current !== undefined) globalThis.clearTimeout(timerRef.current);
        timerRef.current = undefined;
        setErrors({});
        setPendingIds(new Set());
        setAnnouncement("");
    }, [scopeKey]);

    useEffect(() => {
        return () => {
            if (timerRef.current !== undefined) globalThis.clearTimeout(timerRef.current);
        };
    }, []);

    const actorReactor = useCallback((): ReactionActor => {
        const current = optionsRef.current;
        return {
            kind: "account",
            name: null,
            operator_actor_id: current.actorId,
            operator_name: current.actorName.trim() === "" ? null : current.actorName,
            participant_number: null,
        };
    }, []);

    const announceOwn = useCallback(
        (previous: string | null, next: string | null) => {
            if (sameChoice(previous, next)) return;
            const author = t("conversation.reactions.you");
            if (next === null) {
                setAnnouncement(t("conversation.reactions.announceRemove", { author }));
            } else if (previous === null) {
                setAnnouncement(
                    t("conversation.reactions.announceAdd", { author, emoji: next }),
                );
            } else {
                setAnnouncement(
                    t("conversation.reactions.announceChange", { author, emoji: next }),
                );
            }
        },
        [t],
    );

    const sendNext = useCallback(
        (messageId: string, flight: Flight, desired: ReactionChoice) => {
            const current = optionsRef.current;
            flight.inFlight = desired;
            const call =
                desired === null
                    ? removeMessageReaction(current.orgId, current.conversationId, messageId)
                    : setMessageReaction(
                          current.orgId,
                          current.conversationId,
                          messageId,
                          desired,
                      );
            void call
                .then((result) => {
                    const confirmed: MessageReactions = {
                        message_id: result.message_id,
                        reactions: result.reactions,
                        reactions_revision: result.revision,
                        can_react: result.can_react,
                    };
                    flight.confirmed = confirmed;
                    const confirmedOwn = ownReaction(result.reactions);
                    if (
                        flight.queued !== undefined &&
                        !sameChoice(flight.queued, desired)
                    ) {
                        const next = flight.queued;
                        flight.queued = undefined;
                        const optimistic = withOwnReaction(
                            result.reactions,
                            next,
                            actorReactor(),
                        );
                        current.patchOwnReactions(messageId, {
                            reactions: optimistic,
                            reactions_revision: result.revision,
                            can_react: result.can_react,
                        });
                        sendNext(messageId, flight, next);
                        return;
                    }
                    flight.inFlight = undefined;
                    flight.queued = undefined;
                    flightsRef.current.delete(messageId);
                    setPendingIds((previous) => {
                        const nextSet = new Set(previous);
                        nextSet.delete(messageId);
                        return nextSet;
                    });
                    current.patchReactions(confirmed);
                    announceOwn(flight.burstOwn, confirmedOwn);
                })
                .catch((failure: unknown) => {
                    flight.inFlight = undefined;
                    flight.queued = undefined;
                    flightsRef.current.delete(messageId);
                    setPendingIds((previous) => {
                        const nextSet = new Set(previous);
                        nextSet.delete(messageId);
                        return nextSet;
                    });
                    current.patchReactions(flight.confirmed);
                    setErrors((previous) => ({
                        ...previous,
                        [messageId]: { key: reactionErrorKey(failure), choice: desired },
                    }));
                });
        },
        [actorReactor, announceOwn],
    );

    const applyChoice = useCallback(
        (messageId: string, desired: ReactionChoice) => {
            const current = optionsRef.current;
            const message = messagesRef.current.find((item) => item.id === messageId);
            if (message === undefined) return;
            if (message.can_react === false) return;

            setErrors((previous) => {
                if (!(messageId in previous)) return previous;
                const next = { ...previous };
                delete next[messageId];
                return next;
            });

            const existing = flightsRef.current.get(messageId);
            const groups = messageReactionGroups(message);
            const optimistic = withOwnReaction(groups, desired, actorReactor());
            current.patchOwnReactions(messageId, {
                reactions: optimistic,
                reactions_revision: messageRevision(message),
                can_react: message.can_react ?? false,
            });

            if (existing !== undefined) {
                existing.queued = desired;
                return;
            }

            const flight: Flight = {
                inFlight: undefined,
                queued: undefined,
                burstOwn: ownReaction(groups),
                confirmed: {
                    message_id: messageId,
                    reactions: groups,
                    reactions_revision: messageRevision(message),
                    can_react: message.can_react ?? false,
                },
            };
            flightsRef.current.set(messageId, flight);
            setPendingIds((previous) => new Set(previous).add(messageId));
            sendNext(messageId, flight, desired);
        },
        [actorReactor, sendNext],
    );

    const choose = useCallback(
        (messageId: string, emoji: string) => {
            const message = messagesRef.current.find((item) => item.id === messageId);
            if (message === undefined) return;
            const own = ownReaction(messageReactionGroups(message));
            applyChoice(messageId, sameEmoji(own, emoji) ? null : emoji);
        },
        [applyChoice],
    );

    const retry = useCallback(
        (messageId: string) => {
            const error = errors[messageId];
            if (error === undefined) return;
            applyChoice(messageId, error.choice);
        },
        [applyChoice, errors],
    );

    const flushPending = useCallback(() => {
        const current = optionsRef.current;
        if (!current.ready) return;
        const ids: string[] = [];
        for (const [messageId, revision] of pendingRef.current) {
            const message = messagesRef.current.find((item) => item.id === messageId);
            if (message === undefined) {
                pendingRef.current.delete(messageId);
                continue;
            }
            if (revision > messageRevision(message)) ids.push(messageId);
            else pendingRef.current.delete(messageId);
        }
        if (ids.length === 0) return;
        if (fetchingRef.current) return;
        fetchingRef.current = true;

        void loadMessageReactions(current.orgId, current.conversationId, ids)
            .then((items) => {
                fetchingRef.current = false;
                const labels = labelsRef.current;
                for (const item of items) {
                    const before = messagesRef.current.find(
                        (entry) => entry.id === item.message_id,
                    );
                    const pendingRevision = pendingRef.current.get(item.message_id);
                    current.patchReactions(item);
                    if (before !== undefined) {
                        const text = diffAnnouncement(
                            messageReactionGroups(before),
                            item.reactions,
                            {
                                ...labels,
                                add: (author, emoji) =>
                                    t("conversation.reactions.announceAdd", {
                                        author,
                                        emoji,
                                    }),
                                change: (author, emoji) =>
                                    t("conversation.reactions.announceChange", {
                                        author,
                                        emoji,
                                    }),
                                remove: (author) =>
                                    t("conversation.reactions.announceRemove", { author }),
                            },
                        );
                        if (text !== "") setAnnouncement(text);
                    }
                    if (
                        pendingRevision !== undefined &&
                        item.reactions_revision >= pendingRevision
                    ) {
                        pendingRef.current.delete(item.message_id);
                    }
                }
                const stillPending = [...pendingRef.current.entries()].some(
                    ([messageId, revision]) => {
                        const message = messagesRef.current.find(
                            (item) => item.id === messageId,
                        );
                        return (
                            message !== undefined && revision > messageRevision(message)
                        );
                    },
                );
                if (stillPending) {
                    if (timerRef.current !== undefined) {
                        globalThis.clearTimeout(timerRef.current);
                    }
                    timerRef.current = globalThis.setTimeout(
                        () => flushPending(),
                        REACTION_DEBOUNCE_MS,
                    );
                }
            })
            .catch(() => {
                fetchingRef.current = false;
            });
    }, [t]);

    const scheduleFlush = useCallback(() => {
        if (timerRef.current !== undefined) globalThis.clearTimeout(timerRef.current);
        timerRef.current = globalThis.setTimeout(
            () => flushPending(),
            REACTION_DEBOUNCE_MS,
        );
    }, [flushPending]);

    const noteEvent = useCallback(
        (ref: ReactionEventRef) => {
            const current = optionsRef.current;
            if (ref.conversationId !== current.conversationId) return;
            const message = messagesRef.current.find((item) => item.id === ref.messageId);
            if (message !== undefined && ref.revision <= messageRevision(message)) {
                return;
            }
            const held = pendingRef.current.get(ref.messageId) ?? 0;
            if (ref.revision > held) pendingRef.current.set(ref.messageId, ref.revision);
            if (!current.ready) return;
            scheduleFlush();
        },
        [scheduleFlush],
    );

    useEffect(() => {
        if (options.ready) flushPending();
    }, [options.ready, options.messages, flushPending]);

    return { announcement, errors, pendingIds, choose, retry, noteEvent };
}

export function messageReactionGroups(message: ConversationMessage): ReactionGroup[] {
    return message.reactions ?? [];
}
