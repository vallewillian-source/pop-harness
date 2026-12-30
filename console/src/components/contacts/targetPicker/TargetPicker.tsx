import {
    Fragment,
    memo,
    useCallback,
    useEffect,
    useId,
    useMemo,
    useRef,
    useState,
    type FocusEvent as ReactFocusEvent,
    type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import {
    IconBuilding,
    IconCheck,
    IconChevronRight,
    IconPhone,
    IconPlus,
    IconSearch,
    IconUser,
    IconUsers,
    SofaAvatar,
    SofaButton,
    SofaEmptyState,
    SofaErrorState,
    SofaInput,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { DEFAULT_PHONE_COUNTRY } from "../../../contacts/phoneCountries";
import { IconChat, IconChevronsUpDown, IconGlobe } from "../../shell/icons";
import { filterTargetSections, phoneChoiceFromQuery } from "./logic";
import type {
    TargetPickerAvatarTone,
    TargetPickerIconName,
    TargetPickerLabels,
    TargetPickerOption,
    TargetPickerPhoneChoice,
    TargetPickerProps,
    TargetPickerSection,
} from "./types";
import "./targetPicker.css";

type OptionEntry = {
    readonly kind: "option";
    readonly index: number;
    readonly key: string;
    readonly option: TargetPickerOption;
    readonly sectionId: string;
};

type PhoneEntry = {
    readonly kind: "phone";
    readonly index: number;
    readonly key: string;
    readonly phone: TargetPickerPhoneChoice;
};

type NewNumberEntry = {
    readonly kind: "new-number";
    readonly index: number;
    readonly key: string;
};

type PickerEntry = OptionEntry | PhoneEntry | NewNumberEntry;

type SectionBlock = {
    readonly section: TargetPickerSection;
    readonly entries: readonly OptionEntry[];
};

type PickerView = {
    readonly entries: readonly PickerEntry[];
    readonly sectionBlocks: readonly SectionBlock[];
    readonly newNumberEntry: NewNumberEntry | null;
    readonly targetCount: number;
};

const EMPTY_ENTRIES: readonly PickerEntry[] = [];

type Presentation = {
    readonly label: string;
    readonly description?: string;
    readonly icon?: TargetPickerIconName;
    readonly avatarTone?: TargetPickerAvatarTone;
    readonly selected: boolean;
    readonly trailing: "check" | "chevron" | "none";
};

function presentationFor(entry: PickerEntry, labels: TargetPickerLabels): Presentation {
    if (entry.kind === "phone") {
        return {
            label: labels.usePhone(entry.phone.display),
            description: labels.phoneQueryHint,
            icon: "phone",
            selected: false,
            trailing: "chevron",
        };
    }
    if (entry.kind === "new-number") {
        return {
            label: labels.useNewNumber,
            description: labels.useNewNumberHint,
            icon: "plus",
            selected: false,
            trailing: "chevron",
        };
    }
    return {
        label: entry.option.label,
        description: entry.option.description,
        icon: entry.option.icon,
        avatarTone: entry.option.avatarTone,
        selected: entry.option.selected === true,
        trailing: entry.option.selected === true ? "check" : "none",
    };
}

function renderIcon(name: TargetPickerIconName) {
    if (name === "phone") return <IconPhone size={15} aria-hidden="true" />;
    if (name === "plus") return <IconPlus size={15} aria-hidden="true" />;
    if (name === "chat") return <IconChat size={15} aria-hidden="true" />;
    if (name === "globe") return <IconGlobe size={15} aria-hidden="true" />;
    if (name === "building") return <IconBuilding size={15} aria-hidden="true" />;
    if (name === "users") return <IconUsers size={15} aria-hidden="true" />;
    return <IconUser size={15} aria-hidden="true" />;
}

type RowProps = {
    readonly domId: string;
    readonly label: string;
    readonly description?: string;
    readonly icon?: TargetPickerIconName;
    readonly avatarTone?: TargetPickerAvatarTone;
    readonly selected: boolean;
    readonly trailing: "check" | "chevron" | "none";
    readonly active: boolean;
    readonly index: number;
    readonly onActivate: (index: number) => void;
    readonly onChoose: (index: number) => void;
};

const TargetPickerRow = memo(function TargetPickerRow({
    domId,
    label,
    description,
    icon,
    avatarTone,
    selected,
    trailing,
    active,
    index,
    onActivate,
    onChoose,
}: RowProps) {
    const avatarClass =
        avatarTone === "member"
            ? "poph-target-picker__avatar"
            : "poph-target-picker__avatar poph-target-picker__avatar--plain";
    const accent = avatarTone === "member" ? "var(--pop-identity-members)" : "var(--pop-line)";
    return (
        <div
            id={domId}
            role="option"
            aria-selected={selected}
            data-active={active ? "true" : undefined}
            className="poph-target-picker__option"
            onMouseDown={(event) => {
                event.preventDefault();
            }}
            onMouseEnter={() => onActivate(index)}
            onClick={() => onChoose(index)}
        >
            {icon === undefined ? (
                <SofaAvatar name={label} size={28} accent={accent} className={avatarClass} />
            ) : (
                <span className="poph-target-picker__icon-tile" aria-hidden="true">
                    {renderIcon(icon)}
                </span>
            )}
            <span className="poph-target-picker__option-text">
                <span className="poph-target-picker__option-label">{label}</span>
                {description !== undefined && (
                    <span className="poph-target-picker__option-meta">{description}</span>
                )}
            </span>
            {trailing === "check" && (
                <span className="poph-target-picker__option-trailing" aria-hidden="true">
                    <IconCheck size={16} />
                </span>
            )}
            {trailing === "chevron" && (
                <span className="poph-target-picker__option-trailing" aria-hidden="true">
                    <IconChevronRight size={16} />
                </span>
            )}
        </div>
    );
});

function buildView(
    sections: readonly TargetPickerSection[],
    query: string,
    phoneCountry: NonNullable<TargetPickerProps["phoneCountry"]>,
    allowNewNumber: boolean,
): PickerView {
    const phone = phoneChoiceFromQuery(query, phoneCountry);
    if (phone !== null) {
        return {
            entries: [{ kind: "phone", index: 0, key: "phone", phone }],
            sectionBlocks: [],
            newNumberEntry: null,
            targetCount: 1,
        };
    }
    const entries: PickerEntry[] = [];
    const sectionBlocks: SectionBlock[] = [];
    const filtered = filterTargetSections(sections, query);
    for (const section of filtered) {
        const blockEntries: OptionEntry[] = [];
        for (const option of section.options) {
            const entry: OptionEntry = {
                kind: "option",
                index: entries.length,
                key: `${section.id}:${option.id}`,
                option,
                sectionId: section.id,
            };
            entries.push(entry);
            blockEntries.push(entry);
        }
        if (blockEntries.length > 0) {
            sectionBlocks.push({ section, entries: blockEntries });
        }
    }
    const targetCount = entries.length;
    let newNumberEntry: NewNumberEntry | null = null;
    if (allowNewNumber && targetCount > 0) {
        newNumberEntry = { kind: "new-number", index: entries.length, key: "new-number" };
        entries.push(newNumberEntry);
    }
    return { entries, sectionBlocks, newNumberEntry, targetCount };
}

export function TargetPicker({
    label,
    labelInfo,
    hint,
    sections,
    labels,
    query,
    defaultQuery = "",
    onQueryChange,
    status = "ready",
    hasMore = false,
    loadingMore = false,
    onLoadMore,
    onRetry,
    allowNewNumber = true,
    phoneCountry = DEFAULT_PHONE_COUNTRY,
    disabled = false,
    disabledReason,
    open,
    defaultOpen = false,
    onOpenChange,
    onSelect,
    autoFocus = false,
    className,
}: TargetPickerProps) {
    const baseId = useId();
    const inputId = `${baseId}-input`;
    const labelId = `${baseId}-label`;
    const popupId = `${baseId}-popup`;
    const hintId = `${baseId}-hint`;
    const optionId = useCallback((index: number) => `${baseId}-option-${index}`, [baseId]);
    const rootRef = useRef<HTMLDivElement>(null);
    const inputWrapRef = useRef<HTMLSpanElement>(null);
    const skipFocusOpen = useRef(false);
    const [uncontrolledQuery, setUncontrolledQuery] = useState(defaultQuery);
    const [internalOpen, setInternalOpen] = useState(defaultOpen);
    const [activeIndex, setActiveIndex] = useState(0);
    const effectiveQuery = query ?? uncontrolledQuery;
    const isOpen = open ?? internalOpen;

    const updateOpen = useCallback(
        (next: boolean) => {
            if (open === undefined) setInternalOpen(next);
            onOpenChange?.(next);
        },
        [onOpenChange, open],
    );

    const view = useMemo(
        () => buildView(sections, effectiveQuery, phoneCountry, allowNewNumber),
        [allowNewNumber, effectiveQuery, phoneCountry, sections],
    );

    const previousQuery = useRef(effectiveQuery);
    useEffect(() => {
        if (previousQuery.current === effectiveQuery) return;
        previousQuery.current = effectiveQuery;
        setActiveIndex(0);
    }, [effectiveQuery]);

    const navigable = status === "ready" ? view.entries : EMPTY_ENTRIES;
    const safeActiveIndex =
        navigable.length === 0 ? -1 : Math.max(0, Math.min(activeIndex, navigable.length - 1));
    const activeEntry = safeActiveIndex >= 0 ? navigable[safeActiveIndex] : undefined;
    const activeDomId =
        isOpen && status === "ready" && activeEntry !== undefined
            ? optionId(activeEntry.index)
            : undefined;

    useEffect(() => {
        if (!isOpen || activeDomId === undefined) return;
        const element = document.getElementById(activeDomId);
        element?.scrollIntoView?.({ block: "nearest" });
    }, [activeDomId, isOpen]);

    const openPicker = useCallback(
        (index: number) => {
            if (disabled) return;
            updateOpen(true);
            setActiveIndex(Math.max(0, index));
        },
        [disabled, updateOpen],
    );

    const chooseNewNumber = useCallback(() => {
        if (disabled) return;
        updateOpen(false);
        onSelect({ kind: "new-number" });
    }, [disabled, onSelect, updateOpen]);

    const chooseEntry = useCallback(
        (entry: PickerEntry) => {
            if (disabled) return;
            updateOpen(false);
            if (entry.kind === "phone") {
                onSelect({ kind: "phone", phone: entry.phone });
                return;
            }
            if (entry.kind === "new-number") {
                onSelect({ kind: "new-number" });
                return;
            }
            onSelect({ kind: "option", option: entry.option, sectionId: entry.sectionId });
        },
        [disabled, onSelect, updateOpen],
    );

    const handleChooseIndex = useCallback(
        (index: number) => {
            const entry = view.entries[index];
            if (entry !== undefined) chooseEntry(entry);
        },
        [chooseEntry, view.entries],
    );

    const handleActivate = useCallback((index: number) => {
        setActiveIndex(index);
    }, []);

    const handleQueryChange = (next: string) => {
        if (query === undefined) setUncontrolledQuery(next);
        onQueryChange?.(next);
        setActiveIndex(0);
        if (!isOpen && !disabled) {
            updateOpen(true);
        }
    };

    const handleInputKeyDown = (event: ReactKeyboardEvent<HTMLInputElement>) => {
        if (disabled) return;
        if (event.key === "ArrowDown") {
            event.preventDefault();
            if (!isOpen) {
                openPicker(0);
                return;
            }
            if (navigable.length === 0) return;
            const next = safeActiveIndex < 0 ? 0 : Math.min(safeActiveIndex + 1, navigable.length - 1);
            setActiveIndex(next);
            return;
        }
        if (event.key === "ArrowUp") {
            event.preventDefault();
            if (!isOpen) {
                const readyEntries = status === "ready" ? view.entries : EMPTY_ENTRIES;
                openPicker(readyEntries.length > 0 ? readyEntries.length - 1 : 0);
                return;
            }
            if (navigable.length === 0) return;
            const next =
                safeActiveIndex < 0 ? navigable.length - 1 : Math.max(safeActiveIndex - 1, 0);
            setActiveIndex(next);
            return;
        }
        if (event.key === "Home") {
            if (isOpen && navigable.length > 0) {
                event.preventDefault();
                setActiveIndex(0);
            }
            return;
        }
        if (event.key === "End") {
            if (isOpen && navigable.length > 0) {
                event.preventDefault();
                setActiveIndex(navigable.length - 1);
            }
            return;
        }
        if (event.key === "Enter") {
            if (!isOpen) return;
            event.preventDefault();
            if (status === "ready" && activeEntry !== undefined) {
                chooseEntry(activeEntry);
            }
        }
    };

    const handleRootKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
        if (event.key !== "Escape" || !isOpen) return;
        event.preventDefault();
        event.stopPropagation();
        updateOpen(false);
        const input = inputWrapRef.current?.querySelector("input") ?? null;
        if (document.activeElement !== input) {
            skipFocusOpen.current = true;
            input?.focus();
            skipFocusOpen.current = false;
        }
    };

    const handleBlur = (event: ReactFocusEvent<HTMLDivElement>) => {
        const next = event.relatedTarget as Node | null;
        if (next !== null && event.currentTarget.contains(next)) return;
        if (isOpen) updateOpen(false);
    };

    const effectiveHint = disabled ? (disabledReason ?? hint) : hint;
    const rootClass = ["poph-target-picker", className].filter(Boolean).join(" ");
    const renderEntry = (entry: PickerEntry) => {
        const presentation = presentationFor(entry, labels);
        return (
            <TargetPickerRow
                key={entry.key}
                domId={optionId(entry.index)}
                label={presentation.label}
                description={presentation.description}
                icon={presentation.icon}
                avatarTone={presentation.avatarTone}
                selected={presentation.selected}
                trailing={presentation.trailing}
                active={entry.index === safeActiveIndex}
                index={entry.index}
                onActivate={handleActivate}
                onChoose={handleChooseIndex}
            />
        );
    };

    return (
        <div
            ref={rootRef}
            className={rootClass}
            data-open={isOpen ? "true" : undefined}
            data-disabled={disabled ? "true" : undefined}
            onKeyDown={handleRootKeyDown}
            onBlur={handleBlur}
        >
            <div className="poph-target-picker__field">
                <div className="poph-target-picker__label-row">
                    <label className="poph-target-picker__label" id={labelId} htmlFor={inputId}>
                        {label}
                    </label>
                    {labelInfo}
                </div>
                <div className="poph-target-picker__control">
                    <span className="poph-target-picker__control-icon poph-target-picker__control-icon--start">
                        <IconSearch size={16} />
                    </span>
                    <span ref={inputWrapRef} className="poph-target-picker__input-wrap">
                        <SofaInput
                            id={inputId}
                            className="poph-target-picker__input"
                            role="combobox"
                            value={effectiveQuery}
                            placeholder={labels.placeholder}
                            disabled={disabled}
                            autoFocus={autoFocus}
                            autoComplete="off"
                            spellCheck={false}
                            aria-expanded={isOpen}
                            aria-haspopup="listbox"
                            aria-autocomplete="list"
                            aria-controls={isOpen ? popupId : undefined}
                            aria-activedescendant={activeDomId}
                            aria-describedby={effectiveHint === undefined ? undefined : hintId}
                            onChange={(event) => handleQueryChange(event.target.value)}
                            onFocus={() => {
                                if (skipFocusOpen.current || disabled) return;
                                if (!isOpen) openPicker(0);
                            }}
                            onClick={() => {
                                if (!disabled && !isOpen) openPicker(0);
                            }}
                            onKeyDown={handleInputKeyDown}
                        />
                    </span>
                    <span className="poph-target-picker__control-icon poph-target-picker__control-icon--end">
                        <IconChevronsUpDown size={16} />
                    </span>
                </div>
            </div>

            {isOpen && (
                <div
                    id={status === "ready" && view.targetCount > 0 ? undefined : popupId}
                    className="poph-target-picker__panel"
                    data-state={status}
                >
                    {status === "loading" && (
                        <>
                            <div className="poph-target-picker__skeleton-list" aria-hidden="true">
                                {[0, 1, 2].map((index) => (
                                    <div className="poph-target-picker__skeleton-row" key={index}>
                                        <SofaSkeleton
                                            width={28}
                                            height={28}
                                            radius="var(--pop-radius-sm)"
                                        />
                                        <span className="poph-target-picker__skeleton-lines">
                                            <SofaSkeleton
                                                width={150}
                                                height={10}
                                                radius="var(--pop-radius-tag)"
                                            />
                                            <SofaSkeleton
                                                width={90}
                                                height={8}
                                                radius="var(--pop-radius-tag)"
                                            />
                                        </span>
                                    </div>
                                ))}
                            </div>
                            <div
                                className="poph-target-picker__status"
                                role="status"
                                aria-live="polite"
                            >
                                {labels.loading}
                            </div>
                        </>
                    )}

                    {status === "error" && (
                        <div className="poph-target-picker__message">
                            <SofaErrorState
                                title={labels.errorTitle}
                                description={labels.errorBody}
                                retry={
                                    onRetry === undefined
                                        ? undefined
                                        : { label: labels.errorRetry, onClick: onRetry }
                                }
                            />
                        </div>
                    )}

                    {status === "ready" && view.targetCount === 0 && (
                        <>
                            <div className="poph-target-picker__message">
                                <SofaEmptyState
                                    icon={<IconSearch size={18} aria-hidden="true" />}
                                    title={labels.emptyTitle}
                                    description={labels.emptyBody}
                                    action={
                                        <SofaButton
                                            variant="secondary"
                                            size="sm"
                                            icon={<IconPlus size={16} aria-hidden="true" />}
                                            onClick={chooseNewNumber}
                                        >
                                            {labels.emptyAction}
                                        </SofaButton>
                                    }
                                />
                            </div>
                            <div className="poph-target-picker__footer">
                                <span
                                    className="poph-target-picker__count"
                                    role="status"
                                    aria-live="polite"
                                    aria-atomic="true"
                                >
                                    {labels.resultsCount(0)}
                                </span>
                            </div>
                        </>
                    )}

                    {status === "ready" && view.targetCount > 0 && (
                        <>
                            <div
                                id={popupId}
                                className="poph-target-picker__listbox"
                                role="listbox"
                                aria-labelledby={labelId}
                            >
                                {view.entries
                                    .filter((entry): entry is PhoneEntry => entry.kind === "phone")
                                    .map((entry) => renderEntry(entry))}
                                {view.sectionBlocks.map((block, blockIndex) => {
                                    const groupLabelId = `${baseId}-group-${blockIndex}`;
                                    return (
                                        <div
                                            key={block.section.id}
                                            role="group"
                                            aria-labelledby={groupLabelId}
                                            className="poph-target-picker__group"
                                        >
                                            <div
                                                id={groupLabelId}
                                                className="poph-target-picker__group-label"
                                            >
                                                {block.section.label}
                                            </div>
                                            {block.entries.map((entry) => renderEntry(entry))}
                                        </div>
                                    );
                                })}
                                {view.newNumberEntry !== null && (
                                    <Fragment key={view.newNumberEntry.key}>
                                        <div
                                            className="poph-target-picker__divider"
                                            aria-hidden="true"
                                        />
                                        {renderEntry(view.newNumberEntry)}
                                    </Fragment>
                                )}
                            </div>
                            <div className="poph-target-picker__footer">
                                <span
                                    className="poph-target-picker__count"
                                    role="status"
                                    aria-live="polite"
                                    aria-atomic="true"
                                >
                                    {labels.resultsCount(view.targetCount)}
                                </span>
                                {hasMore && onLoadMore !== undefined && (
                                    <SofaButton
                                        variant="secondary"
                                        size="sm"
                                        loading={loadingMore}
                                        disabled={loadingMore}
                                        onClick={onLoadMore}
                                    >
                                        {labels.loadMore}
                                    </SofaButton>
                                )}
                            </div>
                        </>
                    )}
                </div>
            )}

            {effectiveHint !== undefined && (
                <p className="poph-target-picker__hint" id={hintId}>
                    {effectiveHint}
                </p>
            )}
        </div>
    );
}
