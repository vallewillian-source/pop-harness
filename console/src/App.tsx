
import { useEffect, type ReactNode } from "react";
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
import { ContactsScreen } from "./screens/contacts/ContactsScreen";
import { ConnectWhatsapp } from "./screens/channels/ConnectWhatsapp";
import { ElementMatrix } from "./screens/channels/ElementMatrix";
import { Help } from "./screens/Help";
import {
    resolveDefaultOrgPath,
    useSession,
    writeLastOrgId,
    type Session,
} from "./session/Session";
import type { Membership } from "./session/organization";
import { externalLoginAddress } from "./session/externalLogin";
import { useUiConfig, useUiConfigReady } from "./ui/UiConfigProvider";
import { useDocumentTitle } from "./ui/documentTitle";
import { AdminOnly, OrgAdminOnly, OrgWriteOnly } from "./session/gate";
import { AgentLayout } from "./screens/agents/AgentLayout";
import { AgentSpeech } from "./screens/agents/AgentSpeech";
import { AgentKnowledgeTab } from "./screens/agents/AgentKnowledgeTab";
import { AgentServiceTab } from "./screens/agents/AgentServiceTab";
import { AgentFilesTab } from "./screens/agents/AgentFilesTab";
import { AgentTestTab } from "./screens/agents/AgentTestTab";
import { AgentAdvancedTab } from "./screens/agents/AgentAdvancedTab";
import { AgentsList } from "./screens/agents/AgentsList";
import { AgentWizard } from "./screens/agents/AgentWizard";
import { AccountLogin } from "./screens/auth/AccountLogin";
import { AccountSignup } from "./screens/auth/AccountSignup";
import { PasswordForgot, PasswordReset } from "./screens/auth/PasswordRecovery";
import { signupPlanSearch } from "./screens/auth/plans";
import { TokenLogin } from "./screens/auth/TokenLogin";
import { loginMode, showsTokenScreen } from "./session/loginMode";
import { TeamScreen } from "./screens/team/TeamScreen";
import { UsersScreen } from "./screens/users/UsersScreen";
import { CatalogScreen } from "./screens/catalog/CatalogScreen";
import { CompanyScreen } from "./screens/company/CompanyScreen";
import { DiagnosticsScreen } from "./screens/diagnostics/DiagnosticsScreen";
import { CompaniesScreen } from "./screens/companies/CompaniesScreen";
import { InboxWorkspace, InboxWorkspaceEmpty } from "./screens/inbox/InboxWorkspace";
import { ConversationView } from "./screens/inbox/ConversationView";
import { InternalChat } from "./screens/inbox/InternalChat";
import { InternalInboxProvider } from "./components/inbox/internalInbox";
import {
    protectedExtensionRouteElements,
    publicExtensionRouteElements,
    useExtensions,
} from "./extensions/registry";

function KeyedConversationView() {
    const { conversationId = "" } = useParams();
    return <ConversationView key={conversationId} />;
}

function KeyedInternalChat() {
    const { conversationId = "" } = useParams();
    return <InternalChat key={conversationId} />;
}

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

export function SessionGate({ children }: { children: ReactNode }) {
    const { session, booting, externalLoginFailed } = useSession();
    const config = useUiConfig();
    const { pathname, search } = useLocation();
    const account = loginMode(config) === "account";
    const external = account
        ? null
        : externalLoginAddress(config, window.location.origin, pathname, search);
    const redirect = !booting && session === null && external !== null && !externalLoginFailed;

    useEffect(() => {
        if (redirect && external !== null) window.location.assign(external);
    }, [redirect, external]);

    if (booting) return null;
    if (session === null) {
        return redirect ? null : <Navigate to={`/login${signupPlanSearch(search)}`} replace />;
    }
    return <>{children}</>;
}

function activeOrganizationId(
    session: Session | null,
    memberships: readonly Membership[],
): string | null {
    if (session === null || session.kind !== "human" || session.scope === "global") {
        return null;
    }
    const current = memberships.find((item) => item.current);
    if (current !== undefined) {
        const org = session.orgs.find(
            (item) =>
                item.id === current.tenantId ||
                item.external_tenant_id === current.tenantId,
        );
        if (org !== undefined) return org.id;
    }
    return session.orgs.length === 1 ? (session.orgs[0]?.id ?? null) : null;
}

export function ActiveOrganizationGate({ children }: { children: ReactNode }) {
    const { session, booting, memberships } = useSession();
    const { pathname } = useLocation();
    if (booting) return null;
    const parts = pathname.split("/").filter(Boolean);
    const urlOrgId = parts[0] === "orgs" ? (parts[1] ?? null) : null;
    const activeId = activeOrganizationId(session, memberships);
    if (urlOrgId !== null && activeId !== null && urlOrgId !== activeId) {
        return (
            <Navigate
                to={`/orgs/${encodeURIComponent(activeId)}/inicio`}
                replace
            />
        );
    }
    return <>{children}</>;
}

function Protegido() {
    return (
        <SessionGate>
            <GuardChangesProvider>
                <RememberLastOrg />
                <ActiveOrganizationGate>
                    <Shell>
                        <Outlet />
                    </Shell>
                </ActiveOrganizationGate>
            </GuardChangesProvider>
        </SessionGate>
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

function DepartmentsRedirect() {
    const { orgId = "" } = useParams();
    return <Navigate to={`/orgs/${encodeURIComponent(orgId)}/departamentos`} replace />;
}

function UsersRedirect() {
    const { orgId = "" } = useParams();
    return <Navigate to={`/orgs/${encodeURIComponent(orgId)}/usuarios`} replace />;
}

function UsersGate({ children }: { children: ReactNode }) {
    const config = useUiConfig();
    const { session, booting, canAdmin } = useSession();
    const { orgId = "" } = useParams();
    if (booting && session === null) return null;
    if (!config.pop_auth || session?.kind !== "human" || !canAdmin) {
        return <Navigate to={`/orgs/${encodeURIComponent(orgId)}/inicio`} replace />;
    }
    return <>{children}</>;
}

function useAuthScreen(): "loading" | "session" | "account" | "token" {
    const { session, booting } = useSession();
    const config = useUiConfig();
    const ready = useUiConfigReady();
    if (session) return "session";
    if (booting || !ready) return "loading";
    return loginMode(config);
}

export function LoginOrSignIn() {
    const { session } = useSession();
    const screen = useAuthScreen();
    if (screen === "session" && session) {
        return <Navigate to={resolveDefaultOrgPath(session.orgs)} replace />;
    }
    if (screen === "loading") return null;
    return screen === "account" ? <AccountLogin /> : <TokenLogin />;
}

export function TokenSignIn() {
    const { session } = useSession();
    const config = useUiConfig();
    const screen = useAuthScreen();
    if (screen === "session" && session) {
        return <Navigate to={resolveDefaultOrgPath(session.orgs)} replace />;
    }
    if (screen === "loading") return null;
    if (!showsTokenScreen(config)) return <Navigate to="/login" replace />;
    return <TokenLogin />;
}

function AccountOnly({ children }: { children: ReactNode }) {
    const { session } = useSession();
    const { search } = useLocation();
    const screen = useAuthScreen();
    if (screen === "session" && session) {
        return <Navigate to={resolveDefaultOrgPath(session.orgs)} replace />;
    }
    if (screen === "loading") return null;
    if (screen !== "account") return <Navigate to={`/login${signupPlanSearch(search)}`} replace />;
    return <>{children}</>;
}

export function App() {
    useDocumentTitle();
    const extensions = useExtensions();
    return (
        <Routes>
            <Route path="/login" element={<LoginOrSignIn />} />
            <Route path="/login/token" element={<TokenSignIn />} />
            <Route
                path="/signup"
                element={
                    <AccountOnly>
                        <AccountSignup />
                    </AccountOnly>
                }
            />
            <Route
                path="/password/forgot"
                element={
                    <AccountOnly>
                        <PasswordForgot />
                    </AccountOnly>
                }
            />
            <Route
                path="/password/reset"
                element={
                    <AccountOnly>
                        <PasswordReset />
                    </AccountOnly>
                }
            />
            {publicExtensionRouteElements(extensions.routes)}
            <Route element={<Protegido />}>
                <Route path="/" element={<SessionHome />} />
                <Route path="/inicio" element={<SessionHome />} />
                <Route
                    path="/orgs"
                    element={
                        <AdminOnly>
                            <CompaniesScreen />
                        </AdminOnly>
                    }
                />
                <Route
                    path="/empresas"
                    element={
                        <AdminOnly>
                            <CompaniesScreen />
                        </AdminOnly>
                    }
                />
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
                    element={
                        <OrgAdminOnly>
                            <CompanyScreen tab="access" />
                        </OrgAdminOnly>
                    }
                />
                <Route
                    path="/orgs/:orgId/empresa/mcp"
                    element={
                        <OrgAdminOnly>
                            <CompanyScreen tab="mcp" />
                        </OrgAdminOnly>
                    }
                />
                <Route
                    path="/orgs/:orgId/empresa/backup"
                    element={
                        <OrgAdminOnly>
                            <CompanyScreen tab="backup" />
                        </OrgAdminOnly>
                    }
                />
                <Route path="/orgs/:orgId/empresa/users" element={<UsersRedirect />} />
                <Route path="/orgs/:orgId/users" element={<UsersRedirect />} />
                {extensions.companyTabs.map((tab) => (
                    <Route
                        key={`company-tab:${tab.id}`}
                        path={`/orgs/:orgId/empresa/${tab.id}`}
                        element={
                            tab.adminOnly ? (
                                <OrgAdminOnly>
                                    <CompanyScreen tab="data" extensionTab={tab.id} />
                                </OrgAdminOnly>
                            ) : (
                                <CompanyScreen tab="data" extensionTab={tab.id} />
                            )
                        }
                    />
                ))}
                <Route path="/orgs/:orgId/knowledge" element={<KnowledgeScreen />} />
                <Route
                    path="/orgs/:orgId/inbox"
                    element={
                        <InternalInboxProvider>
                            <InboxWorkspace />
                        </InternalInboxProvider>
                    }
                >
                    <Route index element={<InboxWorkspaceEmpty />} />
                    <Route path=":conversationId" element={<KeyedConversationView />} />
                    <Route path="internal" element={<KeyedInternalChat />} />
                    <Route path="internal/line/:conversationId" element={<KeyedConversationView />} />
                    <Route path="internal/:conversationId" element={<KeyedInternalChat />} />
                </Route>
                <Route path="/orgs/:orgId/channels" element={<ChannelsScreen />} />
                <Route path="/orgs/:orgId/contacts" element={<ContactsScreen />} />
                <Route
                    path="/orgs/:orgId/channels/whatsapp/connect"
                    element={<ConnectWhatsapp />}
                />
                <Route path="/orgs/:orgId/channels/element" element={<ElementMatrix />} />
                <Route path="/orgs/:orgId/ajuda" element={<Help />} />
                <Route path="/orgs/:orgId/departamentos" element={<TeamScreen />} />
                <Route
                    path="/orgs/:orgId/usuarios"
                    element={
                        <UsersGate>
                            <UsersScreen />
                        </UsersGate>
                    }
                />
                <Route path="/orgs/:orgId/structure" element={<DepartmentsRedirect />} />
                <Route path="/orgs/:orgId/equipe" element={<DepartmentsRedirect />} />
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
                    element={
                        <OrgAdminOnly>
                            <DiagnosticsScreen />
                        </OrgAdminOnly>
                    }
                />
                <Route
                    path="/orgs/:orgId/diagnostico"
                    element={
                        <OrgAdminOnly>
                            <DiagnosticsScreen />
                        </OrgAdminOnly>
                    }
                />
                <Route path="/orgs/:orgId/matrix" element={<MatrixRedirect />} />
                <Route path="/orgs/:orgId/agents" element={<AgentsList />} />
                <Route
                    path="/orgs/:orgId/agents/new"
                    element={
                        <OrgWriteOnly>
                            <AgentWizard />
                        </OrgWriteOnly>
                    }
                />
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
                {protectedExtensionRouteElements(extensions.routes)}
                <Route path="*" element={<SessionHome />} />
            </Route>
        </Routes>
    );
}
