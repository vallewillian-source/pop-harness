import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { View } from "react-native";
import type {
    ActiveContactChannel,
    ActiveContactDepartment,
    ActiveContactListItem,
} from "@console/api/activeContact";
import type {
    ActiveContactDestinationChoice,
    ActiveContactOpenSuccess,
    ActiveContactSelection,
} from "@console/contacts/activeContactState";
import {
    isCompletePhone,
    maxNationalDigits,
} from "@console/contacts/phoneInput";
import type { PhoneCountry } from "@console/contacts/phoneCountries";
import {
    useActiveContact,
    type ActiveContactClient,
} from "@console/contacts/useActiveContact";
import { useI18n } from "../../i18n";
import { IconChevronRight, IconRefresh, IconUsers } from "../../icons";
import { spacing, useTheme } from "../../theme";
import { AppText, Button, EmptyState, ListRow, Sheet } from "../../ui";
import { ActiveContactBanner } from "./ActiveContactBanner";
import {
    AssistantSwitch,
    ColleagueInfo,
    DepartmentField,
    DestinationChoices,
    LineField,
    PhoneDisplayRow,
    PhoneField,
    SelectedTargetRow,
    TargetPhoneBox,
} from "./ActiveContactFields";
import { ActiveContactPicker } from "./ActiveContactPicker";
import { ActiveContactExistingCard } from "./ActiveContactExistingCard";
import { FieldGroup, InfoOverlay, type ActiveContactInfoKey } from "./InfoTip";
import {
    formatPhoneDisplay,
    formatPhonePrefix,
    phoneDisplayCountry,
    phoneEditCaret,
    phoneQueryOption,
    type ActiveContactPerson,
} from "./activeContactView";

type Layer = "country" | "line" | "department" | "target" | null;

const EMPTY_PEOPLE: readonly ActiveContactPerson[] = [];
const EMPTY_DEPARTMENTS: readonly ActiveContactDepartment[] = [];
const EMPTY_CHANNELS: readonly ActiveContactChannel[] = [];

export type NewConversationSheetProps = {
    visible: boolean;
    orgId: string;
    onClose: () => void;
    onOpened?: (opened: ActiveContactOpenSuccess) => void;
    people?: readonly ActiveContactPerson[];
    departments?: readonly ActiveContactDepartment[];
    canConfigureChannels?: boolean;
    onOpenChannels?: () => void;
    initialSelection?: ActiveContactSelection | null;
    client?: Partial<ActiveContactClient>;
    debounceMs?: number;
    pageSize?: number;
    country?: PhoneCountry;
    destination?: ActiveContactDestinationChoice;
    activeContactAvailable?: boolean;
    onOpenGroup?: () => void;
};

export function NewConversationSheet({
    visible,
    orgId,
    onClose,
    onOpened,
    people = EMPTY_PEOPLE,
    departments = EMPTY_DEPARTMENTS,
    canConfigureChannels = false,
    onOpenChannels,
    initialSelection = null,
    client,
    debounceMs,
    pageSize,
    country,
    destination,
    activeContactAvailable = true,
    onOpenGroup,
}: NewConversationSheetProps) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    const colleagueOnly = !activeContactAvailable;
    const active = useActiveContact(orgId, {
        enabled: visible && !colleagueOnly,
        client,
        debounceMs,
        pageSize,
        country,
        destination,
    });
    const {
        reset,
        selectTarget,
        selectNewNumber,
        selectColleague,
        selectItem,
        clearTarget,
        editPhone,
        setPhoneCountry,
        setDestination,
        setIntegration,
        setWithAssistant,
        setExistingChoice,
        requestCheck,
        submit,
        setQuery,
    } = active;
    const [openInfo, setOpenInfo] = useState<ActiveContactInfoKey | null>(null);
    const [layer, setLayer] = useState<Layer>(null);
    const [channelsCache, setChannelsCache] = useState<{
        readonly key: string;
        readonly channels: readonly ActiveContactChannel[];
    }>({ key: "", channels: EMPTY_CHANNELS });
    const [pendingExisting, setPendingExisting] = useState<"primary" | "separate" | null>(null);
    const lastTriggerFocus = useRef<(() => void) | null>(null);
    const previousVisible = useRef(visible);
    const appliedInitial = useRef(false);
    const openedRef = useRef<ActiveContactOpenSuccess | null>(null);
    const onOpenedRef = useRef(onOpened);
    onOpenedRef.current = onOpened;
    const onCloseRef = useRef(onClose);
    onCloseRef.current = onClose;

    useEffect(() => {
        if (active.channels.length > 0) {
            setChannelsCache({ key: active.targetKey, channels: active.channels });
        }
    }, [active.channels, active.targetKey]);

    useEffect(() => {
        if (visible && !previousVisible.current) {
            reset();
            setOpenInfo(null);
            setLayer(null);
            setPendingExisting(null);
            setChannelsCache({ key: "", channels: EMPTY_CHANNELS });
        }
        if (!visible) {
            setOpenInfo(null);
            setLayer(null);
            setPendingExisting(null);
        }
        previousVisible.current = visible;
    }, [visible, reset]);

    useEffect(() => {
        if (!visible) {
            appliedInitial.current = false;
            return;
        }
        if (appliedInitial.current) return;
        if (colleagueOnly) return;
        appliedInitial.current = true;
        if (initialSelection !== null) {
            void selectTarget(initialSelection);
        }
    }, [visible, initialSelection, selectTarget, colleagueOnly]);

    useEffect(() => {
        if (!visible) {
            openedRef.current = null;
            return;
        }
        if (active.opened !== null && openedRef.current !== active.opened) {
            openedRef.current = active.opened;
            onOpenedRef.current?.(active.opened);
            onCloseRef.current();
        }
    }, [active.opened, visible]);

    const target = active.target;
    const phoneOption = useMemo(
        () =>
            colleagueOnly
                ? null
                : phoneQueryOption(active.query, active.phoneCountry),
        [colleagueOnly, active.query, active.phoneCountry],
    );
    const pickerVisible = target === null || layer === "target";
    const channels =
        active.channels.length > 0
            ? active.channels
            : channelsCache.key === active.targetKey
              ? channelsCache.channels
              : EMPTY_CHANNELS;
    const selectedLineId =
        active.integrationId ??
        channels.find((channel) => channel.selected)?.integration_id ??
        null;
    const error = active.error;
    const errorCode = error?.code ?? null;
    const noLine = errorCode === "not_compatible";
    const existing = active.existing;
    const existingVisible = existing !== null && !noLine;
    const colleague = target?.kind === "colleague";
    const previewReady =
        target !== null &&
        target.kind !== "colleague" &&
        (target.kind !== "phone" || active.phoneE164 !== null);
    const phoneFieldError =
        error !== null &&
        target?.kind === "phone" &&
        (error.code === "incomplete" ||
            error.code === "invalid_phone" ||
            error.code === "not_on_channel")
            ? t(error.titleKey)
            : undefined;
    const rawPhone =
        active.checkResult?.contact.phone ??
        (target?.kind === "contact" || target?.kind === "channel_contact"
            ? target.phone
            : active.phoneE164);
    const existingPhone =
        formatPhoneDisplay(rawPhone) ??
        formatPhonePrefix(active.phoneCountry, active.state.phone.nationalDigits);
    const existingCountry = phoneDisplayCountry(rawPhone, active.phoneCountry);
    const contactName =
        active.checkResult?.contact.name?.trim() ||
        (target !== null && target.kind !== "phone" && target.kind !== "colleague"
            ? target.name
            : existingPhone);
    const colleagueSubtitle = colleague
        ? (people.find((person) => person.actorId === target.actorId)?.subtitle ?? undefined)
        : undefined;

    const toggleInfo = (key: ActiveContactInfoKey, focusTrigger: () => void) => {
        if (openInfo === key) {
            setOpenInfo(null);
            return;
        }
        setOpenInfo(key);
        lastTriggerFocus.current = focusTrigger;
    };

    const closeInfo = (restoreFocus: boolean) => {
        if (openInfo === null) return;
        setOpenInfo(null);
        if (restoreFocus) lastTriggerFocus.current?.();
    };

    const requestClose = useCallback(() => {
        if (openInfo !== null) {
            setOpenInfo(null);
            lastTriggerFocus.current?.();
            return;
        }
        if (layer !== null) {
            setLayer(null);
            return;
        }
        onClose();
    }, [layer, onClose, openInfo]);

    const refreshPreview = (ready: boolean) => {
        if (!ready) return;
        void requestCheck();
    };

    const chooseNewNumber = () => {
        setOpenInfo(null);
        setLayer(null);
        void selectNewNumber();
    };

    const choosePhoneOption = () => {
        if (phoneOption === null) return;
        setOpenInfo(null);
        setLayer(null);
        void selectNewNumber({
            country: phoneOption.country,
            nationalDigits: phoneOption.nationalDigits,
        });
    };

    const choosePerson = (person: ActiveContactPerson) => {
        setOpenInfo(null);
        setLayer(null);
        void selectColleague({
            actorId: person.actorId,
            name: person.name,
            existingDirect: person.existingDirect ?? false,
        });
    };

    const chooseItem = (item: ActiveContactListItem) => {
        setOpenInfo(null);
        setLayer(null);
        void selectItem(item);
    };

    const changeTarget = () => {
        setOpenInfo(null);
        setLayer(null);
        setQuery("");
        clearTarget();
    };

    const openTargetLayer = () => {
        setOpenInfo(null);
        setQuery("");
        setLayer("target");
    };

    const changePhone = (next: string) => {
        const previous = active.phoneText;
        const caret = phoneEditCaret(previous, next);
        setOpenInfo(null);
        editPhone({ text: next, caret });
    };

    const blurPhone = () => {
        if (target?.kind !== "phone") return;
        if (active.state.phone.nationalDigits === "") return;
        if (active.checkStatus === "ready" || active.checkStatus === "checking") return;
        setOpenInfo(null);
        void requestCheck();
    };

    const chooseCountry = (nextCountry: PhoneCountry) => {
        setOpenInfo(null);
        setLayer(null);
        setPhoneCountry(nextCountry);
        const digits = active.state.phone.nationalDigits.slice(
            0,
            maxNationalDigits(nextCountry),
        );
        const ready =
            target !== null &&
            target.kind !== "colleague" &&
            (target.kind !== "phone" || isCompletePhone(nextCountry, digits));
        refreshPreview(ready);
    };

    const chooseLine = (channel: ActiveContactChannel) => {
        setOpenInfo(null);
        setLayer(null);
        const current = selectedLineId;
        if (channel.integration_id === current && active.checkStatus === "ready") return;
        setIntegration(channel.integration_id);
        refreshPreview(previewReady);
    };

    const choosePersonal = () => {
        setOpenInfo(null);
        setLayer(null);
        if (active.destination.kind === "personal") return;
        setDestination({ kind: "personal" });
        refreshPreview(previewReady);
    };

    const chooseDepartment = (department: ActiveContactDepartment) => {
        setOpenInfo(null);
        setLayer(null);
        if (
            active.destination.kind === "department" &&
            active.destination.departmentId === department.id
        ) {
            return;
        }
        setDestination({
            kind: "department",
            departmentId: department.id,
            departmentName: department.name,
        });
        refreshPreview(previewReady);
    };

    const toggleLayer = (next: Exclude<Layer, null>) => {
        setOpenInfo(null);
        setLayer(layer === next ? null : next);
    };

    const retryCheck = () => {
        setOpenInfo(null);
        void requestCheck();
    };

    const openLineLayer = () => {
        setOpenInfo(null);
        setLayer("line");
    };

    const primaryPress = () => {
        setOpenInfo(null);
        if (errorCode === "not_compatible") {
            onOpenChannels?.();
            return;
        }
        void submit();
    };

    const openExisting = async (action: "primary" | "separate") => {
        if (pendingExisting !== null) return;
        setOpenInfo(null);
        setPendingExisting(action);
        setExistingChoice(action === "separate" ? "separate" : "reopen");
        try {
            await submit();
        } finally {
            setPendingExisting(null);
        }
    };

    const renderBanner = (): ReactNode => {
        if (error === null) return null;
        const code = error.code;
        if (code === "not_compatible" || code === "conversation_changed") return null;
        if (
            target?.kind === "phone" &&
            (code === "incomplete" || code === "invalid_phone" || code === "not_on_channel")
        ) {
            return null;
        }
        if (code === "channel_check_failed") {
            return (
                <ActiveContactBanner
                    testID="active-contact-banner-channel_check_failed"
                    tone="warn"
                    body={t(error.titleKey)}
                    actionLabel={t("activeContact.errorRetry")}
                    onAction={retryCheck}
                />
            );
        }
        if (code === "channel_disconnected") {
            const another = channels.length > 1;
            return (
                <ActiveContactBanner
                    testID="active-contact-banner-channel_disconnected"
                    tone="warn"
                    body={t(error.titleKey)}
                    actionLabel={another ? t("activeContact.chooseAnotherLine") : undefined}
                    onAction={another ? openLineLayer : undefined}
                />
            );
        }
        if (code === "rate_limited") {
            return (
                <ActiveContactBanner
                    testID="active-contact-banner-rate_limited"
                    tone="warn"
                    body={t(error.titleKey)}
                />
            );
        }
        if (code === "assistant_unavailable") {
            return (
                <ActiveContactBanner
                    testID="active-contact-banner-assistant_unavailable"
                    tone="warn"
                    body={t(error.titleKey)}
                />
            );
        }
        if (code === "not_on_channel") {
            return (
                <ActiveContactBanner
                    testID="active-contact-banner-not_on_channel"
                    tone="danger"
                    body={t(error.titleKey)}
                />
            );
        }
        return (
            <ActiveContactBanner
                testID={`active-contact-banner-${code}`}
                tone="danger"
                body={t(error.titleKey)}
            />
        );
    };

    const showChangedBanner =
        existingVisible &&
        (errorCode === "conversation_changed" || (active.changed && errorCode === null));

    let body: ReactNode;
    if (existingVisible && existing !== null) {
        const separateAllowed =
            existing.scope !== "personal" && active.destination.kind === "personal";
        body = (
            <>
                <FieldGroup
                    testID="active-contact-field-phone"
                    label={t("activeContact.fieldPhone")}
                    infoKey="phone"
                    openInfo={openInfo}
                    onToggleInfo={toggleInfo}
                >
                    {target?.kind === "phone" ? (
                        <PhoneField
                            country={active.phoneCountry}
                            value={active.phoneText}
                            error={phoneFieldError}
                            countryOpen={layer === "country"}
                            onToggleCountry={() => toggleLayer("country")}
                            onSelectCountry={chooseCountry}
                            onChangeText={changePhone}
                            onBlur={blurPhone}
                            onSubmit={blurPhone}
                        />
                    ) : (
                        <PhoneDisplayRow country={existingCountry} value={existingPhone} />
                    )}
                </FieldGroup>
                {showChangedBanner ? (
                    <ActiveContactBanner
                        testID="active-contact-banner-conversation_changed"
                        tone="warn"
                        title={t("activeContact.existingChangedTitle")}
                        body={t("activeContact.existingChangedBody")}
                        icon={<IconRefresh size={16} color={tokens.pophAccentInk} />}
                    />
                ) : null}
                <ActiveContactExistingCard
                    existing={existing}
                    contactName={contactName}
                    phone={existingPhone}
                    separateAllowed={separateAllowed}
                    pending={pendingExisting}
                    onPrimary={() => void openExisting("primary")}
                    onSeparate={() => void openExisting("separate")}
                />
            </>
        );
    } else if (noLine) {
        const canOpenChannels = canConfigureChannels && onOpenChannels !== undefined;
        body = (
            <EmptyState
                testID="active-contact-error-block"
                tone="error"
                title={t("activeContact.noLineTitle")}
                description={t(
                    canOpenChannels
                        ? "activeContact.noLineBody"
                        : "activeContact.noLineBodyNoAccess",
                )}
            />
        );
    } else if (pickerVisible) {
        body = (
            <>
                <FieldGroup
                    testID="active-contact-field-target"
                    label={t("activeContact.fieldTarget")}
                    infoKey="target"
                    openInfo={openInfo}
                    onToggleInfo={toggleInfo}
                >
                    <ActiveContactPicker
                        active={active}
                        people={people}
                        phoneOption={phoneOption}
                        showHint={target === null && !colleagueOnly}
                        colleagueOnly={colleagueOnly}
                        onSelectPerson={choosePerson}
                        onSelectItem={chooseItem}
                        onSelectNewNumber={chooseNewNumber}
                        onSelectPhoneOption={choosePhoneOption}
                    />
                </FieldGroup>
                {onOpenGroup === undefined ? null : (
                    <ListRow
                        testID="active-contact-group"
                        title={t("internal.newGroup")}
                        description={t("internal.typeGroup")}
                        leading={<IconUsers size={18} color={tokens.popTextSecondary} />}
                        trailing={<IconChevronRight size={16} color={tokens.popTextMuted} />}
                        onPress={() => {
                            setOpenInfo(null);
                            setLayer(null);
                            onClose();
                            onOpenGroup();
                        }}
                    />
                )}
            </>
        );
    } else if (colleague && target !== null && target.kind === "colleague") {
        body = (
            <>
                <FieldGroup
                    testID="active-contact-field-target"
                    label={t("activeContact.fieldTarget")}
                    infoKey="target"
                    openInfo={openInfo}
                    onToggleInfo={toggleInfo}
                >
                    <SelectedTargetRow
                        name={target.name}
                        subtitle={colleagueSubtitle}
                        ringColor={tokens.popIdentityMembers}
                        onChange={changeTarget}
                    />
                </FieldGroup>
                <ColleagueInfo
                    name={target.name}
                    existingDirect={target.existingDirect}
                />
            </>
        );
    } else {
        const showLine = channels.length > 0 || active.checkStatus === "checking";
        const departmentChoice =
            active.destination.kind === "department" ? active.destination : null;
        body = (
            <>
                <FieldGroup
                    testID="active-contact-field-target"
                    label={t("activeContact.fieldTarget")}
                    infoKey="target"
                    openInfo={openInfo}
                    onToggleInfo={toggleInfo}
                >
                    {target?.kind === "phone" ? (
                        <TargetPhoneBox open={false} onPress={openTargetLayer} />
                    ) : target !== null ? (
                        <SelectedTargetRow
                            name={target.name}
                            subtitle={
                                formatPhoneDisplay(target.phone) ??
                                (target.kind === "channel_contact"
                                    ? target.originLabel
                                    : null) ??
                                undefined
                            }
                            onChange={changeTarget}
                        />
                    ) : null}
                </FieldGroup>
                {target?.kind === "phone" ? (
                    <FieldGroup
                        testID="active-contact-field-phone"
                        label={t("activeContact.fieldPhone")}
                        infoKey="phone"
                        openInfo={openInfo}
                        onToggleInfo={toggleInfo}
                    >
                        <PhoneField
                            country={active.phoneCountry}
                            value={active.phoneText}
                            error={phoneFieldError}
                            countryOpen={layer === "country"}
                            onToggleCountry={() => toggleLayer("country")}
                            onSelectCountry={chooseCountry}
                            onChangeText={changePhone}
                            onBlur={blurPhone}
                            onSubmit={blurPhone}
                        />
                    </FieldGroup>
                ) : null}
                {renderBanner()}
                {showLine ? (
                    <FieldGroup
                        testID="active-contact-field-line"
                        label={t("activeContact.fieldLine")}
                        infoKey="line"
                        openInfo={openInfo}
                        onToggleInfo={toggleInfo}
                    >
                        <LineField
                            channels={channels}
                            selectedId={selectedLineId}
                            loading={active.checkStatus === "checking"}
                            open={layer === "line"}
                            onToggle={() => toggleLayer("line")}
                            onSelect={chooseLine}
                        />
                    </FieldGroup>
                ) : null}
                <FieldGroup
                    testID="active-contact-field-destination"
                    label={t("activeContact.fieldDestination")}
                    infoKey="destination"
                    openInfo={openInfo}
                    onToggleInfo={toggleInfo}
                >
                    <DestinationChoices
                        destination={active.destination}
                        departments={departments}
                        onPersonal={choosePersonal}
                        onDepartment={chooseDepartment}
                    />
                    {departmentChoice !== null ? (
                        <DepartmentField
                            departments={departments}
                            selectedId={departmentChoice.departmentId}
                            open={layer === "department"}
                            onToggle={() => toggleLayer("department")}
                            onSelect={chooseDepartment}
                        />
                    ) : null}
                </FieldGroup>
                {departmentChoice !== null && active.assistant !== null ? (
                    <FieldGroup
                        testID="active-contact-field-assistant"
                        label={t("activeContact.fieldAssistant")}
                        infoKey="assistant"
                        openInfo={openInfo}
                        onToggleInfo={toggleInfo}
                    >
                        <AssistantSwitch
                            name={active.assistant.name}
                            checked={active.withAssistant}
                            onToggle={() => setWithAssistant(!active.withAssistant)}
                        />
                    </FieldGroup>
                ) : null}
            </>
        );
    }

    const cancelDisabled = active.opening || pendingExisting !== null;
    const cancelButton = (
        <Button
            testID="active-contact-cancel"
            variant="secondary"
            fullWidth
            disabled={cancelDisabled}
            onPress={onClose}
        >
            {t("activeContact.cancel")}
        </Button>
    );

    let footer: ReactNode;
    if (existingVisible) {
        footer = <View style={{ width: "100%" }}>{cancelButton}</View>;
    } else if (noLine) {
        const canOpenChannels = canConfigureChannels && onOpenChannels !== undefined;
        footer = (
            <View style={{ width: "100%", gap: spacing.md }}>
                {cancelButton}
                {canOpenChannels ? (
                    <Button
                        testID="active-contact-primary"
                        variant="primary"
                        fullWidth
                        onPress={primaryPress}
                    >
                        {t("activeContact.openChannels")}
                    </Button>
                ) : null}
            </View>
        );
    } else if (pickerVisible) {
        footer = (
            <View style={{ width: "100%", gap: spacing.md }}>
                {cancelButton}
                <Button
                    testID="active-contact-primary"
                    variant="primary"
                    fullWidth
                    disabled
                    onPress={primaryPress}
                >
                    {t("activeContact.open")}
                </Button>
            </View>
        );
    } else if (colleague) {
        footer = (
            <View style={{ width: "100%", gap: spacing.md }}>
                {cancelButton}
                <Button
                    testID="active-contact-primary"
                    variant="primary"
                    fullWidth
                    loading={active.opening}
                    disabled={!active.canSubmit || active.opening}
                    onPress={primaryPress}
                >
                    {t("activeContact.colleagueOpen")}
                </Button>
            </View>
        );
    } else {
        const checking = active.checkStatus === "checking";
        const busy = active.opening || checking;
        footer = (
            <View style={{ width: "100%", gap: spacing.md }}>
                {cancelButton}
                <Button
                    testID="active-contact-primary"
                    variant="primary"
                    fullWidth
                    loading={busy}
                    disabled={!active.canSubmit || busy}
                    onPress={primaryPress}
                >
                    {t("activeContact.open")}
                </Button>
            </View>
        );
    }

    return (
        <Sheet
            visible={visible}
            onClose={requestClose}
            title={t("activeContact.title")}
            closeLabel={t("activeContact.close")}
            testID="active-contact-sheet"
            footer={footer}
        >
            <View style={{ gap: spacing.lg, position: "relative" }}>
                {openInfo === null ? null : (
                    <InfoOverlay onPress={() => closeInfo(true)} />
                )}
                {body}
            </View>
        </Sheet>
    );
}
