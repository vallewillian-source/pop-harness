import { useParams } from "react-router-dom";
import { useHomeData } from "../components/shell/homeData";

export function Home() {
    const { orgId = "" } = useParams();
    const { data, loading, error } = useHomeData(orgId);
    return (
        <div className="poph-home">
            <h1>{data?.org.name ?? "Início"}</h1>
            <p>{loading ? "Carregando…" : error ? "Erro" : "Pronto"}</p>
        </div>
    );
}
