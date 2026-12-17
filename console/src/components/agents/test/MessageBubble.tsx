import { SofaButton, SofaTag } from "@sofacoding/sofa-ui";
import type { FileOrigin } from "../../../api/testFile";
import { turnStateLabel } from "../../../api/turnWhy";
import { formatTime } from "../../../i18n/format";
import { useI18n } from "../../../i18n";
import { latencyLabel, readableSize } from "./helpers";
import { MessageText } from "../../inbox/message/MessageText";

export type BubbleFile = {
    key: string;
    name: string;
    sizeBytes: number | null;
    origin: FileOrigin;
};

export type FileActions = {
    downloading: string | null;
    onView: (origin: FileOrigin) => void;
    onDownload: (origin: FileOrigin) => void;
};

function Files({ files, actions }: { files: BubbleFile[]; actions: FileActions }) {
    const { translate } = useI18n();
    if (files.length === 0) return null;
    return (
        <ul className="poph-tst__files" aria-label={translate("agentTestTab.attachmentsLabel")}>
            {files.map((file) => (
                <li key={file.key} className="poph-tst__file">
                    <span className="poph-tst__file-name">
                        {file.name}
                        {file.sizeBytes !== null ? ` · ${readableSize(file.sizeBytes)}` : ""}
                    </span>
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        loading={actions.downloading === file.key}
                        onClick={() => actions.onDownload(file.origin)}
                        aria-label={translate("agentTestTab.downloadAttachment", {
                            name: file.name,
                        })}
                    >
                        {translate("testChat.download")}
                    </SofaButton>
                    {file.origin.mime.startsWith("image/") && (
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            onClick={() => actions.onView(file.origin)}
                            aria-label={translate("agentTestTab.viewAttachment", { name: file.name })}
                        >
                            {translate("testChat.view")}
                        </SofaButton>
                    )}
                </li>
            ))}
        </ul>
    );
}

export function ClientBubble({
    text,
    at,
    files,
    actions,
}: {
    text: string | null;
    at: number;
    files: BubbleFile[];
    actions: FileActions;
}) {
    return (
        <div className="poph-tst__row poph-tst__row--client">
            <div className="poph-tst__bubble poph-tst__bubble--client">
                {text !== null && text !== "" && <p className="poph-tst__text">{text}</p>}
                <Files files={files} actions={actions} />
                <span className="poph-tst__stamp">{formatTime(at)}</span>
            </div>
        </div>
    );
}

export type AgentIndicators = {
    sources: number;
    products: number;
    latencyMs: number | null;
    onWhy?: () => void;
};

export function AgentBubble({
    text,
    files,
    actions,
    indicators,
}: {
    text: string | null;
    files: BubbleFile[];
    actions: FileActions;
    indicators: AgentIndicators | null;
}) {
    const { translate, formatNumber } = useI18n();
    const hasBadges =
        indicators !== null &&
        (indicators.sources > 0 || indicators.products > 0 || indicators.onWhy !== undefined);
    return (
        <div className="poph-tst__row poph-tst__row--agent">
            <div className="poph-tst__bubble poph-tst__bubble--agent">
                {text !== null && text !== "" && (
                    <div className="poph-tst__text">
                        <MessageText text={text} dialect="markdown" />
                    </div>
                )}
                <Files files={files} actions={actions} />
            </div>
            {hasBadges && indicators !== null && (
                <div className="poph-tst__indicators">
                    {indicators.sources > 0 && (
                        <SofaTag className="poph-tst__badge">
                            {indicators.sources === 1
                                ? translate("agentTestTab.badgeSourcesOne")
                                : translate("agentTestTab.badgeSourcesMany", {
                                      count: formatNumber(indicators.sources),
                                  })}
                        </SofaTag>
                    )}
                    {indicators.products > 0 && (
                        <SofaTag className="poph-tst__badge">
                            {translate("agentTestTab.badgeCatalog")}
                        </SofaTag>
                    )}
                    {indicators.latencyMs !== null && (
                        <SofaTag tier="quiet" className="poph-tst__badge">
                            {latencyLabel(indicators.latencyMs, translate)}
                        </SofaTag>
                    )}
                    {indicators.onWhy !== undefined && (
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            className="poph-tst__why"
                            onClick={indicators.onWhy}
                        >
                            {translate("agentTestTab.why")}
                        </SofaButton>
                    )}
                </div>
            )}
        </div>
    );
}

export function StreamingAgentBubble({
    text,
    tools,
    sources,
    error,
    cancelled,
}: {
    text: string;
    tools: string[];
    sources: number | null;
    error: string | null;
    cancelled: boolean;
}) {
    const { translate, formatNumber } = useI18n();
    return (
        <div className="poph-tst__row poph-tst__row--agent">
            <div
                className="poph-tst__bubble poph-tst__bubble--agent"
                aria-busy={text === "" && error === null}
            >
                {tools.map((name, index) => (
                    <p key={`${name}-${index}`} className="poph-tst__event">
                        {translate("testChat.toolRunning", { name })}
                    </p>
                ))}
                {sources !== null && (
                    <p className="poph-tst__event">
                        {sources === 1
                            ? translate("testChat.sourcesOne")
                            : translate("testChat.sourcesMany", {
                                  count: formatNumber(sources),
                              })}
                    </p>
                )}
                {text !== "" ? (
                    <p className="poph-tst__text">
                        {text}
                        {!cancelled && error === null && (
                            <span className="poph-tst__caret" aria-hidden="true">
                                ▌
                            </span>
                        )}
                    </p>
                ) : (
                    error === null &&
                    !cancelled && (
                        <p className="poph-tst__event">{translate("agentTestTab.streaming")}</p>
                    )
                )}
                {error !== null && <p className="poph-tst__error">{error}</p>}
            </div>
        </div>
    );
}

export function NoResponseBubble({
    text,
    error,
    number,
    state,
    onWhy,
}: {
    text: string;
    error: string | null;
    number: number | null;
    state: string;
    onWhy: () => void;
}) {
    const { translate, formatNumber } = useI18n();
    return (
        <div className="poph-tst__row poph-tst__row--agent">
            <div className="poph-tst__bubble poph-tst__bubble--agent">
                <span className="poph-tst__turn-heading">
                    {number === null
                        ? translate("testChat.turnHeadingNoNumber", {
                              state: turnStateLabel(state),
                          })
                        : translate("testChat.turnHeading", {
                              number: formatNumber(number),
                              state: turnStateLabel(state),
                          })}
                </span>
                <p className="poph-tst__event">{text}</p>
                {error !== null && error !== "" && <p className="poph-tst__error">{error}</p>}
                <SofaButton variant="subtle" size="sm" className="poph-tst__why" onClick={onWhy}>
                    {translate("agentTestTab.why")}
                </SofaButton>
            </div>
        </div>
    );
}
