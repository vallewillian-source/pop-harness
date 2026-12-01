import { useParams } from "react-router-dom";
import { useI18n } from "../i18n";

export function KnowledgeLibrary() {
    const { orgId = "" } = useParams();
    const { translate } = useI18n();
    return (
        <div className="poph-page">
            <h1 className="poph-page__title">{translate("library.pageTitle")}</h1>
            <p className="poph-page__description">{translate("library.pageDescription")}</p>
            <span>{orgId}</span>
        </div>
    );
}
