import { useI18n } from "../i18n";

export function Help() {
    const { translate } = useI18n();
    return (
        <div className="poph-page">
            <h1 className="poph-page__title">{translate("helpCenter.pageTitle")}</h1>
            <p className="poph-page__description">{translate("helpCenter.pageDescription")}</p>
        </div>
    );
}
