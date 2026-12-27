import {
    forwardRef,
    type ReactNode,
    useCallback,
    useEffect,
    useId,
    useImperativeHandle,
    useMemo,
    useRef,
    useState,
    type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { SofaSkeleton } from "@sofacoding/sofa-ui";
import type { ContactItem } from "../../api/contacts";
import {
    sectionForLetter,
    sectionYForItemOffset,
    stickyHeaderAtY,
    type ContactIndex,
    type ContactIndexSection,
} from "../../contacts/contactIndex";
import { formatContactPhone } from "../../contacts/contactFormat";
import { useI18n } from "../../i18n";
import { ContactAvatar } from "./ContactAvatar";
import "../../styles/contacts-modal.css";

const BUFFER_ROWS = 10;
const FALLBACK_VIEWPORT_HEIGHT = 520;

export type ContactLetterListHandle = {
    jumpToLetter: (letter: string) => void;
};

export type ContactLetterListProps = {
    orgId: string;
    index: ContactIndex;
    items: readonly (ContactItem | null)[];
    selectedId: string | null;
    onSelect: (contact: ContactItem) => void;
    onCurrentLetterChange: (letter: string) => void;
    ensureRange: (startItem: number, endItemExclusive: number) => void;
    className?: string;
    table?: ReactNode;
};

type VirtualEntry =
    | {
          key: string;
          kind: "letter";
          letter: string;
          y: number;
          height: number;
          section: ContactIndexSection;
      }
    | {
          key: string;
          kind: "row";
          letter: string;
          itemOffset: number;
          y: number;
          height: number;
          section: ContactIndexSection;
      };

function visibleEntries(
    index: ContactIndex,
    scrollTop: number,
    viewportHeight: number,
): VirtualEntry[] {
    if (index.sections.length === 0) return [];
    const top = Math.max(0, scrollTop - index.rowHeight * BUFFER_ROWS);
    const bottom = scrollTop + viewportHeight + index.rowHeight * BUFFER_ROWS;
    const entries: VirtualEntry[] = [];
    for (const section of index.sections) {
        if (section.yOffset + section.height <= top) continue;
        if (section.yOffset >= bottom) break;
        if (index.sectionHeight > 0 && section.yOffset + index.sectionHeight > top) {
            entries.push({
                key: `letter-${section.letter}-${section.yOffset}`,
                kind: "letter",
                letter: section.letter,
                y: section.yOffset,
                height: index.sectionHeight,
                section,
            });
        }
        const rowsTop = section.yOffset + index.sectionHeight;
        if (section.count <= 0) continue;
        if (rowsTop >= bottom || rowsTop + section.count * index.rowHeight <= top) continue;
        const first = Math.max(0, Math.floor((top - rowsTop) / index.rowHeight));
        const last = Math.min(
            section.count,
            Math.ceil((bottom - rowsTop) / index.rowHeight),
        );
        for (let row = first; row < last; row += 1) {
            entries.push({
                key: `row-${section.itemOffset + row}`,
                kind: "row",
                letter: section.letter,
                itemOffset: section.itemOffset + row,
                y: rowsTop + row * index.rowHeight,
                height: index.rowHeight,
                section,
            });
        }
    }
    return entries;
}

export const ContactLetterList = forwardRef<ContactLetterListHandle, ContactLetterListProps>(
    function ContactLetterList(
        {
            orgId,
            index,
            items,
            selectedId,
            onSelect,
            onCurrentLetterChange,
            ensureRange,
            className,
            table,
        },
        ref,
    ) {
        const { translate: t } = useI18n();
        const baseId = useId();
        const scrollerRef = useRef<HTMLDivElement>(null);
        const scrollTopRef = useRef(0);
        const activeOffsetRef = useRef<number | null>(null);
        const [scrollTop, setScrollTop] = useState(0);
        const [viewportHeight, setViewportHeight] = useState(FALLBACK_VIEWPORT_HEIGHT);
        const [pointerSelection, setPointerSelection] = useState(false);
        const [activeOffset, setActiveOffsetState] = useState<number | null>(null);
        const [pendingOpenOffset, setPendingOpenOffset] = useState<number | null>(null);

        const setActiveOffset = useCallback((offset: number | null) => {
            activeOffsetRef.current = offset;
            setActiveOffsetState(offset);
        }, []);

        const applyScroll = useCallback((y: number) => {
            const next = Math.max(0, y);
            scrollTopRef.current = next;
            setScrollTop(next);
            const element = scrollerRef.current;
            if (element !== null) element.scrollTop = next;
        }, []);

        useEffect(() => {
            const measure = () => {
                const element = scrollerRef.current;
                if (element === null) return;
                setViewportHeight(
                    element.clientHeight > 0 ? element.clientHeight : FALLBACK_VIEWPORT_HEIGHT,
                );
            };
            measure();
            window.addEventListener("resize", measure);
            return () => window.removeEventListener("resize", measure);
        }, []);

        const entries = useMemo(
            () => visibleEntries(index, scrollTop, viewportHeight),
            [index, scrollTop, viewportHeight],
        );

        const rangeStart = useMemo(() => {
            let start: number | undefined;
            for (const entry of entries) {
                if (entry.kind !== "row") continue;
                if (start === undefined || entry.itemOffset < start) start = entry.itemOffset;
            }
            return start;
        }, [entries]);

        const rangeEnd = useMemo(() => {
            let end: number | undefined;
            for (const entry of entries) {
                if (entry.kind !== "row") continue;
                end = Math.max(end ?? 0, entry.itemOffset + 1);
            }
            return end;
        }, [entries]);

        useEffect(() => {
            if (rangeStart !== undefined && rangeEnd !== undefined) {
                ensureRange(rangeStart, rangeEnd);
            }
        }, [rangeStart, rangeEnd, ensureRange]);

        const sticky = useMemo(() => stickyHeaderAtY(index, scrollTop), [index, scrollTop]);
        const stickyLetter = sticky?.letter ?? index.sections[0]?.letter ?? "";

        useEffect(() => {
            if (stickyLetter !== "") onCurrentLetterChange(stickyLetter);
        }, [stickyLetter, onCurrentLetterChange]);

        useEffect(() => {
            if (index.totalItems !== 0) return;
            applyScroll(0);
            setActiveOffset(null);
            setPendingOpenOffset(null);
        }, [index.totalItems, applyScroll, setActiveOffset]);

        useEffect(() => {
            if (pendingOpenOffset === null) return;
            const item = items[pendingOpenOffset];
            if (item === undefined || item === null) return;
            setPendingOpenOffset(null);
            onSelect(item);
        }, [items, pendingOpenOffset, onSelect]);

        const jumpToLetter = useCallback(
            (letter: string) => {
                const section = sectionForLetter(index, letter);
                if (section === null) return;
                const maxScroll = Math.max(0, index.totalHeight - viewportHeight);
                applyScroll(table ? section.yOffset : Math.min(section.yOffset, maxScroll));
                setActiveOffset(section.itemOffset);
            },
            [index, viewportHeight, applyScroll, setActiveOffset, table],
        );

        useImperativeHandle(ref, () => ({ jumpToLetter }), [jumpToLetter]);

        const scrollRowIntoView = useCallback(
            (offset: number) => {
                const y = sectionYForItemOffset(index, offset);
                if (y === null) return;
                const current = scrollTopRef.current;
                let next = current;
                if (y < current + index.sectionHeight) {
                    next = Math.max(0, y - index.sectionHeight);
                } else if (y + index.rowHeight > current + viewportHeight) {
                    next = y + index.rowHeight - viewportHeight;
                }
                const maxScroll = Math.max(0, index.totalHeight - viewportHeight);
                next = Math.min(next, maxScroll);
                if (next !== current) applyScroll(next);
            },
            [index, viewportHeight, applyScroll],
        );

        const firstVisibleOffset = useMemo(() => {
            for (const entry of entries) {
                if (entry.kind === "row") return entry.itemOffset;
            }
            return 0;
        }, [entries]);

        const handleKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
            setPointerSelection(false);
            if (index.totalItems <= 0) return;
            if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                event.preventDefault();
                const current = activeOffsetRef.current;
                let next: number;
                if (current === null) {
                    next =
                        event.key === "ArrowDown"
                            ? firstVisibleOffset
                            : Math.max(0, firstVisibleOffset);
                } else {
                    next =
                        event.key === "ArrowDown"
                            ? Math.min(index.totalItems - 1, current + 1)
                            : Math.max(0, current - 1);
                }
                setActiveOffset(next);
                ensureRange(next, next + 1);
                scrollRowIntoView(next);
                return;
            }
            if (event.key === "Enter") {
                const current = activeOffsetRef.current;
                if (current === null) return;
                event.preventDefault();
                const item = items[current];
                if (item !== undefined && item !== null) {
                    onSelect(item);
                } else {
                    ensureRange(current, current + 1);
                    setPendingOpenOffset(current);
                }
            }
        };

        const selectItem = (item: ContactItem, offset: number) => {
            setActiveOffset(offset);
            onSelect(item);
        };

        const activeItem =
            activeOffset === null ? null : (items[activeOffset] ?? null);
        const activeId =
            activeItem !== null && activeItem !== undefined
                ? `${baseId}-row-${activeItem.id}`
                : undefined;

        const rootClass = ["poph-contacts-modal__list", className ?? ""]
            .filter(Boolean)
            .join(" ");

        if (table) {
            return (
                <div
                    ref={scrollerRef}
                    className={className}
                    onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
                >
                    {table}
                </div>
            );
        }

        return (
            <div className={rootClass}>
                {sticky !== null && index.sectionHeight > 0 && (
                    <div
                        className="poph-contacts-modal__sticky"
                        aria-hidden="true"
                        data-testid="contacts-sticky-letter"
                        data-letter={sticky.letter}
                        style={{
                            height: index.sectionHeight,
                            transform: `translateY(${sticky.pushY}px)`,
                        }}
                    >
                        {sticky.letter}
                    </div>
                )}
                <div
                    ref={scrollerRef}
                    className="poph-contacts-modal__scroll"
                    role="listbox"
                    tabIndex={0}
                    aria-label={t("contacts.listLabel")}
                    aria-activedescendant={activeId}
                    data-testid="contacts-list-scroll"
                    onScroll={(event) => {
                        const next = event.currentTarget.scrollTop;
                        scrollTopRef.current = next;
                        setScrollTop(next);
                    }}
                    data-pointer-selection={pointerSelection}
                    onPointerDown={() => setPointerSelection(true)}
                    onBlur={() => setPointerSelection(false)}
                    onKeyDown={handleKeyDown}
                >
                    <div
                        className="poph-contacts-modal__content"
                        role="presentation"
                        style={{ height: index.totalHeight }}
                    >
                        {entries.map((entry) => {
                            if (entry.kind === "letter") {
                                return (
                                    <div
                                        key={entry.key}
                                        className="poph-contacts-modal__letter"
                                        data-letter={entry.letter}
                                        style={{ top: entry.y, height: entry.height }}
                                    >
                                        {entry.letter}
                                    </div>
                                );
                            }
                            const item = items[entry.itemOffset] ?? null;
                            if (item === null) {
                                return (
                                    <div
                                        key={entry.key}
                                        className="poph-contacts-modal__row poph-contacts-modal__row--skeleton"
                                        aria-hidden="true"
                                        data-contact-skeleton="true"
                                        style={{ top: entry.y, height: entry.height }}
                                    >
                                        <SofaSkeleton width={36} height={36} radius="10px" />
                                        <span className="poph-contacts-modal__row-text">
                                            <SofaSkeleton width="58%" height={13} />
                                            <SofaSkeleton width="36%" height={11} />
                                        </span>
                                    </div>
                                );
                            }
                            const selected = selectedId === item.id;
                            const active = activeOffset === entry.itemOffset;
                            const phoneText = formatContactPhone(item.phone);
                            const rowClass = [
                                "poph-contacts-modal__row",
                                selected ? "poph-contacts-modal__row--selected" : "",
                                active ? "poph-contacts-modal__row--active" : "",
                            ]
                                .filter(Boolean)
                                .join(" ");
                            return (
                                <div
                                    key={item.id}
                                    id={`${baseId}-row-${item.id}`}
                                    className={rowClass}
                                    role="option"
                                    aria-selected={selected}
                                    data-contact-row="true"
                                    data-contact-id={item.id}
                                    data-letter={entry.letter}
                                    style={{ top: entry.y, height: entry.height }}
                                    onClick={() => selectItem(item, entry.itemOffset)}
                                >
                                    <ContactAvatar
                                        orgId={orgId}
                                        contactId={item.id}
                                        name={item.name}
                                        version={item.avatar_version}
                                        size={36}
                                    />
                                    <span className="poph-contacts-modal__row-text">
                                        <span className="poph-contacts-modal__row-name">
                                            {item.name}
                                        </span>
                                        {phoneText !== "" && (
                                            <span className="poph-contacts-modal__row-phone">
                                                {phoneText}
                                            </span>
                                        )}
                                    </span>
                                </div>
                            );
                        })}
                    </div>
                </div>
            </div>
        );
    },
);
