import { SofaButton, SofaCard, SofaDrawer, SofaStatusIndicator, type SofaStatusTone } from "@sofacoding/sofa-ui";
import type { TestTurn } from "../../../api/testChat";
import { formatPriceCents, readTurnRetrieved, readTurnTimings, readTurnTools, turnDuration, countTools } from "../../../api/turnWhy";
import { useI18n } from "../../../i18n";
import { latencyLabel } from "./helpers";

export type WhyDrawerProps = {
    open: boolean;
    turn: TestTurn | null;
    loading: boolean;
    error: string | null;
    onClose: () => void;
    onRetry: () => void;
    onEditInstructions: () => void;
};

function statusOf(turn: TestTurn): { tone: SofaStatusTone; text: "done" | "failed" | "running" | "skipped" } {
    if (turn.state === "failed") return { tone: "danger", text: "failed" };
    if (turn.state === "running") return { tone: "attention", text: "running" };
    if (turn.state === "skipped") return { tone: "muted", text: "skipped" };
    return { tone: "success", text: "done" };
}

export function WhyDrawer({
    open,
    turn,
    loading,
    error,
    onClose,
    onRetry,
    onEditInstructions,
}: WhyDrawerProps) {
    const { translate } = useI18n();
    return (
        <SofaDrawer
            open={open}
            onOpenChange={(next) => {
                if (!next) onClose();
            }}
            title={translate("agentTestTab.whyTitle")}
            description={translate("agentTestTab.whyDescription")}
            closeLabel={translate("agentTestTab.whyClose")}
            footer={
                <>
                    <SofaButton variant="secondary" size="sm" onClick={onEditInstructions}>
                        {translate("agentTestTab.whyEditInstructions")}
                    </SofaButton>
                    <SofaButton variant="primary" size="sm" onClick={onClose}>
                        {translate("agentTestTab.whyCloseAction")}
                    </SofaButton>
                </>
            }
        >
            {error !== null && (
                <div className="poph-tst__why-error" role="alert">
                    <p className="poph-tst__why-error-title">{translate("testChat.panelRefreshError")}</p>
                    <p className="poph-tst__why-error-body">{error}</p>
                    <SofaButton variant="secondary" size="sm" loading={loading} onClick={onRetry}>
                        {translate("testChat.retry")}
                    </SofaButton>
                </div>
            )}

            {turn === null ? (
                <p className="poph-tst__why-empty">
                    {loading ? translate("testChat.panelRefreshing") : translate("testChat.panelEmpty")}
                </p>
            ) : (
                <Content turn={turn} />
            )}
        </SofaDrawer>
    );
}

function Content({ turn }: { turn: TestTurn }) {
    const { translate, formatNumber: fmt } = useI18n();
    const retrieved = readTurnRetrieved(turn.retrieved);
    const sources = retrieved.excerpts.length;
    const products = retrieved.products.length;
    const tools = countTools(readTurnTools(turn.tools));
    const duration = turnDuration(turn.started_at, turn.finished_at, readTurnTimings(turn.timings));
    const status = statusOf(turn);

    const sourcesText =
        sources === 1
            ? translate("agentTestTab.sourcesOne")
            : translate("agentTestTab.sourcesMany", { count: fmt(sources) });
    const productsText =
        products === 1
            ? translate("agentTestTab.productsOne")
            : translate("agentTestTab.productsMany", { count: fmt(products) });

    const summary =
        sources > 0 && products > 0
            ? translate("agentTestTab.summaryBoth", { sources: sourcesText, products: productsText })
            : sources > 0
              ? translate("agentTestTab.summarySources", { sources: sourcesText })
              : products > 0
                ? translate("agentTestTab.summaryProducts", { products: productsText })
                : translate("agentTestTab.summaryNone");

    const statusText =
        status.text === "done"
            ? duration !== null
                ? translate("agentTestTab.whyDoneIn", {
                      duration: latencyLabel(duration, translate),
                  })
                : translate("agentTestTab.whyDone")
            : status.text === "failed"
              ? translate("agentTestTab.whyFailed")
              : status.text === "running"
                ? translate("agentTestTab.whyRunning")
                : translate("agentTestTab.whySkipped");

    return (
        <div className="poph-tst__why">
            <SofaCard className="poph-tst__why-card">
                <SofaStatusIndicator tone={status.tone} className="poph-tst__why-status">
                    {statusText}
                </SofaStatusIndicator>
                <p className="poph-tst__why-summary">{summary}</p>
                {turn.error !== null && turn.error !== "" && (
                    <p className="poph-tst__why-error-line">{turn.error}</p>
                )}
            </SofaCard>

            <h3 className="poph-tst__why-eyebrow">{translate("agentTestTab.whySources")}</h3>
            {sources === 0 && products === 0 ? (
                <p className="poph-tst__why-empty">{translate("agentTestTab.noSources")}</p>
            ) : (
                <div className="poph-tst__why-cards">
                    {retrieved.excerpts.map((excerpt, index) => (
                        <SofaCard
                            key={`${excerpt.item ?? "passage"}-${index}`}
                            className="poph-tst__why-card"
                        >
                            <span className="poph-tst__why-card-title">{excerpt.title}</span>
                            <span className="poph-tst__why-card-meta">
                                {translate("agentTestTab.groupLine", {
                                    group:
                                        excerpt.group !== ""
                                            ? excerpt.group
                                            : translate("agentTestTab.noGroup"),
                                })}
                            </span>
                        </SofaCard>
                    ))}
                    {retrieved.products.map((product, index) => {
                        const price =
                            product.priceText ??
                            formatPriceCents(product.priceCents) ??
                            null;
                        return (
                            <SofaCard
                                key={`${product.product ?? "product"}-${index}`}
                                className="poph-tst__why-card"
                            >
                                <span className="poph-tst__why-card-title">
                                    {price !== null ? `${product.name} · ${price}` : product.name}
                                </span>
                                <span className="poph-tst__why-card-meta">
                                    {translate("agentTestTab.catalogLine")}
                                </span>
                            </SofaCard>
                        );
                    })}
                </div>
            )}

            <h3 className="poph-tst__why-eyebrow">{translate("agentTestTab.whyTools")}</h3>
            {tools.length === 0 ? (
                <p className="poph-tst__why-empty">{translate("agentTestTab.noTools")}</p>
            ) : (
                <SofaCard className="poph-tst__why-card">
                    <ul className="poph-tst__why-tools">
                        {tools.map((tool) => (
                            <li key={tool.name}>
                                {tool.times === 1
                                    ? translate("agentTestTab.toolLine", { name: tool.name })
                                    : translate("agentTestTab.toolLineMany", {
                                          name: tool.name,
                                          count: fmt(tool.times),
                                      })}
                            </li>
                        ))}
                    </ul>
                </SofaCard>
            )}
        </div>
    );
}
