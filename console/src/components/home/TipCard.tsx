import { Link } from "react-router-dom";
import { IconArrowRight, SofaCard } from "@sofacoding/sofa-ui";
import { IconLightbulb } from "../shell/icons";
import { useI18n } from "../../i18n";

export type TipCardProps = {
    orgId: string;
};

export function TipCard({ orgId }: TipCardProps) {
    const { translate } = useI18n();
    return (
        <SofaCard padding="none" className="poph-hm-tip">
            <div className="poph-hm-tip__head">
                <span className="poph-hm-tip__icon">
                    <IconLightbulb size={16} />
                </span>
                <h2 className="poph-hm-tip__title">{translate("home.tipTitle")}</h2>
            </div>
            <p className="poph-hm-tip__body">{translate("home.tipBody")}</p>
            <Link
                className="poph-hm-tip__link"
                to={`/orgs/${encodeURIComponent(orgId)}/ajuda#simulator`}
            >
                {translate("home.tipLink")}
                <IconArrowRight size={11} />
            </Link>
        </SofaCard>
    );
}
