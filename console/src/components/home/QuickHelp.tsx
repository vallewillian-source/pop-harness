import type { ReactNode } from "react";
import { Link } from "react-router-dom";
import { IconArrowRight, IconChevronRight, IconPhone } from "@sofacoding/sofa-ui";
import { IconBookOpen, IconCircleHelp } from "../shell/icons";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";

export type QuickHelpProps = {
    orgId: string;
    live: boolean;
};

type HelpCard = {
    id: string;
    to: string;
    icon: ReactNode;
    title: TranslationKey;
    body: TranslationKey;
};

export function QuickHelp({ orgId, live }: QuickHelpProps) {
    const { translate } = useI18n();
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    const cards: HelpCard[] = [
        {
            id: "teach",
            to: `${base}/knowledge`,
            icon: <IconBookOpen size={16} />,
            title: "home.helpTeachTitle",
            body: "home.helpTeachBody",
        },
        live
            ? {
                  id: "glossary",
                  to: `${base}/ajuda`,
                  icon: <IconCircleHelp size={16} />,
                  title: "home.helpGlossaryTitle",
                  body: "home.helpGlossaryBody",
              }
            : {
                  id: "whatsapp",
                  to: `${base}/channels`,
                  icon: <IconPhone size={16} />,
                  title: "home.helpWhatsappTitle",
                  body: "home.helpWhatsappBody",
              },
    ];

    return (
        <section className="poph-hm-help" aria-labelledby="poph-hm-help-title">
            <div className="poph-hm-help__head">
                <h2 className="poph-hm-help__title" id="poph-hm-help-title">
                    {translate("home.helpTitle")}
                </h2>
                <Link className="poph-hm-help__all" to={`${base}/ajuda`}>
                    {translate("home.helpViewAll")}
                    <IconArrowRight size={12} />
                </Link>
            </div>
            <div className="poph-hm-help__grid">
                {cards.map((card) => (
                    <Link key={card.id} className="poph-hm-help__card" to={card.to}>
                        <span className="poph-hm-help__icon">{card.icon}</span>
                        <span className="poph-hm-help__text">
                            <span className="poph-hm-help__card-title">
                                {translate(card.title)}
                            </span>
                            <span className="poph-hm-help__card-body">
                                {translate(card.body)}
                            </span>
                        </span>
                        <span className="poph-hm-help__chevron">
                            <IconChevronRight size={14} />
                        </span>
                    </Link>
                ))}
            </div>
        </section>
    );
}
