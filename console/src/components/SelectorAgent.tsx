
import {
    useEffect,
    useId,
    useRef,
    useState,
    type FocusEvent,
    type KeyboardEvent,
    type MouseEvent,
} from "react";
import { Link } from "react-router-dom";
import { createPortal } from "react-dom";
import { IconArrowLeft, IconBot, IconCheck, IconSearch } from "@sofacoding/sofa-ui";
import { listAgents, getAgent, type Agent } from "../api/agents";
import { normaliseSearch } from "../components/search";
import { useGuardChanges } from "../components/GuardChanges";
import { positionTrigger, type Position } from "../components/SelectorOrganization";
import { translate, useI18n } from "../i18n";
import "../styles/agent-selector.css";

const DEADLINE_READ_MS = 12_000;

function labelSituation(situation: string): string {
    switch (situation) {
        case "active":
            return translate("agents.agentStatusActive");
        case "inactive":
            return translate("agents.agentStatusInactive");
        case "archived":
            return translate("agents.agentStatusArchived");
        default:
            return situation;
    }
}

function labelModel(agent: Agent): string {
    const model = agent.model?.trim();
    return model ? model : translate("agents.defaultServerModel");
}

function subtitleAgent(agent: Agent): string {
    const parts = [labelModel(agent), labelSituation(agent.status)].filter(Boolean);
    return parts.join(" · ");
}

function messageError(failure: unknown): string {
    const text = failure instanceof Error ? failure.message : String(failure);
    return text.length > 120 ? `${text.slice(0, 117)}…` : text;
}

type List =
    | { state: "carregando" }
    | { state: "pronto"; agents: Agent[] }
    | { state: "erro"; message: string };

function IconArrows() {
    return (
        <svg
            className="poph-agent-select__arrows"
            viewBox="0 0 12 12"
            width="12"
            height="12"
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

export function ReturnAgents({
    orgId,
    compact,
}: {
    orgId: string;
    compact: boolean;
}) {
    const { translate: t } = useI18n();
    return (
        <Link
            to={`/orgs/${orgId}/agents`}
            className={
                compact ? "poph-agent-select__return poph-agent-select__return--compact" : "poph-agent-select__return"
            }
            aria-label={t("agents.backToAgents")}
            title={t("agents.backToAgents")}
        >
            <IconArrowLeft aria-hidden="true" className="poph-agent-select__return-arrow" />
            <span className="poph-agent-select__return-text">{t("agents.backToAgents")}</span>
        </Link>
    );
}

export function SelectorAgent({
    orgId,
    agentId,
    compact,
    onChangeName,
}: {
    orgId: string;
    agentId: string;
    compact: boolean;
    onChangeName?: (name: string) => void;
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

    const read = useRef(new Map<string, Agent[]>());
    const [list, setList] = useState<List>(() =>
        read.current.has(orgId)
            ? { state: "pronto", agents: read.current.get(orgId) ?? [] }
            : { state: "carregando" },
    );

    useEffect(() => {
        const guarded = read.current.get(orgId);
        if (guarded) {
            setList({ state: "pronto", agents: guarded });
            return;
        }
        let ended = false;
        setList({ state: "carregando" });
        const deadline = setTimeout(() => {
            if (ended) return;
            ended = true;
            setList({ state: "erro", message: translate("agents.agentsTimeout") });
        }, DEADLINE_READ_MS);
        listAgents(orgId)
            .then((agents) => {
                if (ended) return;
                ended = true;
                clearTimeout(deadline);
                read.current.set(orgId, agents);
                setList({ state: "pronto", agents });
            })
            .catch((failure: unknown) => {
                if (ended) return;
                ended = true;
                clearTimeout(deadline);
                setList({ state: "erro", message: messageError(failure) });
            });
        return () => {
            ended = true;
            clearTimeout(deadline);
        };
    }, [orgId]);

    const agents = list.state === "pronto" ? list.agents : [];
    const fromList = agents.find((agent) => agent.id === agentId) ?? null;
    const needReadStandalone = list.state === "pronto" && !fromList && agentId !== "";
    const keyOne_off = `${orgId}/${agentId}`;
    const [standalone, setStandalone] = useState<{ key: string; agent: Agent | null } | null>(null);

    useEffect(() => {
        if (!needReadStandalone) return;
        let ended = false;
        getAgent(orgId, agentId)
            .then((agent) => {
                if (!ended) setStandalone({ key: keyOne_off, agent });
            })
            .catch(() => {
                if (!ended) setStandalone({ key: keyOne_off, agent: null });
            });
        return () => {
            ended = true;
        };
    }, [needReadStandalone, keyOne_off, orgId, agentId]);

    const standaloneKey = standalone?.key === keyOne_off ? standalone : null;
    const current: Agent | null = fromList ?? standaloneKey?.agent ?? null;
    let name: string;
    if (current) name = current.name;
    else if (list.state === "erro")
        name = agentId ? t("agents.agentsUnavailable") : t("agents.noAgents");
    else if (list.state === "carregando") name = t("agents.loading");
    else if (!agentId) name = t("agents.noAgentOpen");
    else if (!standaloneKey) name = t("agents.loading");
    else name = t("agents.agentNotFound");
    const subtitulo = current ? subtitleAgent(current) : "";

    const notifyName = useRef(onChangeName);
    notifyName.current = onChangeName;
    useEffect(() => {
        notifyName.current?.(name);
    }, [name]);

    const termClean = term.trim();
    const target = normaliseSearch(termClean);
    const visible =
        target === ""
            ? agents
            : agents.filter(
                  (agent) =>
                      normaliseSearch(agent.name).includes(target) ||
                      normaliseSearch(agent.slug).includes(target),
              );
    const indexActive = visible.length === 0 ? -1 : Math.min(active, visible.length - 1);
    const idList = `${idBase}-lista`;
    const idOption = (positionList: number) => `${idBase}-opcao-${positionList}`;

    useEffect(() => {
        if (isOpen) field.current?.focus();
    }, [isOpen]);

    useEffect(() => {
        if (!isOpen || indexActive < 0) return;
        document.getElementById(`${idBase}-opcao-${indexActive}`)?.scrollIntoView?.({ block: "nearest" });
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

    function choose(agent: Agent) {
        close(true);
        if (agent.id === agentId) return;
        guard.tryNavigate(`/orgs/${orgId}/agents/${agent.id}/instructions`);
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
        const last = Math.max(visible.length - 1, 0);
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
                const chosen = indexActive >= 0 ? visible[indexActive] : undefined;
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

    function onPressTrigger(event: MouseEvent<HTMLButtonElement>) {
        if (isOpen) event.preventDefault();
    }

    const popover = isOpen
        ? createPortal(
              <div
                  ref={panel}
                  className="poph-agent-select__panel"
                  style={{
                      top: position.top,
                      left: position.left,
                      width: position.width,
                      maxHeight: position.maxHeight,
                  }}
                  onKeyDown={pressOnPopover}
                  onBlur={onExitFocus}
              >
                  <div className="poph-agent-select__search">
                      <IconSearch aria-hidden="true" />
                      <input
                          ref={field}
                          id={`${idBase}-filtro`}
                          type="text"
                          className="poph-agent-select__field"
                          placeholder={t("agents.filterAgentsPlaceholder")}
                          aria-label={t("agents.filterAgentsLabel")}
                          autoComplete="off"
                          spellCheck={false}
                          value={term}
                          aria-controls={idList}
                          aria-autocomplete="list"
                          aria-activedescendant={indexActive >= 0 ? idOption(indexActive) : undefined}
                          onChange={(event) => {
                              setTerm(event.target.value);
                              setActive(0);
                          }}
                      />
                  </div>
                  <div className="poph-agent-select__group" aria-hidden="true">
                      {t("agents.agentsOfOrg")}
                  </div>
                  {list.state === "carregando" ? (
                      <p className="poph-agent-select__notice" role="status">
                          {t("agents.loadingAgents")}
                      </p>
                  ) : list.state === "erro" ? (
                      <p className="poph-agent-select__notice" role="status">
                          {t("agents.agentsLoadFailed", { message: list.message })}
                      </p>
                  ) : visible.length === 0 ? (
                      <p className="poph-agent-select__notice" role="status">
                          {agents.length === 0
                              ? t("agents.noAgentsInOrg")
                              : t("agents.noAgentsFoundFor", { term: termClean })}
                      </p>
                  ) : (
                      <ul
                          id={idList}
                          role="listbox"
                          aria-label={t("agents.agentsOfOrg")}
                          className="poph-agent-select__list"
                      >
                          {visible.map((agent, positionList) => {
                              const destacado = positionList === indexActive;
                              const corrente = agent.id === agentId;
                              return (
                                  <li
                                      key={agent.id}
                                      id={idOption(positionList)}
                                      role="option"
                                      aria-selected={destacado}
                                      aria-current={corrente ? "true" : undefined}
                                      className={
                                          destacado
                                              ? "poph-agent-select__option poph-agent-select__option--active"
                                              : "poph-agent-select__option"
                                      }
                                      onMouseDown={(event) => event.preventDefault()}
                                      onMouseEnter={() => setActive(positionList)}
                                      onClick={() => choose(agent)}
                                  >
                                      <IconBot aria-hidden="true" />
                                      <span className="poph-agent-select__text">
                                          <span className="poph-agent-select__name">{agent.name}</span>
                                          <span className="poph-agent-select__slug">
                                              {subtitleAgent(agent)}
                                          </span>
                                      </span>
                                      {corrente && (
                                          <IconCheck
                                              className="poph-agent-select__mark"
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
        <div className={compact ? "poph-agent-select poph-agent-select--compact" : "poph-agent-select"}>
            <button
                ref={trigger}
                type="button"
                role="combobox"
                aria-haspopup="listbox"
                aria-expanded={isOpen}
                aria-controls={isOpen ? idList : undefined}
                aria-label={t("agents.agentSelectorLabel", { name: name })}
                title={name}
                className="poph-agent-select__trigger"
                onClick={() => (isOpen ? close(true) : open())}
                onMouseDown={onPressTrigger}
                onKeyDown={(event) => {
                    if (event.key === "ArrowDown" && !isOpen) {
                        event.preventDefault();
                        open();
                    }
                }}
            >
                <IconBot aria-hidden="true" className="poph-agent-select__icon" />
                <span className="poph-agent-select__column">
                    <span className="poph-agent-select__label">{name}</span>
                    {subtitulo !== "" && <span className="poph-agent-select__sub">{subtitulo}</span>}
                </span>
                <IconArrows />
            </button>
            {popover}
        </div>
    );
}
