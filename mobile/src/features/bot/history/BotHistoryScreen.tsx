import { useCallback, useEffect, useState } from "react";
import { View } from "react-native";
import { usePathname, useRouter } from "expo-router";
import { listThreads, type AssistantThread } from "@console/api/assistant";
import { ApiError } from "@console/api/client";
import { lastThreadByOrg } from "@console/components/assistant/threadMemory";
import { formatDate, formatTime } from "@console/i18n/format";
import { useI18n } from "../../../i18n";
import { IconChevronRight, IconPlus } from "../../../icons";
import { spacing } from "../../../theme";
import { AppText, Button, EmptyState, ListRow, Screen, Skeleton, Surface } from "../../../ui";
import { BotAvatar } from "../thread/BotAvatar";
import { BotHeader } from "../thread/BotHeader";
import { botHistoryPath, botThreadPath } from "./botPaths";
import { useNewThread } from "./useNewThread";

type LoadState = "loading" | "ready" | "error" | "disabled";

export type BotHistoryScreenProps = {
    orgId: string;
};

export function BotHistoryScreen({ orgId }: BotHistoryScreenProps) {
    const { translate } = useI18n();
    const router = useRouter();
    const pathname = usePathname();
    const [threads, setThreads] = useState<AssistantThread[]>([]);
    const [state, setState] = useState<LoadState>("loading");
    const [reloadKey, setReloadKey] = useState(0);
    const {
        start: startNew,
        creating,
        error: newError,
        disabled,
        clearError: clearNewError,
    } = useNewThread(orgId, "push");
    const onHistory = pathname.replace(/\/+$/, "") === botHistoryPath(orgId);

    useEffect(() => {
        if (!onHistory) return undefined;
        let alive = true;
        setState("loading");
        listThreads(orgId)
            .then((list) => {
                if (!alive) return;
                setThreads(Array.isArray(list?.items) ? list.items : []);
                setState("ready");
            })
            .catch((failure: unknown) => {
                if (!alive) return;
                if (failure instanceof ApiError && failure.status === 404) {
                    setState("disabled");
                } else {
                    setState("error");
                }
            });
        return () => {
            alive = false;
        };
    }, [onHistory, orgId, reloadKey]);

    const retry = useCallback(() => {
        clearNewError();
        setReloadKey((value) => value + 1);
    }, [clearNewError]);

    const selectThread = useCallback(
        (thread: AssistantThread) => {
            lastThreadByOrg.set(orgId, thread.id);
            router.push(botThreadPath(orgId, thread.id));
        },
        [orgId, router],
    );

    const effective: LoadState = disabled ? "disabled" : state;
    const selectedId = lastThreadByOrg.get(orgId) ?? null;
    const threadTitle = (thread: AssistantThread): string =>
        thread.title.trim() === "" ? translate("assistant.threadUntitled") : thread.title;
    const updatedLabel = (thread: AssistantThread): string =>
        translate("assistant.historyUpdated", {
            date: `${formatDate(thread.updated_at)} · ${formatTime(thread.updated_at)}`,
        });

    return (
        <Screen testID="bot-history-screen" header={<BotHeader />}>
            {effective === "disabled" ? (
                <EmptyState
                    testID="bot-history-disabled"
                    title={translate("assistant.disabledTitle")}
                    description={translate("assistant.disabledDescription")}
                />
            ) : (
                <>
                    <Button
                        testID="bot-new-conversation"
                        variant="primary"
                        fullWidth
                        loading={creating}
                        disabled={creating}
                        icon={<IconPlus size={16} />}
                        onPress={startNew}
                    >
                        {translate("assistant.newConversation")}
                    </Button>
                    {newError === null ? null : (
                        <AppText testID="bot-history-new-error" role="alert" tone="danger" variant="bodySm">
                            {newError}
                        </AppText>
                    )}
                    <View style={{ gap: spacing.md }}>
                        <AppText variant="labelCaps" tone="muted">
                            {translate("assistant.historyTitle")}
                        </AppText>
                        {effective === "loading" && threads.length === 0 ? (
                            <Surface
                                testID="bot-history-loading"
                                tone="card"
                                rounded="card"
                                padding="lg"
                                style={{ gap: spacing.lg }}
                            >
                                <Skeleton lines={2} />
                                <Skeleton lines={2} />
                                <Skeleton lines={2} />
                            </Surface>
                        ) : effective === "error" && threads.length === 0 ? (
                            <EmptyState
                                testID="bot-history-error"
                                tone="error"
                                title={translate("assistant.error")}
                                description={translate("assistant.historyEmpty")}
                                action={
                                    <Button testID="bot-history-retry" onPress={retry}>
                                        {translate("assistant.retry")}
                                    </Button>
                                }
                            />
                        ) : threads.length === 0 ? (
                            <EmptyState
                                testID="bot-history-empty"
                                title={translate("assistant.historyEmpty")}
                                description={translate("assistant.emptyDescription")}
                            />
                        ) : (
                            <Surface
                                testID="bot-history-list"
                                tone="card"
                                rounded="card"
                                padding="none"
                            >
                                {threads.map((thread, index) => (
                                    <ListRow
                                        key={thread.id}
                                        testID={`bot-thread-${thread.id}`}
                                        title={threadTitle(thread)}
                                        description={updatedLabel(thread)}
                                        selected={thread.id === selectedId}
                                        showDivider={index < threads.length - 1}
                                        leading={<BotAvatar size={32} />}
                                        trailing={<IconChevronRight size={16} />}
                                        onPress={() => selectThread(thread)}
                                    />
                                ))}
                            </Surface>
                        )}
                    </View>
                </>
            )}
        </Screen>
    );
}
