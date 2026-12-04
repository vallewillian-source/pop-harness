
import {
    useEffect,
    useId,
    useRef,
    useState,
    type FocusEvent,
    type KeyboardEvent,
    type MouseEvent,
} from "react";
import { createPortal } from "react-dom";
import { IconBuilding, IconCheck, IconGrid, IconSearch } from "@sofacoding/sofa-ui";
import type { Org } from "../api/client";
import { filterOrgs } from "../components/search";
import { useGuardChanges } from "../components/GuardChanges";
import { useI18n } from "../i18n";
import "../styles/org-selector.css";

const WIDTH_TRIGGER_COLLAPSED = 64;
const POPOVER_WIDTH_SIDE = 264;
const SPACE_WINDOW = 16;

export type Position = { top: number; left: number; width: number; maxHeight: number };

export function positionTrigger(trigger: HTMLElement | null): Position {
    const target = trigger?.getBoundingClientRect();
    if (!target) return { top: 0, left: 0, width: 240, maxHeight: 400 };
    if (target.width <= WIDTH_TRIGGER_COLLAPSED) {
        return {
            top: target.top,
            left: target.right + 8,
            width: POPOVER_WIDTH_SIDE,
            maxHeight: Math.max(160, window.innerHeight - target.top - SPACE_WINDOW),
        };
    }
    return {
        top: target.bottom + 4,
        left: target.left,
        width: target.width,
        maxHeight: Math.max(160, window.innerHeight - target.bottom - SPACE_WINDOW),
    };
}

type Option = { key: string; org: Org | null };

function Situation({ status }: { status: string | undefined }) {
    const { translate: t } = useI18n();
    if (status !== "active" && status !== "inactive") return null;
    const active = status === "active";
    const label = active ? t("navigation.orgStatusActive") : t("navigation.orgStatusInactive");
    return (
        <span
            className={
                active
                    ? "poph-org-select__situation poph-org-select__situation--active"
                    : "poph-org-select__situation poph-orgsel__situacao--inativa"
            }
        >
            <span className="poph-org-select__point" aria-hidden="true" />
            <span className="poph-org-select__only-reader">{label}</span>
        </span>
    );
}

function IconArrows() {
    return (
        <svg
            className="poph-org-select__arrows"
            viewBox="0 0 12 12"
            width="11"
            height="11"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.3"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
        >
            <path d="M1 3.5 6 .5l5 3" />
            <path d="M1 8.5 6 11.5l5-3" />
        </svg>
    );
}

export function SelectorOrganization({
    orgs,
    scope,
    selected,
    listOrgs,
    compact,
}: {
    orgs: Org[];
    scope: "global" | "org";
    selected: string;
    listOrgs: boolean;
    compact: boolean;
}) {
    const { translate: t } = useI18n();
    const guard = useGuardChanges();
    const idBase = useId();
    const trigger = useRef<HTMLButtonElement>(null);
    const panel = useRef<HTMLDivElement>(null);
    const field = useRef<HTMLInputElement>(null);
    const [isOpen, setOpen] = useState(false);
    const [term, setTerm] = useState("");
    const [active, setActive] = useState(0);
    const [position, setPosition] = useState<Position>({ top: 0, left: 0, width: 240, maxHeight: 400 });

    const bloqueado = scope === "org";
    const current = orgs.find((org) => org.id === selected) ?? null;
    const label = current
        ? current.name
        : orgs.length === 0
          ? t("navigation.orgNone")
          : listOrgs
            ? t("navigation.orgManage")
            : t("navigation.orgSelect");

    const termClean = term.trim();
    const items: Option[] = [];
    if (termClean === "" && scope === "global" && orgs.length > 0) {
        items.push({ key: "todas", org: null });
    }
    for (const org of termClean === "" ? orgs : filterOrgs(orgs, term)) {
        items.push({ key: org.id, org });
    }
    const indexActive = items.length === 0 ? -1 : Math.min(active, items.length - 1);

    const idList = `${idBase}-lista`;
    const idOption = (positionList: number) => `${idBase}-opcao-${positionList}`;

    useEffect(() => {
        if (isOpen) field.current?.focus();
    }, [isOpen]);

    useEffect(() => {
        if (!isOpen || indexActive < 0) return;
        const elemento = document.getElementById(`${idBase}-opcao-${indexActive}`);
        elemento?.scrollIntoView?.({ block: "nearest" });
    }, [isOpen, indexActive, idBase]);

    useEffect(() => {
        if (!isOpen) return;
        const update = (event: Event) => {
            if (event.target instanceof Node && panel.current?.contains(event.target)) return;
            setPosition(positionTrigger(trigger.current));
        };
        window.addEventListener("resize", update);
        window.addEventListener("scroll", update, true);
        return () => {
            window.removeEventListener("resize", update);
            window.removeEventListener("scroll", update, true);
        };
    }, [isOpen]);

    function open() {
        if (bloqueado) return;
        setPosition(positionTrigger(trigger.current));
        setTerm("");
        setActive(0);
        setOpen(true);
    }

    function close(returnFocus: boolean) {
        setOpen(false);
        setTerm("");
        if (returnFocus) trigger.current?.focus();
    }

    function choose(option: Option) {
        if (option.org === null) {
            close(true);
            if (!listOrgs) guard.tryNavigate("/orgs");
            return;
        }
        if (option.org.id !== selected) guard.tryNavigate(`/orgs/${option.org.id}`);
        close(true);
    }

    function onExitFocus(event: FocusEvent<HTMLDivElement>) {
        const destination = event.relatedTarget;
        if (
            destination instanceof Node &&
            (panel.current?.contains(destination) || trigger.current?.contains(destination))
        ) {
            return;
        }
        close(false);
    }

    function pressOnPopover(event: KeyboardEvent<HTMLDivElement>) {
        const last = Math.max(items.length - 1, 0);
        switch (event.key) {
            case "ArrowDown":
                event.preventDefault();
                setActive(Math.min((indexActive < 0 ? 0 : indexActive) + 1, last));
                return;
            case "ArrowUp":
                event.preventDefault();
                setActive(Math.max((indexActive < 0 ? 0 : indexActive) - 1, 0));
                return;
            case "Home":
                event.preventDefault();
                setActive(0);
                return;
            case "End":
                event.preventDefault();
                setActive(last);
                return;
            case "Enter": {
                const chosen = indexActive >= 0 ? items[indexActive] : undefined;
                if (!chosen) return;
                event.preventDefault();
                choose(chosen);
                return;
            }
            case "Escape":
                event.preventDefault();
                event.stopPropagation();
                close(true);
                return;
            default:
                return;
        }
    }

    function onClickTrigger() {
        if (isOpen) close(true);
        else open();
    }

    function onPressTrigger(event: MouseEvent<HTMLButtonElement>) {
        if (isOpen) event.preventDefault();
    }

    const popover =
        isOpen && !bloqueado
            ? createPortal(
                  <div
                      ref={panel}
                      className="poph-org-select__panel"
                      style={{
                          top: position.top,
                          left: position.left,
                          width: position.width,
                          maxHeight: position.maxHeight,
                      }}
                      onKeyDown={pressOnPopover}
                      onBlur={onExitFocus}
                  >
                      <div className="poph-org-select__search">
                          <IconSearch aria-hidden="true" />
                          <input
                              ref={field}
                              id={`${idBase}-filtro`}
                              type="text"
                              className="poph-org-select__field"
                              placeholder={t("navigation.orgFilterPlaceholder")}
                              aria-label={t("navigation.orgFilterLabel")}
                              autoComplete="off"
                              spellCheck={false}
                              value={term}
                              aria-controls={idList}
                              aria-autocomplete="list"
                              aria-activedescendant={
                                  indexActive >= 0 ? idOption(indexActive) : undefined
                              }
                              onChange={(event) => {
                                  setTerm(event.target.value);
                                  setActive(0);
                              }}
                          />
                      </div>
                      <div className="poph-org-select__group" aria-hidden="true">
                          {t("navigation.orgsAvailable")}
                      </div>
                      {items.length === 0 ? (
                          <p className="poph-org-select__empty" role="status">
                              {orgs.length === 0
                                  ? t("navigation.orgNone")
                                  : t("navigation.orgsEmptyFor", { term: termClean })}
                          </p>
                      ) : (
                          <ul
                              id={idList}
                              role="listbox"
                              aria-label={t("navigation.orgsAvailable")}
                              className="poph-org-select__list"
                          >
                              {items.map((option, positionList) => {
                                  const active = positionList === indexActive;
                                  const corrente = option.org
                                      ? option.org.id === selected
                                      : listOrgs;
                                  return (
                                      <li
                                          key={option.key}
                                          id={idOption(positionList)}
                                          role="option"
                                          aria-selected={active}
                                          aria-current={corrente ? "true" : undefined}
                                          className={
                                              active
                                                  ? "poph-org-select__option poph-org-select__option--active"
                                                  : "poph-org-select__option"
                                          }
                                          onMouseDown={(event) => event.preventDefault()}
                                          onMouseEnter={() => setActive(positionList)}
                                          onClick={() => choose(option)}
                                      >
                                          {option.org ? (
                                              <IconBuilding aria-hidden="true" />
                                          ) : (
                                              <IconGrid aria-hidden="true" />
                                          )}
                                          <span className="poph-org-select__text">
                                              <span className="poph-org-select__name">
                                                  {option.org
                                                      ? option.org.name
                                                      : t("navigation.orgManage")}
                                              </span>
                                              {option.org && (
                                                  <span className="poph-org-select__slug">
                                                      {option.org.slug}
                                                  </span>
                                              )}
                                          </span>
                                          {option.org && <Situation status={option.org.status} />}
                                          {corrente && (
                                              <IconCheck
                                                  className="poph-org-select__mark"
                                                  aria-hidden="true"
                                              />
                                          )}
                                      </li>
                                  );
                              })}
                          </ul>
                      )}
                  </div>,
                  document.body,
              )
            : null;

    return (
        <div className={compact ? "poph-org-select poph-org-select--compact" : "poph-org-select"}>
            <button
                ref={trigger}
                type="button"
                role="combobox"
                aria-haspopup="listbox"
                aria-expanded={isOpen}
                aria-controls={isOpen ? idList : undefined}
                aria-label={t("navigation.orgSelectorLabel", { name: label })}
                title={label}
                disabled={bloqueado}
                className="poph-org-select__trigger"
                onClick={onClickTrigger}
                onMouseDown={onPressTrigger}
                onKeyDown={(event) => {
                    if (event.key === "ArrowDown" && !isOpen) {
                        event.preventDefault();
                        open();
                    }
                }}
            >
                <IconBuilding aria-hidden="true" className="poph-org-select__icon" />
                <span className="poph-org-select__label-trigger">{label}</span>
                <IconArrows />
            </button>
            {popover}
        </div>
    );
}
