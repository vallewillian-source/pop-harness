import { useParams } from "react-router-dom";
import { useI18n } from "../i18n";

export function Channels() {
    const { orgId = "" } = useParams();
    const { translate } = useI18n();
    return (
        <div className="poph-page">
            <h1 className="poph-page__title">{translate("channels.pageTitle")}</h1>
            <p className="poph-page__description">{translate("channels.pageDescription")}</p>
            <span>{orgId}</span>
        </div>
    );
}
