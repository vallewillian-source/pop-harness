import { useCallback, useEffect, useReducer, useRef } from "react";
import {
    checkActiveContact,
    listActiveContactTargets,
    openActiveContact,
    type ActiveContactAssistant,
    type ActiveContactChannel,
    type ActiveContactCheckResult,
    type ActiveContactExisting,
    type ActiveContactExistingChoice,
    type ActiveContactListItem,
    type ActiveContactOpenedOutcome,
    type ActiveContactSection,
} from "../api/activeContact";
import { createInternalConversation } from "../api/internalChat";
import type { PhoneCountry } from "./phoneCountries";
import { applyPhoneTextEdit, maxNationalDigits, type PhoneTextEditResult } from "./phoneInput";
import {
    ACTIVE_CONTACT_SEARCH_DEBOUNCE_MS,
    activeContactAssistant,
    activeContactCanSubmit,
    activeContactChannels,
    activeContactCheckResult,
    activeContactEffectiveIntegrationId,
    activeContactError,
    activeContactErrorFrom,
    activeContactExisting,
    activeContactIncompleteError,
    activeContactPhoneE164,
    activeContactPhoneText,
    activeContactReducer,
    activeContactSelectionFromItem,
    activeContactSelectionTarget,
    activeContactTargetKey,
    buildActiveContactCheckBody,
    buildActiveContactOpenBody,
    initialActiveContactState,
    type ActiveContactAction,
    type ActiveContactCheckState,
    type ActiveContactDestinationChoice,
    type ActiveContactErrorInfo,
    type ActiveContactOpenSuccess,
    type ActiveContactSearchStatus,
    type ActiveContactSelection,
    type ActiveContactSelectedTarget,
    type ActiveContactState,
} from "./activeContactState";

export type ActiveContactClient = {
    listTargets: typeof listActiveContactTargets;
    check: typeof checkActiveContact;
    open: typeof openActiveContact;
    openInternal: typeof createInternalConversation;
};

export type UseActiveContactOptions = {
    enabled?: boolean;
    debounceMs?: number;
    pageSize?: number;
    country?: PhoneCountry;
    destination?: ActiveContactDestinationChoice;
    client?: Partial<ActiveContactClient>;
};

export type ActiveContactColleagueInput = {
    actorId: string;
    name: string;
    existingDirect?: boolean;
};

export type ActiveContactPhonePrefill = {
    country?: PhoneCountry;
    nationalDigits?: string;
};

export type UseActiveContactResult = {
    state: ActiveContactState;
    target: ActiveContactSelectedTarget | null;
    targetKey: string;
    phoneText: string;
    phoneCountry: PhoneCountry;
    phoneE164: string | null;
    query: string;
    sections: readonly ActiveContactSection[];
    searchStatus: ActiveContactSearchStatus;
    searchError: unknown;
    moreError: unknown;
    hasMore: boolean;
    loadingMore: boolean;
    checkStatus: ActiveContactCheckState["status"];
    checkResult: ActiveContactCheckResult | null;
    existing: ActiveContactExisting | null;
    channels: readonly ActiveContactChannel[];
    assistant: ActiveContactAssistant | null;
    changed: boolean;
    opening: boolean;
    error: ActiveContactErrorInfo | null;
    opened: ActiveContactOpenSuccess | null;
    destination: ActiveContactDestinationChoice;
    integrationId: string | null;
    effectiveIntegrationId: string | null;
    withAssistant: boolean;
    existingChoice: ActiveContactExistingChoice;
    canSubmit: boolean;
    setQuery: (query: string) => void;
    retrySearch: () => void;
    loadMore: (source?: string | null) => void;
    selectTarget: (selection: ActiveContactSelection) => Promise<ActiveContactCheckResult | null>;
    selectItem: (item: ActiveContactListItem) => Promise<ActiveContactCheckResult | null>;
    selectColleague: (person: ActiveContactColleagueInput) => Promise<ActiveContactCheckResult | null>;
    selectNewNumber: (prefill?: ActiveContactPhonePrefill) => Promise<ActiveContactCheckResult | null>;
    clearTarget: () => void;
    editPhone: (input: { text: string; caret: number }) => PhoneTextEditResult;
    setPhoneCountry: (country: PhoneCountry) => void;
    setDestination: (destination: ActiveContactDestinationChoice) => void;
    setIntegration: (integrationId: string | null) => void;
    setWithAssistant: (enabled: boolean) => void;
    setExistingChoice: (choice: ActiveContactExistingChoice) => void;
    requestCheck: () => Promise<ActiveContactCheckResult | null>;
    submit: () => Promise<ActiveContactOpenSuccess | null>;
    reset: () => void;
};

export function useActiveContact(
    orgId: string,
    options: UseActiveContactOptions = {},
): UseActiveContactResult {
    const enabled = options.enabled ?? true;
    const debounceMs = Math.max(0, options.debounceMs ?? ACTIVE_CONTACT_SEARCH_DEBOUNCE_MS);
    const pageSize = options.pageSize;
    const normalizedOrg = orgId.trim();

    const listTargetsRef = useRef(options.client?.listTargets ?? listActiveContactTargets);
    const checkFnRef = useRef(options.client?.check ?? checkActiveContact);
    const openFnRef = useRef(options.client?.open ?? openActiveContact);
    const openInternalFnRef = useRef(options.client?.openInternal ?? createInternalConversation);
    listTargetsRef.current = options.client?.listTargets ?? listActiveContactTargets;
    checkFnRef.current = options.client?.check ?? checkActiveContact;
    openFnRef.current = options.client?.open ?? openActiveContact;
    openInternalFnRef.current = options.client?.openInternal ?? createInternalConversation;

    const initialOptionsRef = useRef({
        country: options.country,
        destination: options.destination,
    });
    initialOptionsRef.current = {
        country: options.country,
        destination: options.destination,
    };
    const initialStateRef = useRef<ActiveContactState | null>(null);
    if (initialStateRef.current === null) {
        initialStateRef.current = initialActiveContactState({
            country: options.country,
            destination: options.destination,
            searchStatus: enabled && normalizedOrg !== "" ? "loading" : "idle",
        });
    }
    const [state, rawDispatch] = useReducer(activeContactReducer, initialStateRef.current);
    const stateRef = useRef(state);
    stateRef.current = state;
    const dispatch = useCallback(
        (action: ActiveContactAction): ActiveContactState => {
            const next = activeContactReducer(stateRef.current, action);
            stateRef.current = next;
            rawDispatch(action);
            return next;
        },
        [rawDispatch],
    );

    const mountedRef = useRef(true);
    const searchTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
    const searchAbortRef = useRef<AbortController | null>(null);
    const searchRequestRef = useRef(0);
    const moreRequestRef = useRef(0);
    const checkRequestRef = useRef(0);
    const checkAbortRef = useRef<AbortController | null>(null);
    const openRequestRef = useRef(0);
    const busyRef = useRef(false);
    const phoneCaretRef = useRef(0);

    useEffect(() => {
        mountedRef.current = true;
        return () => {
            mountedRef.current = false;
            searchRequestRef.current += 1;
            moreRequestRef.current += 1;
            checkRequestRef.current += 1;
            openRequestRef.current += 1;
            if (searchTimerRef.current !== null) {
                clearTimeout(searchTimerRef.current);
                searchTimerRef.current = null;
            }
            searchAbortRef.current?.abort();
            checkAbortRef.current?.abort();
        };
    }, []);

    const runSearch = useCallback(
        (query: string) => {
            if (!enabled || normalizedOrg === "") return;
            if (searchTimerRef.current !== null) {
                clearTimeout(searchTimerRef.current);
                searchTimerRef.current = null;
            }
            searchAbortRef.current?.abort();
            const requestId = ++searchRequestRef.current;
            const controller = new AbortController();
            searchAbortRef.current = controller;
            dispatch({ type: "searchStarted", requestId, query });
            void listTargetsRef
                .current(normalizedOrg, {
                    q: query,
                    limit: pageSize,
                    signal: controller.signal,
                })
                .then(
                    (result) => {
                        if (!mountedRef.current || requestId !== searchRequestRef.current) return;
                        dispatch({
                            type: "searchSucceeded",
                            requestId,
                            query,
                            sections: result.sections ?? [],
                        });
                    },
                    (failure: unknown) => {
                        if (!mountedRef.current || requestId !== searchRequestRef.current) return;
                        if (controller.signal.aborted) return;
                        dispatch({ type: "searchFailed", requestId, query, error: failure });
                    },
                )
                .finally(() => {
                    if (searchAbortRef.current === controller) searchAbortRef.current = null;
                });
        },
        [dispatch, enabled, normalizedOrg, pageSize],
    );

    useEffect(() => {
        if (!enabled || normalizedOrg === "") return;
        const query = state.search.query;
        searchRequestRef.current += 1;
        if (searchTimerRef.current !== null) {
            clearTimeout(searchTimerRef.current);
            searchTimerRef.current = null;
        }
        searchAbortRef.current?.abort();
        if (debounceMs === 0) {
            runSearch(query);
            return;
        }
        searchTimerRef.current = setTimeout(() => {
            searchTimerRef.current = null;
            runSearch(query);
        }, debounceMs);
        return () => {
            if (searchTimerRef.current !== null) {
                clearTimeout(searchTimerRef.current);
                searchTimerRef.current = null;
            }
        };
    }, [debounceMs, enabled, normalizedOrg, runSearch, state.search.query]);

    const setQuery = useCallback(
        (query: string) => {
            dispatch({ type: "setQuery", query });
        },
        [dispatch],
    );

    const retrySearch = useCallback(() => {
        runSearch(stateRef.current.search.query);
    }, [runSearch]);

    const loadMore = useCallback(
        (source?: string | null) => {
            if (!enabled || normalizedOrg === "") return;
            const current = stateRef.current;
            if (current.search.status !== "ready" || current.search.loadingMore) return;
            const section =
                typeof source === "string" && source !== ""
                    ? current.search.sections.find((candidate) => candidate.source === source)
                    : current.search.sections.find(
                          (candidate) => (candidate.next_cursor ?? null) !== null,
                      );
            if (section === undefined) return;
            const cursor = section.next_cursor ?? null;
            if (cursor === null) return;
            const query = current.search.query;
            const requestId = ++moreRequestRef.current;
            const controller = new AbortController();
            const started = dispatch({
                type: "moreStarted",
                requestId,
                query,
                source: section.source,
            });
            if (!started.search.loadingMore || started.search.moreRequestId !== requestId) return;
            void listTargetsRef
                .current(normalizedOrg, {
                    q: query,
                    source: section.source,
                    cursor,
                    limit: pageSize,
                    signal: controller.signal,
                })
                .then(
                    (result) => {
                        if (!mountedRef.current || requestId !== moreRequestRef.current) return;
                        dispatch({
                            type: "moreSucceeded",
                            requestId,
                            query,
                            source: section.source,
                            sections: result.sections ?? [],
                        });
                    },
                    (failure: unknown) => {
                        if (!mountedRef.current || requestId !== moreRequestRef.current) return;
                        if (controller.signal.aborted) return;
                        dispatch({
                            type: "moreFailed",
                            requestId,
                            query,
                            source: section.source,
                            error: failure,
                        });
                    },
                );
        },
        [dispatch, enabled, normalizedOrg, pageSize],
    );

    const runCheck = useCallback(
        async (originState: ActiveContactState): Promise<ActiveContactCheckResult | null> => {
            const target = originState.target;
            if (target === null || target.kind === "colleague") return null;
            if (target.kind === "phone" && activeContactPhoneE164(originState.phone) === null) {
                dispatch({ type: "localError", error: activeContactIncompleteError() });
                return null;
            }
            const body = buildActiveContactCheckBody(originState);
            if (body === null || normalizedOrg === "") return null;
            checkAbortRef.current?.abort();
            const requestId = ++checkRequestRef.current;
            const targetKey = activeContactTargetKey(originState);
            const controller = new AbortController();
            checkAbortRef.current = controller;
            const started = dispatch({ type: "checkStarted", requestId, targetKey });
            if (started.check.status !== "checking" || started.check.requestId !== requestId) {
                return null;
            }
            try {
                const result = await checkFnRef.current(normalizedOrg, body, {
                    signal: controller.signal,
                });
                if (!mountedRef.current || requestId !== checkRequestRef.current) return null;
                const applied = dispatch({
                    type: "checkSucceeded",
                    requestId,
                    targetKey,
                    result,
                });
                if (applied.check.status !== "ready" || applied.check.requestId !== requestId) {
                    return null;
                }
                return result;
            } catch (failure: unknown) {
                if (!mountedRef.current || requestId !== checkRequestRef.current) return null;
                if (controller.signal.aborted) return null;
                dispatch({
                    type: "checkFailed",
                    requestId,
                    targetKey,
                    error: activeContactErrorFrom(failure, "check"),
                });
                return null;
            } finally {
                if (checkAbortRef.current === controller) checkAbortRef.current = null;
            }
        },
        [dispatch, normalizedOrg],
    );

    const selectTarget = useCallback(
        async (selection: ActiveContactSelection): Promise<ActiveContactCheckResult | null> => {
            checkRequestRef.current += 1;
            checkAbortRef.current?.abort();
            const current = stateRef.current;
            const mapped = activeContactSelectionTarget(selection, current.phone);
            const next = dispatch({
                type: "selectTarget",
                target: mapped.target,
                phone: mapped.phone,
            });
            phoneCaretRef.current = activeContactPhoneText(next.phone).length;
            if (selection.kind === "contact" || selection.kind === "channel_contact") {
                return runCheck(next);
            }
            return null;
        },
        [dispatch, runCheck],
    );

    const selectItem = useCallback(
        (item: ActiveContactListItem): Promise<ActiveContactCheckResult | null> => {
            const selection = activeContactSelectionFromItem(item);
            if (selection === null) return Promise.resolve(null);
            return selectTarget(selection);
        },
        [selectTarget],
    );

    const selectColleague = useCallback(
        (person: ActiveContactColleagueInput): Promise<ActiveContactCheckResult | null> =>
            selectTarget({
                kind: "colleague",
                actorId: person.actorId,
                name: person.name,
                existingDirect: person.existingDirect,
            }),
        [selectTarget],
    );

    const selectNewNumber = useCallback(
        (prefill?: ActiveContactPhonePrefill): Promise<ActiveContactCheckResult | null> =>
            selectTarget({
                kind: "new_number",
                country: prefill?.country,
                nationalDigits: prefill?.nationalDigits,
            }),
        [selectTarget],
    );

    const clearTarget = useCallback(() => {
        checkRequestRef.current += 1;
        checkAbortRef.current?.abort();
        dispatch({ type: "clearTarget" });
    }, [dispatch]);

    const editPhone = useCallback(
        (input: { text: string; caret: number }): PhoneTextEditResult => {
            const current = stateRef.current;
            const previousText = activeContactPhoneText(current.phone);
            const previousCaret = Math.max(0, Math.min(phoneCaretRef.current, previousText.length));
            const result = applyPhoneTextEdit(
                { text: previousText, caret: previousCaret },
                { text: input.text, caret: input.caret },
                current.phone.country,
            );
            checkRequestRef.current += 1;
            checkAbortRef.current?.abort();
            dispatch({
                type: "setPhone",
                country: result.country,
                nationalDigits: result.nationalDigits,
            });
            phoneCaretRef.current = result.caret;
            return result;
        },
        [dispatch],
    );

    const setPhoneCountry = useCallback(
        (country: PhoneCountry) => {
            const current = stateRef.current;
            const nationalDigits = current.phone.nationalDigits.slice(
                0,
                maxNationalDigits(country),
            );
            checkRequestRef.current += 1;
            checkAbortRef.current?.abort();
            const next = dispatch({ type: "setPhone", country, nationalDigits });
            phoneCaretRef.current = activeContactPhoneText(next.phone).length;
        },
        [dispatch],
    );

    const setDestination = useCallback(
        (destination: ActiveContactDestinationChoice) => {
            checkRequestRef.current += 1;
            checkAbortRef.current?.abort();
            dispatch({ type: "setDestination", destination });
        },
        [dispatch],
    );

    const setIntegration = useCallback(
        (integrationId: string | null) => {
            checkRequestRef.current += 1;
            checkAbortRef.current?.abort();
            dispatch({ type: "setIntegration", integrationId });
        },
        [dispatch],
    );

    const setWithAssistant = useCallback(
        (enabledValue: boolean) => {
            dispatch({ type: "setWithAssistant", enabled: enabledValue });
        },
        [dispatch],
    );

    const setExistingChoice = useCallback(
        (choice: ActiveContactExistingChoice) => {
            dispatch({ type: "setExistingChoice", choice });
        },
        [dispatch],
    );

    const requestCheck = useCallback((): Promise<ActiveContactCheckResult | null> => {
        return runCheck(stateRef.current);
    }, [runCheck]);

    const openConversation = useCallback(
        async (originState: ActiveContactState): Promise<ActiveContactOpenSuccess | null> => {
            const body = buildActiveContactOpenBody(originState);
            if (body === null || normalizedOrg === "") return null;
            const targetKey = activeContactTargetKey(originState);
            const requestId = ++openRequestRef.current;
            const started = dispatch({ type: "openStarted", requestId, targetKey });
            if (!started.opening || started.openRequestId !== requestId) return null;
            try {
                const opened = await openFnRef.current(normalizedOrg, body);
                if (!mountedRef.current || requestId !== openRequestRef.current) return null;
                const success: ActiveContactOpenSuccess = {
                    kind: "conversation",
                    conversationId: opened.conversation_id,
                    outcome: opened.outcome as ActiveContactOpenedOutcome,
                    personal: opened.personal,
                };
                const next = dispatch({ type: "openSucceeded", requestId, targetKey, opened: success });
                if (next.opened === null) return null;
                return success;
            } catch (failure: unknown) {
                if (!mountedRef.current || requestId !== openRequestRef.current) return null;
                const error = activeContactErrorFrom(failure, "open");
                if (error.code === "conversation_changed") {
                    dispatch({
                        type: "conversationChanged",
                        requestId,
                        targetKey,
                        error,
                        existing: error.existing,
                    });
                } else {
                    dispatch({ type: "openFailed", requestId, targetKey, error });
                }
                return null;
            }
        },
        [dispatch, normalizedOrg],
    );

    const openColleague = useCallback(
        async (
            target: Extract<ActiveContactSelectedTarget, { kind: "colleague" }>,
        ): Promise<ActiveContactOpenSuccess | null> => {
            const actorId = target.actorId.trim();
            if (actorId === "" || normalizedOrg === "") return null;
            const originState = stateRef.current;
            const targetKey = activeContactTargetKey(originState);
            const requestId = ++openRequestRef.current;
            const started = dispatch({ type: "openStarted", requestId, targetKey });
            if (!started.opening || started.openRequestId !== requestId) return null;
            try {
                const conversation = await openInternalFnRef.current(normalizedOrg, {
                    participant_ids: [actorId],
                });
                if (!mountedRef.current || requestId !== openRequestRef.current) return null;
                const success: ActiveContactOpenSuccess = {
                    kind: "internal",
                    conversationId: conversation.id,
                };
                const next = dispatch({ type: "openSucceeded", requestId, targetKey, opened: success });
                if (next.opened === null) return null;
                return success;
            } catch (failure: unknown) {
                if (!mountedRef.current || requestId !== openRequestRef.current) return null;
                dispatch({
                    type: "openFailed",
                    requestId,
                    targetKey,
                    error: activeContactErrorFrom(failure, "open"),
                });
                return null;
            }
        },
        [dispatch, normalizedOrg],
    );

    const submit = useCallback(async (): Promise<ActiveContactOpenSuccess | null> => {
        if (busyRef.current) return null;
        busyRef.current = true;
        try {
            let current = stateRef.current;
            if (current.target === null) return null;
            if (current.target.kind === "colleague") {
                return await openColleague(current.target);
            }
            if (current.target.kind === "phone" && activeContactPhoneE164(current.phone) === null) {
                dispatch({ type: "localError", error: activeContactIncompleteError() });
                return null;
            }
            const hadPreview =
                current.check.status === "ready" &&
                current.check.targetKey === activeContactTargetKey(current);
            if (!hadPreview) {
                const checked = await runCheck(current);
                if (checked === null) return null;
                current = stateRef.current;
                if (checked.existing !== null) return null;
            }
            current = stateRef.current;
            return await openConversation(current);
        } finally {
            busyRef.current = false;
        }
    }, [dispatch, openColleague, openConversation, runCheck]);

    const reset = useCallback(() => {
        searchRequestRef.current += 1;
        moreRequestRef.current += 1;
        checkRequestRef.current += 1;
        openRequestRef.current += 1;
        searchAbortRef.current?.abort();
        checkAbortRef.current?.abort();
        if (searchTimerRef.current !== null) {
            clearTimeout(searchTimerRef.current);
            searchTimerRef.current = null;
        }
        busyRef.current = false;
        phoneCaretRef.current = 0;
        const initial = initialActiveContactState({
            country: initialOptionsRef.current.country,
            destination: initialOptionsRef.current.destination,
            searchStatus: enabled && normalizedOrg !== "" ? "loading" : "idle",
        });
        dispatch({ type: "reset", state: initial });
        if (enabled && normalizedOrg !== "") runSearch("");
    }, [dispatch, enabled, normalizedOrg, runSearch]);

    const checkResult = activeContactCheckResult(state);
    const canSubmit = activeContactCanSubmit(state);
    const hasMore = state.search.sections.some(
        (candidate) => (candidate.next_cursor ?? null) !== null,
    );

    return {
        state,
        target: state.target,
        targetKey: activeContactTargetKey(state),
        phoneText: activeContactPhoneText(state.phone),
        phoneCountry: state.phone.country,
        phoneE164: activeContactPhoneE164(state.phone),
        query: state.search.query,
        sections: state.search.sections,
        searchStatus: state.search.status,
        searchError: state.search.error,
        moreError: state.search.moreError,
        hasMore,
        loadingMore: state.search.loadingMore,
        checkStatus: state.check.status,
        checkResult,
        existing: activeContactExisting(state),
        channels: activeContactChannels(state),
        assistant: activeContactAssistant(state),
        changed: state.changed,
        opening: state.opening,
        error: activeContactError(state),
        opened: state.opened,
        destination: state.destination,
        integrationId: state.integrationId,
        effectiveIntegrationId: activeContactEffectiveIntegrationId(state),
        withAssistant: state.withAssistant,
        existingChoice: state.existingChoice,
        canSubmit,
        setQuery,
        retrySearch,
        loadMore,
        selectTarget,
        selectItem,
        selectColleague,
        selectNewNumber,
        clearTarget,
        editPhone,
        setPhoneCountry,
        setDestination,
        setIntegration,
        setWithAssistant,
        setExistingChoice,
        requestCheck,
        submit,
        reset,
    };
}
