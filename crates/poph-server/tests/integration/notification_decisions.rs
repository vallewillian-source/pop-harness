use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_server::ServerState;
use poph_store::{
    AdminIntegration, Agent, Conversation, IntegrationOwner, NewAgent, NewConversation,
    NewDepartment, NewInboxItemWithMessage, NewInternalConversation, NewOrg, Org, Store,
};
use poph_types::{ConversationId, DepartmentId, HarnessConfig, IntegrationId, MessageId, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method};
use serde_json::{Value, json};

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "poph-notification-decisions-{label}-{}-{}",
            std::process::id(),
            OrgId::generate()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("data")).expect("data folder");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("data");
        config.validate().expect("valid configuration");
        let store = Store::open(&config).expect("opens the database");
        Self {
            dir,
            store: Arc::new(store),
            config,
        }
    }

    fn state(&self) -> ServerState {
        ServerState::new(Arc::clone(&self.store), self.config.clone()).expect("server state")
    }

    fn org(&self, slug: &str) -> Org {
        self.store
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
    }

    fn token(&self, org: OrgId, label: &str) -> (String, String) {
        let secret = format!("secret-{label}");
        let hash = hash_argon2(&secret);
        let created = self
            .store
            .tokens()
            .create(Some(org), label, &hash)
            .expect("creates the token");
        (
            format!("poph_{}_{secret}", created.id),
            created.id.to_string(),
        )
    }

    fn agent(&self, org: &Org, slug: &str) -> Agent {
        self.store
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: format!("Agent {slug}"),
                    slug: slug.to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
    }

    fn department(&self, org: &Org, name: &str) -> DepartmentId {
        self.store
            .departments()
            .create(
                org.id,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
            .id
    }

    fn members(&self, org: &Org, department: DepartmentId, actors: &[&str]) {
        let actors: Vec<String> = actors.iter().map(|actor| (*actor).to_owned()).collect();
        self.store
            .department_memberships()
            .replace(org.id, department, &actors)
            .expect("department members");
    }

    fn conversation(
        &self,
        org: &Org,
        agent: &Agent,
        channel: &str,
        integration: Option<IntegrationId>,
        department: Option<DepartmentId>,
    ) -> Conversation {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: integration,
                    channel: channel.to_owned(),
                    external_peer: Some("5511999999999".to_owned()),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
    }

    fn member_channel(&self, org: &Org, owner: &str) -> IntegrationId {
        let channel = self
            .store
            .create_org_integration(
                org.id,
                IntegrationOwner::Member(owner.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the member-owned channel");
        channel_id(&channel)
    }

    fn inbound(&self, org: OrgId, integration: IntegrationId, conversation: ConversationId) -> u64 {
        self.store
            .inbox()
            .receive_with_message(
                org,
                NewInboxItemWithMessage {
                    integration_id: integration,
                    external_id: format!("external-{}", MessageId::generate()),
                    event_json: "{}".to_owned(),
                    conversation_id: conversation,
                    message_id: MessageId::generate(),
                    text: "a private customer detail".to_owned(),
                    attachments_json: "[]".to_owned(),
                },
            )
            .expect("inbound message");
        self.store
            .push_subscriptions()
            .latest_event_seq()
            .expect("event seq")
    }

    fn assign(&self, org: OrgId, conversation: ConversationId, assignee: &str, actor: &str) {
        self.store
            .conversations()
            .assign_audited(
                org,
                conversation,
                Some(assignee.to_owned()),
                actor.to_owned(),
            )
            .expect("assigns the conversation");
    }
}

fn channel_id(channel: &AdminIntegration) -> IntegrationId {
    channel.id.parse().expect("integration id")
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

async fn serve(state: ServerState) -> String {
    let app = poph_server::router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = format!("http://{}", listener.local_addr().expect("address"));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    address
}

struct Response {
    status: reqwest::StatusCode,
    json: Value,
    text: String,
}

async fn request(base: &str, path: &str, token: Option<&str>) -> Response {
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client");
    let mut call = client.request(Method::GET, format!("{base}{path}"));
    if let Some(token) = token {
        call = call.bearer_auth(token);
    }
    let response = call.send().await.expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    Response { status, json, text }
}

fn decision_path(org: OrgId, seq: u64) -> String {
    format!("/admin/v1/orgs/{org}/notifications/events/{seq}")
}

async fn decide(base: &str, org: OrgId, seq: u64, token: &str) -> Response {
    request(base, &decision_path(org, seq), Some(token)).await
}

#[tokio::test]
async fn decision_notifies_each_target_and_never_leaks_non_targets() {
    let c = Scenario::new("rule");
    let state = c.state();
    assert!(
        state.push.is_none(),
        "the decision route must not require VAPID"
    );
    let base = serve(state).await;
    let org_a = c.org("rule-a");
    let org_b = c.org("rule-b");
    let agent_a = c.agent(&org_a, "rule-a");
    let agent_b = c.agent(&org_b, "rule-b");
    let support = c.department(&org_a, "Support");
    let (token_ana, actor_ana) = c.token(org_a.id, "ana");
    let (token_alice, actor_alice) = c.token(org_a.id, "alice");
    let (token_dave, actor_dave) = c.token(org_a.id, "dave");
    let (token_bob, actor_bob) = c.token(org_a.id, "bob");
    let (token_carol, actor_carol) = c.token(org_a.id, "carol");
    let (token_manager, actor_manager) = c.token(org_a.id, "manager");
    let (token_mia, actor_mia) = c.token(org_b.id, "mia");
    c.members(&org_a, support, &[&actor_dave, &actor_bob]);

    let member_line = c.member_channel(&org_a, &actor_alice);
    let member_conv = c.conversation(
        &org_a,
        &agent_a,
        "whatsapp",
        Some(member_line),
        Some(support),
    );
    let before_member_assignment = c
        .store
        .push_subscriptions()
        .latest_event_seq()
        .expect("seq");
    c.assign(org_a.id, member_conv.id, &actor_ana, &actor_manager);
    let member_assignment_seq = c
        .store
        .push_subscriptions()
        .latest_event_seq()
        .expect("seq");
    assert_eq!(member_assignment_seq, before_member_assignment + 2);
    let member_message_seq = c.inbound(org_a.id, member_line, member_conv.id);

    let department_conv = c.conversation(&org_a, &agent_a, "whatsapp", None, Some(support));
    c.assign(org_a.id, department_conv.id, &actor_ana, &actor_manager);
    let department_message_seq = c.inbound(org_a.id, IntegrationId::generate(), department_conv.id);
    c.assign(org_a.id, department_conv.id, &actor_bob, &actor_manager);
    let department_assignment_seq = c
        .store
        .push_subscriptions()
        .latest_event_seq()
        .expect("seq");

    let internal = c
        .store
        .internal_chat()
        .create(
            org_a.id,
            NewInternalConversation {
                title: Some("Shift"),
                created_by: &actor_carol,
                participant_ids: std::slice::from_ref(&actor_ana),
            },
        )
        .expect("internal conversation");
    c.store
        .internal_chat()
        .post(
            org_a.id,
            internal.id,
            &actor_carol,
            "Carol",
            "hello team",
            None,
        )
        .expect("internal message");
    let internal_message_seq = c
        .store
        .push_subscriptions()
        .latest_event_seq()
        .expect("seq");

    let closed_conv = c.conversation(&org_a, &agent_a, "whatsapp", None, Some(support));
    c.assign(org_a.id, closed_conv.id, &actor_ana, &actor_manager);
    let closed_message_seq = c.inbound(org_a.id, IntegrationId::generate(), closed_conv.id);
    let closed_version = c
        .store
        .conversations()
        .get(org_a.id, closed_conv.id)
        .expect("conversation")
        .version;
    c.store
        .conversations()
        .close_audited(
            org_a.id,
            closed_conv.id,
            closed_version,
            actor_manager.clone(),
        )
        .expect("closes the conversation");

    let org_b_conv = c.conversation(&org_b, &agent_b, "whatsapp", None, None);
    c.assign(org_b.id, org_b_conv.id, &actor_mia, &actor_manager);
    let org_b_message_seq = c.inbound(org_b.id, IntegrationId::generate(), org_b_conv.id);
    assert_ne!(org_b_message_seq, department_message_seq);

    let assignee = decide(&base, org_a.id, member_message_seq, &token_ana).await;
    assert_eq!(
        assignee.status,
        reqwest::StatusCode::OK,
        "{}",
        assignee.text
    );
    assert_eq!(assignee.json["notify"], true);
    let notification = &assignee.json["notification"];
    assert_eq!(notification["version"], 1);
    assert_eq!(notification["kind"], "message.created");
    assert_eq!(notification["title"], "New message");
    assert_eq!(notification["body"], "Support · WhatsApp");
    assert_eq!(notification["org_id"], org_a.id.to_string());
    assert_eq!(notification["conversation_id"], member_conv.id.to_string());
    assert_eq!(notification["department"], "Support");
    assert_eq!(notification["channel"], "whatsapp");
    assert_eq!(
        notification["url"],
        format!("/orgs/{}/inbox/{}", org_a.id, member_conv.id)
    );
    assert!(
        !assignee.text.contains("a private customer detail")
            && !assignee.text.contains("5511999999999"),
        "private data leaked: {}",
        assignee.text
    );

    let owner = decide(&base, org_a.id, member_message_seq, &token_alice).await;
    assert_eq!(owner.json["notify"], true, "{}", owner.text);
    assert_eq!(owner.json["notification"]["kind"], "message.created");

    let department_member = decide(&base, org_a.id, department_message_seq, &token_dave).await;
    assert_eq!(
        department_member.json["notify"], true,
        "{}",
        department_member.text
    );
    assert_eq!(
        department_member.json["notification"]["conversation_id"],
        department_conv.id.to_string()
    );

    let internal_participant = decide(&base, org_a.id, internal_message_seq, &token_ana).await;
    assert_eq!(
        internal_participant.json["notify"], true,
        "{}",
        internal_participant.text
    );
    assert_eq!(
        internal_participant.json["notification"]["channel"],
        "internal"
    );
    assert_eq!(
        internal_participant.json["notification"]["body"],
        "Internal chat"
    );

    let new_assignee = decide(&base, org_a.id, department_assignment_seq, &token_bob).await;
    assert_eq!(new_assignee.json["notify"], true, "{}", new_assignee.text);
    assert_eq!(
        new_assignee.json["notification"]["kind"],
        "assignment.changed"
    );
    assert_eq!(new_assignee.json["notification"]["title"], "New assignment");
    assert_eq!(
        new_assignee.json["notification"]["conversation_id"],
        department_conv.id.to_string()
    );

    let member_assignee = decide(&base, org_a.id, member_assignment_seq, &token_ana).await;
    assert_eq!(
        member_assignee.json["notify"], true,
        "{}",
        member_assignee.text
    );
    assert_eq!(
        member_assignee.json["notification"]["kind"],
        "assignment.changed"
    );

    let other_org_target = decide(&base, org_b.id, org_b_message_seq, &token_mia).await;
    assert_eq!(
        other_org_target.json["notify"], true,
        "{}",
        other_org_target.text
    );

    let unknown_seq = c
        .store
        .push_subscriptions()
        .latest_event_seq()
        .expect("seq")
        + 1_000;
    let conversation_updated_seq = member_assignment_seq - 1;
    let false_cases = [
        (
            "second operator on the member line",
            org_a.id,
            member_message_seq,
            &token_dave,
        ),
        (
            "another operator on the member line",
            org_a.id,
            member_message_seq,
            &token_bob,
        ),
        (
            "manager without target",
            org_a.id,
            department_message_seq,
            &token_manager,
        ),
        (
            "manager on the member line",
            org_a.id,
            member_message_seq,
            &token_manager,
        ),
        (
            "actor of the assignment",
            org_a.id,
            department_assignment_seq,
            &token_manager,
        ),
        (
            "previous assignee",
            org_a.id,
            department_assignment_seq,
            &token_ana,
        ),
        (
            "department member on assignment",
            org_a.id,
            department_assignment_seq,
            &token_dave,
        ),
        (
            "author of the internal message",
            org_a.id,
            internal_message_seq,
            &token_carol,
        ),
        (
            "operator outside the internal chat",
            org_a.id,
            internal_message_seq,
            &token_bob,
        ),
        (
            "closed conversation",
            org_a.id,
            closed_message_seq,
            &token_ana,
        ),
        (
            "event of another organization",
            org_a.id,
            org_b_message_seq,
            &token_ana,
        ),
        ("unknown sequence", org_a.id, unknown_seq, &token_ana),
        (
            "non-notifying kind",
            org_a.id,
            conversation_updated_seq,
            &token_ana,
        ),
        (
            "owner on assignment of another actor",
            org_a.id,
            member_assignment_seq,
            &token_alice,
        ),
    ];
    let mut first_text: Option<String> = None;
    for (label, org, seq, token) in false_cases {
        let response = decide(&base, org, seq, token).await;
        assert_eq!(
            response.status,
            reqwest::StatusCode::OK,
            "{label}: {}",
            response.text
        );
        assert_eq!(
            response.json,
            json!({ "notify": false }),
            "{label}: {}",
            response.text
        );
        let text = match &first_text {
            Some(first) => {
                assert_eq!(
                    &response.text, first,
                    "{label} answered a different body than the other non-targets"
                );
                first.clone()
            }
            None => {
                first_text = Some(response.text.clone());
                response.text.clone()
            }
        };
        assert_eq!(text, "{\"notify\":false}", "{label}");
        assert!(
            !text.contains(&org_a.id.to_string()) && !text.contains(&org_b.id.to_string()),
            "{label} leaked an organization id: {text}"
        );
    }

    let anonymous = request(&base, &decision_path(org_a.id, member_message_seq), None).await;
    assert_eq!(anonymous.status, reqwest::StatusCode::UNAUTHORIZED);
    let foreign = decide(&base, org_a.id, member_message_seq, &token_mia).await;
    assert_eq!(
        foreign.status,
        reqwest::StatusCode::FORBIDDEN,
        "{}",
        foreign.text
    );
    let reverse = decide(&base, org_b.id, org_b_message_seq, &token_ana).await;
    assert_eq!(
        reverse.status,
        reqwest::StatusCode::FORBIDDEN,
        "{}",
        reverse.text
    );
}
