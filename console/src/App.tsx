
import { useEffect } from "react";
import {
    Navigate,
    Outlet,
    Route,
    Routes,
    useLocation,
    useParams,
} from "react-router-dom";
import { GuardChangesProvider } from "./components/GuardChanges";
import { Shell } from "./components/shell/Shell";
import { Home } from "./screens/Home";
import { KnowledgeScreen } from "./screens/knowledge/KnowledgeScreen";
import { ChannelsScreen } from "./screens/channels/ChannelsScreen";
import { ConnectWhatsapp } from "./screens/channels/ConnectWhatsapp";
import { ElementMatrix } from "./screens/channels/ElementMatrix";
import { Help } from "./screens/Help";
import { resolveDefaultOrgPath, useSession, writeLastOrgId } from "./session/Session";
import { AgentLayout } from "./screens/agents/AgentLayout";
import { AgentSpeech } from "./screens/agents/AgentSpeech";
import { AgentKnowledgeTab } from "./screens/agents/AgentKnowledgeTab";
import { AgentServiceTab } from "./screens/agents/AgentServiceTab";
import { AgentFilesTab } from "./screens/agents/AgentFilesTab";
import { AgentTestTab } from "./screens/agents/AgentTestTab";
import { AgentAdvancedTab } from "./screens/agents/AgentAdvancedTab";
import { AgentsList } from "./screens/agents/AgentsList";
import { AgentWizard } from "./screens/agents/AgentWizard";
import { Login } from "./screens/Login";
import { TeamScreen } from "./screens/team/TeamScreen";
import { CatalogScreen } from "./screens/catalog/CatalogScreen";
import { CompanyScreen } from "./screens/company/CompanyScreen";
import { DiagnosticsScreen } from "./screens/diagnostics/DiagnosticsScreen";
import { CompaniesScreen } from "./screens/companies/CompaniesScreen";

function RememberLastOrg() {
    const { session } = useSession();
    const { pathname } = useLocation();
    useEffect(() => {
        const [root, orgId] = pathname.split("/").filter(Boolean);
        if (root !== "orgs" || !orgId) return;
        if (session?.orgs.some((org) => org.id === orgId)) writeLastOrgId(orgId);
    }, [pathname, session]);
    return null;
}

function Protegido() {
    const { session } = useSession();
    if (!session) {
        return <Navigate to="/login" replace />;
    }
    return (
        <GuardChangesProvider>
            <RememberLastOrg />
            <Shell>
                <Outlet />
            </Shell>
        </GuardChangesProvider>
    );
}

function SessionHome() {
    const { session } = useSession();
    return <Navigate to={resolveDefaultOrgPath(session?.orgs ?? [])} replace />;
}

function IntegrationsRedirect() {
    const { orgId = "" } = useParams();
    return <Navigate to={`/orgs/${encodeURIComponent(orgId)}/channels`} replace />;
}

function MatrixRedirect() {
    const { orgId = "" } = useParams();
    return <Navigate to={`/orgs/${encodeURIComponent(orgId)}/channels/element`} replace />;
}

function LoginOrSignIn() {
    const { session } = useSession();
    return session ? <Navigate to={resolveDefaultOrgPath(session.orgs)} replace /> : <Login />;
}

export function App() {
    return (
        <Routes>
            <Route path="/login" element={<LoginOrSignIn />} />
            <Route element={<Protegido />}>
                <Route path="/" element={<SessionHome />} />
                <Route path="/inicio" element={<SessionHome />} />
                <Route path="/orgs" element={<CompaniesScreen />} />
                <Route path="/empresas" element={<CompaniesScreen />} />
                <Route path="/orgs/:orgId" element={<Home />} />
                <Route path="/orgs/:orgId/inicio" element={<Home />} />
                <Route path="/orgs/:orgId/empresa" element={<CompanyScreen tab="data" />} />
                <Route
                    path="/orgs/:orgId/empresa/dados"
                    element={<CompanyScreen tab="data" />}
                />
                <Route path="/orgs/:orgId/empresa/ia" element={<CompanyScreen tab="ai" />} />
                <Route
                    path="/orgs/:orgId/empresa/acesso"
                    element={<CompanyScreen tab="access" />}
                />
                <Route
                    path="/orgs/:orgId/empresa/backup"
                    element={<CompanyScreen tab="backup" />}
                />
                <Route path="/orgs/:orgId/knowledge" element={<KnowledgeScreen />} />
                <Route path="/orgs/:orgId/channels" element={<ChannelsScreen />} />
                <Route
                    path="/orgs/:orgId/channels/whatsapp/connect"
                    element={<ConnectWhatsapp />}
                />
                <Route path="/orgs/:orgId/channels/element" element={<ElementMatrix />} />
                <Route path="/orgs/:orgId/ajuda" element={<Help />} />
                <Route path="/orgs/:orgId/structure" element={<TeamScreen />} />
                <Route path="/orgs/:orgId/equipe" element={<TeamScreen />} />
                <Route
                    path="/orgs/:orgId/products"
                    element={<CatalogScreen tab="products" />}
                />
                <Route
                    path="/orgs/:orgId/products/categories"
                    element={<CatalogScreen tab="categories" />}
                />
                <Route
                    path="/orgs/:orgId/operacao"
                    element={<DiagnosticsScreen />}
                />
                <Route
                    path="/orgs/:orgId/diagnostico"
                    element={<DiagnosticsScreen />}
                />
                <Route path="/orgs/:orgId/matrix" element={<MatrixRedirect />} />
                <Route path="/orgs/:orgId/agents" element={<AgentsList />} />
                <Route path="/orgs/:orgId/agents/new" element={<AgentWizard />} />
                <Route path="/orgs/:orgId/agents/:agentId" element={<AgentLayout />}>
                    <Route index element={<Navigate to="instructions" replace />} />
                    <Route path="instructions" element={<AgentSpeech />} />
                    <Route path="knowledge-base" element={<AgentKnowledgeTab />} />
                    <Route path="atendimento" element={<AgentServiceTab />} />
                    <Route path="files" element={<AgentFilesTab />} />
                    <Route path="test-chat" element={<AgentTestTab />} />
                    <Route path="avancado" element={<AgentAdvancedTab />} />
                    <Route path="routing" element={<Navigate to="../atendimento" replace />} />
                    <Route path="model-jev" element={<Navigate to="../avancado" replace />} />
                </Route>
                <Route
                    path="/orgs/:orgId/agents/:agentId/integrations"
                    element={<IntegrationsRedirect />}
                />
                <Route path="*" element={<SessionHome />} />
            </Route>
        </Routes>
    );
}
