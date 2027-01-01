import {
    useCallback,
    useEffect,
    useId,
    useMemo,
    useRef,
    useState,
    type ChangeEvent,
} from "react";
import { useNavigate } from "react-router-dom";
import {
    IconAlertTriangle,
    IconPhone,
    SofaAvatar,
    SofaBanner,
    SofaButton,
    SofaInput,
    SofaModal,
    SofaRadio,
    SofaSelect,
    SofaSwitch,
} from "@sofacoding/sofa-ui";
import type { ActiveContactChannel } from "../../../api/activeContact";
import { listStructure } from "../../../api/structure";
import {
    findPhoneCountryByIso2,
    PHONE_COUNTRIES,
} from "../../../contacts/phoneCountries";
import type {
    ActiveContactDestinationChoice,
    ActiveContactOpenSuccess,
    ActiveContactSelection,
} from "../../../contacts/activeContactState";
import {
    useActiveContact,
    type ActiveContactClient,
} from "../../../contacts/useActiveContact";
import { usePeople } from "../../../hooks/usePeople";
import { useI18n } from "../../../i18n";
import { IconChat, IconChevronsUpDown, IconGlobe } from "../../shell/icons";
import { TargetPicker, type TargetPickerChoice } from "../targetPicker";
import { ExistingConversationCard } from "./ExistingConversationCard";
import { InfoExplainer } from "./InfoExplainer";
import {
    activeContactLineMissing,
    activeContactLookupKey,
    activeContactOpenedPath,
    activeContactPickerLabels,
    activeContactResultNeedsLine,
    buildActiveContactPicker,
} from "./logic";
import "./activeContactModal.css";

export type ActiveContactInitialContact = {
    readonly id: string;
    readonly name: string;
    readonly phone?: string | null;
    readonly avatarUrl?: string | null;
};

export type ActiveContactModalProps = {
    readonly orgId: string;
    readonly open: boolean;
    readonly onOpenChange: (open: boolean) => void;
    readonly onOpened?: (result: ActiveContactOpenSuccess) => void;
    readonly initialContact?: ActiveContactInitialContact | null;
    readonly canConfigureChannels?: boolean;
    readonly onOpenChannels?: () => void;
    readonly currentActorId?: string | null;
    readonly searchDebounceMs?: number;
    readonly pageSize?: number;
    readonly client?: Partial<ActiveContactClient>;
};

type DepartmentChoice = {
    readonly id: string;
    readonly name: string;
};

function focusElement(id: string): void {
    if (typeof document === "undefined") return;
    const element = document.getElementById(id);
    if (element instanceof HTMLElement) element.focus();
}

function sameDestination(
    left: ActiveContactDestinationChoice,
    right: ActiveContactDestinationChoice,
): boolean {
    if (left.kind === "personal") return right.kind === "personal";
    return right.kind === "department" && left.departmentId === right.departmentId;
}

function radioRowClass(selected: boolean): string {
    return selected
        ? "poph-ac__radio-row poph-ac__radio-row--selected"
        : "poph-ac__radio-row";
}

export function ActiveContactModal({
    orgId,
    open,
    onOpenChange,
    onOpened,
    initialContact = null,
    canConfigureChannels = false,
    onOpenChannels,
    currentActorId = null,
    searchDebounceMs,
    pageSize,
    client,
}: ActiveContactModalProps) {
    const { translate: t } = useI18n();
    const navigate = useNavigate();
    const baseId = useId();
    const phoneId = `${baseId}-phone`;
    const phoneErrorId = `${baseId}-phone-error`;
    const lineId = `${baseId}-line`;
    const lineErrorId = `${baseId}-line-error`;
    const departmentId = `${baseId}-department`;
    const destinationLabelId = `${baseId}-destination`;
    const targetErrorId = `${baseId}-target-error`;
    const changeTargetId = `${baseId}-change`;

    const active = useActiveContact(orgId, {
        enabled: open,
        debounceMs: searchDebounceMs,
        pageSize,
        destination: { kind: "personal" },
        client,
    });
    const peopleResult = usePeople(open ? orgId : null);

    const [departments, setDepartments] = useState<readonly DepartmentChoice[]>([]);
    const [lastChannels, setLastChannels] = useState<readonly ActiveContactChannel[]>([]);
    const [pickerAutoFocus, setPickerAutoFocus] = useState(false);

    const openRef = useRef(open);
    openRef.current = open;
    const wasOpenRef = useRef(false);
    const initialContactRef = useRef(initialContact);
    initialContactRef.current = initialContact;
    const primaryInFlightRef = useRef(false);
    const focusPhonePendingRef = useRef(false);
    const focusChangePendingRef = useRef(false);
    const pendingCaretRef = useRef<number | null>(null);

    const reset = active.reset;
    const selectTarget = active.selectTarget;

    useEffect(() => {
        if (!open) {
            if (!wasOpenRef.current) return;
            wasOpenRef.current = false;
            primaryInFlightRef.current = false;
            focusPhonePendingRef.current = false;
            focusChangePendingRef.current = false;
            pendingCaretRef.current = null;
            setPickerAutoFocus(false);
            setDepartments([]);
            setLastChannels([]);
            reset();
            return;
        }
        if (wasOpenRef.current) return;
        wasOpenRef.current = true;
        primaryInFlightRef.current = false;
        focusPhonePendingRef.current = false;
        focusChangePendingRef.current = false;
        pendingCaretRef.current = null;
        setPickerAutoFocus(false);
        setLastChannels([]);
        reset();
        const contact = initialContactRef.current;
        if (contact !== null && contact.id.trim() !== "") {
            const selection: ActiveContactSelection = {
                kind: "contact",
                id: contact.id,
                name: contact.name,
                phone: contact.phone ?? null,
                avatarUrl: contact.avatarUrl ?? null,
            };
            void selectTarget(selection);
        }
    }, [open, reset, selectTarget]);

    useEffect(() => {
        if (!open) return;
        let alive = true;
        listStructure("department", orgId).then(
            (items) => {
                if (!alive) return;
                setDepartments(
                    items
                        .filter((item) => item.status !== "archived")
                        .map((item) => ({ id: item.id, name: item.name })),
                );
            },
            () => {
                if (alive) setDepartments([]);
            },
        );
        return () => {
            alive = false;
        };
    }, [open, orgId]);

    useEffect(() => {
        if (active.channels.length > 0) setLastChannels(active.channels);
    }, [active.channels]);

    useEffect(() => {
        setLastChannels([]);
    }, [active.targetKey]);

    useEffect(() => {
        const caret = pendingCaretRef.current;
        if (caret === null) return;
        pendingCaretRef.current = null;
        const input = document.getElementById(phoneId);
        if (input instanceof HTMLInputElement) {
            input.focus();
            input.setSelectionRange(caret, caret);
        }
    }, [active.phoneText, phoneId]);

    useEffect(() => {
        if (active.target?.kind !== "phone") {
            focusPhonePendingRef.current = false;
            return;
        }
        if (!focusPhonePendingRef.current) return;
        focusPhonePendingRef.current = false;
        focusElement(phoneId);
    }, [active.target?.kind, phoneId]);

    useEffect(() => {
        if (!focusChangePendingRef.current) return;
        if (active.target === null || active.target.kind === "phone") return;
        focusChangePendingRef.current = false;
        focusElement(changeTargetId);
    }, [active.target, active.targetKey, changeTargetId]);

    const picker = useMemo(
        () =>
            buildActiveContactPicker({
                people: peopleResult.people,
                sections: active.sections,
                target: active.target,
                currentActorId,
                teamLabel: t("activeContact.sectionTeam"),
                orgLabel: t("activeContact.sectionOrgContacts"),
            }),
        [active.sections, active.target, currentActorId, peopleResult.people, t],
    );
    const pickerLabels = useMemo(() => activeContactPickerLabels(t), [t]);

    const finishOpened = useCallback(
        (result: ActiveContactOpenSuccess) => {
            onOpened?.(result);
            onOpenChange(false);
            navigate(activeContactOpenedPath(orgId, result), {
                state: { focusComposer: true },
            });
        },
        [navigate, onOpenChange, onOpened, orgId],
    );

    const handleOpenChange = (next: boolean) => {
        if (!next && active.opening) return;
        onOpenChange(next);
    };

    const handleCancel = () => {
        if (active.opening) return;
        onOpenChange(false);
    };

    const handleOpenChannels = () => {
        onOpenChange(false);
        if (onOpenChannels !== undefined) {
            onOpenChannels();
            return;
        }
        navigate(`/orgs/${encodeURIComponent(orgId)}/channels`);
    };

    const handleChangeTarget = () => {
        if (active.opening) return;
        setPickerAutoFocus(true);
        active.clearTarget();
        active.setQuery("");
    };

    const handlePhoneChange = (event: ChangeEvent<HTMLInputElement>) => {
        const input = event.currentTarget;
        const previous = active.phoneText;
        const result = active.editPhone({
            text: input.value,
            caret: input.selectionStart ?? input.value.length,
        });
        if (input.value !== result.text) input.value = result.text;
        if (result.text === previous) {
            pendingCaretRef.current = null;
            input.setSelectionRange(result.caret, result.caret);
            return;
        }
        pendingCaretRef.current = result.caret;
    };

    const handleCountryChange = (event: ChangeEvent<HTMLSelectElement>) => {
        const country = findPhoneCountryByIso2(event.target.value);
        if (country !== null) active.setPhoneCountry(country);
    };

    const handleDestinationChange = (next: ActiveContactDestinationChoice) => {
        if (sameDestination(active.destination, next)) return;
        active.setDestination(next);
        if (
            active.target !== null &&
            active.target.kind !== "colleague" &&
            (active.target.kind !== "phone" || active.phoneE164 !== null)
        ) {
            void active.requestCheck();
        }
    };

    const handleDepartmentRadio = () => {
        const first = departments[0];
        if (first === undefined) return;
        handleDestinationChange({
            kind: "department",
            departmentId: first.id,
            departmentName: first.name,
        });
    };

    const handleDepartmentSelect = (event: ChangeEvent<HTMLSelectElement>) => {
        const chosen = departments.find((item) => item.id === event.target.value);
        if (chosen === undefined) return;
        handleDestinationChange({
            kind: "department",
            departmentId: chosen.id,
            departmentName: chosen.name,
        });
    };

    const handleLineChange = (event: ChangeEvent<HTMLSelectElement>) => {
        const next = event.target.value;
        if (next === "" || next === active.effectiveIntegrationId) return;
        active.setIntegration(next);
        if (active.target !== null && active.target.kind !== "colleague") {
            void active.requestCheck();
        }
    };

    const handleChooseAnotherLine = () => {
        const error = active.error;
        const disconnectedId = error?.integrationId ?? null;
        const alternative = [...lastChannels, ...active.channels].find(
            (channel) => channel.integration_id !== disconnectedId,
        );
        if (alternative === undefined) {
            focusElement(lineId);
            return;
        }
        active.setIntegration(alternative.integration_id);
        void active.requestCheck();
    };

    const handlePickerSelect = (choice: TargetPickerChoice) => {
        setPickerAutoFocus(false);
        if (choice.kind === "new-number") {
            focusPhonePendingRef.current = true;
            void active.selectNewNumber();
            return;
        }
        if (choice.kind === "phone") {
            focusPhonePendingRef.current = true;
            void (async () => {
                await active.selectNewNumber({
                    country: choice.phone.country,
                    nationalDigits: choice.phone.nationalDigits,
                });
                await active.requestCheck();
            })();
            return;
        }
        const record = picker.lookup.get(
            activeContactLookupKey(choice.sectionId, choice.option.id),
        );
        if (record === undefined) return;
        if (record.kind === "colleague") {
            focusChangePendingRef.current = true;
            void active.selectColleague({
                actorId: record.actorId,
                name: record.name,
                existingDirect: false,
            });
            return;
        }
        focusChangePendingRef.current = true;
        void active.selectItem(record.item);
    };

    const handlePrimary = async () => {
        if (primaryInFlightRef.current || active.opening) return;
        const target = active.target;
        if (target === null) return;
        primaryInFlightRef.current = true;
        try {
            if (target.kind !== "colleague") {
                let preview =
                    active.checkStatus === "ready" ? active.checkResult : null;
                if (preview === null) {
                    preview = await active.requestCheck();
                    if (preview === null) return;
                    if (!openRef.current) return;
                    if (preview.existing !== null) return;
                    if (activeContactResultNeedsLine(preview)) {
                        focusElement(lineId);
                        return;
                    }
                } else {
                    if (preview.existing !== null) return;
                    if (activeContactLineMissing(active.channels, active.effectiveIntegrationId)) {
                        focusElement(lineId);
                        return;
                    }
                }
            }
            const opened = await active.submit();
            if (opened !== null && openRef.current) finishOpened(opened);
        } finally {
            primaryInFlightRef.current = false;
        }
    };

    const handleExistingAction = async (choice: "reopen" | "separate") => {
        if (primaryInFlightRef.current || active.opening) return;
        primaryInFlightRef.current = true;
        try {
            active.setExistingChoice(choice);
            const opened = await active.submit();
            if (opened !== null && openRef.current) finishOpened(opened);
        } finally {
            primaryInFlightRef.current = false;
        }
    };

    const target = active.target;
    const isColleague = target?.kind === "colleague";
    const isPhone = target?.kind === "phone";
    const existing = active.existing;
    const changed = active.changed || active.error?.code === "conversation_changed";
    const error = active.error;
    const code = error?.code ?? null;
    const phoneFieldError =
        error !== null &&
        (code === "invalid_phone" || code === "incomplete" || code === "not_on_channel");
    const errorChanged = code === "conversation_changed";
    const errorCheckUnavailable = code === "channel_check_failed";
    const errorRateLimited = code === "rate_limited";
    const errorLineDisconnected = code === "channel_disconnected";
    const errorNoLine = code === "not_compatible";
    const generalError =
        error !== null &&
        !phoneFieldError &&
        !errorChanged &&
        !errorCheckUnavailable &&
        !errorRateLimited &&
        !errorLineDisconnected &&
        !errorNoLine
            ? error
            : null;
    const checking = active.checkStatus === "checking";
    const channels = active.channels;
    const noCompatibleLine =
        target !== null &&
        !isColleague &&
        (errorNoLine || (active.checkStatus === "ready" && channels.length === 0));
    const showLine = target !== null && !isColleague && existing === null && channels.length > 0;
    const showDestination =
        target !== null && !isColleague && existing === null && !noCompatibleLine;
    const effectiveChannel =
        channels.find((channel) => channel.integration_id === active.effectiveIntegrationId) ??
        channels.find((channel) => channel.selected) ??
        null;
    const showSharedNotice = effectiveChannel === null || !effectiveChannel.personal_line;
    const pickerStatus =
        active.searchStatus === "error"
            ? "error"
            : active.searchStatus === "ready" && !peopleResult.loading
              ? "ready"
              : "loading";
    const previewContact = active.checkResult?.contact ?? null;
    const targetName =
        target !== null && (target.kind === "contact" || target.kind === "channel_contact")
            ? target.name.trim()
            : "";
    const targetPhone =
        target !== null && (target.kind === "contact" || target.kind === "channel_contact")
            ? (target.phone ?? "").trim()
            : "";
    const contactName = (previewContact?.name ?? "").trim() || targetName;
    const contactPhone =
        (previewContact?.phone ?? "").trim() || targetPhone || (isPhone ? active.phoneText : "");
    const disconnectedAlternatives = lastChannels.filter(
        (channel) => channel.integration_id !== (error?.integrationId ?? null),
    );
    const hasDisconnectedAlternative = disconnectedAlternatives.length > 0;
    const primaryBusy = checking || active.opening;

    const retryAction = (
        <SofaButton variant="subtle" size="sm" onClick={() => void handlePrimary()}>
            {t("activeContact.errorRetry")}
        </SofaButton>
    );

    const changedBanner = (
        <SofaBanner
            tone="warn"
            title={t("activeContact.existingChangedTitle")}
            className="poph-ac__banner"
        >
            {t("activeContact.existingChangedBody")}
        </SofaBanner>
    );

    const lineDisconnectedBanner =
        errorLineDisconnected && error !== null ? (
            <SofaBanner
                tone="warn"
                className="poph-ac__banner"
                action={
                    hasDisconnectedAlternative ? (
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            onClick={handleChooseAnotherLine}
                        >
                            {t("activeContact.chooseAnotherLine")}
                        </SofaButton>
                    ) : undefined
                }
            >
                {t(error.titleKey)}
            </SofaBanner>
        ) : null;

    const warnings = (
        <>
            {errorCheckUnavailable && error !== null && (
                <SofaBanner tone="warn" className="poph-ac__banner" action={retryAction}>
                    {t(error.titleKey)}
                </SofaBanner>
            )}
            {errorRateLimited && error !== null && (
                <SofaBanner tone="warn" className="poph-ac__banner">
                    {t(error.titleKey)}
                </SofaBanner>
            )}
            {generalError !== null && (
                <SofaBanner
                    tone={generalError.code === "assistant_unavailable" ? "warn" : "danger"}
                    className="poph-ac__banner"
                >
                    <span>{t(generalError.titleKey)}</span>
                    {generalError.bodyKey !== null && <span>{t(generalError.bodyKey)}</span>}
                </SofaBanner>
            )}
            {!showLine && lineDisconnectedBanner}
        </>
    );

    const targetField =
        target === null ? (
            <TargetPicker
                label={t("activeContact.fieldTarget")}
                labelInfo={
                    <InfoExplainer
                        label={t("activeContact.infoTarget.aria")}
                        text={t("activeContact.infoTarget")}
                    />
                }
                hint={t("activeContact.targetHint")}
                sections={picker.sections}
                labels={pickerLabels}
                query={active.query}
                onQueryChange={active.setQuery}
                status={pickerStatus}
                hasMore={active.hasMore}
                loadingMore={active.loadingMore}
                onLoadMore={() => active.loadMore()}
                onRetry={() => {
                    active.retrySearch();
                    if (peopleResult.error !== null) peopleResult.refresh();
                }}
                phoneCountry={active.phoneCountry}
                disabled={active.opening}
                autoFocus={pickerAutoFocus}
                onSelect={handlePickerSelect}
            />
        ) : target.kind === "colleague" ? (
            <div className="poph-ac__field">
                <div className="poph-ac__label-row">
                    <span className="poph-ac__label">{t("activeContact.fieldTarget")}</span>
                    <InfoExplainer
                        label={t("activeContact.infoTarget.aria")}
                        text={t("activeContact.infoTarget")}
                    />
                </div>
                <div className="poph-ac__selected-row">
                    <SofaAvatar
                        name={target.name}
                        size={32}
                        identity="members"
                        className="poph-ac__selected-avatar"
                    />
                    <span className="poph-ac__selected-text">
                        <span className="poph-ac__selected-name">{target.name}</span>
                    </span>
                    <SofaButton
                        id={changeTargetId}
                        variant="secondary"
                        size="sm"
                        disabled={active.opening}
                        onClick={handleChangeTarget}
                    >
                        {t("activeContact.change")}
                    </SofaButton>
                </div>
                <div className="poph-ac__info-block">
                    <IconChat size={16} aria-hidden="true" className="poph-ac__info-block-icon" />
                    <div className="poph-ac__info-block-text">
                        <p className="poph-ac__info-block-title">
                            {t("activeContact.colleagueBody", { name: target.name })}
                        </p>
                        {target.existingDirect && (
                            <p className="poph-ac__info-block-body">
                                {t("activeContact.colleagueExisting")}
                            </p>
                        )}
                    </div>
                </div>
            </div>
        ) : target.kind === "phone" ? (
            <div className="poph-ac__field">
                <div className="poph-ac__label-row">
                    <span className="poph-ac__label">{t("activeContact.fieldTarget")}</span>
                    <InfoExplainer
                        label={t("activeContact.infoTarget.aria")}
                        text={t("activeContact.infoTarget")}
                    />
                </div>
                <button
                    type="button"
                    className="poph-ac__selected-row poph-ac__selected-row--button"
                    disabled={active.opening}
                    onClick={handleChangeTarget}
                >
                    <span className="poph-ac__selected-icon" aria-hidden="true">
                        <IconPhone size={16} />
                    </span>
                    <span className="poph-ac__selected-text">
                        <span className="poph-ac__selected-name">
                            {t("activeContact.targetNewNumber")}
                        </span>
                    </span>
                    <IconChevronsUpDown
                        size={16}
                        aria-hidden="true"
                        className="poph-ac__selected-chevron"
                    />
                </button>
            </div>
        ) : (
            <div className="poph-ac__field">
                <div className="poph-ac__label-row">
                    <span className="poph-ac__label">{t("activeContact.fieldTarget")}</span>
                    <InfoExplainer
                        label={t("activeContact.infoTarget.aria")}
                        text={t("activeContact.infoTarget")}
                    />
                </div>
                <div className="poph-ac__selected-row">
                    <SofaAvatar
                        name={target.name.trim() !== "" ? target.name : targetPhone || "?"}
                        size={32}
                        className="poph-ac__selected-avatar"
                    />
                    <span className="poph-ac__selected-text">
                        <span className="poph-ac__selected-name">
                            {target.name.trim() !== ""
                                ? target.name
                                : targetPhone || t("activeContact.fieldTarget")}
                        </span>
                        {targetPhone !== "" && (
                            <span className="poph-ac__selected-meta">{targetPhone}</span>
                        )}
                    </span>
                    <SofaButton
                        id={changeTargetId}
                        variant="secondary"
                        size="sm"
                        disabled={active.opening}
                        onClick={handleChangeTarget}
                    >
                        {t("activeContact.change")}
                    </SofaButton>
                </div>
            </div>
        );

    const targetError =
        phoneFieldError && !isPhone && error !== null ? (
            <p className="poph-ac__field-error" role="alert" id={targetErrorId}>
                <IconAlertTriangle size={14} aria-hidden="true" />
                <span>{t(error.titleKey)}</span>
            </p>
        ) : null;

    const phoneField = isPhone ? (
        <div className="poph-ac__field">
            <div className="poph-ac__label-row">
                <label className="poph-ac__label" htmlFor={phoneId}>
                    {t("activeContact.fieldPhone")}
                </label>
                <InfoExplainer
                    label={t("activeContact.infoPhone.aria")}
                    text={t("activeContact.infoPhone")}
                />
            </div>
            <div className="poph-ac__phone-row">
                <SofaSelect
                    aria-label={t("activeContact.countryLabel")}
                    className="poph-ac__country"
                    value={active.phoneCountry.iso2}
                    disabled={active.opening}
                    onChange={handleCountryChange}
                >
                    {PHONE_COUNTRIES.map((country) => (
                        <option key={country.iso2} value={country.iso2}>
                            {country.name}
                        </option>
                    ))}
                </SofaSelect>
                <SofaInput
                    id={phoneId}
                    className="poph-ac__phone-input"
                    value={active.phoneText}
                    placeholder={t("activeContact.phonePlaceholder")}
                    inputMode="tel"
                    autoComplete="tel"
                    disabled={active.opening}
                    invalid={phoneFieldError}
                    aria-describedby={phoneFieldError ? phoneErrorId : undefined}
                    onChange={handlePhoneChange}
                    onKeyDown={(event) => {
                        if (event.key !== "Enter") return;
                        event.preventDefault();
                        void handlePrimary();
                    }}
                />
            </div>
            {phoneFieldError && error !== null && (
                <p className="poph-ac__field-error" role="alert" id={phoneErrorId}>
                    <IconAlertTriangle size={14} aria-hidden="true" />
                    <span>{t(error.titleKey)}</span>
                </p>
            )}
            {checking && !phoneFieldError && (
                <p className="poph-ac__status" role="status" aria-live="polite">
                    {t("activeContact.checking")}
                </p>
            )}
        </div>
    ) : null;

    const lineField = showLine ? (
        <div className="poph-ac__field">
            <div className="poph-ac__label-row">
                <label className="poph-ac__label" htmlFor={lineId}>
                    {t("activeContact.fieldLine")}
                </label>
                <InfoExplainer
                    label={t("activeContact.infoLine.aria")}
                    text={t("activeContact.infoLine")}
                />
            </div>
            <SofaSelect
                id={lineId}
                value={active.effectiveIntegrationId ?? ""}
                disabled={active.opening}
                invalid={errorLineDisconnected}
                aria-describedby={errorLineDisconnected ? lineErrorId : undefined}
                onChange={handleLineChange}
            >
                <option value="" disabled>
                    —
                </option>
                {channels.map((channel) => (
                    <option key={channel.integration_id} value={channel.integration_id}>
                        {channel.label}
                    </option>
                ))}
            </SofaSelect>
            {errorLineDisconnected && lineDisconnectedBanner !== null && (
                <div id={lineErrorId}>{lineDisconnectedBanner}</div>
            )}
        </div>
    ) : null;

    const destinationField = showDestination ? (
        <div
            className="poph-ac__field"
            role="radiogroup"
            aria-labelledby={destinationLabelId}
        >
            <div className="poph-ac__label-row">
                <span id={destinationLabelId} className="poph-ac__label">
                    {t("activeContact.fieldDestination")}
                </span>
                <InfoExplainer
                    label={t("activeContact.infoDestination.aria")}
                    text={t("activeContact.infoDestination")}
                    secondary={
                        showSharedNotice ? t("activeContact.infoDestinationShared") : undefined
                    }
                />
            </div>
            <div className="poph-ac__choices">
                <SofaRadio
                    name="poph-active-contact-destination"
                    value="personal"
                    className={radioRowClass(active.destination.kind === "personal")}
                    label={t("activeContact.destinationPersonal")}
                    description={t("activeContact.destinationPersonalHint")}
                    checked={active.destination.kind === "personal"}
                    disabled={active.opening}
                    onChange={() => handleDestinationChange({ kind: "personal" })}
                />
                <SofaRadio
                    name="poph-active-contact-destination"
                    value="department"
                    className={radioRowClass(active.destination.kind === "department")}
                    label={t("activeContact.destinationDepartment")}
                    description={t("activeContact.destinationDepartmentHint")}
                    checked={active.destination.kind === "department"}
                    disabled={active.opening || departments.length === 0}
                    onChange={handleDepartmentRadio}
                />
            </div>
            {active.destination.kind === "department" && (
                <div className="poph-ac__department">
                    <SofaSelect
                        id={departmentId}
                        aria-label={t("activeContact.destinationDepartment")}
                        value={active.destination.departmentId}
                        disabled={active.opening}
                        onChange={handleDepartmentSelect}
                    >
                        {departments.map((department) => (
                            <option key={department.id} value={department.id}>
                                {department.name}
                            </option>
                        ))}
                    </SofaSelect>
                    {active.assistant !== null && (
                        <div className="poph-ac__assistant">
                            <div className="poph-ac__label-row">
                                <span className="poph-ac__label">
                                    {t("activeContact.fieldAssistant")}
                                </span>
                                <InfoExplainer
                                    label={t("activeContact.infoAssistant.aria")}
                                    text={t("activeContact.infoAssistant")}
                                />
                            </div>
                            <SofaSwitch
                                label={active.assistant.name}
                                description={t("activeContact.infoAssistant")}
                                checked={active.withAssistant}
                                disabled={active.opening}
                                onChange={(event) =>
                                    active.setWithAssistant(event.target.checked)
                                }
                            />
                        </div>
                    )}
                </div>
            )}
        </div>
    ) : null;

    const noLineBlock = (
        <div className="poph-ac__no-line" role="alert">
            <span className="poph-ac__no-line-tile" aria-hidden="true">
                <IconAlertTriangle size={18} />
            </span>
            <p className="poph-ac__no-line-title">{t("activeContact.noLineTitle")}</p>
            <p className="poph-ac__no-line-body">
                {t(
                    canConfigureChannels
                        ? "activeContact.noLineBody"
                        : "activeContact.noLineBodyNoAccess",
                )}
            </p>
        </div>
    );

    const content = noCompatibleLine ? (
        noLineBlock
    ) : (
        <>
            {changed && existing === null && changedBanner}
            {targetField}
            {targetError}
            {target !== null && !isColleague && !isPhone && checking && (
                <p className="poph-ac__status" role="status" aria-live="polite">
                    {t("activeContact.checking")}
                </p>
            )}
            {phoneField}
            {warnings}
            {lineField}
            {destinationField}
            {existing !== null && (
                <>
                    {changed && changedBanner}
                    <ExistingConversationCard
                        existing={existing}
                        contactName={contactName}
                        contactPhone={contactPhone}
                        destination={active.destination}
                        busy={active.opening}
                        onReopen={() => void handleExistingAction("reopen")}
                        onSeparate={() => void handleExistingAction("separate")}
                    />
                </>
            )}
        </>
    );

    const footer = noCompatibleLine ? (
        <>
            <SofaButton
                variant="secondary"
                size="md"
                disabled={active.opening}
                onClick={handleCancel}
            >
                {t("activeContact.cancel")}
            </SofaButton>
            {canConfigureChannels && (
                <SofaButton
                    variant="primary"
                    size="md"
                    icon={<IconGlobe size={16} aria-hidden="true" />}
                    onClick={handleOpenChannels}
                >
                    {t("activeContact.openChannels")}
                </SofaButton>
            )}
        </>
    ) : existing !== null ? (
        <SofaButton
            variant="secondary"
            size="md"
            disabled={active.opening}
            onClick={handleCancel}
        >
            {t("activeContact.cancel")}
        </SofaButton>
    ) : isColleague ? (
        <>
            <SofaButton
                variant="secondary"
                size="md"
                disabled={active.opening}
                onClick={handleCancel}
            >
                {t("activeContact.cancel")}
            </SofaButton>
            <SofaButton
                variant="primary"
                size="md"
                icon={<IconChat size={16} aria-hidden="true" />}
                loading={active.opening}
                disabled={active.opening}
                onClick={() => void handlePrimary()}
            >
                {t("activeContact.colleagueOpen")}
            </SofaButton>
        </>
    ) : (
        <>
            <SofaButton
                variant="secondary"
                size="md"
                disabled={active.opening}
                onClick={handleCancel}
            >
                {t("activeContact.cancel")}
            </SofaButton>
            <SofaButton
                variant="primary"
                size="md"
                loading={primaryBusy}
                disabled={target === null || primaryBusy}
                aria-disabled={target === null || primaryBusy || undefined}
                onClick={() => void handlePrimary()}
            >
                {t("activeContact.open")}
            </SofaButton>
        </>
    );

    return (
        <SofaModal
            open={open}
            onOpenChange={handleOpenChange}
            title={t("activeContact.title")}
            closeLabel={t("activeContact.close")}
            size="md"
            className="poph-ac__modal"
            footer={footer}
        >
            <div className="poph-ac__content">{content}</div>
        </SofaModal>
    );
}
