import {
    activeContactErrorCode,
    conversationChangedExisting,
    disconnectedIntegrationId,
    type ActiveContactAssistant,
    type ActiveContactChannel,
    type ActiveContactCheckBody,
    type ActiveContactCheckResult,
    type ActiveContactDestination,
    type ActiveContactErrorCode,
    type ActiveContactExisting,
    type ActiveContactExistingChoice,
    type ActiveContactListItem,
    type ActiveContactOpenBody,
    type ActiveContactSection,
    type ActiveContactTarget,
} from "../api/activeContact";
import type { TranslationKey } from "../i18n/catalog";
import { DEFAULT_PHONE_COUNTRY, type PhoneCountry } from "./phoneCountries";
import {
    formatNationalPhone,
    isCompletePhone,
    maxNationalDigits,
    toE164Phone,
} from "./phoneInput";

export const ACTIVE_CONTACT_SEARCH_DEBOUNCE_MS = 250;

export type ActiveContactPhoneDraft = {
    readonly country: PhoneCountry;
    readonly nationalDigits: string;
};

export type ActiveContactSelection =
    | {
          readonly kind: "contact";
          readonly id: string;
          readonly name: string;
          readonly phone?: string | null;
          readonly avatarUrl?: string | null;
      }
    | {
          readonly kind: "channel_contact";
          readonly id: string;
          readonly name: string;
          readonly phone?: string | null;
          readonly avatarUrl?: string | null;
          readonly originLabel?: string | null;
      }
    | {
          readonly kind: "colleague";
          readonly actorId: string;
          readonly name: string;
          readonly existingDirect?: boolean;
      }
    | {
          readonly kind: "new_number";
          readonly country?: PhoneCountry;
          readonly nationalDigits?: string;
      };

export type ActiveContactSelectedTarget =
    | {
          readonly kind: "contact";
          readonly id: string;
          readonly name: string;
          readonly phone: string | null;
          readonly avatarUrl: string | null;
      }
    | {
          readonly kind: "channel_contact";
          readonly id: string;
          readonly name: string;
          readonly phone: string | null;
          readonly avatarUrl: string | null;
          readonly originLabel: string | null;
      }
    | {
          readonly kind: "colleague";
          readonly actorId: string;
          readonly name: string;
          readonly existingDirect: boolean;
      }
    | { readonly kind: "phone" };

export type ActiveContactDestinationChoice =
    | { readonly kind: "personal" }
    | { readonly kind: "department"; readonly departmentId: string; readonly departmentName: string };

export type ActiveContactSearchStatus = "idle" | "loading" | "ready" | "error";

export type ActiveContactSearchState = {
    readonly query: string;
    readonly status: ActiveContactSearchStatus;
    readonly requestId: number;
    readonly moreRequestId: number;
    readonly sections: readonly ActiveContactSection[];
    readonly loadingMore: boolean;
    readonly error: unknown;
    readonly moreError: unknown;
};

export type ActiveContactErrorSource =
    | ActiveContactErrorCode
    | "incomplete"
    | "forbidden"
    | "not_found"
    | "generic";

export type ActiveContactErrorField = "phone" | "line" | "destination" | "target";

export type ActiveContactErrorCopy = {
    readonly titleKey: TranslationKey;
    readonly bodyKey: TranslationKey | null;
    readonly bodyNoAccessKey: TranslationKey | null;
    readonly actionKey: TranslationKey | null;
    readonly field: ActiveContactErrorField | null;
};

export type ActiveContactErrorInfo = ActiveContactErrorCopy & {
    readonly code: ActiveContactErrorSource;
    readonly status: number;
    readonly integrationId: string | null;
    readonly existing: ActiveContactExisting | null;
};

export const ACTIVE_CONTACT_ERROR_COPY: Record<ActiveContactErrorCode, ActiveContactErrorCopy> = {
    invalid_phone: {
        titleKey: "activeContact.errorIncomplete",
        bodyKey: null,
        bodyNoAccessKey: null,
        actionKey: null,
        field: "phone",
    },
    not_on_channel: {
        titleKey: "activeContact.errorNotOnWhatsApp",
        bodyKey: null,
        bodyNoAccessKey: null,
        actionKey: null,
        field: "phone",
    },
    channel_check_failed: {
        titleKey: "activeContact.errorCheckUnavailable",
        bodyKey: null,
        bodyNoAccessKey: null,
        actionKey: null,
        field: "phone",
    },
    channel_disconnected: {
        titleKey: "activeContact.errorLineDisconnected",
        bodyKey: null,
        bodyNoAccessKey: null,
        actionKey: "activeContact.chooseAnotherLine",
        field: "line",
    },
    not_compatible: {
        titleKey: "activeContact.noLineTitle",
        bodyKey: "activeContact.noLineBody",
        bodyNoAccessKey: "activeContact.noLineBodyNoAccess",
        actionKey: "activeContact.openChannels",
        field: "line",
    },
    rate_limited: {
        titleKey: "activeContact.errorRateLimited",
        bodyKey: null,
        bodyNoAccessKey: null,
        actionKey: null,
        field: "phone",
    },
    conversation_changed: {
        titleKey: "activeContact.existingChangedTitle",
        bodyKey: "activeContact.existingChangedBody",
        bodyNoAccessKey: null,
        actionKey: null,
        field: null,
    },
    actor_required: {
        titleKey: "activeContact.errorActorRequired",
        bodyKey: null,
        bodyNoAccessKey: null,
        actionKey: null,
        field: null,
    },
    assistant_unavailable: {
        titleKey: "activeContact.errorAssistantUnavailable",
        bodyKey: null,
        bodyNoAccessKey: null,
        actionKey: null,
        field: "destination",
    },
};

export const ACTIVE_CONTACT_LOCAL_ERROR_COPY: Record<
    "incomplete" | "forbidden" | "not_found" | "generic",
    ActiveContactErrorCopy
> = {
    incomplete: {
        titleKey: "activeContact.errorIncomplete",
        bodyKey: null,
        bodyNoAccessKey: null,
        actionKey: null,
        field: "phone",
    },
    forbidden: {
        titleKey: "activeContact.errorForbidden",
        bodyKey: null,
        bodyNoAccessKey: null,
        actionKey: null,
        field: null,
    },
    not_found: {
        titleKey: "activeContact.errorNotFound",
        bodyKey: null,
        bodyNoAccessKey: null,
        actionKey: null,
        field: null,
    },
    generic: {
        titleKey: "activeContact.errorGeneric",
        bodyKey: null,
        bodyNoAccessKey: null,
        actionKey: null,
        field: null,
    },
};

function errorStatus(error: unknown): number {
    if (error !== null && typeof error === "object" && "status" in error) {
        const status = (error as { status?: unknown }).status;
        if (typeof status === "number" && Number.isFinite(status)) return status;
    }
    return 0;
}

export function activeContactIncompleteError(): ActiveContactErrorInfo {
    return {
        code: "incomplete",
        status: 422,
        ...ACTIVE_CONTACT_LOCAL_ERROR_COPY.incomplete,
        integrationId: null,
        existing: null,
    };
}

export function activeContactErrorFrom(
    error: unknown,
    context: "check" | "open" = "open",
): ActiveContactErrorInfo {
    const status = errorStatus(error);
    const code = activeContactErrorCode(error);
    if (code !== null) {
        return {
            code,
            status,
            ...ACTIVE_CONTACT_ERROR_COPY[code],
            integrationId: code === "channel_disconnected" ? disconnectedIntegrationId(error) : null,
            existing: code === "conversation_changed" ? conversationChangedExisting(error) : null,
        };
    }
    if (status === 403) {
        return {
            code: "forbidden",
            status,
            ...ACTIVE_CONTACT_LOCAL_ERROR_COPY.forbidden,
            integrationId: null,
            existing: null,
        };
    }
    if (status === 404) {
        return {
            code: "not_found",
            status,
            ...ACTIVE_CONTACT_LOCAL_ERROR_COPY.not_found,
            integrationId: null,
            existing: null,
        };
    }
    if (context === "check") {
        return {
            code: "channel_check_failed",
            status,
            ...ACTIVE_CONTACT_ERROR_COPY.channel_check_failed,
            integrationId: null,
            existing: null,
        };
    }
    return {
        code: "generic",
        status,
        ...ACTIVE_CONTACT_LOCAL_ERROR_COPY.generic,
        integrationId: null,
        existing: null,
    };
}

export type ActiveContactCheckState =
    | { readonly status: "idle"; readonly requestId: number }
    | {
          readonly status: "checking";
          readonly requestId: number;
          readonly targetKey: string;
      }
    | {
          readonly status: "ready";
          readonly requestId: number;
          readonly targetKey: string;
          readonly result: ActiveContactCheckResult;
      }
    | {
          readonly status: "error";
          readonly requestId: number;
          readonly targetKey: string;
          readonly error: ActiveContactErrorInfo;
      };

export type ActiveContactOpenSuccess =
    | {
          readonly kind: "conversation";
          readonly conversationId: string;
          readonly outcome:
              | "created"
              | "reopened"
              | "taken_over"
              | "unchanged";
          readonly personal: boolean;
      }
    | { readonly kind: "internal"; readonly conversationId: string };

export type ActiveContactState = {
    readonly target: ActiveContactSelectedTarget | null;
    readonly phone: ActiveContactPhoneDraft;
    readonly destination: ActiveContactDestinationChoice;
    readonly integrationId: string | null;
    readonly withAssistant: boolean;
    readonly existingChoice: ActiveContactExistingChoice;
    readonly check: ActiveContactCheckState;
    readonly changed: boolean;
    readonly opening: boolean;
    readonly openRequestId: number;
    readonly openError: ActiveContactErrorInfo | null;
    readonly opened: ActiveContactOpenSuccess | null;
    readonly search: ActiveContactSearchState;
};

export type ActiveContactInitialOptions = {
    readonly country?: PhoneCountry;
    readonly destination?: ActiveContactDestinationChoice;
    readonly searchStatus?: ActiveContactSearchStatus;
};

export function initialActiveContactState(
    options: ActiveContactInitialOptions = {},
): ActiveContactState {
    const searchStatus = options.searchStatus ?? "idle";
    return {
        target: null,
        phone: { country: options.country ?? DEFAULT_PHONE_COUNTRY, nationalDigits: "" },
        destination: options.destination ?? { kind: "personal" },
        integrationId: null,
        withAssistant: false,
        existingChoice: "reopen",
        check: { status: "idle", requestId: 0 },
        changed: false,
        opening: false,
        openRequestId: 0,
        openError: null,
        opened: null,
        search: {
            query: "",
            status: searchStatus,
            requestId: 0,
            moreRequestId: 0,
            sections: [],
            loadingMore: false,
            error: null,
            moreError: null,
        },
    };
}

export type ActiveContactAction =
    | { type: "reset"; state?: ActiveContactState }
    | { type: "setQuery"; query: string }
    | { type: "searchStarted"; requestId: number; query: string }
    | {
          type: "searchSucceeded";
          requestId: number;
          query: string;
          sections: readonly ActiveContactSection[];
      }
    | { type: "searchFailed"; requestId: number; query: string; error: unknown }
    | { type: "moreStarted"; requestId: number; query: string; source: string }
    | {
          type: "moreSucceeded";
          requestId: number;
          query: string;
          source: string;
          sections: readonly ActiveContactSection[];
      }
    | { type: "moreFailed"; requestId: number; query: string; source: string; error: unknown }
    | {
          type: "selectTarget";
          target: ActiveContactSelectedTarget;
          phone?: ActiveContactPhoneDraft;
      }
    | { type: "clearTarget" }
    | { type: "setDestination"; destination: ActiveContactDestinationChoice }
    | { type: "setIntegration"; integrationId: string | null }
    | { type: "setWithAssistant"; enabled: boolean }
    | { type: "setExistingChoice"; choice: ActiveContactExistingChoice }
    | { type: "setPhone"; country: PhoneCountry; nationalDigits: string }
    | { type: "localError"; error: ActiveContactErrorInfo }
    | { type: "checkStarted"; requestId: number; targetKey: string }
    | {
          type: "checkSucceeded";
          requestId: number;
          targetKey: string;
          result: ActiveContactCheckResult;
      }
    | {
          type: "checkFailed";
          requestId: number;
          targetKey: string;
          error: ActiveContactErrorInfo;
      }
    | { type: "openStarted"; requestId: number; targetKey: string }
    | {
          type: "openSucceeded";
          requestId: number;
          targetKey: string;
          opened: ActiveContactOpenSuccess;
      }
    | {
          type: "openFailed";
          requestId: number;
          targetKey: string;
          error: ActiveContactErrorInfo;
      }
    | {
          type: "conversationChanged";
          requestId: number;
          targetKey: string;
          error: ActiveContactErrorInfo;
          existing: ActiveContactExisting | null;
      };

export function activeContactTargetKey(state: Pick<ActiveContactState, "target" | "phone">): string {
    const target = state.target;
    if (target === null) return "none";
    if (target.kind === "contact") return `contact:${target.id}`;
    if (target.kind === "channel_contact") return `channel_contact:${target.id}`;
    if (target.kind === "colleague") return `colleague:${target.actorId}`;
    return `phone:${state.phone.country.iso2}:${state.phone.nationalDigits}`;
}

export function activeContactPhoneText(phone: ActiveContactPhoneDraft): string {
    return formatNationalPhone(phone.nationalDigits, phone.country);
}

export function activeContactPhoneE164(phone: ActiveContactPhoneDraft): string | null {
    if (!isCompletePhone(phone.country, phone.nationalDigits)) return null;
    return toE164Phone(phone.country, phone.nationalDigits);
}

export function activeContactSelectionTarget(
    selection: ActiveContactSelection,
    currentPhone: ActiveContactPhoneDraft,
): { target: ActiveContactSelectedTarget; phone: ActiveContactPhoneDraft } {
    if (selection.kind === "contact") {
        return {
            target: {
                kind: "contact",
                id: selection.id,
                name: selection.name,
                phone: selection.phone ?? null,
                avatarUrl: selection.avatarUrl ?? null,
            },
            phone: currentPhone,
        };
    }
    if (selection.kind === "channel_contact") {
        return {
            target: {
                kind: "channel_contact",
                id: selection.id,
                name: selection.name,
                phone: selection.phone ?? null,
                avatarUrl: selection.avatarUrl ?? null,
                originLabel: selection.originLabel ?? null,
            },
            phone: currentPhone,
        };
    }
    if (selection.kind === "colleague") {
        return {
            target: {
                kind: "colleague",
                actorId: selection.actorId,
                name: selection.name,
                existingDirect: selection.existingDirect ?? false,
            },
            phone: currentPhone,
        };
    }
    return {
        target: { kind: "phone" },
        phone: {
            country: selection.country ?? currentPhone.country,
            nationalDigits: selection.nationalDigits ?? "",
        },
    };
}

export function activeContactSelectionFromItem(
    item: ActiveContactListItem,
): ActiveContactSelection | null {
    if (item.target.kind === "contact") {
        return {
            kind: "contact",
            id: item.target.id,
            name: item.name,
            phone: item.phone ?? null,
            avatarUrl: item.avatar_url ?? null,
        };
    }
    if (item.target.kind === "channel_contact") {
        return {
            kind: "channel_contact",
            id: item.target.id,
            name: item.name,
            phone: item.phone ?? null,
            avatarUrl: item.avatar_url ?? null,
            originLabel: item.origins[0]?.label ?? null,
        };
    }
    return null;
}

export function activeContactCheckResult(state: ActiveContactState): ActiveContactCheckResult | null {
    return state.check.status === "ready" ? state.check.result : null;
}

export function activeContactExisting(state: ActiveContactState): ActiveContactExisting | null {
    return activeContactCheckResult(state)?.existing ?? null;
}

export function activeContactChannels(state: ActiveContactState): readonly ActiveContactChannel[] {
    return activeContactCheckResult(state)?.channels ?? [];
}

export function activeContactAssistant(state: ActiveContactState): ActiveContactAssistant | null {
    return activeContactCheckResult(state)?.assistant ?? null;
}

export function activeContactError(state: ActiveContactState): ActiveContactErrorInfo | null {
    if (state.openError !== null) return state.openError;
    if (state.check.status === "error") return state.check.error;
    return null;
}

export function activeContactEffectiveIntegrationId(state: ActiveContactState): string | null {
    if (state.integrationId !== null) return state.integrationId;
    const selected = activeContactCheckResult(state)?.channels.find((channel) => channel.selected);
    return selected?.integration_id ?? null;
}

export function activeContactCanSubmit(state: ActiveContactState): boolean {
    if (state.opening || state.opened !== null) return false;
    const target = state.target;
    if (target === null) return false;
    if (target.kind === "colleague") return target.actorId.trim() !== "";
    if (target.kind === "phone") return activeContactPhoneE164(state.phone) !== null;
    return true;
}

function activeContactApiDestination(
    destination: ActiveContactDestinationChoice,
): ActiveContactDestination {
    if (destination.kind === "personal") return { kind: "personal" };
    return { kind: "department", department_id: destination.departmentId };
}

export function activeContactApiTarget(state: ActiveContactState): ActiveContactTarget | null {
    const target = state.target;
    if (target === null || target.kind === "colleague") return null;
    if (target.kind === "contact") return { kind: "contact", id: target.id };
    if (target.kind === "channel_contact") return { kind: "channel_contact", id: target.id };
    const phone = activeContactPhoneE164(state.phone);
    return phone === null ? null : { kind: "phone", phone };
}

export function buildActiveContactCheckBody(
    state: ActiveContactState,
): ActiveContactCheckBody | null {
    const target = activeContactApiTarget(state);
    if (target === null) return null;
    return {
        target,
        integration_id: state.integrationId,
        destination: activeContactApiDestination(state.destination),
    };
}

export function buildActiveContactOpenBody(state: ActiveContactState): ActiveContactOpenBody | null {
    const target = activeContactApiTarget(state);
    if (target === null) return null;
    const existing = activeContactExisting(state);
    const choice: ActiveContactExistingChoice =
        state.destination.kind === "department" ? "reopen" : state.existingChoice;
    const body: ActiveContactOpenBody = {
        target,
        integration_id: activeContactEffectiveIntegrationId(state),
        destination: activeContactApiDestination(state.destination),
        existing: choice,
        with_assistant: state.destination.kind === "department" && state.withAssistant,
    };
    if (existing !== null && choice === "reopen") {
        return { ...body, expected_version: existing.version };
    }
    return body;
}

export function mergeActiveContactSections(
    current: readonly ActiveContactSection[],
    incoming: readonly ActiveContactSection[],
): readonly ActiveContactSection[] {
    if (incoming.length === 0) return current;
    const merged: ActiveContactSection[] = current.map((section) => ({
        ...section,
        items: [...section.items],
    }));
    for (const next of incoming) {
        const index = merged.findIndex((section) => section.source === next.source);
        if (index === -1) {
            merged.push({ ...next, items: [...next.items] });
            continue;
        }
        const existing = merged[index];
        if (existing === undefined) continue;
        const seen = new Set(existing.items.map((item) => `${item.target.kind}:${item.target.id}`));
        const items = [...existing.items];
        for (const item of next.items) {
            const key = `${item.target.kind}:${item.target.id}`;
            if (seen.has(key)) continue;
            seen.add(key);
            items.push(item);
        }
        merged[index] = {
            ...existing,
            label: next.label.trim() === "" ? existing.label : next.label,
            items,
            next_cursor: next.next_cursor ?? null,
        };
    }
    return merged;
}

function invalidated(
    state: ActiveContactState,
    patch: Partial<
        Pick<
            ActiveContactState,
            "target" | "phone" | "destination" | "integrationId" | "withAssistant"
        >
    >,
): ActiveContactState {
    return {
        ...state,
        ...patch,
        existingChoice: "reopen",
        check: { status: "idle", requestId: 0 },
        changed: false,
        opening: false,
        openRequestId: 0,
        openError: null,
        opened: null,
    };
}

function searchQueryMatches(state: ActiveContactState, query: string): boolean {
    return state.search.query === query;
}

export function activeContactReducer(
    state: ActiveContactState,
    action: ActiveContactAction,
): ActiveContactState {
    switch (action.type) {
        case "reset":
            return action.state ?? initialActiveContactState();
        case "setQuery": {
            if (action.query === state.search.query) return state;
            return {
                ...state,
                search: {
                    ...state.search,
                    query: action.query,
                    status: "loading",
                    requestId: 0,
                    moreRequestId: 0,
                    sections: [],
                    loadingMore: false,
                    error: null,
                    moreError: null,
                },
            };
        }
        case "searchStarted": {
            if (!searchQueryMatches(state, action.query)) return state;
            return {
                ...state,
                search: {
                    ...state.search,
                    status: "loading",
                    requestId: action.requestId,
                    moreRequestId: 0,
                    sections: [],
                    loadingMore: false,
                    error: null,
                    moreError: null,
                },
            };
        }
        case "searchSucceeded": {
            if (!searchQueryMatches(state, action.query)) return state;
            if (state.search.status !== "loading" || state.search.requestId !== action.requestId) {
                return state;
            }
            return {
                ...state,
                search: {
                    ...state.search,
                    status: "ready",
                    sections: action.sections,
                    error: null,
                    loadingMore: false,
                    moreRequestId: 0,
                },
            };
        }
        case "searchFailed": {
            if (!searchQueryMatches(state, action.query)) return state;
            if (state.search.status !== "loading" || state.search.requestId !== action.requestId) {
                return state;
            }
            return {
                ...state,
                search: {
                    ...state.search,
                    status: "error",
                    sections: [],
                    error: action.error,
                    loadingMore: false,
                    moreRequestId: 0,
                },
            };
        }
        case "moreStarted": {
            if (!searchQueryMatches(state, action.query)) return state;
            if (state.search.status !== "ready" || state.search.loadingMore) return state;
            return {
                ...state,
                search: {
                    ...state.search,
                    loadingMore: true,
                    moreRequestId: action.requestId,
                    moreError: null,
                },
            };
        }
        case "moreSucceeded": {
            if (!searchQueryMatches(state, action.query)) return state;
            if (!state.search.loadingMore || state.search.moreRequestId !== action.requestId) {
                return state;
            }
            return {
                ...state,
                search: {
                    ...state.search,
                    sections: mergeActiveContactSections(state.search.sections, action.sections),
                    loadingMore: false,
                    moreRequestId: 0,
                    moreError: null,
                },
            };
        }
        case "moreFailed": {
            if (!searchQueryMatches(state, action.query)) return state;
            if (!state.search.loadingMore || state.search.moreRequestId !== action.requestId) {
                return state;
            }
            return {
                ...state,
                search: {
                    ...state.search,
                    loadingMore: false,
                    moreRequestId: 0,
                    moreError: action.error,
                },
            };
        }
        case "selectTarget": {
            return invalidated(state, {
                target: action.target,
                phone: action.phone ?? state.phone,
                integrationId: null,
                withAssistant: false,
            });
        }
        case "clearTarget": {
            return invalidated(state, {
                target: null,
                integrationId: null,
                withAssistant: false,
            });
        }
        case "setDestination": {
            const same =
                action.destination.kind === "personal"
                    ? state.destination.kind === "personal"
                    : state.destination.kind === "department" &&
                      state.destination.departmentId === action.destination.departmentId;
            if (same) return state;
            return invalidated(state, {
                destination: action.destination,
                withAssistant:
                    action.destination.kind === "personal" ? false : state.withAssistant,
            });
        }
        case "setIntegration": {
            if (state.integrationId === action.integrationId) return state;
            return invalidated(state, { integrationId: action.integrationId });
        }
        case "setWithAssistant": {
            if (state.destination.kind !== "department") return state;
            if (state.withAssistant === action.enabled) return state;
            return { ...state, withAssistant: action.enabled };
        }
        case "setExistingChoice": {
            if (state.existingChoice === action.choice) return state;
            if (action.choice === "separate" && state.destination.kind === "department") {
                return state;
            }
            return { ...state, existingChoice: action.choice };
        }
        case "setPhone": {
            const digits = action.nationalDigits
                .replace(/\D/g, "")
                .slice(0, maxNationalDigits(action.country));
            const phone: ActiveContactPhoneDraft = {
                country: action.country,
                nationalDigits: digits,
            };
            const targetChanged = state.target?.kind !== "phone";
            return invalidated(state, {
                target: { kind: "phone" },
                phone,
                integrationId: targetChanged ? null : state.integrationId,
                withAssistant: targetChanged ? false : state.withAssistant,
            });
        }
        case "localError": {
            return {
                ...state,
                check: {
                    status: "error",
                    requestId: 0,
                    targetKey: activeContactTargetKey(state),
                    error: action.error,
                },
                changed: false,
                opening: false,
                openRequestId: 0,
                openError: null,
                opened: null,
            };
        }
        case "checkStarted": {
            if (action.targetKey !== activeContactTargetKey(state) || state.target === null) {
                return state;
            }
            return {
                ...state,
                check: {
                    status: "checking",
                    requestId: action.requestId,
                    targetKey: action.targetKey,
                },
                changed: false,
                openError: null,
                opened: null,
            };
        }
        case "checkSucceeded": {
            if (state.check.status !== "checking") return state;
            if (state.check.requestId !== action.requestId) return state;
            if (action.targetKey !== activeContactTargetKey(state)) return state;
            const result = action.result;
            const keepsIntegration =
                state.integrationId !== null &&
                result.channels.some((channel) => channel.integration_id === state.integrationId);
            const selected =
                result.channels.find((channel) => channel.selected) ?? null;
            const integrationId = keepsIntegration
                ? state.integrationId
                : (selected?.integration_id ?? null);
            const withAssistant =
                state.destination.kind === "department" &&
                state.withAssistant &&
                (result.assistant ?? null) !== null;
            return {
                ...state,
                integrationId,
                withAssistant,
                check: {
                    status: "ready",
                    requestId: action.requestId,
                    targetKey: action.targetKey,
                    result,
                },
                changed: false,
                openError: null,
                opened: null,
            };
        }
        case "checkFailed": {
            if (state.check.status !== "checking") return state;
            if (state.check.requestId !== action.requestId) return state;
            if (action.targetKey !== activeContactTargetKey(state)) return state;
            return {
                ...state,
                check: {
                    status: "error",
                    requestId: action.requestId,
                    targetKey: action.targetKey,
                    error: action.error,
                },
                changed: false,
                openError: null,
                opened: null,
            };
        }
        case "openStarted": {
            if (action.targetKey !== activeContactTargetKey(state) || state.target === null) {
                return state;
            }
            return {
                ...state,
                opening: true,
                openRequestId: action.requestId,
                openError: null,
                opened: null,
            };
        }
        case "openSucceeded": {
            if (!state.opening || state.openRequestId !== action.requestId) return state;
            if (action.targetKey !== activeContactTargetKey(state)) return state;
            return {
                ...state,
                opening: false,
                openRequestId: 0,
                openError: null,
                opened: action.opened,
                changed: false,
            };
        }
        case "openFailed": {
            if (!state.opening || state.openRequestId !== action.requestId) return state;
            if (action.targetKey !== activeContactTargetKey(state)) return state;
            return {
                ...state,
                opening: false,
                openRequestId: 0,
                openError: action.error,
                opened: null,
            };
        }
        case "conversationChanged": {
            if (!state.opening || state.openRequestId !== action.requestId) return state;
            if (action.targetKey !== activeContactTargetKey(state)) return state;
            const nextExisting = action.existing ?? action.error.existing;
            let check = state.check;
            if (check.status === "ready") {
                if (nextExisting !== null) {
                    check = {
                        ...check,
                        result: { ...check.result, existing: { ...nextExisting } },
                    };
                } else {
                    check = { status: "idle", requestId: 0 };
                }
            }
            return {
                ...state,
                check,
                changed: true,
                opening: false,
                openRequestId: 0,
                openError: action.error,
                opened: null,
            };
        }
    }
}
